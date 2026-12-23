//! The quest walk — events, monotonic objectives, fail precedence (dsl
//! 0.4.0 §4.4, Task 20). Fixtures: `docs/examples/quest-rescue-halsin.lute`
//! (the §4.6 worked example, adapted per its own header comment) for the
//! event/objective/completion/fail-precedence mechanics (a)-(c); a small
//! synthetic quest for the pre-event-snapshot mechanism (d), which
//! `quest-rescue-halsin.lute` doesn't exercise (it has only one `<on>` per
//! event).
//!
//! Harness mirrors `tests/walk.rs`'s `input_for`/`load_input` idiom (each
//! integration-test binary carries its own small copy — the house
//! precedent `tests/mock.rs`/`tests/walk.rs` already both follow).

use std::path::Path;

use lute_check::{CheckInput, Mode};
use lute_trace::mock::MockSet;
use lute_trace::{Decision, Step, TraceExit, UnresolvedEntry, trace_document};

/// Assemble a [`CheckInput`] for `text` exactly as `lute check`/`lute
/// compile`/`lute trace` do (no `--project`; `base` resolves any `uses:`/
/// `components:` relative paths).
fn input_for(text: &str, uri: &str, base: &Path) -> CheckInput {
    input_for_with(text, uri, base, |_| {})
}

/// [`input_for`], with `edit` applied to the resolved snapshot first.
fn input_for_with(
    text: &str,
    uri: &str,
    base: &Path,
    edit: impl FnOnce(&mut lute_manifest::snapshot::CapabilitySnapshot),
) -> CheckInput {
    let (doc, parse_diags) = lute_syntax::parse(text);
    assert!(
        parse_diags.is_empty(),
        "fixture must parse clean: {parse_diags:?}"
    );
    let (meta0, _) = lute_check::parse_meta(
        &doc.meta,
        &lute_manifest::snapshot::CapabilitySnapshot::default(),
    );
    let (mut snapshot, _) = lute_manifest::project::resolve_document_snapshot(
        None,
        meta0.profile.as_deref(),
        &meta0.plugins,
    );
    edit(&mut snapshot);
    let imports = lute_check::resolve_imports(base, &meta0.uses, &meta0.extends, doc.meta.span);
    let components = lute_check::resolve_components(base, &meta0.components, doc.meta.span);
    CheckInput::new(
        text.to_string(),
        uri.to_string(),
        Mode::Ci,
        lute_check::InputSources::from_parts(
            snapshot,
            lute_manifest::provider::ProviderSet::default(),
            imports,
            components,
            Default::default(),
        ),
    )
}

/// Load and assemble a real `docs/examples/*.lute` fixture by path
/// (relative to this crate's `Cargo.toml`, the house `../../docs/examples/…`
/// idiom).
fn load_input(path: &str) -> CheckInput {
    let file = Path::new(path);
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let base = file.parent().unwrap_or_else(|| Path::new("."));
    input_for(&text, path, base)
}

/// rescueHalsin activates DECLARATIVELY (`start="holds(inParty(shadowheart))"`,
/// dsl 0.4.0 §4.4) — `questActive` fires automatically from that ONE
/// transition, so no `--event questActive` is supplied (that lifecycle name
/// is now `E-TRACE-EVENT`-rejected pre-walk, §4.3).
fn quest_facts(facts: &[&str]) -> MockSet {
    MockSet {
        facts: facts.iter().map(std::string::ToString::to_string).collect(),
        ..Default::default()
    }
}

fn assert_complete(exit: &TraceExit) {
    assert!(
        matches!(exit, TraceExit::Complete),
        "expected Complete, got {exit:?}"
    );
}

fn assert_incomplete(exit: &TraceExit) {
    assert!(
        matches!(exit, TraceExit::Incomplete),
        "expected Incomplete, got {exit:?}"
    );
}

fn quest_decision<'a>(decisions: &'a [Decision], outcome: &str) -> Option<&'a Decision> {
    decisions
        .iter()
        .find(|d| d.construct == "quest" && d.outcome == outcome)
}

fn has_step_assert(steps: &[Step], text: &str) -> bool {
    steps
        .iter()
        .any(|s| matches!(s, Step::Assert { text: t, .. } if t == text))
}

fn count_step_assert(steps: &[Step], text: &str) -> usize {
    steps
        .iter()
        .filter(|s| matches!(s, Step::Assert { text: t, .. } if t == text))
        .count()
}

fn count_quest_decisions(decisions: &[Decision], id: &str, outcome: &str) -> usize {
    decisions
        .iter()
        .filter(|d| d.construct == "quest" && d.id == id && d.outcome == outcome)
        .count()
}

fn has_step_retract(steps: &[Step], text: &str) -> bool {
    steps
        .iter()
        .any(|s| matches!(s, Step::Retract { text: t, .. } if t == text))
}

fn has_step_set(steps: &[Step], path: &str, value: &str) -> bool {
    steps
        .iter()
        .any(|s| matches!(s, Step::Set { path: p, value: v, .. } if p == path && v == value))
}

fn has_line_containing(steps: &[Step], needle: &str) -> bool {
    steps
        .iter()
        .any(|s| matches!(s, Step::Line { text, .. } if text.contains(needle)))
}

fn objective_unresolved<'a>(
    unresolved: &'a [UnresolvedEntry],
    id: &str,
) -> Option<&'a UnresolvedEntry> {
    unresolved
        .iter()
        .find(|u| u.construct == "objective" && u.id == id)
}

// ---------------------------------------------------------------------
// (a) The §4.6 quest transcript under `derive: false`: start decides true
//     -> active, the `<on questActive>` handler's assert lands, `learn`'s
//     `done` (an unsupplied `derive:true` relation) goes unknown -> incomplete,
//     naming `believesLocation` + the mock hint.
// ---------------------------------------------------------------------

#[test]
fn quest_activates_and_halts_on_unresolved_derived_objective() {
    let input = load_input("../../docs/examples/quest-rescue-halsin.lute");
    // `derive: false` (dsl 0.22.0 §6) reproduces the 0.21 model exactly.
    let mocks = MockSet {
        derive: Some(false),
        ..quest_facts(&["inParty(shadowheart)"])
    };

    let (report, exit) = trace_document(&input, mocks);
    assert_incomplete(&exit);

    // `start` decided true -> active, recorded EXACTLY once (the
    // declarative path activates at most one time per quest).
    let active =
        quest_decision(&report.decisions, "active").expect("quest must record an active decision");
    assert_eq!(active.id, "rescueHalsin");
    assert_eq!(
        count_quest_decisions(&report.decisions, "rescueHalsin", "active"),
        1,
        "activation must be recorded exactly once: {:?}",
        report.decisions
    );

    // The `<on event="questActive">` handler fired: its `::assert` landed
    // in the transcript — EXACTLY ONCE. Regression guard for the historical
    // double-fire (declarative auto-activation dispatching `questActive`,
    // then a `--event questActive` re-dispatching it a second time): that
    // event name is now `E-TRACE-EVENT`-rejected pre-walk (§4.3), so the
    // ONE call site in `walk_quest` is the only place it can ever fire.
    assert_eq!(
        count_step_assert(&report.steps, "heardLocation(player, halsin, grove)"),
        1,
        "questActive handler's assert must fire EXACTLY ONCE (double-fire regression): {:?}",
        report.steps
    );

    // `learn`'s `done` (`holds(believesLocation(...))`, `derive:true`,
    // never supplied) is unresolved, naming `believesLocation` and the
    // §4.6 "supply it as a mock" hint.
    let learn =
        objective_unresolved(&report.unresolved, "learn").expect("`learn` must be unresolved");
    assert!(
        learn
            .atoms
            .iter()
            .any(|a| a.contains("believesLocation") && a.contains("--fact")),
        "unresolved atoms must name believesLocation + the mock hint: {:?}",
        learn.atoms
    );

    // Never reaches completion or failure.
    assert!(quest_decision(&report.decisions, "complete").is_none());
    assert!(quest_decision(&report.decisions, "failed").is_none());
}

// ---------------------------------------------------------------------
// (b) Supplying both derived facts completes the quest: exit 0, state
//     complete, `questComplete` handlers' writes visible.
// ---------------------------------------------------------------------

#[test]
fn supplying_derived_facts_completes_the_quest() {
    let input = load_input("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = quest_facts(&[
        "inParty(shadowheart)",
        "believesLocation(player, halsin, grove)",
        "canReach(player, grove)",
    ]);

    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert!(
        report.unresolved.is_empty(),
        "a complete trace has nothing left unresolved: {:?}",
        report.unresolved
    );
    assert!(
        report.notes.is_empty(),
        "§3.1 note must not fire once `--fact` mocks are supplied: {:?}",
        report.notes
    );

    let complete = quest_decision(&report.decisions, "complete")
        .expect("quest must record a complete decision");
    assert_eq!(complete.id, "rescueHalsin");

    // Both objectives recorded done.
    let reach_done = report
        .decisions
        .iter()
        .any(|d| d.construct == "objective" && d.id == "reach" && d.outcome == "done");
    let learn_done = report
        .decisions
        .iter()
        .any(|d| d.construct == "objective" && d.id == "learn" && d.outcome == "done");
    assert!(
        reach_done,
        "reach must be recorded done: {:?}",
        report.decisions
    );
    assert!(
        learn_done,
        "learn must be recorded done: {:?}",
        report.decisions
    );

    // `questComplete`'s writes are visible in the transcript.
    assert!(
        has_step_retract(&report.steps, "captive(halsin)"),
        "retract must be visible: {:?}",
        report.steps
    );
    assert!(
        has_step_assert(&report.steps, "inParty(halsin)"),
        "assert must be visible: {:?}",
        report.steps
    );
    assert!(
        has_step_set(&report.steps, "user.xp", "300"),
        "set must be visible: {:?}",
        report.steps
    );
}

// ---------------------------------------------------------------------
// (c) Fail precedence (`0.2 §6.3`): a seeded `atLocation(halsin,
//     moonrise)` fails the quest EVEN THOUGH both objectives would
//     otherwise complete.
// ---------------------------------------------------------------------

#[test]
fn fail_takes_precedence_over_derived_completion() {
    let input = load_input("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = quest_facts(&[
        "inParty(shadowheart)",
        "believesLocation(player, halsin, grove)",
        "canReach(player, grove)",
        "atLocation(halsin, moonrise)",
    ]);

    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit); // every guard fully decided; the quest itself failed

    let failed =
        quest_decision(&report.decisions, "failed").expect("quest must record a failed decision");
    assert_eq!(failed.id, "rescueHalsin");

    // Completion never fires, even though both objectives are done.
    assert!(
        quest_decision(&report.decisions, "complete").is_none(),
        "fail must PREEMPT completion, never both: {:?}",
        report.decisions
    );
    assert!(
        !has_step_retract(&report.steps, "captive(halsin)"),
        "questComplete must never fire"
    );
    assert!(
        !has_step_set(&report.steps, "user.xp", "300"),
        "questComplete's ::set must never fire"
    );
}

// ---------------------------------------------------------------------
// (d) Pre-event snapshot: an `<on>` guard reading a path an EARLIER
//     `<on>` handler for the SAME event just wrote sees the OLD (pre-
//     event) value, never that in-flow write.
// ---------------------------------------------------------------------

fn pre_event_snapshot_fixture() -> String {
    "---\n\
     kind: quest\n\
     luteVersion: \"0.4.0\"\n\
     title: Pre-event snapshot\n\
     state:\n  \
       run.flag: { type: bool, default: true }\n\
     ---\n\n\
     <quest id=\"q\" title=\"Q\" start=\"true\">\n\
     <on event=\"questActive\">\n\
     ::set{ run.flag = false }\n\
     </on>\n\
     <on event=\"questActive\" when=\"run.flag\">\n\
     @narrator: saw flag\n\
     </on>\n\
     </quest>\n"
        .to_string()
}

#[test]
fn on_guard_reads_pre_event_snapshot_not_a_sibling_arms_write() {
    let text = pre_event_snapshot_fixture();
    let input = input_for(&text, "pre_event_snapshot.lute", Path::new("."));

    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    // The first handler's write landed.
    assert!(
        has_step_set(&report.steps, "run.flag", "false"),
        "the first handler's ::set must land: {:?}",
        report.steps
    );

    // The second handler's guard (`when="run.flag"`) fired using the
    // PRE-EVENT value (schema default `true`) — NOT the sibling arm's
    // live write. If the walk wrongly used live state, this line would
    // never appear.
    assert!(
        has_line_containing(&report.steps, "saw flag"),
        "the second handler must fire on the OLD (pre-event) value: {:?}",
        report.steps
    );
    let on_decisions: Vec<&Decision> = report
        .decisions
        .iter()
        .filter(|d| d.construct == "on")
        .collect();
    assert!(
        on_decisions.iter().any(|d| d.outcome == "fires"),
        "at least one on-decision must record a fire: {on_decisions:?}"
    );
}

// ---------------------------------------------------------------------
// (e) Two-path activation (dsl 0.4.0 §4.4): a `start`-less quest is
//     ACCEPT-DRIVEN — it stays inactive ("awaiting accept", exit 0, NOT
//     unresolved/exit-3) until a matching `--accepted-quest <questId>` activates
//     it, firing `questActive` EXACTLY ONCE.
// ---------------------------------------------------------------------

fn accept_driven_fixture() -> String {
    "---\n\
     kind: quest\n\
     luteVersion: \"0.4.0\"\n\
     title: Accept-driven quest\n\
     ---\n\n\
     <quest id=\"sideQuest\" title=\"Side Quest\">\n\
     <on event=\"questActive\">\n\
     @narrator: accepted!\n\
     </on>\n\
     </quest>\n"
        .to_string()
}

#[test]
fn start_less_quest_stays_inactive_without_accept_exit_zero_not_incomplete() {
    let text = accept_driven_fixture();
    let input = input_for(&text, "accept_driven.lute", Path::new("."));

    let (report, exit) = trace_document(&input, MockSet::default());
    // Awaiting accept is NOT an unknown/halt condition — the walk
    // completes cleanly, never incomplete.
    assert_complete(&exit);

    let awaiting = quest_decision(&report.decisions, "awaiting accept")
        .expect("a start-less, unaccepted quest must report awaiting-accept");
    assert_eq!(awaiting.id, "sideQuest");
    assert!(
        quest_decision(&report.decisions, "active").is_none(),
        "must never activate without --accepted-quest"
    );
    assert!(
        !has_line_containing(&report.steps, "accepted!"),
        "questActive must never fire without activation"
    );
}

#[test]
fn start_less_quest_activates_on_matching_accept_questactive_fires_once() {
    let text = accept_driven_fixture();
    let input = input_for(&text, "accept_driven.lute", Path::new("."));
    let mocks = MockSet {
        accepts: vec!["sideQuest".to_string()],
        ..Default::default()
    };

    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);

    // Activated exactly once via the accept-driven path.
    let active = quest_decision(&report.decisions, "active")
        .expect("`--accepted-quest` must activate the quest");
    assert_eq!(active.id, "sideQuest");
    assert_eq!(
        count_quest_decisions(&report.decisions, "sideQuest", "active"),
        1,
        "accept-driven activation must be recorded exactly once: {:?}",
        report.decisions
    );
    assert!(quest_decision(&report.decisions, "awaiting accept").is_none());

    // `questActive` fired from the ONE activation, exactly once (double-fire
    // regression guard for the accept-driven path).
    let fire_count = report
        .steps
        .iter()
        .filter(|s| matches!(s, Step::Line { text, .. } if text.contains("accepted!")))
        .count();
    assert_eq!(
        fire_count, 1,
        "questActive handler must fire exactly once: {:?}",
        report.steps
    );
}

// ---------------------------------------------------------------------
// (f) §3.2 terminal quests: a quest driven to FAILED (fail-precedence)
//     with objectives whose `done` stays UNKNOWN this same pass (recorded
//     by `reevaluate_objectives` BEFORE `fail` is checked, `0.2 §6.3`
//     ordering) must not keep the walk unresolved — once terminal, an
//     objective "can no longer affect any outcome" (§3.2).
// ---------------------------------------------------------------------

#[test]
fn terminal_failed_quest_purges_unresolved_objectives() {
    let input = load_input("../../docs/examples/quest-rescue-halsin.lute");
    // `atLocation(halsin, moonrise)` seeds `fail` true; neither `canReach`
    // nor `believesLocation` is supplied, so BOTH objectives' `done` guards
    // go unknown on this same settle pass, before `fail` decides.
    let mocks = quest_facts(&["inParty(shadowheart)", "atLocation(halsin, moonrise)"]);

    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit); // terminal (failed) -> NOT incomplete

    let failed =
        quest_decision(&report.decisions, "failed").expect("quest must record a failed decision");
    assert_eq!(failed.id, "rescueHalsin");

    assert!(
        report.unresolved.is_empty(),
        "a terminally-failed quest's unresolved objectives must not survive: {:?}",
        report.unresolved
    );
    assert!(objective_unresolved(&report.unresolved, "reach").is_none());
    assert!(objective_unresolved(&report.unresolved, "learn").is_none());
}

// ---------------------------------------------------------------------
// (g) §3.2 de-duplication: an objective whose `done` stays unknown across
//     MULTIPLE settle passes on a quest that never reaches a terminal
//     state is reported unresolved exactly ONCE, not once per pass.
// ---------------------------------------------------------------------

#[test]
fn nonterminal_quest_dedupes_unresolved_objective_across_passes() {
    // `derive: false`: the 0.21 lookup model keeps both derived objectives
    // unknown across passes.
    let input = load_input("../../docs/examples/quest-rescue-halsin.lute");
    // No `atLocation` fact -> `fail` stays unknown, never true -> the quest
    // stays Active across both custom (non-lifecycle) events, re-running
    // `settle_quest`/`reevaluate_objectives` on `reach`/`learn` each time.
    let mocks = MockSet {
        facts: vec!["inParty(shadowheart)".to_string()],
        events: vec!["poke1".to_string(), "poke2".to_string()],
        derive: Some(false),
        ..Default::default()
    };

    let (report, exit) = trace_document(&input, mocks);
    assert_incomplete(&exit); // still genuinely unresolved (not terminal) -> incomplete

    assert!(quest_decision(&report.decisions, "failed").is_none());
    assert!(quest_decision(&report.decisions, "complete").is_none());

    let reach_count = report
        .unresolved
        .iter()
        .filter(|u| u.construct == "objective" && u.id == "reach")
        .count();
    let learn_count = report
        .unresolved
        .iter()
        .filter(|u| u.construct == "objective" && u.id == "learn")
        .count();
    assert_eq!(
        reach_count, 1,
        "`reach` must be reported unresolved exactly once, not once per pass: {:?}",
        report.unresolved
    );
    assert_eq!(
        learn_count, 1,
        "`learn` must be reported unresolved exactly once, not once per pass: {:?}",
        report.unresolved
    );
}

// ---------------------------------------------------------------------
// (h) §3.1 under `derive: false` (dsl 0.22.0 §6): the schema declares seed
//     `facts:` (`act1.schema.yaml`, imported via `uses:`) but NO `--fact`
//     mock is supplied at all — trace signals
//     the explicit-world model with an informational note naming a
//     declared-but-un-supplied seeded relation. Nothing about the walk
//     itself changes: a non-`derive:true` relation with zero asserted
//     facts DECIDES `false` (`FactStore::holds`, closed-world over the
//     explicit set), so `start` (reading the unsupplied `inParty` seed)
//     decides `false` -> the quest never activates -> exit 0, EXACTLY as
//     it did before this note existed — the note is purely informational
//     signage explaining why a schema-seeded relation reads empty here.
// ---------------------------------------------------------------------

#[test]
fn declares_seed_facts_with_no_mocks_emits_not_auto_loaded_note() {
    let input = load_input("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = MockSet {
        derive: Some(false),
        ..MockSet::default()
    };

    let (report, exit) = trace_document(&input, mocks);

    assert_eq!(
        report.notes.len(),
        1,
        "expected exactly one §3.1 note: {:?}",
        report.notes
    );
    let note = &report.notes[0];
    assert!(
        note.to_lowercase().contains("not auto-load"),
        "note must state schema seed facts are not auto-loaded: {note}"
    );
    assert!(
        note.contains("--fact"),
        "note must say --fact supplies them: {note}"
    );
    assert!(
        ["inParty", "captive", "atLocation", "connected"]
            .iter()
            .any(|r| note.contains(r)),
        "note must name a declared seed relation: {note}"
    );

    // Fact set / exit code are UNCHANGED vs before this note existed:
    // nothing was auto-loaded (0 seeded facts, same banner as always), so
    // `start` decides `false` off the genuinely-empty explicit set and the
    // quest never activates — informational only, never a reachability
    // claim, never touching the exit-code decision.
    assert_eq!(
        report.seeds.facts, 0,
        "the seeded-count banner reflects supplied mocks only, unaffected by the note"
    );
    assert_complete(&exit);
    assert!(
        report.unresolved.is_empty(),
        "the note must never manufacture an unresolved atom: {:?}",
        report.unresolved
    );
    let never = quest_decision(&report.decisions, "never")
        .expect("start decides false off the empty explicit set");
    assert_eq!(never.id, "rescueHalsin");
}

// ---------------------------------------------------------------------
// (i) §3.1 regression (`derive: false`): an UNRELATED `--fact` (a real, declared relation
//     the schema just never seeded) must NOT silence the note — "none
//     were supplied" means none of the DECLARED SEED tuples, not merely
//     "the mock list happens to be non-empty". `heardLocation` is a
//     declared `act1.schema.yaml` relation but is NOT among its seeded
//     `facts:` (only `inParty`/`captive`/`atLocation`/`connected`×2 are).
// ---------------------------------------------------------------------

#[test]
fn unrelated_supplied_fact_does_not_silence_the_note() {
    let input = load_input("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = MockSet {
        derive: Some(false),
        ..quest_facts(&["heardLocation(player, halsin, grove)"])
    };

    let (report, _exit) = trace_document(&input, mocks);

    assert_eq!(
        report.notes.len(),
        1,
        "an unrelated supplied fact must not silence the §3.1 note (zero DECLARED SEEDS were supplied): {:?}",
        report.notes
    );
    let note = &report.notes[0];
    assert!(
        ["inParty", "captive", "atLocation", "connected"]
            .iter()
            .any(|r| note.contains(r)),
        "note must name a declared-but-unsupplied seed relation, not the unrelated one: {note}"
    );
}

// ---------------------------------------------------------------------
// Subquest scenarios (design doc 2026-08-31, `docs/superpowers/specs/
// 2026-08-31-lute-subquest-design.md`). Trace consumes the SAME
// `lute_compile::normalize::normalize_document` synthesis the compiler
// runs (spec §2.1/§2.2: parent objective `done` synthesized to
// `quest.<c>.state == 'complete'`, parent `fail` extended with required
// children's `quest.<c>.state == 'failed'` disjuncts). Test (a) and (b)
// depend on that synthesis being present in normalize; without it, the
// synth `done` slot is empty and the parent's required objective can
// never reach `done` via the child's state — those two tests will fail
// UNTIL normalize's synthesis lands (task D in the plan). Tests (c) and
// (d) exercise the two engine rules trace itself owns (§2.3 downward
// cascade, §2.4 activation of referenced children) and do not depend on
// synthesis.
// ---------------------------------------------------------------------

fn subquest_parent_child_fixture() -> String {
    // Parent's ONE required objective references child `findKey`. Child
    // has no `start`: activation is derived from parent-Active per §2.4.
    // Runtime state paths avoid the checker's E-OBJECTIVE-UNSATISFIABLE
    // (which fires only for constant-`false` `done`).
    r#"---
kind: quest
luteVersion: "0.14.0"
title: Subquest parent+child
state:
  run.gotKey: { type: bool, default: false }
  run.canStart: { type: bool, default: true }
---

<quest id="parentQ" title="Parent" start="run.canStart">
  <objective id="getIt" title="Get the key" quest="findKey"/>
</quest>

<quest id="findKey" title="Find the key">
  <objective id="got" title="Got it" done="run.gotKey"/>
</quest>
"#
    .to_string()
}

/// (a) Parent + child same file: seeding the child's own objective true
/// completes the child during the fixpoint's initial-settle pass; the
/// parent's synth objective (`quest.findKey.state == 'complete'`) then
/// reads true on the re-settle, and parent completes. Depends on
/// normalize's parent-objective `done` synthesis (spec §2.1): without
/// synthesis, the parent's `<objective quest="findKey"/>` has an EMPTY
/// `done` slot and the objective never becomes done — the assertion on
/// parent completing then fails. Marked `#[ignore]`-worthy pre-synthesis
/// but left live so the contract is exercised end-to-end once
/// CompileSynth lands.
#[test]
fn subquest_child_completion_propagates_to_parent() {
    let text = subquest_parent_child_fixture();
    let input = input_for(&text, "subquest_child_complete.lute", Path::new("."));
    let mocks = MockSet {
        state: vec![("run.gotKey".to_string(), "true".to_string(), None)],
        ..Default::default()
    };

    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);

    assert_eq!(
        count_quest_decisions(&report.decisions, "findKey", "complete"),
        1,
        "child must reach complete: {:?}",
        report.decisions
    );
    assert_eq!(
        count_quest_decisions(&report.decisions, "parentQ", "complete"),
        1,
        "parent must reach complete via synth objective referencing child state: {:?}",
        report.decisions
    );
}

/// (b) Required child fails → parent's synth `fail` disjunction
/// (`quest.childQ.state == 'failed'`) fires → parent fails. Upward
/// failure needs NO trace code — the disjunction assembled in
/// normalize provides it. Depends on normalize's parent-`fail`
/// synthesis (spec §2.2): without synthesis, the parent has no
/// authored fail and no synthesized fail, so the child's failure never
/// propagates and the assertion on parent-failed fails.
#[test]
fn subquest_required_child_failure_fails_parent_via_synth_fail() {
    let text = r#"---
kind: quest
luteVersion: "0.14.0"
title: Subquest upward fail
state:
  run.giveUp: { type: bool, default: true }
  run.win: { type: bool, default: false }
---

<quest id="parentQ" title="Parent" start="true">
  <objective id="delegate" title="Delegate" quest="childQ"/>
</quest>

<quest id="childQ" title="Child" fail="run.giveUp">
  <objective id="win" title="Win" done="run.win"/>
</quest>
"#;
    let input = input_for(text, "subquest_child_fail.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    assert_eq!(
        count_quest_decisions(&report.decisions, "childQ", "failed"),
        1,
        "child must record a failed decision: {:?}",
        report.decisions
    );
    // Parent's synth fail disjunction includes `quest.childQ.state == 'failed'`.
    assert_eq!(
        count_quest_decisions(&report.decisions, "parentQ", "failed"),
        1,
        "parent must fail via synth fail disjunction referencing child: {:?}",
        report.decisions
    );
}

/// (c) Parent transitions to `failed` (authored fail) → §2.3 downward
/// cascade fails every still-`Active` child; fires `questFailed` on each.
/// Does NOT depend on normalize synthesis — this is a pure trace-engine
/// rule and must pass regardless of CompileSynth's progress.
#[test]
fn subquest_parent_failure_cascades_to_active_child() {
    // Parent has authored fail that fires immediately; child is
    // referenced no-start, so §2.4 activates it when parent activates.
    // Same fixpoint pass: parent activates and settles → authored fail
    // decides true → parent Failed → cascade fails still-Active child.
    let text = r#"---
kind: quest
luteVersion: "0.14.0"
title: Subquest downward cascade
state:
  run.explode: { type: bool, default: true }
  run.grinded: { type: bool, default: false }
---

<quest id="parentQ" title="Parent" start="true" fail="run.explode">
  <objective id="delegate" title="Delegate" quest="childQ"/>
</quest>

<quest id="childQ" title="Child">
  <objective id="grind" title="Grind" done="run.grinded"/>
  <on event="questFailed">
    @narrator: child heard the boom
  </on>
</quest>
"#;
    let input = input_for(text, "subquest_cascade.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    assert_eq!(
        count_quest_decisions(&report.decisions, "parentQ", "failed"),
        1,
        "parent must record a failed decision (authored fail): {:?}",
        report.decisions
    );
    assert_eq!(
        count_quest_decisions(&report.decisions, "childQ", "failed"),
        1,
        "child must record a failed decision via §2.3 cascade: {:?}",
        report.decisions
    );

    // The cascade fires `questFailed` on the child — its handler ran.
    assert!(
        has_line_containing(&report.steps, "child heard the boom"),
        "cascade must fire the child's questFailed handler: {:?}",
        report.steps
    );

    // Cascade decision annotates its guard as `cascade from quest.<parent>`
    // so a trace reader can tell derived cascades from authored fails.
    let child_decision = report
        .decisions
        .iter()
        .find(|d| d.construct == "quest" && d.id == "childQ" && d.outcome == "failed")
        .unwrap();
    assert_eq!(
        child_decision.guard.as_deref(),
        Some("cascade from quest.parentQ"),
        "cascade must annotate its source: {child_decision:?}"
    );
}

/// (d) A referenced no-start child must NOT activate before its parent
/// activates. Here the parent is start-gated by `run.canStart=false`,
/// so the parent never activates; the child must therefore never
/// activate either — and, because it never activated, must never record
/// its `questActive`-driven side effect. This is the §2.4 gate holding,
/// independent of any synthesis (trace-engine rule).
#[test]
fn subquest_no_start_child_waits_for_parent_activation() {
    let text = r#"---
kind: quest
luteVersion: "0.14.0"
title: Subquest child gate
state:
  run.canStart: { type: bool, default: false }
---

<quest id="parentQ" title="Parent" start="run.canStart">
  <objective id="delegate" title="Delegate" quest="childQ"/>
</quest>

<quest id="childQ" title="Child">
  <objective id="grind" title="Grind" done="true"/>
  <on event="questActive">
    @narrator: child woke up
  </on>
</quest>
"#;
    let input = input_for(text, "subquest_child_waits.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    // Parent records "never" (start decided false) — its own record.
    assert_eq!(
        count_quest_decisions(&report.decisions, "parentQ", "never"),
        1,
        "parent must record 'never': {:?}",
        report.decisions
    );

    // Child must NEVER activate — no `active` decision, no `questActive`
    // handler side effect, no `awaiting accept` (accept-driven semantics
    // do not apply to a referenced child, §2.4).
    assert_eq!(
        count_quest_decisions(&report.decisions, "childQ", "active"),
        0,
        "referenced no-start child must not activate before parent: {:?}",
        report.decisions
    );
    assert!(
        !has_line_containing(&report.steps, "child woke up"),
        "child's questActive handler must not have fired: {:?}",
        report.steps
    );
    assert_eq!(
        count_quest_decisions(&report.decisions, "childQ", "awaiting accept"),
        0,
        "referenced no-start child must NOT report accept-driven awaiting: {:?}",
        report.decisions
    );
}

// ---------------------------------------------------------------------
// Task 5: <reward/> grants (dsl 0.16.0 §3 D-D). Fresh transitions:
// objective grants at first `done` (once), quest grants at `complete`/
// `failed` (§2.3 cascade included, once). `when=` gates each grant at
// the transition instant. `outcome="failed"` fires on fail AND cascade-fail,
// never on complete. Ranges are carried verbatim (D-C: never pre-rolled).
// ---------------------------------------------------------------------

use lute_trace::GrantReward;

fn grants(steps: &[Step]) -> Vec<&Step> {
    steps
        .iter()
        .filter(|s| matches!(s, Step::Grant { .. }))
        .collect()
}

fn grant_position<F>(steps: &[Step], pred: F) -> Option<usize>
where
    F: Fn(&Step) -> bool,
{
    steps.iter().position(pred)
}

/// (Task 5 a) The lifecycle-order contract (spec §3 D-D): the objective
/// grant fires once at first `done`, BEFORE the quest grant fires at
/// fresh `complete`, BEFORE the `questComplete` handler body plays.
#[test]
fn objective_grant_precedes_quest_grant_and_questcomplete_body() {
    let text = r#"---
kind: quest
luteVersion: "0.16.0"
title: Reward grant ordering
state:
  run.atGoal: { type: bool, default: true }
  run.done: { type: int, default: 0 }
---

<quest id="reachGoal" title="Reach the Goal" start="true">
  <reward kind="XP" amount="100"/>
  <objective id="arrive" title="Arrive" done="run.atGoal">
    <reward kind="GOLD" amount="5"/>
  </objective>

  <on event="questComplete">
    ::set{ run.done += 1 }
    @narrator: The goal is reached.
  </on>
</quest>
"#;
    let input = input_for(text, "reward_order.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    let all = grants(&report.steps);
    assert_eq!(
        all.len(),
        2,
        "exactly one objective + one quest grant fire on this walk: {all:?}"
    );

    let obj_grant = grant_position(
        &report.steps,
        |s| matches!(s, Step::Grant { objective: Some(oid), .. } if oid == "arrive"),
    )
    .expect("objective grant must fire");
    let quest_grant = grant_position(
        &report.steps,
        |s| matches!(s, Step::Grant { objective: None, quest: q, .. } if q == "reachGoal"),
    )
    .expect("quest grant must fire");
    let handler_line = grant_position(
        &report.steps,
        |s| matches!(s, Step::Line { text, .. } if text.contains("goal is reached")),
    )
    .expect("questComplete handler line must fire");

    assert!(
        obj_grant < quest_grant,
        "objective grant must precede quest grant: obj={obj_grant} quest={quest_grant} steps={:?}",
        report.steps
    );
    assert!(
        quest_grant < handler_line,
        "quest grant must precede questComplete handler body: quest={quest_grant} line={handler_line}"
    );

    // Grants carry the first save instance and owner-relative declaration
    // indexes (objective and quest owners each start at zero).
    for step in all {
        match step {
            Step::Grant {
                quest,
                instance,
                index,
                ..
            } => {
                assert_eq!(*quest, "reachGoal");
                assert_eq!(*instance, 1);
                assert_eq!(*index, 0);
            }
            _ => unreachable!(),
        }
    }

    // Objective grant fires exactly once (monotone `done`, at-most-once
    // per instance).
    let obj_count = report
        .steps
        .iter()
        .filter(|s| {
            matches!(
                s,
                Step::Grant {
                    objective: Some(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(obj_count, 1, "objective grant must fire exactly once");
}

/// (Task 5 b) `when=false` at the grant instant skips exactly that
/// reward once (a transition happens at most once, so a `false` when
/// gate means the reward is never granted for this walk).
#[test]
fn reward_when_false_at_grant_instant_skips_that_reward() {
    let text = r#"---
kind: quest
luteVersion: "0.16.0"
title: Reward when=false
state:
  run.gate: { type: bool, default: false }
  run.atGoal: { type: bool, default: true }
---

<quest id="q" title="Q" start="true">
  <reward kind="XP" amount="1" when="run.gate"/>
  <reward kind="GOLD" amount="7"/>
  <objective id="arrive" done="run.atGoal"/>
</quest>
"#;
    let input = input_for(text, "reward_when.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    let quest_grants: Vec<_> = report
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Grant {
                objective: None,
                instance,
                index,
                reward,
                ..
            } => Some((reward.kind.as_str(), *instance, *index)),
            _ => None,
        })
        .collect();
    assert_eq!(
        quest_grants,
        vec![("GOLD", 1, 1)],
        "only the unguarded reward may fire; when=false must skip while preserving declaration index: {:?}",
        report.steps
    );
}

/// (Task 5 c) An `outcome="failed"` quest reward grants on an authored `fail`
/// AND on a §2.3 cascade-fail, but never on a plain `complete`. A
/// sibling default-on reward grants ONLY on complete.
#[test]
fn on_failed_grants_on_fail_and_cascade_never_on_complete() {
    // Parent fails via authored `fail` → cascades to still-Active child.
    // Parent has an `outcome="failed"` reward, child has an `outcome="failed"`
    // reward. Neither owner ever reaches `complete`.
    let text = r#"---
kind: quest
luteVersion: "0.16.0"
title: Reward on=failed cascade
state:
  run.explode: { type: bool, default: true }
  run.win: { type: bool, default: false }
---

<quest id="parentQ" title="Parent" start="true" fail="run.explode">
  <reward kind="CONSOLE" amount="1" outcome="failed"/>
  <reward kind="WINXP" amount="99"/>
  <objective id="delegate" quest="childQ"/>
</quest>

<quest id="childQ" title="Child">
  <reward kind="CHILD_CONSOLE" amount="1" outcome="failed"/>
  <objective id="win" done="run.win"/>
</quest>
"#;
    let input = input_for(text, "reward_on_failed.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    // Parent's authored fail fires: on_failed reward grants; default-on
    // reward MUST NOT grant.
    let parent_grants: Vec<(&str, bool)> = report
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Grant {
                quest,
                objective: None,
                reward,
                on_failed,
                ..
            } if quest == "parentQ" => Some((reward.kind.as_str(), *on_failed)),
            _ => None,
        })
        .collect();
    assert_eq!(
        parent_grants,
        vec![("CONSOLE", true)],
        "parent's on=failed reward grants on authored fail; default reward MUST NOT grant on fail: {:?}",
        report.steps
    );

    // Child cascade-fails: its on=failed reward grants exactly once.
    let child_grants: Vec<(&str, bool)> = report
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Grant {
                quest,
                objective: None,
                reward,
                on_failed,
                ..
            } if quest == "childQ" => Some((reward.kind.as_str(), *on_failed)),
            _ => None,
        })
        .collect();
    assert_eq!(
        child_grants,
        vec![("CHILD_CONSOLE", true)],
        "cascaded child's on=failed reward grants exactly once: {:?}",
        report.steps
    );
}

#[test]
fn on_failed_reward_never_grants_when_quest_completes() {
    let text = r#"---
kind: quest
luteVersion: "0.16.0"
title: on=failed silent on complete
state:
  run.atGoal: { type: bool, default: true }
---

<quest id="q" title="Q" start="true">
  <reward kind="CONSOLE" amount="1" outcome="failed"/>
  <reward kind="WIN" amount="10"/>
  <objective id="arrive" done="run.atGoal"/>
</quest>
"#;
    let input = input_for(text, "reward_complete_only.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    let grants: Vec<(&str, bool)> = report
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Grant {
                objective: None,
                reward,
                on_failed,
                ..
            } => Some((reward.kind.as_str(), *on_failed)),
            _ => None,
        })
        .collect();
    assert_eq!(
        grants,
        vec![("WIN", false)],
        "on=complete reward alone fires; on=failed MUST stay silent on complete: {:?}",
        report.steps
    );
}

/// (Task 5 d) A range `amount="1..5"` grants a grant event whose reward
/// carries `amountMin`/`amountMax` verbatim (spec D-C: never pre-rolled),
/// and NO scalar `amount`.
#[test]
fn range_reward_grant_carries_min_max_verbatim() {
    let text = r#"---
kind: quest
luteVersion: "0.16.0"
title: Range reward
state:
  run.atGoal: { type: bool, default: true }
---

<quest id="q" title="Q" start="true">
  <reward kind="LOOT" amount="1..5"/>
  <objective id="arrive" done="run.atGoal"/>
</quest>
"#;
    let input = input_for(text, "reward_range.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    let quest_grant = report
        .steps
        .iter()
        .find_map(|s| match s {
            Step::Grant {
                objective: None,
                reward,
                ..
            } => Some(reward.clone()),
            _ => None,
        })
        .expect("quest grant must fire");
    assert_eq!(
        quest_grant,
        GrantReward {
            kind: "LOOT".to_string(),
            target: None,
            amount: None,
            amount_min: Some(1),
            amount_max: Some(5),
        },
        "range reward must carry min/max verbatim (spec D-C: never pre-rolled)"
    );
}

// ---------------------------------------------------------------------
// dsl 0.21.0 §7a.1/§7a.2: `visited('<scene>')` in an objective reads the
// mock's `visited:` set (closed-world), and an `<objective on=…>` is judged
// only when the mock raises that occasion while its quest is active.
// ---------------------------------------------------------------------

fn objective_outcomes<'a>(decisions: &'a [Decision], id: &str) -> Vec<&'a str> {
    decisions
        .iter()
        .filter(|d| d.construct == "objective" && d.id == id)
        .map(|d| d.outcome.as_str())
        .collect()
}

fn visited_fixture() -> &'static str {
    "---\nkind: quest\ntitle: Visited\n---\n\n\
     <quest id=\"q\" title=\"Q\" start=\"true\">\n\
     <objective id=\"sawShed\" title=\"See the shed\" done=\"visited('haven.shed')\"/>\n\
     </quest>\n"
}

#[test]
fn visited_scene_completes_an_objective_that_reads_it() {
    let input = input_for(visited_fixture(), "visited.lute", Path::new("."));
    let mocks = MockSet {
        visited: vec!["haven.shed".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert!(
        objective_outcomes(&report.decisions, "sawShed").contains(&"done"),
        "{:?}",
        report.decisions
    );
    assert_eq!(count_quest_decisions(&report.decisions, "q", "complete"), 1);
}

#[test]
fn an_unvisited_scene_reads_false_never_unknown() {
    let input = input_for(visited_fixture(), "visited.lute", Path::new("."));
    // Closed-world: no `visited:` at all, and a `visited:` naming some other
    // scene, both leave the objective pending — never unresolved, never incomplete.
    for visited in [vec![], vec!["haven.yard".to_string()]] {
        let mocks = MockSet {
            visited: visited.clone(),
            ..Default::default()
        };
        let (report, exit) = trace_document(&input, mocks);
        assert_complete(&exit);
        assert!(
            report.unresolved.is_empty(),
            "{visited:?}: {:?}",
            report.unresolved
        );
        let outcomes = objective_outcomes(&report.decisions, "sawShed");
        assert!(
            !outcomes.is_empty() && outcomes.iter().all(|o| *o == "pending"),
            "{visited:?}: {outcomes:?}"
        );
        assert_eq!(count_quest_decisions(&report.decisions, "q", "complete"), 0);
    }
}

/// `calm`'s `done` is true from the start: were it judged continuously the
/// quest would complete on its own, so any completion is the occasion's doing.
fn occasion_fixture(start: &str) -> String {
    format!(
        "---\nkind: quest\ntitle: Occasion\nstate:\n  run.calm: {{ type: bool, default: true }}\n---\n\n\
         <quest id=\"hold\" title=\"Hold\"{start}>\n\
         <objective id=\"calm\" title=\"Keep calm\" on=\"runEnd\" done=\"run.calm\"/>\n\
         </quest>\n"
    )
}

#[test]
fn an_on_objective_is_not_judged_until_its_occasion_is_raised() {
    let text = occasion_fixture(" start=\"true\"");
    let input = input_for(&text, "occasion.lute", Path::new("."));

    let (report, exit) = trace_document(&input, MockSet::default());
    // Waiting on an occasion is not stuck: exit 0, nothing unresolved.
    assert_complete(&exit);
    assert!(report.unresolved.is_empty(), "{:?}", report.unresolved);
    assert!(
        objective_outcomes(&report.decisions, "calm").is_empty(),
        "never judged without the occasion: {:?}",
        report.decisions
    );
    assert_eq!(
        count_quest_decisions(&report.decisions, "hold", "active"),
        1
    );
    assert_eq!(
        count_quest_decisions(&report.decisions, "hold", "complete"),
        0
    );
    assert!(
        report.notes.iter().any(|n| n.contains(
            "objective `hold.calm` is judged at occasion `runEnd`, which this walk never raised"
        )),
        "{:?}",
        report.notes
    );

    // Raising some other occasion changes nothing, and is itself noted.
    let mocks = MockSet {
        occasions: vec!["hubVisit".to_string()],
        ..Default::default()
    };
    let (report, _) = trace_document(&input, mocks);
    assert!(objective_outcomes(&report.decisions, "calm").is_empty());
    assert_eq!(
        count_quest_decisions(&report.decisions, "hold", "complete"),
        0
    );
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("occasion `hubVisit` is judged by no `<objective on>`")),
        "{:?}",
        report.notes
    );
}

#[test]
fn raising_the_occasion_judges_the_objective_and_completes_the_quest() {
    let text = occasion_fixture(" start=\"true\"");
    let input = input_for(&text, "occasion.lute", Path::new("."));
    let mocks = MockSet {
        occasions: vec!["runEnd".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert_eq!(objective_outcomes(&report.decisions, "calm"), ["done"]);
    assert_eq!(
        count_quest_decisions(&report.decisions, "hold", "complete"),
        1
    );
    // Activation precedes the occasion's judgement, which precedes completion.
    let pos = |construct: &str, outcome: &str| {
        report
            .decisions
            .iter()
            .position(|d| d.construct == construct && d.outcome == outcome)
            .unwrap_or_else(|| panic!("no {construct} {outcome}: {:?}", report.decisions))
    };
    assert!(pos("quest", "active") < pos("objective", "done"));
    assert!(pos("objective", "done") < pos("quest", "complete"));
    assert!(
        !report.notes.iter().any(|n| n.contains("never raised")),
        "{:?}",
        report.notes
    );
}

#[test]
fn an_occasion_does_not_judge_the_objectives_of_an_inactive_quest() {
    // Accept-driven and never accepted: the raise finds no active quest.
    let text = occasion_fixture("");
    let input = input_for(&text, "occasion.lute", Path::new("."));
    let mocks = MockSet {
        occasions: vec!["runEnd".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks.clone());
    assert_complete(&exit);
    assert!(objective_outcomes(&report.decisions, "calm").is_empty());
    assert!(quest_decision(&report.decisions, "awaiting accept").is_some());

    // Accepted, the same raise completes it.
    let mocks = MockSet {
        accepts: vec!["hold".to_string()],
        ..mocks
    };
    let (report, _) = trace_document(&input, mocks);
    assert_eq!(objective_outcomes(&report.decisions, "calm"), ["done"]);
    assert_eq!(
        count_quest_decisions(&report.decisions, "hold", "complete"),
        1
    );
}

// ---------------------------------------------------------------------
// dsl 0.23.0 §2: `<objective by=…>` fails the objective the first time `by`
// holds while it is not done (a required one fails its quest), and
// `<objective on=… target=…>` is judged only by a raise for that target
// (`occasions: [name@target]`).
// ---------------------------------------------------------------------

/// `late` is true from the start; `got` never. `bell` sets `run.bell`.
fn deadline_fixture(objectives: &str) -> String {
    format!(
        "---\nkind: quest\ntitle: Deadline\nstate:\n  \
         run.late: {{ type: bool, default: true }}\n  \
         run.got: {{ type: bool, default: false }}\n  \
         run.early: {{ type: bool, default: true }}\n  \
         run.bell: {{ type: bool, default: false }}\n---\n\n\
         <quest id=\"q\" title=\"Q\" start=\"true\">\n{objectives}\
         <on event=\"bell\">\n::set{{ run.bell = true }}\n</on>\n\
         <on event=\"questFailed\">\n@narrator: Too late.\n</on>\n\
         </quest>\n"
    )
}

/// [`deadline_fixture`] assembled, with the world event `bell` declared.
fn deadline_input(objectives: &str) -> CheckInput {
    input_for_with(
        &deadline_fixture(objectives),
        "deadline.lute",
        Path::new("."),
        |snapshot| {
            snapshot.events.insert(
                "bell".to_string(),
                lute_manifest::schema::EventDecl {
                    name: "bell".to_string(),
                },
            );
        },
    )
}

#[test]
fn a_missed_by_fails_the_objective_once_and_an_optional_miss_spares_the_quest() {
    let input = deadline_input(
        "<objective id=\"side\" title=\"Side\" done=\"run.got\" by=\"run.late\" optional/>\n\
         <objective id=\"main\" title=\"Main\" done=\"run.got\"/>\n",
    );
    // Later events and raises settle the quest again: the failed objective is
    // never judged again, so it fails exactly once.
    let mocks = MockSet {
        events: vec!["bell".to_string(), "bell".to_string()],
        occasions: vec!["tick".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    // The first settle judges `done` (`pending`), then the deadline
    // (`failed`); every later settle skips the failed objective.
    assert_eq!(
        objective_outcomes(&report.decisions, "side"),
        ["pending", "failed"],
        "{:?}",
        report.decisions
    );
    let failed = report
        .decisions
        .iter()
        .find(|d| d.construct == "objective" && d.id == "side" && d.outcome == "failed")
        .unwrap();
    assert_eq!(failed.guard.as_deref(), Some("run.late"));
    assert_eq!(count_quest_decisions(&report.decisions, "q", "failed"), 0);
    assert_eq!(count_quest_decisions(&report.decisions, "q", "active"), 1);
    assert!(!has_line_containing(&report.steps, "Too late."));
}

#[test]
fn a_required_by_miss_fails_the_quest_and_fires_quest_failed() {
    let input = deadline_input(
        "<objective id=\"main\" title=\"Main\" done=\"run.got\" by=\"run.late\"/>\n",
    );
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);
    assert_eq!(
        objective_outcomes(&report.decisions, "main"),
        ["pending", "failed"]
    );
    let quest_failed = quest_decision(&report.decisions, "failed").expect("the quest fails");
    assert_eq!(
        quest_failed.guard.as_deref(),
        Some("run.late"),
        "the deadline is the reason"
    );
    let pos = |construct: &str, outcome: &str| {
        report
            .decisions
            .iter()
            .position(|d| d.construct == construct && d.outcome == outcome)
            .unwrap()
    };
    assert!(pos("objective", "failed") < pos("quest", "failed"));
    assert!(
        has_line_containing(&report.steps, "Too late."),
        "{:?}",
        report.steps
    );
    assert_eq!(count_quest_decisions(&report.decisions, "q", "complete"), 0);
}

#[test]
fn a_by_never_fails_a_done_objective() {
    // `done` and `by` true at the same instant: `done` is judged first.
    let input = deadline_input(
        "<objective id=\"main\" title=\"Main\" done=\"run.early\" by=\"run.late\"/>\n",
    );
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);
    assert_eq!(objective_outcomes(&report.decisions, "main"), ["done"]);
    assert_eq!(count_quest_decisions(&report.decisions, "q", "complete"), 1);
    assert_eq!(count_quest_decisions(&report.decisions, "q", "failed"), 0);

    // Done first, deadline later (the `bell` handler): still never failed —
    // while the not-done sibling with the same deadline fails at the bell.
    let input = deadline_input(
        "<objective id=\"early\" title=\"Early\" done=\"run.early\" by=\"run.bell\"/>\n\
         <objective id=\"slow\" title=\"Slow\" done=\"run.got\" by=\"run.bell\" optional/>\n\
         <objective id=\"main\" title=\"Main\" done=\"run.got\"/>\n",
    );
    let (report, _) = trace_document(&input, MockSet::default());
    assert!(
        objective_outcomes(&report.decisions, "slow")
            .iter()
            .all(|o| *o != "failed")
    );
    let mocks = MockSet {
        events: vec!["bell".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert_eq!(objective_outcomes(&report.decisions, "early"), ["done"]);
    assert!(objective_outcomes(&report.decisions, "slow").contains(&"failed"));
    assert_eq!(count_quest_decisions(&report.decisions, "q", "failed"), 0);
}

#[test]
fn an_on_objectives_until_is_judged_only_at_its_raise_after_done() {
    // lamplight N2, kept by dsl 0.24.0 §2.1 as `until=`: `run.late` is true
    // from the start. The `on="tick"` objective's `until` is not judged
    // continuously — without the raise it neither completes nor fails — and
    // at the raise `done` (also true) wins the tie.
    let input = deadline_input(
        "<objective id=\"named\" title=\"Named\" on=\"tick\" done=\"run.early\" until=\"run.late\"/>\n",
    );
    let (report, _) = trace_document(&input, MockSet::default());
    assert!(
        objective_outcomes(&report.decisions, "named").is_empty(),
        "{:?}",
        report.decisions
    );
    assert_eq!(count_quest_decisions(&report.decisions, "q", "failed"), 0);
    let raise = MockSet {
        occasions: vec!["tick".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, raise.clone());
    assert_complete(&exit);
    assert_eq!(objective_outcomes(&report.decisions, "named"), ["done"]);
    assert_eq!(count_quest_decisions(&report.decisions, "q", "complete"), 1);
    assert_eq!(count_quest_decisions(&report.decisions, "q", "failed"), 0);

    // Not done at the raise: the deadline fails it there, and the quest.
    let input = deadline_input(
        "<objective id=\"named\" title=\"Named\" on=\"tick\" done=\"run.got\" until=\"run.late\"/>\n",
    );
    let (report, _) = trace_document(&input, raise);
    assert_eq!(
        objective_outcomes(&report.decisions, "named"),
        ["pending", "failed"]
    );
    assert_eq!(count_quest_decisions(&report.decisions, "q", "failed"), 1);
    assert!(has_line_containing(&report.steps, "Too late."));
}

#[test]
fn an_on_objectives_by_is_a_moment_judged_without_its_raise() {
    // dsl 0.24.0 §2.1 reverses 0.23.1: `by` is judged at every settle, `on=`
    // or not. `run.late` holds from the start, and `done` is judged only at
    // the (never raised) occasion — so the deadline fails it, and the quest.
    let input = deadline_input(
        "<objective id=\"named\" title=\"Named\" on=\"tick\" done=\"run.early\" by=\"run.late\"/>\n",
    );
    let (report, _) = trace_document(&input, MockSet::default());
    assert_eq!(
        objective_outcomes(&report.decisions, "named"),
        ["failed"],
        "{:?}",
        report.decisions
    );
    assert_eq!(count_quest_decisions(&report.decisions, "q", "failed"), 1);
    assert!(has_line_containing(&report.steps, "Too late."));
}

#[test]
fn a_fresh_done_walks_the_objective_body_once() {
    // ashen N4 / seven N13: trace plays the completion body as play does.
    let input = deadline_input(
        "<objective id=\"main\" title=\"Main\" done=\"run.early\">\n\
         @narrator: The maul-head is heavy.\n\
         </objective>\n",
    );
    let mocks = MockSet {
        events: vec!["bell".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    let bodies = report
        .steps
        .iter()
        .filter(|s| matches!(s, Step::Line { text, .. } if text.contains("maul-head")))
        .count();
    assert_eq!(bodies, 1, "{:?}", report.steps);
    assert!(report.render_human().contains("The maul-head is heavy."));
}

#[test]
fn a_grant_credits_its_kinds_path_as_play_does() {
    // lamplight N4 / ashen N4: `rewardKinds.CASE.credits: user.cases`.
    let text = "---\nkind: quest\ntitle: Credit\nstate:\n  \
                user.cases: { type: int, default: 2 }\n---\n\n\
                <quest id=\"q\" title=\"Q\" start=\"true\">\n\
                <objective id=\"o\" title=\"O\" done=\"true\"/>\n\
                <reward kind=\"CASE\" amount=\"3\"/>\n\
                </quest>\n";
    let input = input_for_with(text, "credit.lute", Path::new("."), |snapshot| {
        snapshot.reward_kinds.insert(
            "CASE".to_string(),
            lute_manifest::schema::RewardKindDecl {
                name: "CASE".to_string(),
                credits: Some("user.cases".to_string()),
                ..Default::default()
            },
        );
    });
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);
    assert_eq!(
        report.final_state.get("user.cases").map(String::as_str),
        Some("5")
    );
    let credited = report.steps.iter().find_map(|s| match s {
        Step::Grant { credited, .. } => credited.clone(),
        _ => None,
    });
    let credited = credited.expect("the grant credits its path");
    assert_eq!(
        (credited.path.as_str(), credited.value.as_str()),
        ("user.cases", "5")
    );
    assert!(report.render_human().contains("(credits user.cases = 5)"));
}

fn targeted_fixture() -> &'static str {
    "---\nkind: quest\ntitle: Targets\n---\n\n\
     <quest id=\"q\" title=\"Q\" start=\"true\">\n\
     <objective id=\"maud\" title=\"Talk to Maud\" on=\"talk\" target=\"npc.maud\" done=\"true\"/>\n\
     <objective id=\"anyone\" title=\"Talk to anyone\" on=\"talk\" done=\"true\" optional/>\n\
     </quest>\n"
}

#[test]
fn a_targeted_on_objective_is_judged_only_by_a_raise_for_its_target() {
    let input = input_for(targeted_fixture(), "targets.lute", Path::new("."));
    let raise = |occasions: &[&str]| {
        let mocks = MockSet {
            occasions: occasions
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
            ..Default::default()
        };
        trace_document(&input, mocks)
    };

    // Another target, or no target: the untargeted objective is judged, the
    // targeted one is not — and the note names the raise that would judge it.
    for occasions in [&["talk@npc.oskar"][..], &["talk"][..]] {
        let (report, exit) = raise(occasions);
        assert_complete(&exit);
        assert!(
            objective_outcomes(&report.decisions, "maud").is_empty(),
            "{occasions:?}"
        );
        assert_eq!(
            objective_outcomes(&report.decisions, "anyone"),
            ["done"],
            "{occasions:?}"
        );
        assert_eq!(count_quest_decisions(&report.decisions, "q", "complete"), 0);
        assert!(
            report.notes.iter().any(|n| n.contains(
                "objective `q.maud` is judged at occasion `talk` for `npc.maud`, which this walk \
                 never raised (supply `--occasion talk@npc.maud` or `occasions: [talk@npc.maud]`)"
            )),
            "{occasions:?}: {:?}",
            report.notes
        );
    }

    let (report, exit) = raise(&["talk@npc.maud"]);
    assert_complete(&exit);
    assert_eq!(objective_outcomes(&report.decisions, "maud"), ["done"]);
    assert_eq!(objective_outcomes(&report.decisions, "anyone"), ["done"]);
    assert_eq!(count_quest_decisions(&report.decisions, "q", "complete"), 1);
    assert!(
        !report.notes.iter().any(|n| n.contains("never raised")),
        "{:?}",
        report.notes
    );
}
