//! `<reward/>` checks (dsl 0.16.0, 0.23.0 §8, 0.26.0 §2.5): shape, kind
//! vocabulary, target contract, and double credit.

use super::{
    diag, Arm, AttrValue, BTreeMap, CapabilitySnapshot, Diagnostic, EntityKindDecl, IdStatus,
    KindShape, Node, ProviderSet, Quest, Reward, RewardTarget, Severity, Span,
};
use lute_manifest::schema::RewardKindDecl;

/// `E-REWARD-ATTR` (dsl 0.16.0 §2/§6): a `<reward>` element's shape is
/// malformed — missing/empty `kind`, an `amount=` value that is not a
/// signed integer or an inclusive `N..M` range with `N <= M`, an `outcome=`
/// value other than `"failed"`, `outcome=` authored on an objective-level
/// reward (only quest-level rewards fire on failure), or (0.52.0 §7.2) an
/// `@ref` value of a kind attribute. Anchored at the offending attribute
/// value (or the reward element for missing `kind`). Unknown attribute keys
/// are `E-UNKNOWN-ATTR` via the D-J closure.
pub const E_REWARD_ATTR: &str = "E-REWARD-ATTR";

/// `E-REWARD-KIND` (dsl 0.16.0 §4/§6): a `<reward kind="…">` value is not
/// a declared reward kind in the resolved capability snapshot's
/// `rewardKinds` vocabulary. Silently accepted when the snapshot carries
/// NO reward kinds (shape-only mode — every scenario compiles clean until
/// a plugin publishes a vocabulary).
pub const E_REWARD_KIND: &str = "E-REWARD-KIND";

/// Reward shape (`E-REWARD-ATTR`) + vocabulary (`E-REWARD-KIND`) + target
/// contract (`E-REWARD-TARGET`) + D-J attribute closure (`E-UNKNOWN-ATTR`)
/// and kind attribute (0.52.0 §7.2: typed like directive attributes,
/// `E-MISSING-ATTR`) checks for every `<reward/>` on this quest AND its
/// objectives (dsl 0.16.0 §2, §4, §6; 0.26.0 §2.5). The vocabulary gate
/// stays silent when `snapshot.reward_kinds` is empty. `providers` resolves
/// a `{ provider: … }` target contract, `kinds` (the document's merged
/// entity kinds) an `{ entity: … }` one; `domains` (the document's merged
/// domains) types a kind attribute as it types a directive's. Anchored at
/// the offending attribute so the author's editor lands on the fault, not
/// the enclosing element.
pub fn check_quest_rewards(
    quest: &Quest,
    snapshot: &CapabilitySnapshot,
    providers: &ProviderSet,
    kinds: &BTreeMap<String, EntityKindDecl>,
    domains: &BTreeMap<String, lute_manifest::snapshot::Domain>,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let targets = RewardTargetEnv { providers, kinds };
    let cx = crate::logic_attrs::StampCx {
        snapshot,
        providers,
        domains,
    };
    for r in &quest.rewards {
        check_one_reward(r, cx, &targets, RewardPos::Quest, &mut diags);
    }
    for node in &quest.body {
        if let Node::Objective(o) = node {
            for r in &o.rewards {
                check_one_reward(r, cx, &targets, RewardPos::Objective, &mut diags);
            }
        }
    }
    check_reward_ids(quest, &mut diags);
    check_reward_double_credit(quest, snapshot, &mut diags);
    diags
}

/// `E-REWARD-DUP` (dsl 0.37.0 §3.5, D10): two rewards of one quest — its
/// own and its objectives' — carry the same `id=`.
pub const E_REWARD_DUP: &str = "E-REWARD-DUP";

/// Whether `id` is the bounded reward-id token `[A-Za-z][A-Za-z0-9_-]{0,63}`
/// (dsl 0.37.0 §3.5).
fn is_reward_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphabetic()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

/// dsl 0.37.0 §3.5: every reward `id=` of `quest` is the bounded token
/// (`E-REWARD-ATTR`) and unique among the quest's rewards, quest-level and
/// objective-level alike (`E-REWARD-DUP`, at each repeat).
fn check_reward_ids(quest: &Quest, diags: &mut Vec<Diagnostic>) {
    let objective_rewards = quest.body.iter().flat_map(|n| match n {
        Node::Objective(o) => o.rewards.as_slice(),
        _ => &[],
    });
    let mut seen: BTreeMap<&str, Span> = BTreeMap::new();
    for r in quest.rewards.iter().chain(objective_rewards) {
        if let Some(a) = r.attrs.iter().find(|a| a.key == "id") {
            diags.push(diag(
                E_REWARD_ATTR,
                Severity::Error,
                "`<reward id=…>` takes a quoted token, e.g. `id=\"gold\"` (dsl 0.37.0 §3.5)"
                    .to_string(),
                a.value_span,
            ));
        }
        let Some((id, span)) = &r.id else {
            continue;
        };
        if !is_reward_id(id) {
            diags.push(diag(
                E_REWARD_ATTR,
                Severity::Error,
                format!(
                    "`<reward id=\"{id}\">` is not a reward id: a letter, then up to 63 letters, \
                     digits, `_` or `-` (dsl 0.37.0 §3.5)"
                ),
                *span,
            ));
            continue;
        }
        match seen.get(id.as_str()) {
            Some(first) => diags.push(diag(
                E_REWARD_DUP,
                Severity::Error,
                format!(
                    "reward id `{id}` is already used in quest `{}` (line {}) — a reward id is \
                     unique among its quest's rewards, objectives' included (dsl 0.37.0 §3.5)",
                    quest.id, first.line
                ),
                *span,
            )),
            None => {
                seen.insert(id, *span);
            }
        }
    }
}

/// What a reward kind's `target:` contract resolves against.
struct RewardTargetEnv<'a> {
    providers: &'a ProviderSet,
    kinds: &'a BTreeMap<String, EntityKindDecl>,
}

/// `E-REWARD-TARGET` (dsl 0.26.0 §2.5).
pub const E_REWARD_TARGET: &str = "E-REWARD-TARGET";

/// dsl 0.26.0 §2.5: `r.target` against its kind's `target:` contract. A
/// missing target fails only `required: true`; a present one fails
/// `forbidden: true` (0.49.0 §3.3), and must otherwise be a member of the
/// `entity:` kind (did-you-mean) or an id of the `provider:` catalog (a
/// stale snapshot only warns, as for a `providerRef` attr).
fn check_reward_target(
    r: &Reward,
    contract: &RewardTarget,
    env: &RewardTargetEnv<'_>,
) -> Option<Diagnostic> {
    let kind = r.kind.trim();
    if contract.forbidden {
        // Only a quoted `target="…"` is lifted into `r.target`; an `@ref` or
        // a bare `target` stays in `attrs`, and is an authored target too.
        let at = r.target_span.or_else(|| {
            r.attrs
                .iter()
                .find(|a| a.key == "target")
                .map(|a| a.value_span)
        });
        return at.map(|at| {
            diag(
                E_REWARD_TARGET,
                Severity::Error,
                format!(
                    "`<reward kind=\"{kind}\">` takes no `target=`: its reward kind declares \
                     `target: {{ forbidden: true }}` — remove the attribute"
                ),
                at,
            )
        });
    }
    let Some(target) = r.target.as_deref() else {
        // An `@ref` or bare `target` is written: [`refuse_unquoted_target`]
        // refuses it, and no contract judges it as absent.
        let written = r.attrs.iter().any(|a| a.key == "target");
        return (contract.required && !written).then(|| {
            diag(
                E_REWARD_TARGET,
                Severity::Error,
                format!(
                    "`<reward kind=\"{kind}\">` needs a `target=`: the reward kind declares \
                     `target: {{ required: true }}` (dsl 0.26.0 §2.5)"
                ),
                r.span,
            )
        });
    };
    let at = r.target_span.unwrap_or(r.span);
    if let Some(entity) = contract.entity.as_deref() {
        let message = match env.kinds.get(entity).map(|d| &d.shape) {
            None if env.kinds.is_empty() => format!(
                "`<reward kind=\"{kind}\">`'s target contract names entity kind `{entity}`, which \
                 this document does not declare — import the schema that declares it through \
                 `uses:` (dsl 0.26.0 §2.5)"
            ),
            // The document reads schemas; none of them has the kind.
            None => {
                let fix = match lute_manifest::suggest::nearest(
                    entity,
                    env.kinds.keys().map(String::as_str),
                    2,
                ) {
                    Some(near) => format!(
                        "did you mean `{near}`? Fix the reward kind's `target: {{ entity: … }}` \
                         in its plugin, or declare `{entity}` under `entities:` in a schema the \
                         document `uses:`"
                    ),
                    None => format!(
                        "declare `{entity}` under `entities:` in a schema the document `uses:`, \
                         or fix the reward kind's `target: {{ entity: … }}` in its plugin"
                    ),
                };
                format!(
                    "`<reward kind=\"{kind}\">`'s target contract names entity kind `{entity}`, \
                     which neither this document nor a schema it `uses:` declares — {fix} (dsl \
                     0.26.0 §2.5)"
                )
            }
            Some(KindShape::Members(ms)) if !ms.iter().any(|m| m == target) => {
                // `keepsake.skyStone`: the member, written with a prefix.
                let hint = match target.rsplit_once('.') {
                    Some((head, bare)) if ms.iter().any(|m| m == bare) => format!(
                        " — write `target=\"{bare}\"`: a reward's target names the member \
                         alone, without `{head}.`"
                    ),
                    _ => crate::rel_schema::member_hint(target, ms),
                };
                format!(
                    "`{target}` is not a member of entity kind `{entity}`, which `<reward \
                     kind=\"{kind}\">` targets (dsl 0.26.0 §2.5){hint}"
                )
            }
            Some(_) => return None,
        };
        return Some(diag(E_REWARD_TARGET, Severity::Error, message, at));
    }
    let provider = contract.provider.as_deref()?;
    match env.providers.contains(provider, target) {
        IdStatus::Fresh => None,
        IdStatus::Stale => Some(diag(
            "W-CATALOG-STALE",
            Severity::Warning,
            format!("`{target}` not found in `{provider}` catalog (snapshot is stale/offline)"),
            at,
        )),
        IdStatus::Absent => Some(diag(
            E_REWARD_TARGET,
            Severity::Error,
            format!(
                "`{target}` is not a known `{provider}` id, which `<reward kind=\"{kind}\">` \
                 targets (dsl 0.26.0 §2.5)"
            ),
            at,
        )),
    }
}

/// `W-REWARD-DOUBLE-CREDIT` (dsl 0.23.0 §8): a reward kind that declares
/// `credits: <path>` already adds its amount to `<path>` when granted, so a
/// content `::set` of that same path in one of this quest's handlers — an
/// `<on>` body or an objective's completion body — pays twice.
pub const W_REWARD_DOUBLE_CREDIT: &str = "W-REWARD-DOUBLE-CREDIT";

fn check_reward_double_credit(
    quest: &Quest,
    snapshot: &CapabilitySnapshot,
    diags: &mut Vec<Diagnostic>,
) {
    let objective_rewards = quest.body.iter().flat_map(|n| match n {
        Node::Objective(o) => o.rewards.as_slice(),
        _ => &[],
    });
    // credited path -> the first reward kind crediting it.
    let mut credited: std::collections::BTreeMap<&str, &str> = std::collections::BTreeMap::new();
    for r in quest.rewards.iter().chain(objective_rewards) {
        let kind = r.kind.trim();
        if let Some(path) = snapshot
            .reward_kinds
            .get(kind)
            .and_then(|k| k.credits.as_deref())
        {
            credited.entry(path).or_insert(kind);
        }
    }
    if credited.is_empty() {
        return;
    }
    let mut sets: Vec<&lute_syntax::ast::Set> = Vec::new();
    for node in &quest.body {
        match node {
            Node::On(o) => collect_sets(&o.body, &mut sets),
            Node::Objective(o) => collect_sets(&o.body, &mut sets),
            _ => {}
        }
    }
    for s in sets {
        if let Some(kind) = credited.get(s.path.as_str()) {
            diags.push(diag(
                W_REWARD_DOUBLE_CREDIT,
                Severity::Warning,
                format!(
                    "`::set` of `{}` in a handler of quest `{}`: its `<reward kind=\"{kind}\">` \
                     already credits `{}` when granted, so the player is paid twice — drop \
                     the `::set` or the reward (dsl 0.23.0 §8)",
                    s.path, quest.id, s.path
                ),
                s.path_span,
            ));
        }
    }
}

/// Every `::set` in `nodes`, descending into choice and arm bodies.
fn collect_sets<'a>(nodes: &'a [Node], out: &mut Vec<&'a lute_syntax::ast::Set>) {
    for node in nodes {
        match node {
            Node::Set(s) => out.push(s),
            Node::Branch(b) => {
                for c in &b.choices {
                    collect_sets(&c.body, out);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies() {
                    collect_sets(b, out);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            collect_sets(body, out);
                        }
                    }
                }
            }
            Node::Objective(o) => collect_sets(&o.body, out),
            Node::On(o) => collect_sets(&o.body, out),
            Node::Element(e) => collect_sets(&e.body, out),
            _ => {}
        }
    }
}

/// The two owner positions a `<reward/>` can occupy (dsl 0.16.0 §2 / D-D).
/// A quest-level reward MAY carry `outcome="failed"`; an objective-level reward
/// MAY NOT (an objective grants at first `done`, never at fail).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RewardPos {
    Quest,
    Objective,
}

fn check_one_reward(
    r: &Reward,
    cx: crate::logic_attrs::StampCx<'_>,
    targets: &RewardTargetEnv<'_>,
    pos: RewardPos,
    diags: &mut Vec<Diagnostic>,
) {
    let snapshot = cx.snapshot;
    // Shape: `kind=` is required (dsl 0.16.0 §2). An empty value hits
    // `E-REWARD-ATTR` at the value span (or the open-tag span when the
    // attribute is missing — the parser stores the same span in both
    // cases, matching how `<quest follows=>` / `<objective quest=>` degrade
    // an absent attr).
    if r.kind.trim().is_empty() {
        diags.push(diag(
            E_REWARD_ATTR,
            Severity::Error,
            "`<reward>` requires a non-empty `kind` (dsl 0.16.0 §2)".to_string(),
            r.kind_span,
        ));
    }
    // A malformed `amount=` was preserved in `attrs` by the parser so the
    // checker can anchor `E-REWARD-ATTR` at the value span exactly. `N > M`
    // is one of the shapes `parse_reward_amount` rejects.
    if r.amount.is_none() {
        if let Some(a) = r.attrs.iter().find(|a| a.key == "amount") {
            let raw = match &a.value {
                AttrValue::Str(s) => s.as_str(),
                _ => "",
            };
            diags.push(diag(
                E_REWARD_ATTR,
                Severity::Error,
                format!(
                    "`<reward amount=\"{raw}\">` is not a valid literal; use a signed integer or \
                     an inclusive `N..M` range with `N <= M` (dsl 0.16.0 §2)"
                ),
                a.value_span,
            ));
        }
    }
    // `outcome=` enum: `"failed"` is the only legal value (dsl 0.16.0 §2),
    // and ONLY on a quest-level reward — an objective reward fires at first
    // `done`, never at fail. Both misuses share the E-REWARD-ATTR code
    // because they are the same rule ("the outcome= surface has no meaning
    // here"); the message names which half.
    if let (Some(outcome), Some(outcome_span)) = (r.outcome.as_deref(), r.outcome_span) {
        if matches!(pos, RewardPos::Objective) {
            diags.push(diag(
                E_REWARD_ATTR,
                Severity::Error,
                "`<reward outcome=…>` is legal only on a quest-level reward; an objective grants \
                 at first `done` and never at fail"
                    .to_string(),
                outcome_span,
            ));
        } else if outcome != "failed" {
            diags.push(diag(
                E_REWARD_ATTR,
                Severity::Error,
                format!(
                    "`<reward outcome=\"{outcome}\">` is not a legal outcome; `failed` is the only \
                     accepted value (a reward without `outcome=` grants on `complete`)"
                ),
                outcome_span,
            ));
        }
    }
    // Vocabulary (dsl 0.16.0 §4): only when a plugin has published one.
    // Skips a shape-invalid empty kind — the E-REWARD-ATTR above already
    // owns that (one code per fault, D-A).
    if !snapshot.reward_kinds.is_empty()
        && !r.kind.trim().is_empty()
        && !snapshot.reward_kinds.contains_key(r.kind.trim())
    {
        diags.push(diag(
            E_REWARD_KIND,
            Severity::Error,
            format!(
                "`<reward kind=\"{}\">` names no declared reward kind{}; add it to a plugin's \
                 `rewardKinds:` export",
                r.kind,
                lute_manifest::suggest::did_you_mean(
                    r.kind.trim(),
                    snapshot.reward_kinds.keys().map(String::as_str)
                )
            ),
            r.kind_span,
        ));
    }
    // dsl 0.26.0 §2.5: the kind's `target:` contract.
    let kind = snapshot.reward_kinds.get(r.kind.trim());
    let contract = kind.and_then(|k| k.target.as_ref());
    // A `forbidden` contract reports any written target itself (remove it).
    if !contract.is_some_and(|c| c.forbidden) {
        refuse_unquoted_target(r, diags);
    }
    if let Some(contract) = contract {
        diags.extend(check_reward_target(r, contract, targets));
    }
    // D-J attribute closure (dsl 0.16.0 §2 tag row) — E-UNKNOWN-ATTR at
    // each residual key's own span; 0.52.0 §7.2: the kind's attributes join
    // it, typed by their declarations. A malformed `amount=` also survives
    // in `attrs`, but `amount` is in REWARD_ATTRS so it is not reported
    // here; its E-REWARD-ATTR emission above owns the diagnostic.
    crate::logic_attrs::check_reward_attrs(r, kind, cx, diags);
    if let Some(kind) = kind {
        check_kind_attrs(r, kind, diags);
    }
}

/// 0.52.0 §7.2: what the closure does not judge of a reward's kind
/// attributes — an `@ref` value (`E-REWARD-ATTR`: the engine grants against
/// static data, as for `target=`) and a `required: true` attribute the
/// reward does not write (`E-MISSING-ATTR`, at the element; a declared
/// `default:` does not satisfy it, as on a directive).
fn check_kind_attrs(r: &Reward, kind: &RewardKindDecl, diags: &mut Vec<Diagnostic>) {
    for a in &r.attrs {
        let AttrValue::Ref(slot) = &a.value else {
            continue;
        };
        if !kind.attrs.iter().any(|d| d.name == a.key) {
            continue;
        }
        diags.push(diag(
            E_REWARD_ATTR,
            Severity::Error,
            format!(
                "`<reward {key}={raw}>`: a reward's attributes are static data the engine \
                 grants against — write a quoted value (`{key}=\"…\"`)",
                key = a.key,
                raw = slot.raw.trim()
            ),
            a.value_span,
        ));
    }
    for d in kind.attrs.iter().filter(|d| d.required) {
        if !r.attrs.iter().any(|a| a.key == d.name) {
            diags.push(diag(
                "E-MISSING-ATTR",
                Severity::Error,
                format!(
                    "`<reward kind=\"{}\">` requires attribute `{}`",
                    kind.name, d.name
                ),
                r.span,
            ));
        }
    }
}

/// 0.49.0 §3.3 (#192): a reward's target is a quoted id. Only `target="…"`
/// reaches the IR (`RewardEntry.target`, static data the engine grants
/// against); an `@ref` or a bare `target` would be dropped, so it is
/// `E-REWARD-ATTR` at the value, whatever the kind's target contract — no
/// `entity:`/`provider:` contract can judge a reference.
fn refuse_unquoted_target(r: &Reward, diags: &mut Vec<Diagnostic>) {
    let Some(a) = r.attrs.iter().find(|a| a.key == "target") else {
        return;
    };
    let written = match &a.value {
        AttrValue::Ref(slot) => format!("`target={}` is a reference", slot.raw),
        AttrValue::BoolTrue | AttrValue::Str(_) => "a bare `target` has no value".to_string(),
    };
    diags.push(diag(
        E_REWARD_ATTR,
        Severity::Error,
        format!(
            "`<reward target=…>` takes a quoted id, e.g. `target=\"potion\"`: {written}, and a \
             reward's target is static data the engine grants against (0.49.0 §3.3)"
        ),
        a.value_span,
    ));
}
