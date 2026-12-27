//! One `*.test.yaml`: its document traced and its expectations judged.

use super::DiscoveryNote;
use super::eligibility::{
    IMPLICIT_ELIGIBLE, eligibility_alone, eligibility_asserted, ineligible_notes, ineligible_why,
    names_presented, presented_eligibility,
};
use super::quest_outcomes::{
    ForeignQuestStart, final_quests, reserved_quest_default, seeded_quest,
};
use super::shared::Shared;
use super::yaml_spelling::{yaml_key_spelling, yaml_scalar_text};
use crate::envelope::CliError;
use crate::play::Stop;
use crate::testcmd::{
    BTreeSet, CoverageAccum, ExpectResult, Path, QUEST_STATES, StderrLine, TEST_EXPECT_KEYS,
    TestResult, TraceExit, accumulate_coverage, closed_key_violations, display_path,
    fold_parent_dirs, nearest_manifest_dir, parse_mock_surfaces, stderr_line,
    trace_beat_with_check, trace_entries_with_check, trace_with_check,
};
use lute_load::build_input_with;

/// The `subject` of the `exit` expectation every test carries implicitly
/// when it declares none: an incomplete trace fails (T1-13).
pub(crate) const IMPLICIT_EXIT: &str = "implicit";

/// The refusal of a test file that is not one: `message`, as plain text.
fn invalid_test(test_file: &Path, message: &str) -> Stop {
    Stop::Refused(CliError::input(
        test_file,
        lute_core_span::plain_message(message),
    ))
}

/// Trace one test file and evaluate its expectations. `Err` stops the whole
/// run: an unreadable file or a malformed test yaml is a refusal, a project
/// that does not resolve a failed run. `Ok` is a decided pass/fail verdict —
/// including a refused trace, which is a test FAILURE (semantic). When `cov`
/// is `Some`, the produced report is folded into it.
///
/// The traced document resolves against its nearest project (module docs). A
/// project-resolution `E-` diagnostic (`resolve_error`) is therefore a
/// build-failing error here too, never folded into a per-test `TestResult`
/// where a caller filtering on `passed` could mistake a broken manifest for a
/// failing assertion.
pub(crate) fn run_one_test(
    test_file: &Path,
    build: &crate::play::Build,
    no_derive: bool,
    note: DiscoveryNote,
    shared: &Shared,
    cov: Option<&mut CoverageAccum>,
) -> Result<TestResult, Stop> {
    let providers = build.providers;
    let text = match std::fs::read_to_string(test_file) {
        Ok(t) => t,
        Err(e) => {
            let kind = e.kind();
            let e = lute_manifest::io_reason(&e);
            let message = format!("lute: cannot read {}: {e}", test_file.display());
            return Err(Stop::Refused(CliError::io(
                test_file,
                kind,
                lute_core_span::plain_message(&message),
            )));
        }
    };

    // The mock surfaces reuse `lute trace --mock`'s EXACT parser, in its
    // OPEN form: this family's legal set adds [`HARNESS_KEYS`], and a key
    // violation here is a per-test failure (exit 1, below) rather than the
    // mock family's parse error (exit 2). `parse_mock_surfaces` therefore
    // skips the closed-key gate and `closed_key_violations` supplies it.
    let mut mocks = match parse_mock_surfaces(&text) {
        Ok(m) => m,
        Err(d) => {
            let message = format!("lute: {}: [{}] {}", test_file.display(), d.code, d.text());
            return Err(invalid_test(test_file, &message));
        }
    };
    // `--no-derive` wins over the test's own `derive:` key (dsl 0.22.0 §6).
    if no_derive {
        mocks.derive = Some(false);
    }

    // Parse `file:` and `expect:` from the same document as a YAML value,
    // mirroring `parse_mock_yaml`'s hand-rolled navigation (no serde derive
    // dependency added to this crate).
    let top: yaml_serde::Value = match yaml_serde::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            let message = format!("lute: {}: malformed test yaml: {e}", test_file.display());
            return Err(invalid_test(test_file, &message));
        }
    };
    let Some(map) = top.as_mapping() else {
        let message = format!(
            "lute: {}: a test file must be a YAML mapping with a `file:` key",
            test_file.display()
        );
        return Err(invalid_test(test_file, &message));
    };

    // #2(a) / D-B: the key set is closed at BOTH levels. A violation is a
    // per-test FAILURE (exit 1), not an I/O error (exit 2) — every offending
    // file must be named in one run, and the suite must keep going. T9.8's
    // acceptance test asks for exit 1 by name.
    let key_violations = closed_key_violations(map, &text, test_file);
    if !key_violations.is_empty() {
        // The document the test names, when `file:` says, as a run of it would.
        let lute_display = match lute_trace::mock_subject(&text) {
            Ok(Some(rel)) => {
                let base = test_file.parent().unwrap_or_else(|| Path::new("."));
                fold_parent_dirs(&base.join(rel)).display().to_string()
            }
            _ => String::new(),
        };
        return Ok(TestResult::refused(
            test_file,
            lute_display,
            "invalid",
            key_violations,
        ));
    }
    // 0.27 prerelease OT-F-3: every string `expect.state` value and where it
    // was written — member-checked once the document's schema is folded.
    let expect_state: Vec<(String, String, String)> = map
        .get("expect")
        .and_then(|e| e.get("state"))
        .and_then(|v| v.as_mapping())
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            use lute_trace::YamlStep::{Key, Value};
            let (path, want) = (k.as_str()?, v.as_str()?);
            let at = lute_trace::yaml_span(&text, &[Key("expect"), Key("state"), Key(path), Value])
                .map_or_else(
                    || test_file.display().to_string(),
                    |s| format!("{}:{}:{}", test_file.display(), s.line, s.column),
                );
            Some((lute_trace::state_key(path), want.to_string(), at))
        })
        .collect();
    let rel = match lute_trace::mock_subject(&text) {
        Ok(Some(s)) => s,
        Ok(None) => {
            let message = format!(
                "lute: {}: missing required `file:` (path to the `.lute` under test)",
                test_file.display()
            );
            return Err(invalid_test(test_file, &message));
        }
        Err(d) => {
            let message = format!("lute: {}: [{}] {}", test_file.display(), d.code, d.text());
            return Err(invalid_test(test_file, &message));
        }
    };
    // dsl 0.22.0 §5: `entry: <id>` / `entries: [ids]` — the lore entries to
    // present, in order. 0.23.1: `beat: <id>` — one bundle `<beat>` (local
    // or canonical `<document id>.<beat id>`), as `lute trace --beat`.
    let entries: Vec<String> = match (map.get("entry"), map.get("entries")) {
        (None, None) => Vec::new(),
        (Some(yaml_serde::Value::String(id)), None) => vec![id.clone()],
        (None, Some(yaml_serde::Value::Sequence(ids)))
            if ids.iter().all(yaml_serde::Value::is_string) =>
        {
            ids.iter()
                .filter_map(|i| i.as_str().map(str::to_string))
                .collect()
        }
        (Some(_), Some(_)) => {
            let message = format!(
                "lute: {}: name the entries to present with ONE of `entry: <id>` or \
                 `entries: [ids]`, not both",
                test_file.display()
            );
            return Err(invalid_test(test_file, &message));
        }
        _ => {
            let message = format!(
                "lute: {}: `entry:` must be one entry id and `entries:` a list of entry ids",
                test_file.display()
            );
            return Err(invalid_test(test_file, &message));
        }
    };
    let beat: Option<String> = match map.get("beat") {
        None => None,
        Some(yaml_serde::Value::String(id)) if !id.trim().is_empty() => Some(id.clone()),
        Some(_) => {
            let message = format!(
                "lute: {}: `beat:` must be one bundle beat id (`<beat id>` or \
                 `<document id>.<beat id>`)",
                test_file.display()
            );
            return Err(invalid_test(test_file, &message));
        }
    };
    if beat.is_some() && !entries.is_empty() {
        let message = format!(
            "lute: {}: a test presents ONE of `beat:` or `entry:` / `entries:`, not both",
            test_file.display()
        );
        return Err(invalid_test(test_file, &message));
    }

    let base = test_file.parent().unwrap_or_else(|| Path::new("."));
    let lute_path = base.join(&rel);
    // Shown folded (`tests/spine/../../lore/a.lute` → `lore/a.lute`), so a
    // report names one document one way wherever the test sits (ML-F9).
    let lute_display = fold_parent_dirs(&lute_path).display().to_string();

    // One test naming a document that no longer exists is that test's
    // failure, never the whole suite's abort.
    /// A test whose `file:` names no document (0.23.1).
    const E_TEST_FILE: &str = "E-TEST-FILE";
    /// A transcript needle naming what no presented line can carry (0.27).
    const E_TEST_NEEDLE: &str = "E-TEST-NEEDLE";
    if !lute_path.is_file() {
        // `file:` is relative to the test file: name the `../` spelling
        // when the path resolves from a directory above it.
        let hint = base
            .ancestors()
            .skip(1)
            .take(4)
            .enumerate()
            .find(|(_, dir)| dir.join(&rel).is_file())
            .map_or_default(|(up, _)| {
                format!(
                    " — `file:` is relative to the test file; did you mean `{}{rel}`?",
                    "../".repeat(up + 1)
                )
            });
        return Ok(TestResult::refused(
            test_file,
            lute_display.clone(),
            "invalid",
            vec![format!(
                "error [{E_TEST_FILE}] `file: {rel}` names no document ({lute_display} does not \
                 exist){hint}"
            )],
        ));
    }

    // 0.23.1: like `lute check <file>` and like the plays of this run, a
    // scenario test resolves its document against the nearest
    // `lute.project.yaml` — announced once per project root, unless
    // `--project` was given (0.52.0 §8.4).
    let discovered = nearest_manifest_dir(&lute_path);
    if let Some(root) = discovered
        .as_ref()
        .filter(|_| note == DiscoveryNote::Announce)
    {
        let shown = crate::cwd_relative(&root.display().to_string());
        stderr_line(StderrLine::Note(
            root.clone(),
            format!(
                "lute: note: scenario tests use project {} (nearest lute.project.yaml); pass \
                 --project to choose another",
                if shown.is_empty() {
                    "."
                } else {
                    shown.as_str()
                }
            ),
        ));
    }
    let resolve_with = discovered.as_deref();
    if let Some(root) = resolve_with
        && let Some(faults) = shared
            .schema_faults(root)
            .filter(|faults| !faults.is_empty())
    {
        return Ok(TestResult::refused(
            test_file,
            display_path(root),
            "invalid",
            faults,
        ));
    }

    let model_doc = resolve_with.and_then(|_| shared.document(&lute_path));
    let standalone = if model_doc.is_none() {
        if resolve_with.is_some() {
            eprintln!(
                "lute: project model has no document {}",
                lute_path.display()
            );
            return Err(Stop::Failed);
        }
        let built = build_input_with(
            &shared.standalone,
            &lute_path,
            providers,
            None,
            build.permission_profile,
        )
        .map_err(|e| Stop::Refused(e.into()))?;
        crate::project::note_project_diags(&built);
        Some(built)
    } else {
        None
    };
    let mut standalone_doc = None;
    let mut standalone_folded = None;
    if let Some(built) = standalone.as_ref() {
        let (mut doc, _) = lute_syntax::parse(&built.input.text);
        let _ = lute_check::desugar_document(&mut doc, &built.input);
        let (folded, _, _) = lute_check::fold_env(&doc, &built.input);
        standalone_doc = Some(doc);
        standalone_folded = Some(folded);
    }
    let (input, doc, folded, meta, resolve_error) = match model_doc {
        Some(document) => (
            &document.input,
            &document.doc,
            &document.folded,
            &document.folded.typed,
            document.resolve_error,
        ),
        None => {
            let built = standalone.as_ref().expect("standalone input is present");
            (
                &built.input,
                standalone_doc
                    .as_ref()
                    .expect("standalone document is present"),
                standalone_folded
                    .as_ref()
                    .expect("standalone fold is present"),
                &standalone_folded
                    .as_ref()
                    .expect("standalone fold is present")
                    .typed,
                built.resolve_error,
            )
        }
    };
    if let Some(document) = model_doc {
        for diag in &document.resolve_diags {
            eprintln!(
                "lute: [{}] {}",
                diag.code,
                lute_core_span::plain_message(&diag.message)
            );
        }
    }
    // plugin 0.0.2 §2: an `E-` capability-resolution diagnostic (bad plugin
    // option, missing active plugin, bad identity template) is a build-failing
    // error; it printed above, and it MUST gate here or it would pass silently.
    if resolve_error {
        return Err(Stop::Failed);
    }

    // 0.27 prerelease OT-F-2 / OT N-2: a needle speaker or attribute no
    // presented line can carry makes `transcriptContains` a sure miss and
    // `transcriptLacks` a vacuous pass — refused like a misspelt key, before
    // anything is walked, located at the needle.
    let item_at = |key: &str, i: usize| {
        use lute_trace::YamlStep::{Item, Key};
        lute_trace::yaml_span(&text, &[Key("expect"), Key(key), Item(i)]).map_or_else(
            || test_file.display().to_string(),
            |s| format!("{}:{}:{}", test_file.display(), s.line, s.column),
        )
    };
    let expect_items = |key: &'static str| {
        map.get("expect")
            .and_then(|e| e.get(key))
            .and_then(|v| v.as_sequence())
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(move |(i, v)| Some((key, i, v.as_str()?)))
    };
    let needles = lute_trace::exec::record::needle_vocab(input, meta);
    let needle_problems: Vec<String> = expect_items("transcriptContains")
        .chain(expect_items("transcriptLacks"))
        .filter_map(|(key, i, n)| {
            let why = lute_trace::exec::record::needle_problem(n, &needles)?;
            Some(format!(
                "{}: error [{E_TEST_NEEDLE}] `expect.{key}` {why}",
                item_at(key, i)
            ))
        })
        .collect();
    if !needle_problems.is_empty() {
        return Ok(TestResult::refused(
            test_file,
            lute_display,
            "invalid",
            needle_problems,
        ));
    }

    // 0.27 prerelease OT N-2: an `expect.facts` / `expect.notFacts` atom
    // naming an undeclared relation, the wrong arity or a foreign argument
    // names no fact that can hold — a `notFacts` one would pass vacuously.
    // Refused as a seed `facts:` entry is ([`lute_check::check_atom`], a
    // derived relation included), located at the atom.
    let expect_atoms: Vec<(&str, usize, &str)> = expect_items("facts")
        .chain(expect_items("notFacts"))
        .collect();
    if !expect_atoms.is_empty() {
        let problems: Vec<String> = expect_atoms
            .iter()
            .flat_map(|&(key, i, atom)| {
                let whys: Vec<String> = match lute_manifest::fact::parse_fact(
                    &crate::play_expect::canonical_atom(atom),
                ) {
                    Err(_) => Vec::new(),
                    Ok(pattern) => lute_check::check_atom(
                        &folded.env.rel_vocab,
                        &folded.env.domains,
                        &pattern.relation,
                        &pattern.args,
                        false,
                        lute_core_span::Span {
                            byte_start: 0,
                            byte_end: 0,
                            line: 0,
                            column: 0,
                            utf16_range: (0, 0),
                        },
                    )
                    .into_iter()
                    .map(|d| d.message)
                    .collect(),
                };
                whys.into_iter().map(move |why| {
                    format!(
                        "{}: error [{}] `expect.{key}` entry `{atom}` names no fact that can \
                         hold: {why}",
                        item_at(key, i),
                        lute_trace::E_TRACE_MOCK_FACT
                    )
                })
            })
            .collect();
        if !problems.is_empty() {
            return Ok(TestResult::refused(
                test_file,
                lute_display,
                "invalid",
                problems,
            ));
        }
    }

    // 0.27 prerelease OT-F-3: an `expect.state` value outside its path's
    // closed domain (`{ domain: K }` / `{ entity: K }`, an inline enum) can
    // never hold — refused like a seed outside it, with the members and the
    // nearest one, not reported as a miss. `unset` is the spelling of "no
    // value" (an implicit choice slot, a quest), never a typo.
    if !expect_state.is_empty() {
        let problems: Vec<String> = expect_state
            .iter()
            .filter(|(_, want, _)| want != "unset")
            .filter_map(|(path, want, at)| {
                let why = lute_trace::mock::state_member_problem(&folded.env.state, path, want)?;
                Some(format!(
                    "{at}: error [E-TRACE-MOCK-TYPE] `expect.state.{path}: {want}` can never \
                     hold: {why}"
                ))
            })
            .collect();
        if !problems.is_empty() {
            return Ok(TestResult::refused(
                test_file,
                lute_display,
                "invalid",
                problems,
            ));
        }
    }

    // `expect.eligible`, a map key naming an entry by its `<document
    // id>.<entry id>` alias resolved to the entry id (dsl 0.26.0 §7, T3-10).
    let eligible_want: Option<yaml_serde::Value> = map
        .get("expect")
        .and_then(|e| e.get("eligible"))
        .map(|want| match want {
            yaml_serde::Value::Mapping(m) => {
                let doc_id = yaml_serde::from_str::<yaml_serde::Value>(&doc.meta.raw_yaml)
                    .ok()
                    .and_then(|v: yaml_serde::Value| {
                        v.get("id")
                            .and_then(yaml_serde::Value::as_str)
                            .map(str::to_string)
                    });
                yaml_serde::Value::Mapping(
                    m.iter()
                        .map(|(k, v)| {
                            let k = match k.as_str() {
                                Some(id) => yaml_serde::Value::String(
                                    lute_trace::entry_local_id(doc, doc_id.as_deref(), id)
                                        .to_string(),
                                ),
                                None => k.clone(),
                            };
                            (k, v.clone())
                        })
                        .collect(),
                )
            }
            other => other.clone(),
        });
    // A map-form `expect.eligible` judges every entry / bundle beat of the
    // file it names under the test's mocks, presented or not (dsl 0.24.0,
    // T3-5) — so a lore test may carry it alone, presenting nothing.
    let judges_eligibility_by_id = eligible_want
        .as_ref()
        .is_some_and(yaml_serde::Value::is_mapping);
    let mut lore_lookup_only = false;
    // dsl 0.26.0 §7 (T1-7): a test asserting `eligible:` judges the
    // presentation, not a walk the engine would never make — an entry,
    // bundle beat or scene whose `when` is false under the mocks is shown on
    // its head and its body is not walked (no bridge answer it would need).
    mocks.gate_eligibility = eligible_want.is_some();

    // T1-13: a lore document is looked up, not played — `lute trace` refuses
    // one without `--entry`/`--beat`, and a test naming it without `entry:`
    // / `entries:` / `beat:` would walk nothing and PASS `end: complete`.
    // Say so instead of asserting against nothing — unless it judges the
    // entries by id (map-form `eligible:`) or the seeded world (`facts:` /
    // `notFacts:`), which presenting nothing answers.
    let judges_world = map
        .get("expect")
        .is_some_and(|e| e.get("facts").is_some() || e.get("notFacts").is_some());
    if entries.is_empty() && beat.is_none() {
        if folded.doc_kind == lute_check::DocKind::Lore
            && (judges_eligibility_by_id || judges_world)
        {
            lore_lookup_only = true;
        } else if folded.doc_kind == lute_check::DocKind::Lore {
            let ids: Vec<&str> = doc.entries.iter().map(|e| e.id.as_str()).collect();
            let beats: Vec<&str> = doc.beats.iter().map(|b| b.id.as_str()).collect();
            return Ok(TestResult::refused(
                test_file,
                lute_display,
                "invalid",
                vec![format!(
                    "error [E-TEST-LORE] `file: {rel}` is a lore document — a lore document is \
                     looked up, not played, so there is no walk to assert against until the \
                     test names what to present: `entry: <id>` or `entries: [ids]` (declared: \
                     {}), or `beat: <id>` (declared: {}), or judges them with `expect: \
                     {{ eligible: {{ <id>: true|false }} }}` or the seeded world with `expect: \
                     {{ facts: [...] }}`",
                    if ids.is_empty() {
                        "none".to_string()
                    } else {
                        ids.join(", ")
                    },
                    if beats.is_empty() {
                        "none".to_string()
                    } else {
                        beats.join(", ")
                    }
                )],
            ));
        }
    }

    // T1-14: mocked facts are judged against the project's producers.
    let project_asserts = if mocks.facts.is_empty() {
        None
    } else {
        shared.for_document(&lute_path)
    };
    // dsl 0.26.0 §7 (T3-5), round-5 T3-24: an `accepts:`, a `quests:` seed or
    // an `expect.quests` naming a quest this document does not declare
    // resolves against every quest of the project.
    let expected_quests: Vec<&str> = map
        .get("expect")
        .and_then(|v| v.get("quests"))
        .and_then(|v| v.as_mapping())
        .map_or_default(|m| m.keys().filter_map(|k| k.as_str()).collect());
    let named_quests: Vec<&str> = mocks
        .accepts
        .iter()
        .map(String::as_str)
        .chain(mocks.state.iter().filter_map(|(p, _, _)| seeded_quest(p)))
        .chain(expected_quests.iter().copied())
        .collect();
    if !named_quests.is_empty() {
        let foreign = named_quests
            .iter()
            .any(|id| !doc.quests.iter().any(|q| q.id == *id));
        if foreign {
            mocks.project_quests = resolve_with.and_then(|root| shared.project_quests(root));
        }
    }
    // What a quest another document declares starts the walk as (T3-24).
    let foreign_start = ForeignQuestStart {
        project: mocks.project_quests.clone(),
        seeds: mocks
            .state
            .iter()
            .filter_map(|(p, v, _)| seeded_quest(p).map(|id| (id.to_string(), v.clone())))
            .collect(),
        accepted: mocks.accepts.clone(),
    };
    // One envelope: the document is gated on its project's verdict (what
    // `lute trace --project` and `lute play` gate on), else the standalone
    // check. An unpresented entry / beat is judged under the same mocks and
    // verdict (T3-5).
    let mut checked = match resolve_with.and_then(|root| shared.gate(root, &lute_path)) {
        Some(check) => check,
        None => model_doc.map_or_else(|| lute_check::check(input), |d| d.analysis_check().clone()),
    };
    // `--deny` / `--deny-warnings` promote the check verdict this test
    // consults: a denied warning refuses the trace, failing the test
    // (0.48.0 §2.2). `lute test` carries no project levels (0.50.0 §6.2).
    if build.policy.any_promoted(&lute_path, &checked.diagnostics) {
        checked.ok = false;
    }
    let eligibility_mocks = judges_eligibility_by_id.then(|| (mocks.clone(), checked.clone()));
    let (report, exit) = if let Some(beat) = &beat {
        trace_beat_with_check(input, checked, mocks, beat, project_asserts.as_ref())
    } else if lore_lookup_only {
        trace_entries_with_check(input, checked, mocks, &[], project_asserts.as_ref())
    } else if entries.is_empty() {
        trace_with_check(input, checked, mocks, project_asserts.as_ref())
    } else {
        let ids: Vec<&str> = entries.iter().map(String::as_str).collect();
        trace_entries_with_check(input, checked, mocks, &ids, project_asserts.as_ref())
    };

    // A refused trace (document check errors or invalid mocks) cannot be
    // asserted against — mark the whole test failed and print every
    // diagnostic the refusal is holding. The harness used to inspect these
    // codes only to choose between two canned strings and then drop the
    // vector, so a stale `choose:` id, a stale branch id and a stale
    // `state:` path were indistinguishable (#25, T9.11).
    if let TraceExit::Refused(diags) = &exit {
        // A `bridges:` answer's diagnostic is anchored in THIS file's text
        // (dsl 0.24.0 §5), every other one in the traced document.
        let test_display = test_file.display().to_string();
        let lines: Vec<String> = diags
            .iter()
            .map(|d| {
                // A diagnostic with no place in the document is about the
                // test's own input (every mock here comes from this file):
                // a refused raise at its `occasions:`, anything else at the
                // file, never at a made-up `:0:0` of the document.
                let at = if d.provenance.as_deref() == Some(lute_trace::MOCK_TEXT) {
                    format!("{test_display}:{}:{}", d.span.line, d.span.column)
                } else if d.span.line > 0 {
                    format!("{lute_display}:{}:{}", d.span.line, d.span.column)
                } else {
                    let key = (d.code == lute_manifest::semantics::gates::E_OCCASION_GATE)
                        .then_some("occasions");
                    match key
                        .and_then(|k| lute_trace::yaml_span(&text, &[lute_trace::YamlStep::Key(k)]))
                    {
                        Some(s) => format!("{test_display}:{}:{}", s.line, s.column),
                        None => test_display.clone(),
                    }
                };
                let severity = crate::output::severity_str(d.severity);
                format!(
                    "{at}: {severity} [{}] {}",
                    d.code,
                    yaml_key_spelling(&d.text())
                )
            })
            .collect();
        return Ok(TestResult::refused(
            test_file,
            lute_display,
            "refused",
            lines,
        ));
    }

    let exit_str = match exit {
        TraceExit::Complete => "complete",
        TraceExit::Incomplete => "incomplete",
        TraceExit::Refused(_) => unreachable!("handled above"),
    };
    // How the walk ended: `terminal` when it completed with the project's
    // `terminal:` holding.
    let ended = match exit_str {
        "complete" if report.terminal == Some(true) => "terminal",
        e => e,
    };

    if let Some(cov) = cov {
        accumulate_coverage(cov, &report);
    }

    // §4.4's auto-pick is legal and deliberate, but it was silent — and
    // silence is what let a dropped selection green a test against the arm
    // the file excluded (#2(d), T9.8).
    let autopicked: Vec<String> = report
        .decisions
        .iter()
        .filter(|d| d.auto && matches!(d.construct.as_str(), "branch" | "hub"))
        .map(|d| format!("{} -> {}", d.id, d.outcome))
        .collect();

    let expect = map.get("expect").and_then(|v| v.as_mapping());
    let mut expectations = Vec::new();

    if let Some(expect) = expect {
        // end: complete | terminal | incomplete | error — how the walk
        // ended.
        if let Some(want) = expect.get("end").and_then(|v| v.as_str()) {
            expectations.push(ExpectResult {
                not_raised: None,
                why: None,
                kind: "end",
                subject: String::new(),
                expected: want.to_string(),
                actual: Some(ended.to_string()),
                passed: want == ended,
            });
        }

        // transcriptContains / transcriptLacks: [substrings] — against the
        // presented content lines in the one canonical transcript form
        // (`lute_trace::exec::said_line`, dsl 0.24.0 T1-2), the form `lute
        // play` matches too; never the trace's human rendering (headers,
        // decisions, staging). A needle's attribute block binds the line it
        // lands on (0.27, T1-11).
        let transcript = if expect.contains_key("transcriptContains")
            || expect.contains_key("transcriptLacks")
        {
            report.said()
        } else {
            String::new()
        };
        for (kind, want_present) in [("transcriptContains", true), ("transcriptLacks", false)] {
            let Some(list) = expect.get(kind).and_then(|v| v.as_sequence()) else {
                continue;
            };
            for sub in list.iter().filter_map(|i| i.as_str()) {
                // A scene walk is one step.
                let miss = lute_trace::exec::record::judge(&transcript, &[], sub, want_present);
                expectations.push(ExpectResult {
                    not_raised: None,
                    why: None,
                    kind,
                    subject: String::new(),
                    expected: sub.to_string(),
                    passed: miss.is_none(),
                    actual: Some(miss.unwrap_or_else(|| {
                        if want_present { "present" } else { "absent" }.to_string()
                    })),
                });
            }
        }

        // options: { <choice id>: [option ids] } (dsl 0.22.0 §5) — the
        // options the walk actually offered at that branch/hub, as a set:
        // every presentation's eligible choices, unioned (a hub is offered
        // once per visit). `None` when the walk never presented it.
        if let Some(options) = expect.get("options").and_then(|v| v.as_mapping()) {
            for (k, v) in options {
                let Some(id) = k.as_str() else { continue };
                let want: Option<BTreeSet<&str>> = v
                    .as_sequence()
                    .and_then(|s| s.iter().map(|i| i.as_str()).collect());
                let presented: Vec<&lute_trace::Decision> = report
                    .decisions
                    .iter()
                    .filter(|d| matches!(d.construct.as_str(), "branch" | "hub") && d.id == id)
                    .collect();
                let actual: Option<BTreeSet<&str>> = (!presented.is_empty()).then(|| {
                    presented
                        .iter()
                        .flat_map(|d| d.eligible.iter().map(String::as_str))
                        .collect()
                });
                let set_text = |s: &BTreeSet<&str>| {
                    format!("[{}]", s.iter().copied().collect::<Vec<_>>().join(", "))
                };
                expectations.push(ExpectResult {
                    not_raised: None,
                    why: None,
                    kind: "options",
                    subject: id.to_string(),
                    expected: match &want {
                        Some(w) => set_text(w),
                        None => "a list of choice ids".to_string(),
                    },
                    actual: actual.as_ref().map(set_text),
                    passed: want.is_some() && want == actual,
                });
            }
        }

        // state: { path: literal } — against the FINAL effective state (T2-5):
        // the last write, else the test's own seed, else the declared
        // `default:` — the same read order every guard in the walk used. A
        // path the walk never wrote used to report "never written" even when
        // its default (or the test's seed) was exactly the expected value.
        // A reserved path of the document's own quests reads its engine
        // default before any write, as in a play (T3-65).
        if let Some(state) = expect.get("state").and_then(|v| v.as_mapping()) {
            let final_state = &report.final_state;
            for (k, v) in state {
                let Some(path) = k.as_str() else { continue };
                let want = yaml_scalar_text(v).unwrap_or_default();
                let key = lute_trace::state_key(path);
                let actual = final_state
                    .get(&key)
                    .cloned()
                    .or_else(|| reserved_quest_default(doc, &key).map(str::to_string));
                expectations.push(ExpectResult {
                    not_raised: None,
                    why: None,
                    kind: "state",
                    subject: path.to_string(),
                    expected: want.clone(),
                    // T9.9: the absent case stays absent all the way to the
                    // renderer. Substituting a display string here is what
                    // let a miss line print its two sides identically.
                    passed: actual.as_deref() == Some(want.as_str()),
                    actual,
                });
            }
        }

        // quests: { id: unset|active|complete|failed } — against the
        // lifecycle the trace ran (dsl 0.21.0 §7a.4); a quest another
        // document of the project declares, against where the walk left it
        // (round-5 T3-24, [`ForeignQuestStart::judge`]).
        if let Some(quests) = expect.get("quests").and_then(|v| v.as_mapping()) {
            let final_quests = final_quests(&report, doc);
            for (k, v) in quests {
                let Some(id) = k.as_str() else { continue };
                let want = yaml_scalar_text(v).unwrap_or_default();
                let (actual, why) = match final_quests.get(id) {
                    Some(state) => (Some(state.clone()), None),
                    None => foreign_start.judge(&report, id, &final_quests),
                };
                expectations.push(ExpectResult {
                    not_raised: None,
                    why,
                    kind: "quests",
                    subject: id.to_string(),
                    passed: QUEST_STATES.contains(&want.as_str())
                        && actual.as_deref() == Some(want.as_str()),
                    expected: want,
                    actual,
                });
            }
        }

        // facts / notFacts: [atoms] — every fact that holds when the walk
        // ends, after derivation (0.23.1), judged as `lute play`'s
        // end-of-play expectation judges it. A fact of a relation whose
        // derivation read undecided state neither holds nor fails to hold.
        for (kind, want_held) in [("facts", true), ("notFacts", false)] {
            let Some(list) = expect.get(kind).and_then(|v| v.as_sequence()) else {
                continue;
            };
            for atom in list.iter().filter_map(yaml_scalar_text) {
                let Some((rel, _)) = crate::play_expect::parse_atom(&atom) else {
                    expectations.push(ExpectResult {
                        not_raised: None,
                        why: None,
                        kind,
                        subject: atom,
                        expected: "a ground atom `rel(a, b)`".to_string(),
                        actual: Some("not a ground atom".to_string()),
                        passed: false,
                    });
                    continue;
                };
                let canonical = crate::play_expect::canonical_atom(&atom);
                let held = if report.final_facts.contains(&canonical) {
                    "holds"
                } else if report.final_undecided.contains(&rel) {
                    "unknown"
                } else {
                    "does not hold"
                };
                let want = if want_held { "holds" } else { "does not hold" };
                expectations.push(ExpectResult {
                    not_raised: None,
                    why: None,
                    kind,
                    subject: atom,
                    expected: want.to_string(),
                    actual: Some(held.to_string()),
                    passed: held == want,
                });
            }
        }

        // eligible: bool | { <id>: bool } (0.23.1) — the `when` verdict of
        // the presented entry/beat. Trace presents it either way (the
        // engine's gate, shown, not enforced); this asserts the verdict. A
        // map key naming an entry / bundle beat of the file this test did
        // NOT present is judged on its own under the same mocks (dsl 0.24.0,
        // T3-5) — `eligible:` covers the whole file, not only what played.
        if let Some(want) = &eligible_want {
            let presented = presented_eligibility(&report);
            // dsl 0.28.0 (T1-25): `{ <id>: { false: <reason> } }` also
            // names the premise that must close it (`spentBy`, `when`, …) —
            // so a beat closed by something else does not pass vacuously.
            let parse = |v: &yaml_serde::Value| -> (Option<bool>, Option<String>) {
                match v {
                    yaml_serde::Value::Mapping(m) if m.len() == 1 => {
                        match m.get(yaml_serde::Value::Bool(false)).map(yaml_scalar_text) {
                            Some(reason) => (Some(false), Some(reason.unwrap_or_default())),
                            None => (None, None),
                        }
                    }
                    other => (other.as_bool(), None),
                }
            };
            let wants: Vec<(Option<String>, Option<bool>, Option<String>)> = match want {
                yaml_serde::Value::Mapping(m) => m
                    .iter()
                    .map(|(k, v)| {
                        let (b, reason) = parse(v);
                        (k.as_str().map(str::to_string), b, reason)
                    })
                    .collect(),
                other => vec![(None, other.as_bool(), None)],
            };
            for (id, want, reason) in wants {
                let mut matched: Vec<(String, Option<bool>)> = presented
                    .iter()
                    .filter(|(p, _)| id.as_deref().is_none_or(|id| names_presented(p, id)))
                    .cloned()
                    .collect();
                let mut alone = None;
                if matched.is_empty()
                    && let (Some(id), Some((mocks, checked))) = (id.as_deref(), &eligibility_mocks)
                {
                    alone =
                        eligibility_alone(doc, input, checked, mocks, id, project_asserts.as_ref());
                    matched = alone.as_ref().map_or_default(presented_eligibility);
                }
                // Round-5 T3-12: an `eligible: true` miss names the false
                // premise, as the implicit miss does. OT-F-10: a key naming
                // nothing the document declares gets a did-you-mean.
                let why = if matched.is_empty() {
                    id.as_deref().and_then(|id| {
                        let names = doc
                            .entries
                            .iter()
                            .map(|e| e.id.as_str())
                            .chain(doc.beats.iter().map(|b| b.id.as_str()));
                        lute_manifest::suggest::nearest(id, names, 3)
                            .map(|k| format!("did you mean `{k}`?"))
                    })
                } else {
                    (want == Some(true))
                        .then(|| matched.iter().find(|(_, e)| *e == Some(false)))
                        .flatten()
                        .map(|(p, _)| ineligible_why(alone.as_ref().unwrap_or(&report), p))
                };
                let judged = alone.as_ref().unwrap_or(&report);
                let by = |p: &str| judged.ineligible_by.get(p).copied();
                let actual = (!matched.is_empty()).then(|| {
                    matched
                        .iter()
                        .map(|(p, e)| match (e, by(p).filter(|_| reason.is_some())) {
                            (Some(true), _) => "true".to_string(),
                            (Some(false), Some(kind)) => format!("false ({kind})"),
                            (Some(false), None) => "false".to_string(),
                            (None, _) => "unknown".to_string(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                });
                let known = |r: &str| lute_runtime::session::PREMISE_KINDS.contains(&r);
                let expected = match (want, &reason) {
                    (Some(_), Some(r)) if known(r) => format!("false ({r})"),
                    (Some(_), Some(r)) => format!(
                        "false for a reason, and `{r}` is none (one of: {})",
                        lute_runtime::session::PREMISE_KINDS.join(", ")
                    ),
                    (Some(b), None) => b.to_string(),
                    (None, _) => "true, false or `{ false: <reason> }`".to_string(),
                };
                let reason_holds = reason.as_deref().is_none_or(|r| {
                    known(r)
                        && matched
                            .iter()
                            .all(|(p, e)| *e != Some(false) || by(p) == Some(r))
                });
                expectations.push(ExpectResult {
                    not_raised: (want == Some(true))
                        .then(|| matched.iter().find(|(_, e)| *e == Some(false)))
                        .flatten()
                        .and_then(|(p, _)| {
                            alone.as_ref().unwrap_or(&report).not_raised.get(p).cloned()
                        }),
                    why,
                    kind: "eligible",
                    subject: id.unwrap_or_default(),
                    passed: want.is_some()
                        && !matched.is_empty()
                        && matched.iter().all(|(_, e)| *e == want)
                        && reason_holds,
                    expected,
                    actual,
                });
            }
        }

        // accepts: [quest ids] (dsl 0.24.0, T3-5) — the quests the walk's
        // `::accept{quest=…}` accepted, as a set. A scene never holds the
        // quest, so its lifecycle (`quests:`) cannot show the accept.
        if let Some(v) = expect.get("accepts") {
            let want: Option<BTreeSet<&str>> = v
                .as_sequence()
                .and_then(|s| s.iter().map(|i| i.as_str()).collect());
            let actual: BTreeSet<&str> = report
                .steps
                .iter()
                .filter_map(|s| match s {
                    lute_trace::Step::Accept { quest, .. } => Some(quest.as_str()),
                    _ => None,
                })
                .collect();
            let set_text = |s: &BTreeSet<&str>| {
                format!("[{}]", s.iter().copied().collect::<Vec<_>>().join(", "))
            };
            expectations.push(ExpectResult {
                not_raised: None,
                why: None,
                kind: "accepts",
                subject: String::new(),
                expected: match &want {
                    Some(w) => set_text(w),
                    None => "a list of quest ids".to_string(),
                },
                actual: Some(set_text(&actual)),
                passed: want.as_ref() == Some(&actual),
            });
        }
    }

    // #2(d) / D-B: `all()` over an empty vector is `true`, so a test that
    // recognised no expectation reported PASS. A test that asserts nothing is
    // not a passing test.
    if expectations.is_empty() {
        let mut r = TestResult::refused(
            test_file,
            lute_display,
            exit_str,
            vec![format!(
                "error [E-TEST-NO-EXPECT] this test declares no recognised expectation \
                 (legal `expect:` keys: {}); a test that asserts nothing cannot pass",
                TEST_EXPECT_KEYS.join(", ")
            )],
        );
        r.autopicked = autopicked;
        r.end = Some(ended.to_string());
        return Ok(r);
    }

    // T1-13: an incomplete trace halted at an unknown guard, so everything
    // after it — including whatever the expectations above were written
    // about — was never walked. It passed whenever the test did not mention
    // `end:`. Now it fails unless the test opts in with `end: incomplete`.
    let declares_exit = expect.is_some_and(|e| e.contains_key("end"));
    if exit_str == "incomplete" && !declares_exit {
        expectations.push(ExpectResult {
            not_raised: None,
            why: None,
            kind: "end",
            subject: IMPLICIT_EXIT.to_string(),
            expected: "complete".to_string(),
            actual: Some(exit_str.to_string()),
            passed: false,
        });
    }

    // dsl 0.26.0 §7 (T1-7): a walk of an entry, bundle beat or scene the
    // engine would never present — its `when` false under these mocks —
    // proves nothing about play (a contract test of another author's file
    // silently went hollow). It fails unless the test asserts `eligible:`.
    let asserted = eligible_want.as_ref();
    for (id, eligible) in presented_eligibility(&report) {
        if eligible == Some(false) && !eligibility_asserted(&id, asserted) {
            expectations.push(ExpectResult {
                not_raised: report.not_raised.get(&id).cloned(),
                why: Some(ineligible_why(&report, &id)),
                kind: "eligible",
                subject: id,
                expected: IMPLICIT_ELIGIBLE.to_string(),
                actual: Some("false".to_string()),
                passed: false,
            });
        }
    }

    let passed = expectations.iter().all(|e| e.passed);
    // Prerelease N3: a scene decided ineligible is judged by `eligible:` (or
    // fails on it above) — the trace's "shows it as if it had been presented"
    // note would contradict both.
    let scene_ineligible = report
        .scene_eligible
        .as_ref()
        .is_some_and(|(_, e)| *e == Some(false));

    Ok(TestResult {
        test_file: test_file.to_path_buf(),
        kind: "test",
        lute_file: lute_display,
        exit: exit_str.to_string(),
        end: Some(ended.to_string()),
        passed,
        expectations,
        misses: Vec::new(),
        autopicked,
        refusal: None,
        unresolved: report.unresolved.clone(),
        forced_unknown: report.forced_unknown.clone(),
        visited: report
            .decisions
            .iter()
            .flat_map(|decision| {
                [
                    format!("{}:{}", decision.construct, decision.id),
                    format!(
                        "{}:{}:{}",
                        decision.construct, decision.id, decision.outcome
                    ),
                ]
            })
            .collect(),
        completed_quests: report
            .decisions
            .iter()
            .filter(|decision| {
                decision.construct == "quest"
                    && decision.outcome == "complete"
                    && decision.guard.as_deref() != Some("seeded")
            })
            .map(|decision| decision.id.clone())
            .collect(),
        notes: report
            .notes
            .iter()
            .filter(|n| {
                (n.starts_with(lute_trace::NOTE_BEAT_WHEN) && !scene_ineligible)
                    || n.starts_with(lute_trace::NOTE_ACCEPT_SPENT)
            })
            .cloned()
            .chain(ineligible_notes(&report, asserted))
            .collect(),
    })
}
