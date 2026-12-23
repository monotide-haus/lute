//! `--mock` surface + STRUCTURAL pre-walk validation (dsl 0.4.0 §4.3, Task
//! 18): the four Appendix A trace fixtures verbatim, a `derive:true`/
//! `reserved:true` relation fact accepted (D18), YAML/flag merge semantics
//! (facts union / choose replace-per-id / flag-state-wins-per-path), and the
//! structural-only pin — a forced choice whose guard would decide false
//! still passes THIS pre-walk pass (eligibility is Task 19's job, §4.4).
//!
//! The Appendix A + derived-fact fixtures resolve the REAL shipped
//! `docs/examples/choice-persist.lute` / `quest-rescue-halsin.lute` (the
//! worked examples the spec itself cites), assembled via the same
//! `resolve_imports`/`fold_env` pipeline `lute check`/`lute compile`'s test
//! suites use (`lute-compile/tests/e2e.rs`'s `input_for` idiom).

use std::collections::BTreeMap;
use std::path::Path;

use lute_check::{CheckInput, FoldedEnv, Mode};
use lute_syntax::ast::Document;
use lute_trace::mock::MockSet;
use lute_trace::{
    E_TRACE_ACCEPT, E_TRACE_CHOICE, E_TRACE_EVENT, E_TRACE_MOCK_FACT, E_TRACE_MOCK_TYPE,
    E_TRACE_MOCK_UNDECLARED, merge, parse_mock_yaml, validate,
};

/// Assemble `(FoldedEnv, Document)` for `text` exactly as `lute check`/
/// `lute compile` do (no `--project`; `base` resolves any `uses:`/
/// `components:` relative paths). Asserts the fold itself is diagnostic-free
/// — every fixture this file drives is a document `validate`'s callers
/// expect to have already passed `check` (§4.3's own pipeline note).
fn folded_and_doc(text: &str, uri: &str, base: &Path) -> (FoldedEnv, Document) {
    let (doc, parse_diags) = lute_syntax::parse(text);
    assert!(
        parse_diags.is_empty(),
        "fixture must parse clean: {parse_diags:?}"
    );
    let (meta0, _) = lute_check::parse_meta(
        &doc.meta,
        &lute_manifest::snapshot::CapabilitySnapshot::default(),
    );
    let (snapshot, _) = lute_manifest::project::resolve_document_snapshot(
        None,
        meta0.profile.as_deref(),
        &meta0.plugins,
    );
    let imports = lute_check::resolve_imports(base, &meta0.uses, &meta0.extends, doc.meta.span);
    let components = lute_check::resolve_components(base, &meta0.components, doc.meta.span);
    let input = CheckInput::new(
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
    );
    let (folded, fd1, fd2) = lute_check::fold_env(&doc, &input);
    assert!(
        fd1.is_empty() && fd2.is_empty(),
        "fixture must fold clean: {fd1:?} {fd2:?}"
    );
    (folded, doc)
}

/// Load and fold a real `docs/examples/*.lute` fixture by path (relative to
/// this crate's `Cargo.toml`, the house `../../docs/examples/…` idiom).
fn load(path: &str) -> (FoldedEnv, Document) {
    let file = Path::new(path);
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let base = file.parent().unwrap_or_else(|| Path::new("."));
    folded_and_doc(&text, path, base)
}

fn codes(diags: &[lute_core_span::Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

// ---------------------------------------------------------------------
// Appendix A, verbatim (dsl 0.4.0 §12 table).
// ---------------------------------------------------------------------

/// `--state run.metHelpfuly=true` (typo, missing the second `l`) against the
/// `choice-persist` schema -> `E-TRACE-MOCK-UNDECLARED`.
#[test]
fn appendix_a_state_typo_is_undeclared() {
    let (folded, doc) = load("../../docs/examples/choice-persist.lute");
    let mocks = MockSet {
        state: vec![("run.metHelpfuly".to_string(), "true".to_string(), None)],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_MOCK_UNDECLARED], "{diags:?}");
}

/// `--state run.tip=warm` against `run.tip: { type: int }` ->
/// `E-TRACE-MOCK-TYPE`.
#[test]
fn appendix_a_state_wrong_type_is_type_error() {
    let (folded, doc) = load("../../docs/examples/choice-persist.lute");
    let mocks = MockSet {
        state: vec![("run.tip".to_string(), "warm".to_string(), None)],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_MOCK_TYPE], "{diags:?}");
}

/// `--fact "inParty(elena, grove)"` against unary `inParty: { args:
/// [character] }` (`docs/examples/act1.schema.yaml`, imported by
/// `quest-rescue-halsin.lute`) -> `E-TRACE-MOCK-FACT` (arity).
#[test]
fn appendix_a_fact_arity_mismatch_is_fact_error() {
    let (folded, doc) = load("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = MockSet {
        facts: vec!["inParty(elena, grove)".to_string()],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_MOCK_FACT], "{diags:?}");
}

/// `--choice sofaHelp=shrug` against the `sofaHelp` branch (choices `help`/
/// `warmly`/`tip`) -> `E-TRACE-CHOICE`.
#[test]
fn appendix_a_choose_unknown_choice_is_choice_error() {
    let (folded, doc) = load("../../docs/examples/choice-persist.lute");
    let mocks = MockSet {
        choose: BTreeMap::from([("sofaHelp".to_string(), vec!["shrug".to_string()])]),
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_CHOICE], "{diags:?}");
}

/// `--choice` naming an unknown branch/hub id entirely (not merely an
/// unknown choice within a real one) is the same code, structurally.
#[test]
fn choose_unknown_branch_id_is_choice_error() {
    let (folded, doc) = load("../../docs/examples/choice-persist.lute");
    let mocks = MockSet {
        choose: BTreeMap::from([("noSuchBranch".to_string(), vec!["x".to_string()])]),
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_CHOICE], "{diags:?}");
}

/// `--event questActive` names a built-in lifecycle event — engine-derived,
/// never user-fired via `--event` (§4.3/§4.4) -> `E-TRACE-EVENT`.
#[test]
fn appendix_a_event_lifecycle_name_is_event_error() {
    let (folded, doc) = load("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = MockSet {
        events: vec!["questActive".to_string()],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_EVENT], "{diags:?}");
}

/// A non-lifecycle `--event` name (e.g. `npcSpoke`) passes clean — only the
/// three built-in lifecycle names are rejected.
#[test]
fn event_non_lifecycle_name_passes_structural_validation() {
    let (folded, doc) = load("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = MockSet {
        events: vec!["npcSpoke".to_string()],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert!(diags.is_empty(), "{diags:?}");
}

/// `--accepted-quest rescueHalsin` against a quest that carries a `start` predicate
/// (declarative — activates on its own, needs no accept) -> `E-TRACE-ACCEPT`.
#[test]
fn appendix_a_accept_on_start_having_quest_is_accept_error() {
    let (folded, doc) = load("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = MockSet {
        accepts: vec!["rescueHalsin".to_string()],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_ACCEPT], "{diags:?}");
}

/// `--accepted-quest noSuchQuest` names a quest id absent from the document ->
/// `E-TRACE-ACCEPT`.
#[test]
fn accept_unknown_quest_id_is_accept_error() {
    let (folded, doc) = load("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = MockSet {
        accepts: vec!["noSuchQuest".to_string()],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_ACCEPT], "{diags:?}");
}

// ---------------------------------------------------------------------
// D18: derive:true / reserved:true relation facts are LEGAL mocks.
// ---------------------------------------------------------------------

/// `believesLocation` is `derive: true` (`act1.schema.yaml`) — the exact
/// §4.6 worked-example mock (`--fact "believesLocation(player, halsin,
/// grove)"`). A mock is a supplied answer, not a content write: `check_atom`
/// alone (never the `::assert`/`::retract` write-policy layer) validates it,
/// so it is structurally clean.
#[test]
fn derived_relation_fact_is_a_legal_mock() {
    let (folded, doc) = load("../../docs/examples/quest-rescue-halsin.lute");
    let mocks = MockSet {
        facts: vec!["believesLocation(player, halsin, grove)".to_string()],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert!(
        diags.is_empty(),
        "a derive:true relation fact is a supplied answer, not a content write (D18, §4.3): {diags:?}"
    );
}

/// A `reserved: true` relation fact is likewise legal (§4.3's own text names
/// both). No shipped example declares one, so this pins it on a minimal
/// inline `relations:` schema (the `lute-check/tests/rel_schema.rs` inline-
/// decl idiom).
#[test]
fn reserved_relation_fact_is_a_legal_mock() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
                entities:\n  character: { members: [halsin] }\n\
                relations:\n  flagged: { args: [character], tier: run, reserved: true }\n\
                ---\n## Shot 1.\n@narrator: hi\n";
    let (folded, doc) = folded_and_doc(text, "reserved-fact", Path::new("."));
    let mocks = MockSet {
        facts: vec!["flagged(halsin)".to_string()],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert!(
        diags.is_empty(),
        "a reserved:true relation fact is a supplied answer, not a content write (§4.3): {diags:?}"
    );
}

// ---------------------------------------------------------------------
// Structural-only pin (§4.3/§4.4): a forced choice's GUARD is never
// evaluated by pre-walk validation, even when it is provably false.
// ---------------------------------------------------------------------

/// `<choice when="1 > 2">` — a `decide()`-provably-false guard (the
/// `lute-check/tests/reachability.rs` idiom for a decidedly-false constant).
/// Forcing it via `--choice` still passes STRUCTURAL validation: eligibility
/// is a walk-time, presentation-point property (Task 19), never evaluated
/// here.
#[test]
fn guard_false_forcing_choice_passes_structural_validation() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n\
                <branch id=\"approach\">\n\
                <choice id=\"soft\" text=\"Soft\" when=\"1 > 2\">\n@narrator: a\n</choice>\n\
                <choice id=\"blunt\" text=\"Blunt\">\n@narrator: b\n</choice>\n\
                </branch>\n";
    let (folded, doc) = folded_and_doc(text, "guard-false", Path::new("."));
    let mocks = MockSet {
        choose: BTreeMap::from([("approach".to_string(), vec!["soft".to_string()])]),
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert!(
        diags.is_empty(),
        "structural pre-walk validation MUST NOT evaluate a forced choice's guard \
         (§4.3/§4.4 — eligibility is Task 19's job): {diags:?}"
    );
}

// ---------------------------------------------------------------------
// `parse_mock_yaml` — the §4.3 `--mock` shape.
// ---------------------------------------------------------------------

#[test]
fn parse_mock_yaml_reads_all_four_surfaces() {
    let yaml = "state:\n  run.metHelpfully: true\n  run.tip: 5\n\
                facts:\n  - \"inParty(shadowheart)\"\n\
                choose:\n  sofaHelp: help\n  h: [a, b]\n\
                events:\n  - questActive\n";
    let mocks = parse_mock_yaml(yaml).expect("valid mock yaml");
    assert_eq!(mocks.facts, vec!["inParty(shadowheart)".to_string()]);
    assert_eq!(
        mocks.choose.get("sofaHelp"),
        Some(&vec!["help".to_string()])
    );
    assert_eq!(
        mocks.choose.get("h"),
        Some(&vec!["a".to_string(), "b".to_string()])
    );
    assert_eq!(mocks.events, vec!["questActive".to_string()]);
    let state: BTreeMap<_, _> = mocks
        .state
        .iter()
        .map(|(p, v, _)| (p.clone(), v.clone()))
        .collect();
    assert_eq!(state.get("run.metHelpfully"), Some(&"true".to_string()));
    assert_eq!(state.get("run.tip"), Some(&"5".to_string()));
}

#[test]
fn parse_mock_yaml_reads_accepts_and_refuses_the_old_accept_key() {
    let err = parse_mock_yaml("accept:\n  - rescueHalsin\n").unwrap_err();
    assert_eq!(err.code, "E-TRACE-MOCK-PARSE", "{err:?}");
    assert!(
        err.message.contains("did you mean `accepts`"),
        "{}",
        err.message
    );
    let mocks =
        parse_mock_yaml("accepts:\n  - rescueHalsin\n  - anotherQuest\n").expect("valid mock yaml");
    assert_eq!(
        mocks.accepts,
        vec!["rescueHalsin".to_string(), "anotherQuest".to_string()]
    );
}

#[test]
fn parse_mock_yaml_empty_document_is_an_empty_mockset() {
    assert_eq!(parse_mock_yaml("").unwrap(), MockSet::default());
    assert_eq!(parse_mock_yaml("state: {}\n").unwrap(), MockSet::default());
}

#[test]
fn parse_mock_yaml_rejects_malformed_shape() {
    let err = parse_mock_yaml("state: not-a-map\n").unwrap_err();
    assert_eq!(err.code, "E-TRACE-MOCK-PARSE", "{err:?}");
    let err = parse_mock_yaml("choose:\n  h: 5\n").unwrap_err();
    assert_eq!(err.code, "E-TRACE-MOCK-PARSE", "{err:?}");
    let err = parse_mock_yaml("state: [1, 2\n").unwrap_err();
    assert_eq!(err.code, "E-TRACE-MOCK-PARSE", "{err:?}");
}

// ---------------------------------------------------------------------
// `merge` — YAML/flag composition semantics (§4.3).
// ---------------------------------------------------------------------

#[test]
fn merge_facts_union_dedupes_and_preserves_file_then_flag_order() {
    let file = MockSet {
        facts: vec!["a(x)".into(), "b(y)".into()],
        ..Default::default()
    };
    let flags = MockSet {
        facts: vec!["b(y)".into(), "c(z)".into()],
        ..Default::default()
    };
    let merged = merge(file, flags);
    assert_eq!(
        merged.facts,
        vec!["a(x)".to_string(), "b(y)".to_string(), "c(z)".to_string()]
    );
}

#[test]
fn merge_choose_flag_replaces_file_entry_per_id() {
    let file = MockSet {
        choose: BTreeMap::from([
            ("sofaHelp".to_string(), vec!["help".to_string()]),
            (
                "otherHub".to_string(),
                vec!["a".to_string(), "b".to_string()],
            ),
        ]),
        ..Default::default()
    };
    let flags = MockSet {
        choose: BTreeMap::from([("sofaHelp".to_string(), vec!["tip".to_string()])]),
        ..Default::default()
    };
    let merged = merge(file, flags);
    assert_eq!(
        merged.choose.get("sofaHelp"),
        Some(&vec!["tip".to_string()]),
        "flag replaces file, per id"
    );
    assert_eq!(
        merged.choose.get("otherHub"),
        Some(&vec!["a".to_string(), "b".to_string()]),
        "an id absent from flags keeps the file entry"
    );
}

#[test]
fn merge_flag_state_wins_per_path() {
    let file = MockSet {
        state: vec![
            ("run.metHelpfully".to_string(), "true".to_string(), None),
            ("run.tip".to_string(), "5".to_string(), None),
        ],
        ..Default::default()
    };
    let flags = MockSet {
        state: vec![("run.metHelpfully".to_string(), "false".to_string(), None)],
        ..Default::default()
    };
    let merged = merge(file, flags);
    let values: BTreeMap<_, _> = merged
        .state
        .iter()
        .map(|(p, v, _)| (p.clone(), v.clone()))
        .collect();
    assert_eq!(
        values.get("run.metHelpfully"),
        Some(&"false".to_string()),
        "flag wins over file, same path"
    );
    assert_eq!(
        values.get("run.tip"),
        Some(&"5".to_string()),
        "file-only path passes through"
    );
    assert_eq!(
        merged.state.len(),
        2,
        "the shadowed file entry for run.metHelpfully is dropped, not duplicated"
    );
}

#[test]
fn merge_events_compose_file_then_flags_in_order() {
    let file = MockSet {
        events: vec!["questActive".to_string()],
        ..Default::default()
    };
    let flags = MockSet {
        events: vec!["npcSpoke".to_string()],
        ..Default::default()
    };
    let merged = merge(file, flags);
    assert_eq!(
        merged.events,
        vec!["questActive".to_string(), "npcSpoke".to_string()]
    );
}

#[test]
fn merge_accepts_union_dedupes_and_preserves_file_then_flag_order() {
    let file = MockSet {
        accepts: vec!["a".into(), "b".into()],
        ..Default::default()
    };
    let flags = MockSet {
        accepts: vec!["b".into(), "c".into()],
        ..Default::default()
    };
    let merged = merge(file, flags);
    assert_eq!(
        merged.accepts,
        vec!["a".to_string(), "b".to_string(), "c".to_string()]
    );
}

/// End-to-end: a `--mock` file seeds a typo'd path, a `--state` flag corrects
/// it (flag wins), and validation is clean.
#[test]
fn end_to_end_yaml_file_plus_flag_state_win_validates_clean() {
    let yaml = "state:\n  run.metHelpfully: false\n";
    let file = parse_mock_yaml(yaml).expect("valid mock yaml");
    let flags = MockSet {
        state: vec![("run.metHelpfully".to_string(), "true".to_string(), None)],
        ..Default::default()
    };
    let merged = merge(file, flags);
    assert_eq!(merged.state.len(), 1);
    assert_eq!(merged.state[0].1, "true");

    let (folded, doc) = load("../../docs/examples/choice-persist.lute");
    assert!(validate(&merged, &folded, &doc).is_empty());
}

// ---------------------------------------------------------------------
// dsl 0.5.1 §1.1: reserved quest paths are seedable when the document
// references them.
// ---------------------------------------------------------------------

fn quest_state_reader_text() -> &'static str {
    "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n\
     <match subject=\"quest.foo.state\">\n\
     <when is=\"active\" test=\"quest.foo.objectives.bar.done\">\n@x: a\n</when>\n\
     <when is=\"complete | failed\">\n@x: b\n</when>\n\
     <otherwise>\n@x: c\n</otherwise>\n\
     </match>\n"
}

/// `--state quest.foo.state=complete` against a scene that reads
/// `quest.foo.state` (the match subject) validates clean — the document
/// REFERENCES the exact path (§1.1).
#[test]
fn reserved_quest_state_mock_admitted_when_document_references_it() {
    let (folded, doc) = folded_and_doc(
        quest_state_reader_text(),
        "quest-state-reader",
        Path::new("."),
    );
    let mocks = MockSet {
        state: vec![("quest.foo.state".to_string(), "complete".to_string(), None)],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert!(diags.is_empty(), "{diags:?}");
}

/// `--state quest.foo.objectives.bar.done=true` against the SAME document
/// (referenced via the `<when test=…>` guard, not just the match subject)
/// also validates clean.
#[test]
fn reserved_quest_objective_done_mock_admitted_when_document_references_it() {
    let (folded, doc) = folded_and_doc(
        quest_state_reader_text(),
        "quest-state-reader",
        Path::new("."),
    );
    let mocks = MockSet {
        state: vec![(
            "quest.foo.objectives.bar.done".to_string(),
            "true".to_string(),
            None,
        )],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert!(diags.is_empty(), "{diags:?}");
}

/// `--state quest.bar.state=complete` names a reserved path the document
/// does NOT reference (the document only reads `quest.foo.*`) -> STILL
/// `E-TRACE-MOCK-UNDECLARED` (§1.1: "you can only preview a read the
/// document actually makes").
#[test]
fn reserved_quest_path_mock_rejected_when_document_does_not_reference_it() {
    let (folded, doc) = folded_and_doc(
        quest_state_reader_text(),
        "quest-state-reader",
        Path::new("."),
    );
    let mocks = MockSet {
        state: vec![("quest.bar.state".to_string(), "complete".to_string(), None)],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_MOCK_UNDECLARED], "{diags:?}");
}

/// dsl 0.22.0 §3 (seven-days N2): a scene whose ONLY read of a quest is its
/// beat frontmatter `when:` admits a seed of that quest's state — trace
/// judges the beat `when`, so the seed can change what trace reports.
#[test]
fn reserved_quest_state_mock_admitted_when_only_the_beat_when_reads_it() {
    let (folded, doc) = folded_and_doc(
        "---\nkind: scene\nid: day4.missed\non: dayStart\n\
         when: \"quest.lighthouse.state == 'failed'\"\n---\n## Shot 1.\n@x: You never came.\n",
        "beat-when-reader",
        Path::new("."),
    );
    let seed = |quest: &str| MockSet {
        state: vec![(format!("quest.{quest}.state"), "failed".to_string(), None)],
        ..Default::default()
    };
    let diags = validate(&seed("lighthouse"), &folded, &doc);
    assert!(diags.is_empty(), "{diags:?}");
    // A quest nothing reads is still refused, and the message names `quests:`.
    let diags = validate(&seed("other"), &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_MOCK_UNDECLARED], "{diags:?}");
    assert!(diags[0].message.contains("quests:"), "{}", diags[0].message);
}

/// `--state quest.foo.state=paused` — a value outside the reserved
/// domain (`active|complete|failed|unset`) on a REFERENCED reserved path
/// -> a typed `E-TRACE-MOCK-TYPE`, never silently admitted (§1.1's own
/// text: "a malformed value ... is `E-TRACE-MOCK-*` as for any typed
/// mock").
#[test]
fn reserved_quest_state_mock_outside_domain_is_type_error() {
    let (folded, doc) = folded_and_doc(
        quest_state_reader_text(),
        "quest-state-reader",
        Path::new("."),
    );
    let mocks = MockSet {
        state: vec![("quest.foo.state".to_string(), "paused".to_string(), None)],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_MOCK_TYPE], "{diags:?}");
}

/// Same domain check for the objective `done` shape: only `true`/`false`
/// are legal, even on a referenced path.
#[test]
fn reserved_quest_objective_done_mock_outside_domain_is_type_error() {
    let (folded, doc) = folded_and_doc(
        quest_state_reader_text(),
        "quest-state-reader",
        Path::new("."),
    );
    let mocks = MockSet {
        state: vec![(
            "quest.foo.objectives.bar.done".to_string(),
            "yes".to_string(),
            None,
        )],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert_eq!(codes(&diags), vec![E_TRACE_MOCK_TYPE], "{diags:?}");
}

// ---------------------------------------------------------------------
// P1 regression: a document that DEFINES `<quest id>` synthesizes a
// `folded.env.state.decls` entry for that quest's OWN reserved paths too
// (`check_quest`) — the reference gate + reserved-domain check must apply
// to THOSE paths identically to a foreign quest's, never falling through
// to the synthesized decl's ordinary schema-type check.
// ---------------------------------------------------------------------

/// dsl 0.26.0 §7 (T3-5): a quest doc DEFINES `q` and reads `quest.q.state`
/// nowhere — a seed of its OWN quest is still admitted (the walk starts the
/// quest there), but only inside the reserved domain; a foreign quest the
/// document never reads stays `E-TRACE-MOCK-UNDECLARED`.
#[test]
fn own_quest_state_seed_admitted_in_its_reserved_domain() {
    let text = "---\nkind: quest\n---\n<quest id=\"q\" start=\"true\">\n\
                <objective id=\"o\" done=\"true\"/>\n\
                </quest>\n";
    let (folded, doc) = folded_and_doc(text, "local-quest-unreferenced", Path::new("."));
    let seed = |path: &str, lit: &str| MockSet {
        state: vec![(path.to_string(), lit.to_string(), None)],
        ..Default::default()
    };
    assert!(validate(&seed("quest.q.state", "complete"), &folded, &doc).is_empty());
    assert_eq!(
        codes(&validate(&seed("quest.q.state", "done"), &folded, &doc)),
        vec![E_TRACE_MOCK_TYPE]
    );
    assert_eq!(
        codes(&validate(
            &seed("quest.other.state", "complete"),
            &folded,
            &doc
        )),
        vec![E_TRACE_MOCK_UNDECLARED]
    );
}

/// A quest doc DEFINES `q` and references `quest.q.state` (a `<match>`
/// inside an `<on>` handler) — `--state quest.q.state=unset` must be
/// ADMITTED, even though the synthesized schema enum for a LOCAL quest's
/// `state` is `[active, complete, failed]` (no `unset` member, no
/// `default:` — `type_accepts` against it would reject `unset`). §1.1
/// explicitly admits `unset` as a reserved-domain member regardless of
/// the synthesized schema shape.
#[test]
fn local_quest_state_mock_unset_admitted_when_document_references_it() {
    let text = "---\nkind: quest\nstate:\n  run.d: { type: bool, default: false }\n---\n\
                <quest id=\"q\">\n<objective id=\"o\" done=\"run.d\"/>\n\
                <on event=\"questComplete\">\n<match subject=\"quest.q.state\">\n\
                <when is=\"complete\">\n@x: done\n</when>\n<otherwise>\n@x: -\n</otherwise>\n\
                </match>\n</on>\n</quest>\n";
    let (folded, doc) = folded_and_doc(text, "local-quest-referenced", Path::new("."));
    let mocks = MockSet {
        state: vec![("quest.q.state".to_string(), "unset".to_string(), None)],
        ..Default::default()
    };
    let diags = validate(&mocks, &folded, &doc);
    assert!(diags.is_empty(), "{diags:?}");
}

// ── 0.10.0 §8 / D-AC: the mock's subject key ───────────────────────────

/// The subject is `file:`, the same spelling and the same base rule
/// `*.test.yaml` has carried since 0.4.0 — not a second one.
#[test]
fn mock_subject_reads_the_file_key() {
    let text = "file: ../scenes/cryobank.lute\nstate:\n  run.shedPressure: 1\n";
    assert_eq!(
        lute_trace::mock_subject(text).unwrap(),
        Some("../scenes/cryobank.lute".to_string())
    );
}

/// Absent is `Ok(None)`, not an error: `lute trace <doc> --mock m.yaml`
/// supplies the subject on the command line, and required-ness belongs to
/// whole-project `check`'s pass over `mocks/*.yaml`, not to the grammar.
#[test]
fn mock_subject_is_absent_not_an_error() {
    assert_eq!(
        lute_trace::mock_subject("choose:\n  path: left\n").unwrap(),
        None
    );
}

/// A `file:` that is present but not a string is a malformed mock.
#[test]
fn mock_subject_must_be_a_string() {
    let d = lute_trace::mock_subject("file: [a, b]\n").unwrap_err();
    assert_eq!(d.code, lute_trace::E_TRACE_MOCK_PARSE);
}

/// The grammar stays OPEN, so `file:` does not disturb the four surfaces
/// `parse_mock_yaml` already reads.
#[test]
fn file_key_does_not_disturb_the_other_surfaces() {
    let m = lute_trace::parse_mock_yaml("file: x.lute\nchoose:\n  path: left\n").unwrap();
    assert_eq!(
        m.choose.get("path").map(std::vec::Vec::as_slice),
        Some(&["left".to_string()][..])
    );
}

// ---------------------------------------------------------------------
// The mock grammar's CLOSED top-level key set (0.10.0 §8, #2(a)/D-B).
// T3.10: a mock spelling `selections:` where the grammar says `choose:` was
// dropped in silence, so `lute trace` auto-picked the arm the file excluded
// and exited 0.
// ---------------------------------------------------------------------

#[test]
fn parse_mock_yaml_refuses_an_unknown_top_level_key() {
    let err = parse_mock_yaml("file: x.lute\nselections:\n  whoWakes: wakeNobody\n").unwrap_err();
    assert_eq!(err.code, "E-TRACE-MOCK-PARSE", "{err:?}");
    assert!(err.message.contains("`selections`"), "{}", err.message);
    // The legal set is recited, as `E-TEST-KEY`'s does — an author who
    // mis-keyed one surface can see every surface there is.
    for key in lute_trace::MOCK_TOP_KEYS {
        assert!(
            err.message.contains(key),
            "{key} missing from: {}",
            err.message
        );
    }
}

#[test]
fn parse_mock_yaml_offers_the_nearest_legal_key() {
    let err = parse_mock_yaml("chooses:\n  h: a\n").unwrap_err();
    assert!(
        err.message.contains("did you mean `choose`"),
        "{}",
        err.message
    );
}

/// The gate must not be a blanket refusal: EVERY key the mock family
/// declares legal still parses, with its surface intact. Without this a
/// `MOCK_TOP_KEYS` that had lost a key would still pass the test above.
#[test]
fn every_legal_mock_key_still_parses() {
    let yaml = "file: x.lute\nstate:\n  run.a: 1\nfacts:\n  - \"f(a)\"\n\
                choose:\n  h: a\nevents:\n  - e\naccepts:\n  - q\n";
    let m = parse_mock_yaml(yaml).expect("every legal key parses");
    assert_eq!(m.state.len(), 1);
    assert_eq!(m.facts, vec!["f(a)".to_string()]);
    assert_eq!(
        m.choose.get("h").map(std::vec::Vec::as_slice),
        Some(&["a".to_string()][..])
    );
    assert_eq!(m.events, vec!["e".to_string()]);
    assert_eq!(m.accepts, vec!["q".to_string()]);
}

/// dsl 0.22.0 §3: `quests:` / `entriesRead:` are save-history seeds, carried
/// as the reserved state seeds they spell — so they get the reserved-path
/// admission rule (the document must reference the path) and domain for free.
#[test]
fn quests_and_entries_read_seed_their_reserved_paths() {
    let m =
        parse_mock_yaml("quests:\n  foo: complete\nentriesRead:\n  run: [ember]\n  user: [ash]\n")
            .expect("valid seeds");
    let seeds: Vec<(&str, &str)> = m
        .state
        .iter()
        .map(|(p, v, _)| (p.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        seeds,
        [
            ("quest.foo.state", "complete"),
            ("entry.ember.read", "true"),
            // Read this run is read ever, as a `lute play` save seeds it.
            ("entry.ember.everRead", "true"),
            ("entry.ash.everRead", "true"),
        ]
    );

    let (folded, doc) = folded_and_doc(
        quest_state_reader_text(),
        "quest-state-reader",
        Path::new("."),
    );
    let ok = parse_mock_yaml("quests:\n  foo: complete\n").unwrap();
    assert!(validate(&ok, &folded, &doc).is_empty());
    // A quest this document never reads is a typo as far as this walk can
    // tell — the same refusal a `state: quest.bar.state` mock gets.
    let stray = parse_mock_yaml("quests:\n  bar: complete\n").unwrap();
    assert_eq!(
        codes(&validate(&stray, &folded, &doc)),
        vec![E_TRACE_MOCK_UNDECLARED]
    );
}

#[test]
fn malformed_history_seeds_are_parse_errors() {
    for yaml in [
        "quests:\n  foo: done\n",
        "quests: [foo]\n",
        "entriesRead:\n  save: [a]\n",
        "entriesRead: [a]\n",
    ] {
        let err = parse_mock_yaml(yaml).unwrap_err();
        assert_eq!(err.code, "E-TRACE-MOCK-PARSE", "{yaml}: {err:?}");
    }
}

/// The one key the two families do NOT share. `expect:` in a `mocks/*.yaml`
/// is meaningless — nothing runs it — so the closed mock grammar rejects it,
/// while `lute test`'s open read (which then applies its OWN closed set,
/// `TEST_TOP_KEYS`) accepts it.
#[test]
fn expect_is_a_test_key_and_not_a_mock_key() {
    let err = parse_mock_yaml("file: x.lute\nexpect:\n  exit: complete\n").unwrap_err();
    assert_eq!(err.code, "E-TRACE-MOCK-PARSE", "{err:?}");
    assert!(err.message.contains("`expect`"), "{}", err.message);
    lute_trace::parse_mock_surfaces("file: x.lute\nexpect:\n  exit: complete\n")
        .expect("`lute test` reads the same document through the OPEN parser");
}

/// The open parser is open: it is the `*.test.yaml` path and must not
/// duplicate `E-TEST-KEY`'s job at a different exit code.
#[test]
fn parse_mock_surfaces_keeps_the_grammar_open() {
    let m =
        lute_trace::parse_mock_surfaces("selections:\n  h: a\nchoose:\n  g: b\n").expect("open");
    assert!(m.choose.contains_key("g"));
    assert!(!m.choose.contains_key("h"));
}

/// 0.49.1: `parse_bridges`' typed refusal renders the 0.49.0 reason text.
#[test]
fn parse_bridges_error_text_is_the_0_49_0_message() {
    let text = |yaml: &str| {
        lute_trace::parse_bridges(&yaml_serde::from_str(yaml).unwrap())
            .unwrap_err()
            .to_string()
    };
    let shape = "`bridges:` must be a mapping of plugin directive tag -> a list of answers, each \
                 a mapping of bridge result field -> literal";
    assert_eq!(text("[a]"), shape);
    assert_eq!(text("{check: 1}"), shape);
    assert_eq!(
        text("{check: [{passed: true}, 2]}"),
        "`bridges.check` answer 2 must be a mapping of bridge result field -> literal, e.g. \
         `{ passed: true }`"
    );
    assert_eq!(
        text("{check: [{passed: [1]}]}"),
        "`bridges.check` answer 1 must map field names to scalar literals (bool/number/string)"
    );
}
