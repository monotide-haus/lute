//! Reward-element checks (dsl 0.16.0 §2/§4/§6): the shape closure
//! (`E-REWARD-ATTR`), the D-J attribute closure (`E-UNKNOWN-ATTR`), the
//! vocabulary closure (`E-REWARD-KIND`), the Bool profile gate on
//! `reward.when`, and `E-MAYBE-UNSET` for a maybe-unset read reached
//! through a reward guard.

use lute_check::{CheckInput, CheckResult, Mode, SchemaImports, check};
use lute_core_span::Severity;
use lute_manifest::provider::ProviderSet;
use lute_manifest::schema::RewardKindDecl;
use lute_manifest::snapshot::CapabilitySnapshot;

fn run_with(text: &str, snapshot: CapabilitySnapshot) -> CheckResult {
    let input = CheckInput::new(
        text.to_string(),
        "reward".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            snapshot,
            ProviderSet::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    );
    check(&input)
}

fn run(text: &str) -> CheckResult {
    run_with(text, lute_manifest::core::load_core_snapshot())
}

fn codes(text: &str) -> Vec<String> {
    run(text).diagnostics.into_iter().map(|d| d.code).collect()
}

fn codes_with(text: &str, snapshot: CapabilitySnapshot) -> Vec<String> {
    run_with(text, snapshot)
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect()
}

#[test]
fn quest_reward_missing_kind_is_e_reward_attr() {
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<reward amount=\"1\"/>\n</quest>\n");
    assert!(
        cs.iter().any(|c| c == "E-REWARD-ATTR"),
        "want E-REWARD-ATTR for a missing kind: {cs:?}"
    );
}

#[test]
fn quest_reward_malformed_amount_string_is_e_reward_attr() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<reward kind=\"gold\" amount=\"x\"/>\n</quest>\n",
    );
    assert!(
        cs.iter().any(|c| c == "E-REWARD-ATTR"),
        "want E-REWARD-ATTR for a non-numeric amount: {cs:?}"
    );
}

#[test]
fn quest_reward_reversed_range_is_e_reward_attr() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<reward kind=\"gold\" amount=\"5..2\"/>\n</quest>\n",
    );
    assert!(
        cs.iter().any(|c| c == "E-REWARD-ATTR"),
        "want E-REWARD-ATTR for a reversed range: {cs:?}"
    );
}

#[test]
fn objective_reward_with_outcome_is_e_reward_attr() {
    // dsl 0.16.0 §2 D-D: only a QUEST-level reward may carry `outcome="failed"`;
    // an objective grants at first `done` and never at fail.
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n\
         <objective id=\"o\" done=\"run.d\">\n\
         <reward kind=\"gold\" amount=\"1\" outcome=\"failed\"/>\n\
         </objective>\n</quest>\n",
    );
    assert!(
        cs.iter().any(|c| c == "E-REWARD-ATTR"),
        "want E-REWARD-ATTR for an objective-level `outcome=`: {cs:?}"
    );
}

#[test]
fn quest_reward_bad_outcome_value_is_e_reward_attr() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n\
         <reward kind=\"gold\" amount=\"1\" outcome=\"banana\"/>\n</quest>\n",
    );
    assert!(
        cs.iter().any(|c| c == "E-REWARD-ATTR"),
        "want E-REWARD-ATTR for outcome=\"banana\": {cs:?}"
    );
}

#[test]
fn quest_reward_unknown_attr_is_e_unknown_attr() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n\
         <reward kind=\"gold\" amount=\"1\" foo=\"bar\"/>\n</quest>\n",
    );
    assert!(
        cs.iter().any(|c| c == "E-UNKNOWN-ATTR"),
        "want E-UNKNOWN-ATTR for `foo=`: {cs:?}"
    );
}

#[test]
fn reward_when_that_fails_to_parse_hits_e_cel_parse() {
    let cs = codes(
        "---\nkind: quest\nstate:\n  run.x: { type: int, default: 0 }\n---\n\
         <quest id=\"q\">\n<reward kind=\"gold\" amount=\"1\" when=\"run.x >\"/>\n</quest>\n",
    );
    assert!(
        cs.iter().any(|c| c == "E-CEL-PARSE"),
        "want E-CEL-PARSE for a truncated when guard: {cs:?}"
    );
}

#[test]
fn reward_when_reading_maybe_unset_path_is_e_maybe_unset() {
    // `run.x` is declared but has no default → a bare read in the guard
    // is `E-MAYBE-UNSET` at the guard's slot span.
    let cs = codes(
        "---\nkind: quest\nstate:\n  run.x: { type: bool }\n---\n\
         <quest id=\"q\">\n<reward kind=\"gold\" amount=\"1\" when=\"run.x\"/>\n</quest>\n",
    );
    assert!(
        cs.iter().any(|c| c == "E-MAYBE-UNSET"),
        "want E-MAYBE-UNSET for a bare maybe-unset read in reward.when: {cs:?}"
    );
}

#[test]
fn vocabulary_gate_is_silent_when_no_reward_kinds_declared() {
    // dsl 0.16.0 §4: shape-only mode — a fresh scenario compiles with any
    // kind name because no plugin has published a vocabulary yet.
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<reward kind=\"GOLD\" amount=\"1\"/>\n</quest>\n",
    );
    assert!(
        !cs.iter().any(|c| c == "E-REWARD-KIND"),
        "shape-only mode must NOT gate on the vocabulary: {cs:?}"
    );
}

#[test]
fn foreign_kind_is_e_reward_kind_when_vocabulary_declared() {
    // With a `rewardKinds: {SHARD}` snapshot: `kind="GOLD"` is foreign;
    // `kind="SHARD"` is clean.
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.reward_kinds.insert(
        "SHARD".into(),
        RewardKindDecl {
            name: "SHARD".into(),
            ..Default::default()
        },
    );
    snap.version = lute_manifest::snapshot::capability_version(&snap);

    let cs_bad = codes_with(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<reward kind=\"GOLD\" amount=\"1\"/>\n</quest>\n",
        snap.clone(),
    );
    assert!(
        cs_bad.iter().any(|c| c == "E-REWARD-KIND"),
        "want E-REWARD-KIND for a foreign kind: {cs_bad:?}"
    );

    let cs_ok = codes_with(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<reward kind=\"SHARD\" amount=\"1\"/>\n</quest>\n",
        snap,
    );
    assert!(
        !cs_ok.iter().any(|c| c == "E-REWARD-KIND"),
        "a declared kind must not flag E-REWARD-KIND: {cs_ok:?}"
    );
}

/// dsl 0.26.0 §2.5 (T1-8): a snapshot whose `ITEM` kind carries `target`.
fn snap_with_target(target: lute_manifest::schema::RewardTarget) -> CapabilitySnapshot {
    snap_with_target_contract(Some(target))
}

/// A snapshot whose `ITEM` kind has `target:` as given (absent when `None`).
fn snap_with_target_contract(
    target: Option<lute_manifest::schema::RewardTarget>,
) -> CapabilitySnapshot {
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.reward_kinds.insert(
        "ITEM".into(),
        RewardKindDecl {
            name: "ITEM".into(),
            target,
            ..Default::default()
        },
    );
    snap.version = lute_manifest::snapshot::capability_version(&snap);
    snap
}

fn reward_target_diags(
    rewards: &str,
    target: lute_manifest::schema::RewardTarget,
    providers: ProviderSet,
) -> Vec<(String, String)> {
    let text = format!(
        "---\nkind: quest\nentities:\n  bagItem: {{ members: [goodRod, potion] }}\n  \
         loot: {{ open: engine }}\n---\n<quest id=\"q\">\n{rewards}</quest>\n"
    );
    let input = CheckInput::new(
        text,
        "reward".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            snap_with_target(target),
            providers,
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    );
    check(&input)
        .diagnostics
        .into_iter()
        .filter(|d| d.code == "E-REWARD-TARGET" || d.code == "W-CATALOG-STALE")
        .map(|d| (d.code, d.message))
        .collect()
}

fn entity_contract(kind: &str, required: bool) -> lute_manifest::schema::RewardTarget {
    lute_manifest::schema::RewardTarget {
        entity: Some(kind.into()),
        required,
        ..Default::default()
    }
}

#[test]
fn entity_target_contract_checks_membership_with_a_did_you_mean() {
    let ok = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"goodRod\"/>\n",
        entity_contract("bagItem", false),
        ProviderSet::default(),
    );
    assert!(ok.is_empty(), "a member target is clean: {ok:?}");

    let bad = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"godRod\"/>\n",
        entity_contract("bagItem", false),
        ProviderSet::default(),
    );
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert_eq!(bad[0].0, "E-REWARD-TARGET");
    assert!(bad[0].1.contains("did you mean `goodRod`"), "{bad:?}");
}

/// A member written with its kind's prefix is pointed at the bare member,
/// and a contract naming a kind the document's schemas lack says the kind
/// is missing (with a did-you-mean), not that the schema is unimported.
#[test]
fn entity_target_says_what_to_write_for_a_prefix_or_a_missing_kind() {
    let prefixed = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"bagItem.potion\"/>\n",
        entity_contract("bagItem", false),
        ProviderSet::default(),
    );
    assert_eq!(prefixed.len(), 1, "{prefixed:?}");
    assert!(
        prefixed[0].1.contains("write `target=\"potion\"`"),
        "{prefixed:?}"
    );

    let missing = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"potion\"/>\n",
        entity_contract("bagItems", false),
        ProviderSet::default(),
    );
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(
        missing[0].1.contains(
            "which neither this document nor a schema it `uses:` declares — did you mean `bagItem`?"
        ),
        "{missing:?}"
    );
    assert!(!missing[0].1.contains("import the schema"), "{missing:?}");
}

#[test]
fn an_open_entity_kind_accepts_any_target() {
    let d = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"anythingAtAll\"/>\n",
        entity_contract("loot", false),
        ProviderSet::default(),
    );
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn a_contract_naming_an_undeclared_kind_is_e_reward_target() {
    let d = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"goodRod\"/>\n",
        entity_contract("bagItems", false),
        ProviderSet::default(),
    );
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].1.contains("entity kind `bagItems`"), "{d:?}");
}

#[test]
fn required_rejects_a_missing_target_and_only_then() {
    let optional = reward_target_diags(
        "<reward kind=\"ITEM\"/>\n",
        entity_contract("bagItem", false),
        ProviderSet::default(),
    );
    assert!(
        optional.is_empty(),
        "no `required:`, no target is fine: {optional:?}"
    );

    let required = reward_target_diags(
        "<reward kind=\"ITEM\"/>\n<objective id=\"o\" title=\"O\" done=\"true\">\n\
         <reward kind=\"ITEM\"/>\n</objective>\n",
        entity_contract("bagItem", true),
        ProviderSet::default(),
    );
    assert_eq!(
        required
            .iter()
            .filter(|(c, _)| c == "E-REWARD-TARGET")
            .count(),
        2,
        "quest- and objective-level rewards both need a target: {required:?}"
    );
}

/// 0.49.0 §3.3 (#168): a kind declaring `target: { forbidden: true }`
/// rejects a `<reward>` with `target=` — quoted, an `@ref`, or bare (the
/// last two stay in the reward's residual attrs) — at the authored value,
/// and accepts one without it.
#[test]
fn forbidden_rejects_a_target_at_the_attribute() {
    let forbidden = || lute_manifest::schema::RewardTarget {
        forbidden: true,
        ..Default::default()
    };
    let none = reward_target_diags(
        "<reward kind=\"ITEM\"/>\n",
        forbidden(),
        ProviderSet::default(),
    );
    assert!(none.is_empty(), "no target is clean: {none:?}");

    // (authored attribute, the text the diagnostic spans)
    for (attr, anchor) in [
        ("target=\"goodRod\"", "goodRod"),
        ("target=@goodRod", "@goodRod"),
        ("target", "target"),
    ] {
        let text = format!(
            "---\nkind: quest\nentities:\n  bagItem: {{ members: [goodRod, potion] }}\n  \
             loot: {{ open: engine }}\n---\n<quest id=\"q\">\n<reward kind=\"ITEM\" {attr}/>\n\
             </quest>\n"
        );
        let input = CheckInput::new(
            text.clone(),
            "reward".into(),
            Mode::Author,
            lute_check::InputSources::from_parts(
                snap_with_target(forbidden()),
                ProviderSet::default(),
                SchemaImports::default(),
                Default::default(),
                Default::default(),
            ),
        );
        let diags: Vec<_> = check(&input)
            .diagnostics
            .into_iter()
            .filter(|d| d.code == "E-REWARD-TARGET" || d.code == "E-REWARD-ATTR")
            .collect();
        assert_eq!(diags.len(), 1, "{attr}: {diags:?}");
        let d = &diags[0];
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(
            d.message,
            "`<reward kind=\"ITEM\">` takes no `target=`: its reward kind declares \
             `target: { forbidden: true }` — remove the attribute"
        );
        let at = text.find(attr).unwrap() + attr.find(anchor).unwrap();
        assert_eq!(
            &text[d.span.byte_start..d.span.byte_end],
            anchor,
            "{attr}: anchored at the authored value"
        );
        assert_eq!(d.span.byte_start, at, "{attr}");
    }
}

/// 0.49.0 §3.3 (#192): only a quoted `target="…"` reaches the IR, so an
/// `@ref` or a bare `target` is `E-REWARD-ATTR` at the value under every
/// contract — `required: true` does not also call it missing, and an
/// `entity:`/`provider:` contract (which cannot judge a reference) reports
/// nothing more. A kind with no contract refuses it too.
#[test]
fn an_unquoted_target_is_refused_under_every_contract() {
    let catalog = || {
        ProviderSet::from_one(lute_manifest::provider::ProviderSnapshot {
            manifest_version: "v".into(),
            provider_version: "1".into(),
            entries: [("items".to_string(), vec!["goodRod".to_string()])].into(),
            stale: false,
        })
    };
    let contracts = [
        ("required", Some(entity_contract("bagItem", true))),
        ("entity", Some(entity_contract("bagItem", false))),
        (
            "provider",
            Some(lute_manifest::schema::RewardTarget {
                provider: Some("items".into()),
                ..Default::default()
            }),
        ),
        // The kind declares no `target:` at all.
        ("none", None),
    ];
    for (name, contract) in contracts {
        for (attr, anchor, why) in [
            (
                "target=@goodRod",
                "@goodRod",
                "`target=@goodRod` is a reference",
            ),
            ("target", "target", "a bare `target` has no value"),
        ] {
            let text = format!(
                "---\nkind: quest\nentities:\n  bagItem: {{ members: [goodRod, potion] }}\n---\n\
                 <quest id=\"q\">\n<reward kind=\"ITEM\" {attr}/>\n</quest>\n"
            );
            let input = CheckInput::new(
                text.clone(),
                "reward".into(),
                Mode::Author,
                lute_check::InputSources::from_parts(
                    snap_with_target_contract(contract.clone()),
                    catalog(),
                    SchemaImports::default(),
                    Default::default(),
                    Default::default(),
                ),
            );
            let diags: Vec<_> = check(&input)
                .diagnostics
                .into_iter()
                .filter(|d| d.code.starts_with("E-REWARD") || d.code == "W-CATALOG-STALE")
                .collect();
            assert_eq!(diags.len(), 1, "{name} {attr}: {diags:?}");
            let d = &diags[0];
            assert_eq!(d.code, "E-REWARD-ATTR", "{name} {attr}");
            assert_eq!(
                d.message,
                format!(
                    "`<reward target=…>` takes a quoted id, e.g. `target=\"potion\"`: {why}, and \
                     a reward's target is static data the engine grants against (0.49.0 §3.3)"
                ),
                "{name} {attr}"
            );
            assert_eq!(
                &text[d.span.byte_start..d.span.byte_end],
                anchor,
                "{name} {attr}"
            );
        }
    }
}

#[test]
fn provider_target_contract_resolves_against_the_pinned_catalog() {
    let providers = |stale: bool| {
        ProviderSet::from_one(lute_manifest::provider::ProviderSnapshot {
            manifest_version: "v".into(),
            provider_version: "1".into(),
            entries: [("items".to_string(), vec!["goodRod".to_string()])].into(),
            stale,
        })
    };
    let contract = || lute_manifest::schema::RewardTarget {
        provider: Some("items".into()),
        ..Default::default()
    };
    let ok = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"goodRod\"/>\n",
        contract(),
        providers(false),
    );
    assert!(ok.is_empty(), "{ok:?}");
    let absent = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"superRod\"/>\n",
        contract(),
        providers(false),
    );
    assert_eq!(absent.len(), 1, "{absent:?}");
    assert_eq!(absent[0].0, "E-REWARD-TARGET");
    let stale = reward_target_diags(
        "<reward kind=\"ITEM\" target=\"superRod\"/>\n",
        contract(),
        providers(true),
    );
    assert_eq!(stale.len(), 1, "{stale:?}");
    assert_eq!(stale[0].0, "W-CATALOG-STALE", "a stale catalog only warns");
}
