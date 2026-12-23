//! The scene walk + output contract (dsl 0.4.0 §4.4/§4.5, Task 19): the 8
//! named fixtures against `docs/examples/choice-persist.lute` (the §4.6
//! worked example) plus synthetic inline documents for the mechanisms
//! `choice-persist.lute` itself doesn't exercise (a guarded branch choice,
//! an unseeded match subject, a `<hub>`).
//!
//! Fixture assembly mirrors `tests/mock.rs`'s `folded_and_doc`/`load` idiom
//! (itself `lute-compile/tests/e2e.rs`'s `input_for`), stopping one step
//! earlier: `trace_document` owns `check`/parse/fold/normalize/expand
//! itself, so a test here only needs a [`CheckInput`].

use std::collections::BTreeMap;
use std::path::Path;

use lute_check::{CheckInput, Mode};
use lute_trace::mock::MockSet;
use lute_trace::{TraceExit, trace_document};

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
/// (relative to this crate's `Cargo.toml`, the house
/// `../../docs/examples/…` idiom).
fn load_input(path: &str) -> CheckInput {
    let file = Path::new(path);
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let base = file.parent().unwrap_or_else(|| Path::new("."));
    input_for(&text, path, base)
}

fn choose(pairs: &[(&str, &[&str])]) -> MockSet {
    let mut choose = BTreeMap::new();
    for (id, cids) in pairs {
        choose.insert(
            id.to_string(),
            cids.iter().map(std::string::ToString::to_string).collect(),
        );
    }
    MockSet {
        choose,
        ..Default::default()
    }
}

fn assert_complete(exit: &TraceExit) {
    assert!(
        matches!(exit, TraceExit::Complete),
        "expected Complete, got {exit:?}"
    );
}

fn assert_refused(exit: &TraceExit) -> &[lute_core_span::Diagnostic] {
    match exit {
        TraceExit::Refused(ds) => ds,
        other => panic!("expected Refused, got {other:?}"),
    }
}

/// `Coverage.arms` is keyed on the `<match>`'s SITE as of 0.10.0 (#24,
/// T9.13) — the subject text is a LABEL now, and two blocks sharing one
/// subject are two entries. Look the row up by label and assert the label is
/// unambiguous in this report, which is the property the re-keying bought.
fn arms_cov_for(report: &lute_trace::TraceReport, label: &str) -> lute_trace::CoverageCount {
    let hits: Vec<_> = report
        .coverage
        .arms
        .values()
        .filter(|c| c.label == label)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "expected exactly one `{label}` match site: {:?}",
        report.coverage.arms
    );
    hits[0].clone()
}

// ---------------------------------------------------------------------
// 1. auto_pick_and_forced_pick — §4.6 worked example, both selection modes.
// ---------------------------------------------------------------------

#[test]
fn auto_pick_and_forced_pick() {
    let input = load_input("../../docs/examples/choice-persist.lute");

    // No --choice: `help` auto-picked (first choice, doc order — none of
    // the 3 choices carry a `when=` guard, so all are trivially eligible);
    // Shot 2's match fires arm 1 since the into sugar wrote
    // `run.metHelpfully = true`.
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);
    let branch = report
        .decisions
        .iter()
        .find(|d| d.construct == "branch")
        .expect("a branch decision was recorded");
    assert_eq!(branch.outcome, "help");
    assert!(branch.auto, "no --choice -> auto pick: {branch:?}");
    assert!(!branch.forced);
    let m = report
        .decisions
        .iter()
        .find(|d| d.construct == "match")
        .expect("a match decision was recorded");
    assert_eq!(m.outcome, "arm 1");

    // `--choice sofaHelp=help`: every choice is eligible (none guarded);
    // Shot 2 still takes arm 1; coverage "choices 1/3, arms 1/2".
    let mocks = choose(&[("sofaHelp", &["help"])]);
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    let branch = report
        .decisions
        .iter()
        .find(|d| d.construct == "branch")
        .expect("branch decision");
    assert_eq!(branch.outcome, "help");
    assert!(!branch.auto && !branch.forced);
    assert_eq!(
        branch.eligible,
        vec!["help".to_string(), "warmly".to_string(), "tip".to_string()]
    );
    let m = report
        .decisions
        .iter()
        .find(|d| d.construct == "match")
        .expect("match decision");
    assert_eq!(m.outcome, "arm 1");
    let choices_cov = report
        .coverage
        .choices
        .get("sofaHelp")
        .expect("branch coverage entry");
    assert_eq!((choices_cov.visited, choices_cov.total), (1, 3));
    let arms_cov = arms_cov_for(&report, "run.metHelpfully");
    assert_eq!((arms_cov.visited, arms_cov.total), (1, 2));
}

// ---------------------------------------------------------------------
// 2. presentation_point_eligibility — the §4.4 wrongly-refused guard.
// ---------------------------------------------------------------------

#[test]
fn presentation_point_eligibility() {
    // `run.flag` has NO default (genuinely unset until written); a choice
    // guarded `when="run.flag"` is enabled ONLY by the in-flow `::set` that
    // runs immediately before the `<branch>` in the SAME shot. Auto-pick
    // must land on `a`, proving eligibility was evaluated AFTER that write
    // — reading only the mock seed (unset, no default) would see `unknown`
    // and wrongly skip it.
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.flag: { type: bool }\n---\n\
                ## Shot 1.\n\
                ::set{run.flag = true}\n\
                <branch id=\"b\">\n\
                <choice id=\"a\" text=\"A\" when=\"run.flag\">\n@narrator: fired a\n</choice>\n\
                <choice id=\"other\" text=\"Other\">\n@narrator: fired other\n</choice>\n\
                </branch>\n";
    let input = input_for(text, "presentation-point", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);
    let branch = report
        .decisions
        .iter()
        .find(|d| d.construct == "branch")
        .expect("branch decision");
    assert_eq!(
        branch.outcome, "a",
        "the in-flow ::set must make `a` eligible: {report:#?}"
    );
    assert!(branch.auto);
}

// ---------------------------------------------------------------------
// 3. forcing_false_guard_is_refused — E-TRACE-CHOICE at the presentation
//    point (§4.4), not merely the structural pre-walk pass (Task 18).
// ---------------------------------------------------------------------

#[test]
fn forcing_false_guard_is_refused() {
    // A `holds(...)` guard is state-DEPENDENT (never a `decide()`-provable
    // constant, §5.1 R5 — decide() reads no facts), so it never trips
    // `E-ARM-DEAD` at check time; with no `--fact` supplied, `claims` (a
    // non-`derive` relation) is DEFINITELY absent — `Bool(false)`, not
    // `unknown` (eval.rs: `non_derived_relation_absent_fact_is_definitely_false`).
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                entities:\n  character: { members: [halsin] }\n\
                relations:\n  claims: { args: [character], tier: run }\n\
                ---\n\
                ## Shot 1.\n\
                <branch id=\"approach\">\n\
                <choice id=\"soft\" text=\"Soft\" when=\"holds('claims', ['halsin'])\">\n@narrator: a\n</choice>\n\
                <choice id=\"blunt\" text=\"Blunt\">\n@narrator: b\n</choice>\n\
                </branch>\n";
    let input = input_for(text, "forced-false", Path::new("."));
    let mocks = choose(&[("approach", &["soft"])]);
    let (_report, exit) = trace_document(&input, mocks);
    let diags = assert_refused(&exit);
    let d = diags
        .iter()
        .find(|d| d.code == lute_trace::E_TRACE_CHOICE)
        .unwrap_or_else(|| panic!("expected E-TRACE-CHOICE: {diags:?}"));
    // Round-5 T3-12: the refusal names the false premise — the guard as
    // authored, the fact that does not hold, and the mock that opens it.
    assert!(
        d.message
            .contains("its guard `holds('claims', ['halsin'])` decided false")
            && d.message.contains("`claims(halsin)` does not hold")
            && d.message.contains("(mock `--fact \"claims(halsin)\"`)"),
        "{}",
        d.message
    );
}

// ---------------------------------------------------------------------
// 4. forcing_unknown_guard_is_forced — permitted, annotated `forced`.
// ---------------------------------------------------------------------

#[test]
fn forcing_unknown_guard_is_forced() {
    // `believes` is `derive: true` with no rule; under `derive: false` (dsl
    // 0.22.0 §6, the 0.21 lookup model) `holds()` over it with zero
    // supplied facts is `unknown` — never `E-MAYBE-UNSET` (that check is
    // state-PATH-only, never fact queries).
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                entities:\n  character: { members: [halsin] }\n\
                relations:\n  believes: { args: [character], derive: true }\n\
                ---\n\
                ## Shot 1.\n\
                <branch id=\"approach\">\n\
                <choice id=\"soft\" text=\"Soft\" when=\"holds('believes', ['halsin'])\">\n@narrator: a\n</choice>\n\
                <choice id=\"blunt\" text=\"Blunt\">\n@narrator: b\n</choice>\n\
                </branch>\n";
    let input = input_for(text, "forced-unknown", Path::new("."));
    let mocks = MockSet {
        derive: Some(false),
        ..choose(&[("approach", &["soft"])])
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    let branch = report
        .decisions
        .iter()
        .find(|d| d.construct == "branch")
        .expect("branch decision");
    assert_eq!(branch.outcome, "soft");
    assert!(
        branch.forced,
        "forcing past an unresolved guard must be annotated forced: {branch:?}"
    );
    assert!(!branch.auto);
}

// ---------------------------------------------------------------------
// 5. unknown_match_guard_halts_incomplete — trace never guesses.
// ---------------------------------------------------------------------

#[test]
fn unknown_match_guard_halts_incomplete() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.y: { type: string }\n---\n\
                ## Shot 1.\n\
                <match subject=\"run.y\">\n\
                <when test=\"$ == 'x'\">\n@narrator: matched\n</when>\n\
                <otherwise>\n@narrator: nope\n</otherwise>\n\
                </match>\n";
    let input = input_for(text, "unknown-match", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert!(
        matches!(exit, TraceExit::Incomplete),
        "expected Incomplete, got {exit:?}"
    );
    assert!(
        !report.unresolved.is_empty(),
        "unresolved[] must name the halted path"
    );
    let u = &report.unresolved[0];
    assert_eq!(u.id, "run.y");
    assert!(
        u.atoms.iter().any(|a| a.contains("run.y")),
        "the unresolved hint must name `run.y` so a mock can resolve it: {:?}",
        u.atoms
    );
    // The trace never guessed past the unknown guard: no match decision
    // (arm 1 fire/skip) was recorded.
    assert!(report.decisions.iter().all(|d| d.construct != "match"));
}

/// An `is=` arm over an unset subject is definitely false in the trace
/// preview (the shorthand compares a value the subject does not have), so an
/// unseeded subject falls through to its `is="unset"` arm instead of halting —
/// unlike the `test=` arm above, whose condition is opaque to the preview.
#[test]
fn is_arms_over_an_unset_subject_fall_through_to_the_unset_arm() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.y: { type: { enum: [eel, choir] } }\n---\n\
                ## Shot 1.\n\
                <match subject=\"run.y\">\n\
                <when is=\"eel\">\n@narrator: eel\n</when>\n\
                <when is=\"choir\">\n@narrator: choir\n</when>\n\
                <when is=\"unset\">\n@narrator: nobody knows\n</when>\n\
                </match>\n";
    let input = input_for(text, "unset-is-arms", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);
    assert_eq!(match_decision(&report, "run.y").outcome, "arm 3");
}

// ---------------------------------------------------------------------
// 6. no_arm_match_reports_and_continues — the §4.4 fourth outcome: every
//    arm's guard decides `false` (none `unknown`), no `<otherwise>` ->
//    "no arm" is annotated in the transcript, coverage is 0/total, and
//    the walk CONTINUES (Complete/exit 0) — contrast with section 5's
//    `unknown`-guard HALT (Incomplete): same "nothing fired"
//    shape, opposite exit because one is knowledge and the other isn't.
// ---------------------------------------------------------------------

#[test]
fn no_arm_match_reports_and_continues() {
    // `run.flag` has `default: false`, so it is never `unset`. Each arm's `test` guard reads
    // a non-`derive` relation with zero supplied facts — DEFINITELY
    // `Bool(false)` (never `unknown`, same idiom as
    // `forcing_false_guard_is_refused` above), so `decide()` never trips
    // `E-ARM-DEAD` at check time (state/fact-dependent, not a constant)
    // yet both arms decide `false` at THIS walk: `is="true"` short-circuits
    // false against the `false` subject, `is="false" && test` is
    // `false && false = false`. No arm fires, no `<otherwise>` — the §4.4
    // fourth outcome.
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                state:\n  run.flag: { type: bool, default: false }\n\
                entities:\n  character: { members: [halsin] }\n\
                relations:\n  claims: { args: [character], tier: run }\n\
                ---\n\
                ## Shot 1.\n\
                <match subject=\"run.flag\">\n\
                <when is=\"true\" test=\"holds('claims', ['halsin'])\">\n@narrator: true-gate\n</when>\n\
                <when is=\"false\" test=\"holds('claims', ['halsin'])\">\n@narrator: false-gate\n</when>\n\
                </match>\n";
    let input = input_for(text, "no-arm-match", Path::new("."));
    // 0.21.1 (T1-12): `check` now refuses this shape — an `is=`+`test=` arm
    // covers only the intersection, so two test-guarded arms and no
    // `<otherwise>` are `E-NONEXHAUSTIVE`, exactly because nothing may fire.
    // The walker's fourth outcome must still be total for a caller-supplied
    // gate (`trace_with_check`), so this test gates on the verdict minus that
    // one diagnostic, and asserts it WAS the only one.
    let mut gate = lute_check::check(&input);
    let before = gate.diagnostics.len();
    gate.diagnostics.retain(|d| d.code != "E-NONEXHAUSTIVE");
    assert_eq!(before - gate.diagnostics.len(), 1, "{:?}", gate.diagnostics);
    assert!(
        gate.diagnostics
            .iter()
            .all(|d| d.severity != lute_core_span::Severity::Error),
        "{:?}",
        gate.diagnostics
    );
    gate.ok = true;
    let (report, exit) = lute_trace::trace_with_check(&input, gate, MockSet::default(), None);

    // (a) the no-arm match itself never forces an incomplete/refused exit.
    assert_complete(&exit);

    // (b) the transcript/report carries the "no arm" decision, at the
    // match's own span, for this exact subject.
    let m = report
        .decisions
        .iter()
        .find(|d| d.construct == "match")
        .expect("a \"no arm\" match decision must be recorded");
    assert_eq!(m.id, "run.flag");
    assert_eq!(m.outcome, "no arm");
    assert!(
        report
            .steps
            .iter()
            .any(|s| matches!(s, lute_trace::Step::Decision(d) if d.outcome == "no arm")),
        "the \"no arm\" outcome must also appear inline in the transcript: {:?}",
        report.steps
    );

    // (c) coverage: no arm was visited out of the 2 declared.
    let arms_cov = arms_cov_for(&report, "run.flag");
    assert_eq!((arms_cov.visited, arms_cov.total), (0, 2));
}

// ---------------------------------------------------------------------
// 7. hub_reevaluates_between_picks — re-evaluation + once-drops-out.
// ---------------------------------------------------------------------

fn hub_fixture() -> String {
    "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.flag: { type: bool, default: false }\n---\n\
     ## Shot 1.\n\
     <hub id=\"h\">\n\
     <choice id=\"c1\" text=\"C1\" once>\n@narrator: c1 fires\n::set{run.flag = true}\n</choice>\n\
     <choice id=\"c2\" text=\"C2\" when=\"run.flag\">\n@narrator: c2 fires\n</choice>\n\
     <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye\n</choice>\n\
     </hub>\n"
        .to_string()
}

// A hub picked again and a `<match>` re-run inside it count each distinct
// option / arm once: `c1` picked three times, `c2` and `leave` once is 3 of
// 3 options, and the match's three arms all ran is 3 of 3 — not "choices
// 5/3" and "arms 1/3" (the last run overwrote the count).
#[test]
fn hub_loop_coverage_counts_distinct_picks_and_arms() {
    let text = "---\nkind: scene\nid: lamp\nstate:\n  scene.n: { type: int, default: 0 }\n---\n\
                ## Shot 1.\n\
                <hub id=\"h\">\n\
                <choice id=\"c1\" text=\"C1\">\n::set{scene.n += 1}\n\
                <match subject=\"scene.n\">\n<when is=\"1\">\n@narrator: one\n</when>\n\
                <when is=\"2\">\n@narrator: two\n</when>\n<otherwise>\n@narrator: more\n</otherwise>\n\
                </match>\n</choice>\n\
                <choice id=\"c2\" text=\"C2\">\n@narrator: c2\n</choice>\n\
                <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye\n</choice>\n\
                </hub>\n";
    let input = input_for(text, "hub-coverage", Path::new("."));
    let mocks = choose(&[("h", &["c1", "c1", "c2", "c1", "leave"])]);
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    let hub = &report.coverage.choices["h"];
    assert_eq!((hub.visited, hub.total), (3, 3), "{hub:?}");
    let arms: Vec<(usize, usize)> = report
        .coverage
        .arms
        .values()
        .map(|c| (c.visited, c.total))
        .collect();
    assert_eq!(arms, [(3, 3)], "{:?}", report.coverage.arms);
}

#[test]
fn hub_reevaluates_between_picks() {
    let text = hub_fixture();

    // c1's ::set enables c2's `when="run.flag"` -> honored when re-checked
    // immediately before c2's presentation point.
    let input = input_for(&text, "hub-reeval", Path::new("."));
    let mocks = choose(&[("h", &["c1", "c2", "leave"])]);
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    let picks: Vec<&str> = report
        .decisions
        .iter()
        .filter(|d| d.construct == "hub")
        .map(|d| d.outcome.as_str())
        .collect();
    assert_eq!(
        picks,
        vec!["c1", "c2", "leave"],
        "c2 must have been honored after c1's write: {report:#?}"
    );

    // `c1` is `once`: forcing it a SECOND time (after it already fired) is
    // ineligible at that presentation point -> Refused. (once-arms drop
    // out of subsequent eligibility.)
    let input2 = input_for(&text, "hub-reeval-2", Path::new("."));
    let mocks2 = choose(&[("h", &["c1", "c2", "c1"])]);
    let (_report2, exit2) = trace_document(&input2, mocks2);
    let diags = assert_refused(&exit2);
    let d = diags
        .iter()
        .find(|d| d.code == lute_trace::E_TRACE_CHOICE)
        .unwrap_or_else(|| panic!("re-forcing a visited `once` choice: {diags:?}"));
    // Round-5 T3-12: named as the spent `once`, never as a false guard.
    assert!(
        d.message
            .contains("it is `once` and already taken in this visit of hub `h`")
            && !d.message.contains("guard"),
        "{}",
        d.message
    );

    // `c2` before `c1` ran: its guard reads `run.flag`, still `false`.
    let input3 = input_for(&text, "hub-reeval-3", Path::new("."));
    let (_report3, exit3) = trace_document(&input3, choose(&[("h", &["c2"])]));
    let diags = assert_refused(&exit3);
    assert!(
        diags.iter().any(|d| d.message.contains(
            "its guard `run.flag` decided false: `run.flag` is false (mock `--state \
             run.flag=<value>`)"
        )),
        "{diags:?}"
    );
}

/// dsl 0.28.0 §5: the hub's `<return>` block runs after each non-`exit`
/// arm and before the next presentation — never before the first menu,
/// never after the `exit` arm. Each run is marked, so the return's lines
/// do not read as the arm's.
#[test]
fn hub_return_runs_after_each_non_exit_arm() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\
                ## Shot 1.\n\
                @narrator: up\n\
                <hub id=\"lamp\">\n\
                <choice id=\"ledger\" text=\"Ledger\">\n@narrator: ledger\n</choice>\n\
                <return>\n@narrator: again\n</return>\n\
                <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye\n</choice>\n\
                </hub>\n\
                @narrator: down\n";
    let lines = |picks: &[&str]| {
        let input = input_for(text, "hub-return", Path::new("."));
        let (report, exit) = trace_document(&input, choose(&[("lamp", picks)]));
        assert_complete(&exit);
        report
            .steps
            .iter()
            .filter_map(|s| match s {
                lute_trace::Step::Line { text, .. } => Some(text.clone()),
                lute_trace::Step::HubReturn { hub } => Some(format!("<return {hub}>")),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lines(&["ledger", "ledger", "leave"]),
        [
            "up",
            "ledger",
            "<return lamp>",
            "again",
            "ledger",
            "<return lamp>",
            "again",
            "bye",
            "down"
        ]
    );
    assert_eq!(lines(&["leave"]), ["up", "bye", "down"]);
}

// ---------------------------------------------------------------------
// 8. writes_are_sequential — §4.6's second paragraph, verbatim.
// ---------------------------------------------------------------------

#[test]
fn writes_are_sequential() {
    let input = load_input("../../docs/examples/choice-persist.lute");
    let mocks = MockSet {
        state: vec![("run.metHelpfully".to_string(), "true".to_string(), None)],
        choose: BTreeMap::from([("sofaHelp".to_string(), vec!["tip".to_string()])]),
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);

    // The seeded `true` survives (`tip`'s into sugar writes run.tip, never
    // run.metHelpfully) — Shot 2 still takes arm 1.
    let m = report
        .decisions
        .iter()
        .find(|d| d.construct == "match")
        .expect("match decision");
    assert_eq!(m.outcome, "arm 1");

    // AND the `tip` arm's own into ::set (`run.tip = 5`) is visible in
    // the transcript — both effects hold at once (sequential in-flow
    // visibility never overwrites the earlier seed).
    let tip_set = report.steps.iter().find_map(|s| match s {
        lute_trace::Step::Set {
            path, value, sugar, ..
        } if path == "run.tip" => Some((value.clone(), *sugar)),
        _ => None,
    });
    let (value, sugar) = tip_set.expect("run.tip ::set must appear in the transcript");
    assert_eq!(value, "5");
    assert!(sugar, "the tip into write must be annotated as sugar");
}

// ---------------------------------------------------------------------
// 9. output_is_byte_deterministic — §4.5's own contract.
// ---------------------------------------------------------------------

#[test]
fn output_is_byte_deterministic() {
    let input = load_input("../../docs/examples/choice-persist.lute");
    let mocks = choose(&[("sofaHelp", &["help"])]);

    let (report1, exit1) = trace_document(&input, mocks.clone());
    let (report2, exit2) = trace_document(&input, mocks);
    assert_eq!(exit1, exit2);

    let human1 = report1.render_human();
    let human2 = report2.render_human();
    assert_eq!(
        human1, human2,
        "render_human must be byte-identical across runs"
    );

    let json1 = report1.render_json();
    let json2 = report2.render_json();
    assert_eq!(
        json1, json2,
        "render_json must be byte-identical across runs"
    );

    // Top-level JSON key order is normative (§4.5): file, seeds, steps,
    // decisions, unresolved, coverage — checked as literal byte positions
    // in the SERIALIZED TEXT (not via a re-parsed `serde_json::Value`,
    // whose `Map` may reorder keys).
    let keys = [
        "\"file\"",
        "\"seeds\"",
        "\"steps\"",
        "\"decisions\"",
        "\"unresolved\"",
        "\"coverage\"",
    ];
    let mut last = 0usize;
    for k in keys {
        let pos = json1
            .find(k)
            .unwrap_or_else(|| panic!("missing key {k} in:\n{json1}"));
        assert!(pos >= last, "key {k} out of order in:\n{json1}");
        last = pos;
    }

    // Sanity: the JSON round-trips as a well-formed document.
    let _: serde_json::Value =
        serde_json::from_str(&json1).expect("render_json must be valid JSON");
    assert!(!matches!(exit1, TraceExit::Refused(_)));
}

// ---------------------------------------------------------------------
// dsl 0.5.1 §1: trace preview of reserved quest-path reads.
// ---------------------------------------------------------------------

/// A scene reading `quest.foo.state` as a `<match>` subject, exhaustive
/// over the reserved domain (`active|complete|failed|unset`) with one arm
/// per literal — no `<otherwise>`, so which arm fires pins down exactly
/// what the subject decided.
fn quest_state_match_text() -> String {
    "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n\
     <match subject=\"quest.foo.state\">\n\
     <when is=\"active\">\n@narrator: is-active\n</when>\n\
     <when is=\"complete\">\n@narrator: is-complete\n</when>\n\
     <when is=\"failed\">\n@narrator: is-failed\n</when>\n\
     <when is=\"unset\">\n@narrator: is-unset\n</when>\n\
     </match>\n"
        .to_string()
}

/// A scene reading `quest.foo.objectives.bar.done` as a `<match>` subject,
/// exhaustive over its bool domain.
fn quest_objective_done_match_text() -> String {
    "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n\
     <match subject=\"quest.foo.objectives.bar.done\">\n\
     <when is=\"true\">\n@narrator: is-true\n</when>\n\
     <when is=\"false\">\n@narrator: is-false\n</when>\n\
     </match>\n"
        .to_string()
}

fn match_decision<'a>(report: &'a lute_trace::TraceReport, id: &str) -> &'a lute_trace::Decision {
    report
        .decisions
        .iter()
        .find(|d| d.construct == "match" && d.id == id)
        .unwrap_or_else(|| panic!("no match decision for {id}: {:?}", report.decisions))
}

fn state_mocks(pairs: &[(&str, &str)]) -> MockSet {
    MockSet {
        state: pairs
            .iter()
            .map(|(p, v)| (p.to_string(), v.to_string(), None))
            .collect(),
        ..Default::default()
    }
}

/// §1.1's own worked example: `--state quest.foo.state=complete` against a
/// scene that reads `quest.foo.state` is ADMITTED (was
/// `E-TRACE-MOCK-UNDECLARED` pre-0.5.1) and previews the `complete` arm.
/// §1.3: the mocked-admission case also gets the existence-unverified
/// note, WITHOUT a "defaults to" clause (nothing was defaulted).
#[test]
fn reserved_quest_state_mock_admitted_and_previews_referenced_arm() {
    let input = input_for(
        &quest_state_match_text(),
        "quest-state-match",
        Path::new("."),
    );
    let mocks = state_mocks(&[("quest.foo.state", "complete")]);
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);

    let d = match_decision(&report, "quest.foo.state");
    assert_eq!(d.outcome, "arm 2", "{d:?}"); // "complete" is the 2nd `<when>`
    assert_eq!(d.guard.as_deref(), Some("is=\"complete\""), "{d:?}");

    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("quest `foo`") && n.contains("unverified")),
        "{:?}",
        report.notes
    );
    assert!(
        !report.notes.iter().any(|n| n.contains("defaults to")),
        "a purely-mocked read must not claim a default: {:?}",
        report.notes
    );
}

/// §1.3 regression: an ADMITTED `--state` mock on a reserved path the
/// document references only inside a `<match>` arm the walk does NOT
/// reach (the first arm short-circuits, so the second arm's `test=`,
/// which reads `quest.foo.objectives.bar.done`, is NEVER evaluated) still
/// gets the existence-unverified note — an explicitly-mocked typo must
/// never be silent (§1.1's own text), regardless of whether the walk ever
/// reads the mocked path. (`objectives.*.done`, not `.state`, so the
/// reference needs no `unset`-covering guard of its own: its
/// definite-assignment default is `false`, dsl 0.2.0 §5.2 — `.state` would
/// trip `E-MAYBE-UNSET` at this unguarded position and never reach the
/// walk this test wants to exercise.)
#[test]
fn reserved_quest_mock_note_fires_even_when_the_referencing_arm_is_never_reached() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                state:\n  run.flag: { type: bool, default: true }\n---\n## Shot 1.\n\
                <match subject=\"run.flag\">\n\
                <when is=\"true\">\n@narrator: a\n</when>\n\
                <when is=\"false\" test=\"quest.foo.objectives.bar.done\">\n@narrator: b\n</when>\n\
                <otherwise>\n@narrator: c\n</otherwise>\n\
                </match>\n";
    // 0.21.1 (T1-12): an `is=`+`test=` arm covers only the INTERSECTION of
    // the two, so `is="false" test=…` no longer makes this match exhaustive
    // and the fixture needs its `<otherwise>` to stay check-clean.
    let input = input_for(text, "unread-mocked-arm", Path::new("."));
    let mocks = state_mocks(&[("quest.foo.objectives.bar.done", "true")]);
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);

    // The FIRST arm fires (short-circuits the match) -- the second arm's
    // `test=` referencing `quest.foo.objectives.bar.done` is never
    // evaluated.
    let d = match_decision(&report, "run.flag");
    assert_eq!(d.outcome, "arm 1", "{d:?}");

    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("quest `foo`") && n.contains("unverified")),
        "an admitted mock on an unread reserved path must still be noted: {:?}",
        report.notes
    );
}

/// §1.1: `--state` on a reserved path the document does NOT reference
/// stays `E-TRACE-MOCK-UNDECLARED` — Refused, end to end.
#[test]
fn reserved_quest_state_mock_on_unreferenced_path_stays_refused() {
    let input = input_for(
        &quest_state_match_text(),
        "quest-state-match",
        Path::new("."),
    );
    let mocks = state_mocks(&[("quest.bar.state", "complete")]);
    let (_, exit) = trace_document(&input, mocks);
    let diags = assert_refused(&exit);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].code, "E-TRACE-MOCK-UNDECLARED", "{diags:?}");
}

/// §1.2: an un-mocked, exhaustive `quest.<id>.state` match fires the
/// `unset` arm (its reserved default) rather than halting/"no arm". §1.3:
/// the defaulted-read case gets the existence-unverified note WITH a
/// "defaults to `unset`" clause.
#[test]
fn unmocked_quest_state_match_fires_unset_arm_not_no_arm() {
    let input = input_for(
        &quest_state_match_text(),
        "quest-state-match",
        Path::new("."),
    );
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    let d = match_decision(&report, "quest.foo.state");
    assert_eq!(d.outcome, "arm 4", "{d:?}"); // "unset" is the 4th `<when>`
    assert_eq!(d.guard.as_deref(), Some("is=\"unset\""), "{d:?}");

    let arms_cov = arms_cov_for(&report, "quest.foo.state");
    assert_eq!((arms_cov.visited, arms_cov.total), (1, 4));

    assert!(
        report.notes.iter().any(|n| n.contains("quest `foo`")
            && n.contains("unverified")
            && n.contains("defaults to `unset`")),
        "{:?}",
        report.notes
    );
}

/// §1.2: an un-mocked, exhaustive `quest.<id>.objectives.<oid>.done` match
/// fires the `false` arm (its reserved default) — the exact 0.5.0 "no arm"
/// defect this revision fixes. §1.3: defaulted note names `false`.
#[test]
fn unmocked_objective_done_match_fires_false_arm_not_no_arm() {
    let input = input_for(
        &quest_objective_done_match_text(),
        "quest-objective-match",
        Path::new("."),
    );
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);

    let d = match_decision(&report, "quest.foo.objectives.bar.done");
    assert_eq!(d.outcome, "arm 2", "{d:?}"); // "false" is the 2nd `<when>`
    assert_eq!(d.guard.as_deref(), Some("is=\"false\""), "{d:?}");

    let arms_cov = arms_cov_for(&report, "quest.foo.objectives.bar.done");
    assert_eq!((arms_cov.visited, arms_cov.total), (1, 2));

    assert!(
        report.notes.iter().any(|n| n.contains("quest `foo`")
            && n.contains("unverified")
            && n.contains("defaults to `false`")),
        "{:?}",
        report.notes
    );
}

// ---------------------------------------------------------------------
// dsl 0.5.1 §4: unmatched `--event` note.
// ---------------------------------------------------------------------

/// A never-completing quest doc (`done` reads a non-derive relation with
/// zero supplied facts — DEFINITELY `false`, state/fact-dependent, so
/// `check` never constant-folds it `E-OBJECTIVE-UNSATISFIABLE`, mirroring
/// `no_arm_match_reports_and_continues`'s idiom) with ONE
/// `<on event="questActive">` handler.
fn never_completing_quest_text() -> String {
    "---\nkind: quest\nrelations:\n  claims: { args: [character], tier: run }\n\
     entities:\n  character: { members: [halsin] }\n---\n\
     <quest id=\"q\" start=\"true\">\n\
     <objective id=\"o\" done=\"holds('claims', ['halsin'])\"/>\n\
     <on event=\"questActive\">\n@narrator: hi\n</on>\n\
     </quest>\n"
        .to_string()
}

/// A quest with ONE `<on event="questActive">` handler; `--event
/// nonexistentHandler` matches no `<on>` handler anywhere in the document
/// -> an informational note, exit UNCHANGED (still Complete).
#[test]
fn unmatched_event_emits_note_and_leaves_exit_unchanged() {
    let input = input_for(
        &never_completing_quest_text(),
        "unmatched-event",
        Path::new("."),
    );
    let mocks = MockSet {
        events: vec!["nonexistentHandler".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("event `nonexistentHandler` matched no `<on>` handler")),
        "{:?}",
        report.notes
    );
}

/// A `--event` naming a defined handler (a capability-declared world event,
/// so it is legal both as an `<on>` name AND a `--event` flag — a
/// lifecycle name can never be, `E-TRACE-EVENT`) produces NO
/// unmatched-event note.
#[test]
fn matched_event_emits_no_unmatched_note() {
    let text = "---\nkind: quest\nrelations:\n  claims: { args: [character], tier: run }\n\
                entities:\n  character: { members: [halsin] }\n---\n\
                <quest id=\"q\" start=\"true\">\n\
                <objective id=\"o\" done=\"holds('claims', ['halsin'])\"/>\n\
                <on event=\"questActive\">\n@narrator: hi\n</on>\n\
                <on event=\"npcSpoke\">\n@narrator: heard\n</on>\n\
                </quest>\n";
    let input = input_for_with(text, "matched-event", Path::new("."), |snapshot| {
        snapshot.events.insert(
            "npcSpoke".to_string(),
            lute_manifest::schema::EventDecl {
                name: "npcSpoke".to_string(),
            },
        );
    });
    let mocks = MockSet {
        events: vec!["npcSpoke".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert!(
        !report.notes.iter().any(|n| n.contains("matched no")),
        "{:?}",
        report.notes
    );
}

/// Preserved behavior (§4's own text): a `--event` naming a built-in
/// lifecycle event is STILL `E-TRACE-EVENT`, Refused, end to end.
#[test]
fn builtin_lifecycle_event_still_refused_end_to_end() {
    let input = input_for(
        &never_completing_quest_text(),
        "lifecycle-event",
        Path::new("."),
    );
    let mocks = MockSet {
        events: vec!["questComplete".to_string()],
        ..Default::default()
    };
    let (_, exit) = trace_document(&input, mocks);
    let diags = assert_refused(&exit);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].code, "E-TRACE-EVENT", "{diags:?}");
}

// ---------------------------------------------------------------------
// spec §4 (0.6.1): `W-TRACE-MOCK-UNPRODUCIBLE` — a mock fact over a
// relation `producible()` judges NOT producible warns (never refuses); a
// seeded/reserved relation stays silent. Warning rides the §3.1 `notes`
// surface, so the exit code is per the walk outcome, unchanged.
// ---------------------------------------------------------------------

/// `orphan` has no `facts:` seed, no `::assert` site, and is not `reserved`
/// — `producible(orphan) == false`, so a supplied mock over it can never
/// arise from authored producers. A warning note fires; the walk still
/// completes (exit 0), since no guard reads `orphan`.
#[test]
fn mock_fact_over_unproducible_relation_warns() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                entities:\n  character: { members: [halsin] }\n\
                relations:\n  orphan: { args: [character], tier: run }\n\
                ---\n\
                ## Shot 1.\n\
                @narrator: hi\n";
    let input = input_for(text, "unproducible", Path::new("."));
    let mocks = MockSet {
        facts: vec!["orphan(halsin)".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("W-TRACE-MOCK-UNPRODUCIBLE") && n.contains("`orphan`")),
        "expected an unproducible warning naming `orphan`: {:?}",
        report.notes
    );
}

/// A relation with a schema `facts:` seed is producible (base case (a)) —
/// a mock over it is a legitimate reachable answer, no warning.
#[test]
fn mock_fact_over_seeded_relation_is_silent() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                entities:\n  character: { members: [halsin] }\n\
                relations:\n  seeded: { args: [character], tier: run }\n\
                facts:\n  - \"seeded(halsin)\"\n\
                ---\n\
                ## Shot 1.\n\
                @narrator: hi\n";
    let input = input_for(text, "seeded", Path::new("."));
    let mocks = MockSet {
        facts: vec!["seeded(halsin)".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert!(
        !report
            .notes
            .iter()
            .any(|n| n.contains("W-TRACE-MOCK-UNPRODUCIBLE")),
        "a seeded relation is producible and must not warn: {:?}",
        report.notes
    );
}

/// A `reserved: true` relation is producible by definition (base case (b),
/// engine-populated out-of-band) — a mock over it never warns.
#[test]
fn mock_fact_over_reserved_relation_is_silent() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                entities:\n  character: { members: [halsin] }\n\
                relations:\n  flagged: { args: [character], tier: run, reserved: true }\n\
                ---\n\
                ## Shot 1.\n\
                @narrator: hi\n";
    let input = input_for(text, "reserved", Path::new("."));
    let mocks = MockSet {
        facts: vec!["flagged(halsin)".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert!(
        !report
            .notes
            .iter()
            .any(|n| n.contains("W-TRACE-MOCK-UNPRODUCIBLE")),
        "a reserved relation is producible by definition and must not warn: {:?}",
        report.notes
    );
}

/// A mock fact over a relation with a reachable `::assert` site is
/// producible (base case (c), conservative all-sites) — no warning, proving
/// the assert-site collection feeds `producible()`.
#[test]
fn mock_fact_over_asserted_relation_is_silent() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                entities:\n  character: { members: [halsin] }\n\
                relations:\n  seen: { args: [character], tier: run }\n\
                ---\n\
                ## Shot 1.\n\
                ::assert{seen(halsin)}\n";
    let input = input_for(text, "asserted", Path::new("."));
    let mocks = MockSet {
        facts: vec!["seen(halsin)".to_string()],
        ..Default::default()
    };
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert!(
        !report
            .notes
            .iter()
            .any(|n| n.contains("W-TRACE-MOCK-UNPRODUCIBLE")),
        "a relation with a live `::assert` site is producible and must not warn: {:?}",
        report.notes
    );
}

// ---------------------------------------------------------------------
// dsl 0.18.0: numeric range literals in `<when is="…">`.
// ---------------------------------------------------------------------

/// A number subject split into `..0`, `1..3`, `4..` plus `<otherwise>` —
/// which arm fires pins down the inclusive-bound / open-end / real-gap
/// semantics the trace runner reads through the shared classifier.
fn range_match_text(ty: &str) -> String {
    let zero = if ty == "double" { "0.0" } else { "0" };
    format!(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
         state:\n  run.score: {{ type: {ty}, default: {zero} }}\n---\n## Shot 1.\n\
         <match subject=\"run.score\">\n\
         <when is=\"..0\">\n@narrator: low\n</when>\n\
         <when is=\"1..3\">\n@narrator: mid\n</when>\n\
         <when is=\"4..\">\n@narrator: high\n</when>\n\
         <otherwise>\n@narrator: gap\n</otherwise>\n\
         </match>\n"
    )
}

fn range_outcome_typed(ty: &str, score: &str) -> String {
    let input = input_for(&range_match_text(ty), "range-match", Path::new("."));
    let (report, exit) = trace_document(&input, state_mocks(&[("run.score", score)]));
    assert_complete(&exit);
    match_decision(&report, "run.score").outcome.clone()
}

fn range_outcome(score: &str) -> String {
    range_outcome_typed("int", score)
}

#[test]
fn range_arm_bounds_are_inclusive() {
    assert_eq!(range_outcome("1"), "arm 2");
    assert_eq!(range_outcome("3"), "arm 2");
    assert_eq!(range_outcome("0"), "arm 1");
    assert_eq!(range_outcome("4"), "arm 3");
}

#[test]
fn range_arm_open_ends_are_unbounded() {
    assert_eq!(range_outcome("-1000"), "arm 1");
    assert_eq!(range_outcome("1000000"), "arm 3");
}

#[test]
fn range_arms_leave_real_gaps_uncovered() {
    // A `double` subject is real-valued: 3.5 sits between `1..3` and `4..`.
    assert_eq!(range_outcome_typed("double", "3.5"), "otherwise");
    assert_eq!(range_outcome_typed("double", "0.5"), "otherwise");
    assert_eq!(range_outcome_typed("double", "2.0"), "arm 2");
}

// ---------------------------------------------------------------------
// 0.21.1 (T1-8): a `<branch>` presented more than once consumes a
// multi-element `choose` list in presentation order, as the reference
// runner does. Only the head used to be read, so every presentation replayed
// the first decision and the rest of the script was dropped in silence.
// ---------------------------------------------------------------------

fn revisited_branch_fixture() -> String {
    "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\
     ## Shot 1.\n\
     <hub id=\"h\">\n\
     <choice id=\"ask\" text=\"Ask\">\n\
     <branch id=\"b\">\n\
     <choice id=\"yes\" text=\"Yes\">\n@narrator: said yes\n</choice>\n\
     <choice id=\"no\" text=\"No\">\n@narrator: said no\n</choice>\n\
     </branch>\n\
     </choice>\n\
     <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye\n</choice>\n\
     </hub>\n"
        .to_string()
}

fn branch_picks(report: &lute_trace::TraceReport) -> Vec<String> {
    report
        .decisions
        .iter()
        .filter(|d| d.construct == "branch")
        .map(|d| d.outcome.clone())
        .collect()
}

#[test]
fn a_branch_choose_list_is_consumed_in_presentation_order() {
    let text = revisited_branch_fixture();
    let input = input_for(&text, "branch-list", Path::new("."));
    let mocks = choose(&[("h", &["ask", "ask", "leave"]), ("b", &["yes", "no"])]);
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert_eq!(branch_picks(&report), ["yes", "no"], "{report:#?}");

    // A single decision stays sticky: it answers every presentation.
    let input = input_for(&text, "branch-single", Path::new("."));
    let mocks = choose(&[("h", &["ask", "ask", "leave"]), ("b", &["no"])]);
    let (report, exit) = trace_document(&input, mocks);
    assert_complete(&exit);
    assert_eq!(branch_picks(&report), ["no", "no"], "{report:#?}");

    // A list that runs out halts incomplete rather than guessing.
    let input = input_for(&text, "branch-exhausted", Path::new("."));
    let mocks = choose(&[
        ("h", &["ask", "ask", "ask", "leave"]),
        ("b", &["yes", "no"]),
    ]);
    let (report, exit) = trace_document(&input, mocks);
    assert!(matches!(exit, TraceExit::Incomplete), "{exit:?}");
    assert_eq!(branch_picks(&report), ["yes", "no"], "{report:#?}");
    assert!(
        report
            .unresolved
            .iter()
            .any(|u| u.id == "b" && u.expression.contains("exhausted")),
        "{:?}",
        report.unresolved
    );
}

/// dsl 0.24.0 §1: `::set{… when="…"}` — the trace applies the write when
/// the guard decides true, and on false records the guard's decision but
/// no `set` step (no phantom write), so a later read sees the old value.
#[test]
fn guarded_set_writes_only_when_its_guard_holds() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  \
                run.flag: { type: bool, default: false }\n  run.n: { type: int, default: 1 }\n---\n\
                ## Shot 1.\n\
                ::set{run.n += 4 when=\"run.flag\"}\n\
                <match subject=\"run.n\">\n<when test=\"$ == 5\">\n@narrator: five\n</when>\n\
                <otherwise>\n@narrator: other\n</otherwise>\n</match>\n";
    let sets = |report: &lute_trace::TraceReport| -> Vec<String> {
        report
            .steps
            .iter()
            .filter_map(|s| match s {
                lute_trace::Step::Set { path, value, .. } => Some(format!("{path}={value}")),
                _ => None,
            })
            .collect()
    };
    let outcomes = |report: &lute_trace::TraceReport| -> Vec<String> {
        report
            .decisions
            .iter()
            .filter(|d| d.construct == "match" || d.construct == "guard")
            .map(|d| format!("{} {}", d.construct, d.outcome))
            .collect()
    };

    // T3-22: the `when=` is a guard, taken or skipped — not a one-arm match.
    let input = input_for(text, "set-when-true", Path::new("."));
    let (report, exit) = trace_document(&input, state_mocks(&[("run.flag", "true")]));
    assert_complete(&exit);
    assert_eq!(sets(&report), ["run.n=5"], "{report:#?}");
    assert_eq!(
        outcomes(&report),
        ["guard taken", "match arm 1"],
        "{report:#?}"
    );

    let input = input_for(text, "set-when-false", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert_complete(&exit);
    assert!(sets(&report).is_empty(), "{report:#?}");
    assert_eq!(
        outcomes(&report),
        ["guard skipped", "match otherwise"],
        "{report:#?}"
    );
}

/// dsl 0.26.0 §7 (T1-4): a taken `::jump` is followed to its label — the
/// content after the label plays, the content it skips does not, as in play.
#[test]
fn a_taken_next_continues_at_its_label() {
    let text = "---\nkind: scene\nid: jump\nstate:\n  run.gold: { type: int, default: 0 }\n---\n\n## Door\n\n\
                ::jump{to=\"hall\" when=\"run.gold == 0\"}\n@narrator: The guard blocks the door.\n\n\
                ## Hall\n\n::label{name=\"hall\"}\n@narrator: The treasure hall.\n::set{run.gold += 10}\n";
    let input = input_for(text, "jump.lute", Path::new("."));
    let (report, exit) = trace_document(&input, MockSet::default());
    assert!(matches!(exit, TraceExit::Complete), "{exit:?}");
    let said = report.said();
    assert!(said.contains("The treasure hall."), "{said}");
    assert!(!said.contains("blocks the door"), "{said}");
    assert_eq!(
        report.final_state.get("run.gold").map(String::as_str),
        Some("10")
    );
}

/// dsl 0.26.0 §7 (T1-5): an `::accept` in a quest `<on>` handler activates
/// the accept-driven sibling it names, as play does.
#[test]
fn a_handler_accept_activates_its_quest() {
    let text = "---\nkind: quest\nstate:\n  run.fish: { type: int, default: 1 }\n---\n\n\
                <quest id=\"first\" start=\"true\">\n  <objective id=\"a\" done=\"run.fish >= 1\"/>\n\
                  <on event=\"questComplete\">\n    ::accept{quest=\"second\"}\n  </on>\n</quest>\n\n\
                <quest id=\"second\">\n  <objective id=\"b\" done=\"run.fish >= 2\"/>\n</quest>\n";
    let input = input_for(text, "handler.lute", Path::new("."));
    let (report, _) = trace_document(&input, MockSet::default());
    let last = report
        .decisions
        .iter()
        .rfind(|d| d.construct == "quest" && d.id == "second")
        .map(|d| d.outcome.as_str());
    assert_eq!(last, Some("active"), "{:#?}", report.decisions);
}
