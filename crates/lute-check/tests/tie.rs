//! dsl 0.26.0 §8 (T3-2): `W-BEAT-PRIORITY-TIE` normalizes negations before
//! the exclusivity check (De Morgan), reads a beat's own asserts under its
//! `once`, and says why two `when`s are not exclusive.

use std::path::PathBuf;

use lute_check::{
    CheckInput, FoldedEnv, Mode, ProjectDocs, SchemaImports, check_project_beats, fold_env,
};
use lute_core_span::Diagnostic;
fn input(text: &str) -> CheckInput {
    CheckInput::new(
        text.to_string(),
        "tie026".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            Default::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    )
}

fn vocab(tier: &str) -> String {
    format!(
        "entities:\n  foe: {{ members: [thief, cook] }}\n  item: {{ members: [key] }}\n\
         relations:\n  beaten: {{ args: [foe], tier: run }}\n  hasItem: {{ args: [item], tier: {tier} }}\n\
         state:\n  run.day: {{ type: int, default: 0 }}\n"
    )
}

fn lore(tier: &str, body: &str) -> String {
    format!("---\nkind: lore\nid: barks\n{}---\n{body}", vocab(tier))
}

fn scene(tier: &str, id: &str, fm: &str, body: &str) -> String {
    format!(
        "---\nkind: scene\nid: {id}\n{fm}{}---\n## Shot 1.\n@narrator: Hi.\n{body}",
        vocab(tier)
    )
}

fn entry(id: &str, when: &str) -> String {
    format!(
        "<entry id=\"{id}\" on=\"talk\" priority=\"10\" when=\"{when}\">\n@narrator: {id}.\n</entry>\n"
    )
}

fn ties(texts: &[&str]) -> Vec<Diagnostic> {
    let mut raw = Vec::new();
    for (i, text) in texts.iter().enumerate() {
        let input = input(text);
        let (doc, _) = lute_syntax::parse(&input.text);
        raw.push((PathBuf::from(format!("{i}.lute")), doc));
    }
    let owned = ProjectDocs::parse(raw, lute_manifest::core::core_snapshot());
    let views = owned.views();
    let foldeds: Vec<_> = owned
        .documents()
        .iter()
        .zip(texts)
        .map(|((_, doc), text)| fold_env(doc, &input(text)).0)
        .collect();
    let refs: Vec<&FoldedEnv> = foldeds.iter().collect();
    check_project_beats(
        &views,
        &refs,
        &lute_check::cast::fact_producers(&views, &Default::default()),
        None,
        &Default::default(),
    )
    .into_iter()
    .map(|(_, d)| d)
    .filter(|d| d.code == "W-BEAT-PRIORITY-TIE")
    .collect()
}

const BOTH: &str = "holds('beaten', ['thief']) && holds('beaten', ['cook'])";

#[test]
fn negations_are_normalized_before_the_exclusivity_check() {
    for negated in [
        "!(holds('beaten', ['thief']) && holds('beaten', ['cook']))",
        "!holds('beaten', ['thief']) || !holds('beaten', ['cook'])",
        "!(!(!holds('beaten', ['thief']) || !holds('beaten', ['cook']))) || (run.day < 0 && run.day > 0)",
        "!(run.day >= 3) && !holds('beaten', ['cook'])",
    ] {
        let when = if negated.contains("run.day >= 3") {
            "run.day > 5 || holds('beaten', ['cook'])"
        } else {
            BOTH
        };
        let body = [entry("neg", negated), entry("pos", when)].concat();
        let out = ties(&[&lore("run", &body)]);
        assert!(out.is_empty(), "{negated}: {out:?}");
    }
    // A disjunct that overlaps keeps the tie, and says on which path.
    let body = [
        entry("neg", "!holds('beaten', ['thief']) || run.day > 2"),
        entry("pos", BOTH),
    ]
    .concat();
    let out = ties(&[&lore("run", &body)]);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(
        out[0].message.contains("entry `neg` reads `run.day`"),
        "{}",
        out[0].message
    );
}

#[test]
fn a_fact_only_the_beats_own_unplayed_presentation_asserts_excludes_it() {
    // The hand-off scene (`once: run`, no `when`) asserts `hasItem(key)`;
    // the bark needs it. In a run they never compete.
    let giver = scene(
        "run",
        "giver",
        "on: talk\npriority: 10\n",
        "::assert{hasItem(key)}\n",
    );
    let bark = lore("run", &entry("after", "holds('hasItem', ['key'])"));
    assert!(ties(&[&giver, &bark]).is_empty());

    // A user-tier fact outlives the run the scene is spent for.
    let giver_user = scene(
        "user",
        "giver",
        "on: talk\npriority: 10\n",
        "::assert{hasItem(key)}\n",
    );
    let bark_user = lore("user", &entry("after", "holds('hasItem', ['key'])"));
    let out = ties(&[&giver_user, &bark_user]);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(
        out[0]
            .message
            .contains("`hasItem(key)` is `tier: user`, which persists across runs"),
        "{}",
        out[0].message
    );

    // Another producer can assert it before the scene plays.
    let other = scene("run", "other", "on: shop\n", "::assert{hasItem(key)}\n");
    let out = ties(&[&giver, &bark, &other]);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(
        out[0]
            .message
            .contains("`hasItem(key)` is also asserted in 2.lute"),
        "{}",
        out[0].message
    );

    // A repeatable scene plays again after asserting it.
    let again = scene(
        "run",
        "giver",
        "on: talk\npriority: 10\nonce: false\nwhen: 'run.day > 1'\n",
        "::assert{hasItem(key)}\n",
    );
    let out = ties(&[&again, &bark]);
    assert_eq!(out.len(), 1, "{out:?}");
    // dsl 0.28.0: the wording covers `once: false` and a latched `spentBy`
    // alike — neither is spent by being presented.
    assert!(
        out[0]
            .message
            .contains("it is not spent by being presented"),
        "{}",
        out[0].message
    );
}

#[test]
fn a_flag_that_outlives_a_run_spend_is_named() {
    let rod = scene("run", "nedRod", "on: talk\npriority: 10\nonce: run\n", "");
    let bark = lore("run", &entry("nedAfter", "visited('nedRod')"));
    let out = ties(&[&rod, &bark]);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(
        out[0]
            .message
            .contains("`visited('nedRod')` persists across runs; `once: run` does not"),
        "{}",
        out[0].message
    );
    // No `when` at all is said as such.
    let plain = scene("run", "plain", "on: talk\npriority: 10\n", "");
    let out = ties(&[&plain, &lore("run", &entry("any", "run.day > 1"))]);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(
        out[0].message.contains("scene `plain` has no `when`"),
        "{}",
        out[0].message
    );
}

/// dsl 0.27.0 (T3-11): a beat waiting on `after: visited('X')` and a
/// `once: user` `X` are never eligible together — `X` is spent exactly when
/// it is visited. A `once: run` `X` plays again in a later run, so that
/// pair still ties.
#[test]
fn a_beat_after_a_once_user_beat_never_ties_it() {
    let first = |once: &str| {
        scene(
            "run",
            "h3",
            &format!("on: talk\npriority: 10\nonce: {once}\nwhen: 'run.day >= 1'\n"),
            "",
        )
    };
    let encore = scene(
        "run",
        "encore",
        "on: talk\npriority: 10\nonce: user\nafter: visited('h3')\nwhen: 'run.day >= 1'\n",
        "",
    );
    let out = ties(&[&first("user"), &encore]);
    assert!(out.is_empty(), "{out:?}");
    let out = ties(&[&first("run"), &encore]);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(
        out[0]
            .message
            .contains("`visited('h3')` persists across runs"),
        "{}",
        out[0].message
    );
}

/// G-1: the same along a chain — `encore` after `visited('mid')`, `mid`
/// after `visited('h3')`: `mid` is visited only once `h3` was, so `encore`
/// needs `h3` spent and never ties it. A cycle of `after:`s stays finite.
#[test]
fn a_beat_after_a_chain_of_afters_never_ties_its_once_user_root() {
    let beat = |id: &str, after: &str| {
        scene(
            "run",
            id,
            &format!("on: talk\npriority: 10\nonce: user\n{after}when: 'run.day >= 1'\n"),
            "",
        )
    };
    let h3 = beat("h3", "");
    let mid = beat("mid", "after: visited('h3')\n");
    let encore = beat("encore", "after: visited('mid')\n");
    let out = ties(&[&h3, &mid, &encore]);
    assert!(out.is_empty(), "{out:?}");
    // A cycle (`h3` waits on `encore` too): the closure terminates.
    let h3 = beat("h3", "after: visited('encore')\n");
    let _ = ties(&[&h3, &mid, &encore]);
}

/// dsl 0.27.0 (T3-11): beats that tie one another draw ONE warning naming
/// each once, at the first — not one per beat repeating every earlier pair.
#[test]
fn beats_that_tie_together_draw_one_warning_with_each_reason_once() {
    let stubs: Vec<String> = (0..6)
        .map(|i| scene("run", &format!("s{i}"), "on: talk\npriority: 10\n", ""))
        .collect();
    let refs: Vec<&str> = stubs.iter().map(String::as_str).collect();
    let out = ties(&refs);
    assert_eq!(out.len(), 1, "{out:?}");
    let m = &out[0].message;
    assert!(
        m.starts_with(
            "scene `s0`, scene `s1`, scene `s2`, scene `s3`, scene `s4` and scene `s5` share \
             priority 10 on occasion `talk`"
        ),
        "{m}"
    );
    assert_eq!(m.matches("scene `s1`").count(), 1, "{m}");
    assert_eq!(m.matches("has a `when`").count(), 1, "{m}");
    assert!(m.contains("none of them has a `when`"), "{m}");
}
