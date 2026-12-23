//! `lute trace` end-to-end (dsl 0.4.0 §4.3/§4.5/§4.6, Task 21): spawn the
//! built `lute` binary and assert exit codes + output, the `examples_check.rs`
//! binary-spawn idiom. Pins the CLI grammar, the exit-code map (`Complete`->0,
//! `Refused`->1, `Incomplete`->1), the `--json` determinism contract, and the
//! ONE reverse Cargo edge this task wires (D15).

use crate::support;

use std::path::PathBuf;
use std::process::Command;

use support::BIN;

fn trace(args: &[&str]) -> std::process::Output {
    Command::new(BIN).arg("trace").args(args).output().unwrap()
}

// --- §4.6 worked example: `docs/examples/choice-persist.lute`
// `--choice sofaHelp=help` -> exit 0; the transcript names the branch
// decision, the into-sugar `::set`, the arm-1 match decision, and the
// trailing coverage summary ("choices 1/3", "arms 1/2").

#[test]
fn choice_persist_worked_example() {
    let out = trace(&[
        "../../docs/examples/choice-persist.lute",
        "--choice",
        "sofaHelp=help",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stderr: {}\nstdout: {stdout}",
        String::from_utf8_lossy(&out.stderr)
    );

    assert!(
        stdout.contains("<branch sofaHelp>") && stdout.contains("-> help"),
        "missing branch decision line: {stdout}"
    );
    assert!(
        stdout.contains("::set  run.metHelpfully = true  (into sugar)"),
        "missing into-sugar ::set: {stdout}"
    );
    assert!(
        stdout.contains("<match run.metHelpfully>") && stdout.contains("-> arm 1"),
        "missing arm-1 match decision: {stdout}"
    );
    assert!(
        stdout.contains("1/3") && stdout.contains("1/2"),
        "missing coverage summary (choices 1/3, arms 1/2): {stdout}"
    );
}

// --- Machine form (§4.5): top-level keys `file`/`seeds`/`steps`/
// `decisions`/`unresolved`/`coverage` are normative; identical inputs (same
// document, mocks, flag order) MUST produce byte-identical output.

#[test]
fn json_contract() {
    let args = [
        "../../docs/examples/choice-persist.lute",
        "--choice",
        "sofaHelp=help",
        "--json",
    ];
    let first = trace(&args);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stdout)
    );

    let v = support::data(&first);
    for key in [
        "file",
        "seeds",
        "steps",
        "decisions",
        "unresolved",
        "coverage",
    ] {
        assert!(v.get(key).is_some(), "top-level key `{key}` missing: {v}");
    }

    let second = trace(&args);
    assert_eq!(
        first.stdout, second.stdout,
        "identical inputs must produce byte-identical --json output (dsl 0.4.0 §4.5)"
    );
}

// --- §4.3: "MUST refuse a document with check errors (exit 1; run check
// first)". `arcia-project/date-minigame.lute` copied OUT of its project
// carries real check errors (resolved core-only, its plugin directive is
// unknown) — the SAME loose copy `cli.rs`'s `check_file_with_errors_exits_one`
// pins for `lute check`. In place, trace (like check) finds the project.

#[test]
fn refused_on_check_errors() {
    let dir_scratch = lute_scratch::ScratchDir::new();
    let dir = dir_scratch.join("lute-trace-refused");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("date-minigame.lute");
    std::fs::copy(
        "../../docs/examples/arcia-project/date-minigame.lute",
        &file,
    )
    .unwrap();
    let out = trace(&[file.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        out.status.code(),
        Some(1),
        "a check-error document must refuse with exit 1"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("[E-UNKNOWN-DIRECTIVE]") || stdout.contains("[E-UNDECLARED]"),
        "check diagnostics must render in the check-diagnostic line format: {stdout}"
    );
    assert!(
        stdout.to_lowercase().contains("run") && stdout.to_lowercase().contains("check"),
        "refusal message must say to run check first: {stdout}"
    );
}

// --- §4.3: an undeclared `--state` path is `E-TRACE-MOCK-UNDECLARED`
// ("state-by-typo MUST fail in mocks exactly as in documents") — a typo'd
// `run.metHelpfuly` against choice-persist's declared `run.metHelpfully`.

#[test]
fn bad_mock_exits_1() {
    let out = trace(&[
        "../../docs/examples/choice-persist.lute",
        "--state",
        "run.metHelpfuly=true",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "an invalid mock must refuse with exit 1"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("[E-TRACE-MOCK-UNDECLARED]"),
        "must render E-TRACE-MOCK-UNDECLARED in the check-diagnostic line format: {stdout}"
    );
}

// --- §4.6 quest transcript: rescue-halsin activates DECLARATIVELY on the
// supplied `inParty` fact (`start="holds(inParty(shadowheart))"`, dsl
// 0.4.0 §4.4); `questActive` fires automatically from that ONE transition
// (no `--event questActive` — that lifecycle name is now `E-TRACE-EVENT`-
// rejected, §4.3); under `--no-derive` `reach`/`learn` read derived
// relations with no supplying `--fact` -> unresolved -> incomplete, exit 1.

#[test]
fn incomplete_exits_1() {
    let out = trace(&[
        "../../docs/examples/quest-rescue-halsin.lute",
        "--fact",
        "inParty(shadowheart)",
        "--project",
        "../../docs/examples",
        "--no-derive",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "an unresolved objective atom must halt the trace incomplete: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("trace incomplete:"), "{stdout}");
    assert!(
        stdout.contains("derived relation `believesLocation`"),
        "each derived read is noted under --no-derive: {stdout}"
    );
}

// --- dsl 0.22.0 §6: by default the seeds load and the rules apply — the
// same trace completes, both derived objectives decided by the rules.

#[test]
fn derivation_completes_the_quest_by_default() {
    let out = trace(&[
        "../../docs/examples/quest-rescue-halsin.lute",
        "--project",
        "../../docs/examples",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("rescueHalsin"), "{stdout}");
    assert!(!stdout.contains("unresolved"), "{stdout}");
}

// --- §4.3/§4.4: `--event questActive` (a built-in lifecycle event) is
// `E-TRACE-EVENT` — engine-derived, never user-fired — exit 1, refused.

#[test]
fn event_lifecycle_name_exits_1_with_trace_event() {
    let out = trace(&[
        "../../docs/examples/quest-rescue-halsin.lute",
        "--fact",
        "inParty(shadowheart)",
        "--event",
        "questActive",
        "--project",
        "../../docs/examples",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("E-TRACE-EVENT"),
        "expected E-TRACE-EVENT in output: {stdout}"
    );
}

// --- §4.3/§4.4: `--accepted-quest` on rescueHalsin (a `start`-having, declarative
// quest) is `E-TRACE-ACCEPT` — it activates on its own and needs no accept.

#[test]
fn accept_on_start_having_quest_exits_1_with_trace_accept() {
    let out = trace(&[
        "../../docs/examples/quest-rescue-halsin.lute",
        "--accepted-quest",
        "rescueHalsin",
        "--project",
        "../../docs/examples",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("E-TRACE-ACCEPT"),
        "expected E-TRACE-ACCEPT in output: {stdout}"
    );
}

// --- D15/T17: the positive half of the quarantine test — `lute-cli`'s OWN
// manifest names `lute-trace` (the ONE reverse edge); `lute-trace/tests/
// quarantine.rs` pins the negative half (the seven non-CLI crates never do).

#[test]
fn quarantine_edge_is_cli_only() {
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(
        manifest.contains("lute-trace"),
        "lute-cli/Cargo.toml must name lute-trace (D15, the ONE reverse edge): {manifest}"
    );
}

// --- §3.1 under `--no-derive` (dsl 0.22.0 §6): the resolved schema (`act1.schema.yaml`, imported via `uses:`)
// declares seed `facts:` but NO `--fact` is supplied at all -> trace prints
// an informational note naming a declared seed relation and saying schema
// facts are not auto-loaded, supplied via `--fact`. Never an error: exit
// stays whatever the (unaffected) walk decides on the empty explicit set.

#[test]
fn declares_seed_facts_with_no_mocks_prints_not_auto_loaded_note() {
    let out = trace(&[
        "../../docs/examples/quest-rescue-halsin.lute",
        "--project",
        "../../docs/examples",
        "--no-derive",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.code() == Some(0)
            || out.status.code() == Some(1) && stdout.contains("trace incomplete:"),
        "an informational note must never change the exit code: {}\n{stdout}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lower = stdout.to_lowercase();
    assert!(
        lower.contains("note:") && lower.contains("not auto-load"),
        "missing §3.1 not-auto-loaded note: {stdout}"
    );
    assert!(
        stdout.contains("--fact"),
        "note must point authors at --fact: {stdout}"
    );
    // The banner still reports the seeded (mock) counts unaffected by the note.
    assert!(
        stdout.contains("0 facts"),
        "seeds banner must still report the (unaffected) mock count: {stdout}"
    );
}

/// #358: only a walk that broke an exclusive relation ends with the
/// `✗ exclusive` footer; a refused mock prints its own diagnostic alone.
#[test]
fn a_refused_mock_points_at_no_exclusive_line() {
    let project = support::TempProject::new("trace-refused-footer");
    let doc = project.write(
        "talk.lute",
        "---\nkind: scene\nid: talk\nstate:\n  run.n: { type: int, default: 0 }\n---\n\n\
         ## Talk\n\n@narrator: Hi.\n",
    );
    let out = trace(&[doc.to_str().unwrap(), "--state", "run.nope=1"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let all = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(1), "{all}");
    assert!(all.contains("E-TRACE-MOCK-UNDECLARED"), "{all}");
    assert!(stdout.contains("trace refused:"), "{all}");
    assert!(
        !all.contains("✗ exclusive") && !all.contains("trace stopped"),
        "{all}"
    );
}

/// #334: a number-like `is=` never matches a string subject, so `trace` takes
/// `<otherwise>` as `run` does instead of stopping undecided.
#[test]
fn a_number_like_is_on_a_string_subject_takes_otherwise() {
    let project = support::TempProject::new("trace-string-is-number");
    let doc = project.write(
        "s.lute",
        "---\nkind: scene\nid: s\nstate:\n  run.s: { type: string, default: \"5\" }\n---\n\n\
         ## S\n\n<match subject=\"run.s\">\n<when is=\"5\">\n@narrator: matched\n</when>\n\
         <otherwise>\n@narrator: fell through\n</otherwise>\n</match>\n",
    );
    let out = trace(&[doc.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("@narrator  fell through"), "{stdout}");
    assert!(!stdout.contains("@narrator  matched"), "{stdout}");
    assert!(stdout.contains("trace complete"), "{stdout}");
}

// --- §3.3: a component-expanding trace's human transcript must not leak
// the internal `__component-begin`/`__component-end` sentinels, nor any
// doubled marker word ("begin begin" / "end end").

#[test]
fn component_expansion_transcript_has_no_sentinel_leak() {
    let out = trace(&["../../docs/examples/components/scene.lute"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stderr: {}\nstdout: {stdout}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !stdout.contains("__component-begin") && !stdout.contains("__component-end"),
        "the internal component sentinel must never leak into the human transcript: {stdout}"
    );
    assert!(
        !stdout.contains("begin begin") && !stdout.contains("end end"),
        "a doubled marker word must never appear: {stdout}"
    );
    // The boundary is still visible in some clean form (a trace reader can
    // still tell inlined component content apart from the document's own):
    // dsl 0.28.0 frames it once, named.
    assert!(
        stdout.contains("-- component greet begin --")
            && stdout.contains("-- component greet end --"),
        "the component boundary itself should still be signposted, just cleanly: {stdout}"
    );
}

// ── 0.10.0 §8 / D-AC: the mock's subject key on a trace command line ───

/// D-AC's third rule: `lute trace <doc> --mock m.yaml` supplies the subject
/// on the command line and THAT wins. A `file:` naming a different document
/// is `E-MOCK-SUBJECT` — the two ways of saying what a mock is for must not
/// be able to disagree in silence.
#[test]
fn trace_refuses_a_mock_whose_file_names_a_different_document() {
    let dir = lute_scratch::ScratchDir::named("mock-subject-disagree");
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    let scene = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n\n## S\n\n@a: hi\n";
    std::fs::write(dir.join("scenes/one.lute"), scene).unwrap();
    std::fs::write(dir.join("scenes/two.lute"), scene).unwrap();
    std::fs::write(dir.join("m.yaml"), "file: scenes/two.lute\n").unwrap();

    let out = std::process::Command::new(BIN)
        .args([
            "trace",
            dir.join("scenes/one.lute").to_str().unwrap(),
            "--mock",
            dir.join("m.yaml").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        out.status.code(),
        Some(2),
        "a mock naming the wrong subject is an input error:\n{text}"
    );
    assert!(text.contains("E-MOCK-SUBJECT"), "{text}");
}

/// The agreeing case, and the absent case, both run.
#[test]
fn trace_accepts_an_agreeing_or_absent_file_key() {
    let dir = lute_scratch::ScratchDir::named("mock-subject-agree");
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("scenes/one.lute"),
        "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n\n## S\n\n@a: hi\n",
    )
    .unwrap();
    std::fs::write(dir.join("agree.yaml"), "file: scenes/one.lute\n").unwrap();
    std::fs::write(dir.join("absent.yaml"), "state: {}\n").unwrap();
    for m in ["agree.yaml", "absent.yaml"] {
        let out = std::process::Command::new(BIN)
            .args([
                "trace",
                dir.join("scenes/one.lute").to_str().unwrap(),
                "--mock",
                dir.join(m).to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{m}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// #32 / T2.5: the entrance and the exit are the same construct with the same
/// attribute names, and the entire difference is which of `brace` and
/// `goUnder` appears in a list in another file. `trace` printed both as
/// `<actor>`. wake.lute's LAST line is the corpus's single declared exit.
#[test]
fn trace_marks_an_exiting_actor_as_an_exit() {
    let out = trace(&[
        "../../docs/examples/haven/scenes/wake.lute",
        "--project",
        "../../docs/examples/haven",
    ]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        text.contains("<actor exit>"),
        "the exit must be marked: {text}"
    );
    // The entrance prints as authored, unmarked.
    assert!(
        text.lines()
            .any(|l| l.trim() == r#"::actor{character="vesna" anchor="port" action="brace"}"#),
        "the entrance must NOT be marked: {text}"
    );
}

/// #32 / T5.9: `reason` is not one attribute among several — it is the
/// terminator's entire payload, the only thing distinguishing `::end` from
/// falling off the end of the document. A project with several endings
/// previewed them all as an identical `<end>`.
#[test]
fn trace_renders_the_end_reason_and_reports_a_disposition() {
    let out = trace(&[
        "../../docs/examples/haven/scenes/bridge.lute",
        "--project",
        "../../docs/examples/haven",
    ]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(text.contains("<end reason=bridge-reached>"), "{text}");

    let out = trace(&[
        "../../docs/examples/haven/scenes/bridge.lute",
        "--project",
        "../../docs/examples/haven",
        "--json",
    ]);
    let v = support::data(&out);
    assert_eq!(
        v["disposition"], "ended",
        "a harness must tell a terminated walk from a spent one"
    );
    assert_eq!(v["endReason"], "bridge-reached", "{v:#?}");

    // A scene that runs out of nodes is `complete`, not `ended`, and carries
    // no reason — that is the distinction the field exists for.
    let out = trace(&[
        "../../docs/examples/haven/scenes/wake.lute",
        "--project",
        "../../docs/examples/haven",
        "--json",
    ]);
    let vw = support::data(&out);
    assert_eq!(vw["disposition"], "complete");
    assert!(vw["endReason"].is_null(), "{vw:#?}");
}

/// #10 row h: the shipped binary printed `## Shot 1.` on the doc page's own
/// file and command, while the heading sat in the IR
/// (`"shots":[{"shot":1,"heading":"Hydroponics"}]`). Doing the tool fix
/// retires the docs row.
#[test]
fn trace_prints_the_shot_heading_it_is_holding() {
    let out = trace(&[
        "../../docs/examples/haven/scenes/hydroponics.lute",
        "--project",
        "../../docs/examples/haven",
    ]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(text.contains("## Hydroponics"), "{text}");
}

/// T3.10: a mis-keyed `choose:` used to be dropped in silence, and the walk
/// then auto-picked the FIRST eligible arm — the one the file excluded — and
/// exited 0. The mock family's key set is closed as of 0.10.0 §8, so the
/// typo is now an input error and the excluded arm is never reached.
#[test]
fn trace_refuses_a_mock_that_mis_keys_a_surface() {
    let dir = lute_scratch::ScratchDir::named("mock-closed-keys");
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("scenes/one.lute"),
        "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n\n## S\n\n\
         <branch id=\"pick\">\n\
         <choice id=\"left\" text=\"L\">\n@a: left\n</choice>\n\
         <choice id=\"right\" text=\"R\">\n@a: right\n</choice>\n\
         </branch>\n",
    )
    .unwrap();
    let scene = dir.join("scenes/one.lute");
    let run = |mock: &str| {
        std::fs::write(dir.join("m.yaml"), mock).unwrap();
        let out = std::process::Command::new(BIN)
            .args([
                "trace",
                scene.to_str().unwrap(),
                "--mock",
                dir.join("m.yaml").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        (
            out.status.code(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        )
    };

    // Control: the correctly keyed file still runs, and picks `right` — so a
    // gate that refused every mock could not pass this test.
    let (code, text) = run("choose:\n  pick: right\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("-> right"),
        "the supplied selection is taken:\n{text}"
    );

    let (code, text) = run("selections:\n  pick: right\n");
    assert_eq!(
        code,
        Some(2),
        "a mis-keyed mock surface is an input error:\n{text}"
    );
    assert!(
        text.contains("E-TRACE-MOCK-PARSE") && text.contains("`selections`"),
        "{text}"
    );
    assert!(
        !text.contains("(auto)"),
        "the excluded arm must never be reached — that was the whole defect:\n{text}"
    );
}

// ── 0.21.0 §7a: quests meet scenes and occasions ───────────────────────

/// A shape-only project: scene `haven.shed` whose `take` choice accepts the
/// start-less `sideJob`, and quest `holdLine` whose `sawShed` objective reads
/// `visited('haven.shed')` and whose `calm` objective is judged at `runEnd`
/// (true whenever judged: `run.pressure` defaults to 0).
fn quest_occasion_project(tag: &str) -> lute_scratch::ScratchDir {
    let dir = lute_scratch::ScratchDir::named(tag);
    let files = [
        (
            "lute.project.yaml",
            "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n",
        ),
        (
            "world.schema.yaml",
            "state:\n  run.pressure: { type: int, default: 0 }\n",
        ),
        (
            "scenes/shed.lute",
            "---\nkind: scene\nid: haven.shed\nuses: ../world.schema.yaml\non: hubVisit\n---\n\n\
             ## Shed\n\n@guard: The shed is quiet.\n\n<branch id=\"offer\">\n\
             <choice id=\"take\" text=\"Take the job\">\n@guard: Deal.\n\
             ::accept{quest=\"sideJob\"}\n</choice>\n\
             <choice id=\"pass\" text=\"Pass\">\n@guard: Suit yourself.\n</choice>\n</branch>\n",
        ),
        (
            "quests/hold.lute",
            "---\nkind: quest\nuses: ../world.schema.yaml\ntitle: Hold\n---\n\n\
             <quest id=\"holdLine\" title=\"Hold the line\" start=\"true\">\n\
             <objective id=\"sawShed\" title=\"See the shed\" done=\"visited('haven.shed')\"/>\n\
             <objective id=\"calm\" title=\"Keep calm\" on=\"runEnd\" done=\"run.pressure < 2\"/>\n\
             </quest>\n\n\
             <quest id=\"sideJob\" title=\"Side job\">\n\
             <objective id=\"paid\" title=\"Get paid\" done=\"run.pressure > 5\"/>\n\
             </quest>\n",
        ),
    ];
    for (rel, text) in files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    dir
}

/// `lute trace <dir>/quests/hold.lute --project <dir> --json <extra…>`:
/// asserts exit 0 and returns the report.
fn trace_quest_json(dir: &std::path::Path, extra: &[&str]) -> serde_json::Value {
    let quest = dir.join("quests/hold.lute");
    let mut args = vec![
        quest.to_str().unwrap(),
        "--project",
        dir.to_str().unwrap(),
        "--json",
    ];
    args.extend_from_slice(extra);
    let out = trace(&args);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    support::data(&out)
}

/// Every outcome recorded for `construct` `id`, in walk order.
fn outcomes<'a>(v: &'a serde_json::Value, construct: &str, id: &str) -> Vec<&'a str> {
    v["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["construct"] == construct && d["id"] == id)
        .map(|d| d["outcome"].as_str().unwrap())
        .collect()
}

fn has_note(v: &serde_json::Value, needle: &str) -> bool {
    v["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n.as_str().unwrap().contains(needle))
}

#[test]
fn trace_visited_mock_makes_a_visited_objective_done() {
    let dir = quest_occasion_project("trace-visited");

    // No `visited:`: closed-world false — pending, never unresolved, exit 0.
    let v = trace_quest_json(&dir, &[]);
    let saw = outcomes(&v, "objective", "sawShed");
    assert!(
        !saw.is_empty() && saw.iter().all(|o| *o == "pending"),
        "{saw:?}"
    );
    assert_eq!(v["unresolved"], serde_json::json!([]));

    std::fs::write(dir.join("m.yaml"), "visited: [haven.shed]\n").unwrap();
    let v = trace_quest_json(&dir, &["--mock", dir.join("m.yaml").to_str().unwrap()]);
    assert!(
        outcomes(&v, "objective", "sawShed").contains(&"done"),
        "{v}"
    );
}

#[test]
fn trace_judges_an_on_objective_only_when_the_occasion_is_raised() {
    let dir = quest_occasion_project("trace-occasion");
    std::fs::write(dir.join("seen.yaml"), "visited: [haven.shed]\n").unwrap();
    std::fs::write(
        dir.join("seen-end.yaml"),
        "visited: [haven.shed]\noccasions: [runEnd]\n",
    )
    .unwrap();
    let mock = |m: &str| dir.join(m).to_str().unwrap().to_string();

    // Every continuous objective done, but `runEnd` never raised: `calm` is
    // never judged, the quest stays active, and the note says why.
    let v = trace_quest_json(&dir, &["--mock", &mock("seen.yaml")]);
    assert!(outcomes(&v, "objective", "calm").is_empty(), "{v}");
    assert_eq!(outcomes(&v, "quest", "holdLine"), ["active"]);
    assert!(
        has_note(
            &v,
            "objective `holdLine.calm` is judged at occasion `runEnd`, which this walk never \
             raised (supply `--occasion runEnd` or `occasions: [runEnd]`)"
        ),
        "{}",
        v["notes"]
    );

    // Raised by the mock key, or by the flag: judged, and the quest completes.
    for extra in [
        vec!["--mock".to_string(), mock("seen-end.yaml")],
        vec![
            "--mock".to_string(),
            mock("seen.yaml"),
            "--occasion".to_string(),
            "runEnd".to_string(),
        ],
    ] {
        let args: Vec<&str> = extra.iter().map(String::as_str).collect();
        let v = trace_quest_json(&dir, &args);
        assert_eq!(outcomes(&v, "objective", "calm"), ["done"], "{extra:?}");
        assert_eq!(
            outcomes(&v, "quest", "holdLine"),
            ["active", "complete"],
            "{extra:?}"
        );
        assert!(!has_note(&v, "never raised"), "{extra:?}: {}", v["notes"]);
    }

    // An occasion no objective is judged at is noted, not an error.
    let v = trace_quest_json(&dir, &["--occasion", "hubVisit"]);
    assert!(
        has_note(&v, "occasion `hubVisit` is judged by no `<objective on>`"),
        "{}",
        v["notes"]
    );
}

#[test]
fn trace_prints_a_scene_accept_on_the_branch_that_takes_it() {
    let dir = quest_occasion_project("trace-accept");
    let scene = dir.join("scenes/shed.lute");
    let run = |choice: &str| {
        let out = trace(&[
            scene.to_str().unwrap(),
            "--project",
            dir.to_str().unwrap(),
            "--choice",
            &format!("offer={choice}"),
        ]);
        assert_eq!(out.status.code(), Some(0));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let text = run("take");
    assert!(
        text.lines().any(|l| l == "    quest sideJob accepted"),
        "{text}"
    );
    let text = run("pass");
    assert!(!text.contains("accepted"), "{text}");
}

#[test]
fn run_raises_an_occasion_on_a_compiled_quest_artifact() {
    let dir = quest_occasion_project("run-occasion");
    let art = dir.join("hold.json");
    let out = Command::new(BIN)
        .args([
            "compile",
            dir.join("quests/hold.lute").to_str().unwrap(),
            "--project",
            dir.to_str().unwrap(),
            "-o",
            art.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "compile: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mock = dir.join("m.yaml");
    std::fs::write(&mock, "visited: [haven.shed]\n").unwrap();
    let run = |extra: &[&str]| {
        let mut args = vec![
            "run",
            art.to_str().unwrap(),
            "--mock",
            mock.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        let out = Command::new(BIN).args(&args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };

    let v = support::data(&run(&["--json"]));
    assert_eq!(v["quests"]["holdLine"], "active", "{v}");

    let v = support::data(&run(&["--occasion", "runEnd", "--json"]));
    assert_eq!(v["quests"]["holdLine"], "complete", "{v}");
    let records = v["commands"].as_array().unwrap();
    let at = |pred: &dyn Fn(&serde_json::Value) -> bool| {
        records
            .iter()
            .position(pred)
            .unwrap_or_else(|| panic!("{v}"))
    };
    let raised = at(&|r| r["kind"] == "occasion" && r["occasion"] == "runEnd");
    let judged = at(&|r| r["kind"] == "objective" && r["objective"] == "calm");
    let complete = at(&|r| r["kind"] == "quest" && r["state"] == "complete");
    assert!(raised < judged && judged < complete, "{v}");

    let out = run(&["--occasion", "runEnd"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.lines().any(|l| l == "  occasion runEnd"), "{text}");
}

/// dsl 0.24.0 §1 (T2-1): integer `%` checks clean and `lute trace` / `lute
/// test` evaluate it; a fractional literal operand is `E-CEL-TYPE`. `%` used
/// to be `E-CEL-PROFILE`, so trace and test refused the document.
#[test]
fn integer_modulo_checks_and_evaluates_in_trace_and_test() {
    let dir = lute_scratch::ScratchDir::named("modulo");
    let scene = |test: &str| {
        format!(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
             state:\n  run.day: {{ type: int, default: 1 }}\n---\n\n## S\n\n\
             <match subject=\"run.day\">\n<when test=\"{test}\">\n@narrator: Sunday.\n</when>\n\
             <otherwise>\n@narrator: Weekday.\n</otherwise>\n</match>\n"
        )
    };
    let file = dir.join("s.lute");
    std::fs::write(&file, scene("$ % 7 == 0")).unwrap();
    let f = file.to_str().unwrap();
    let transcript = |day: &str| {
        let out = trace(&[f, "--state", &format!("run.day={day}")]);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let t = transcript("14");
    assert!(t.contains("Sunday.") && !t.contains("Weekday."), "{t}");
    let t = transcript("15");
    assert!(t.contains("Weekday.") && !t.contains("Sunday."), "{t}");

    std::fs::write(
        dir.join("t.test.yaml"),
        "file: s.lute\nstate:\n  run.day: 21\nexpect:\n  transcriptContains: [\"Sunday.\"]\n",
    )
    .unwrap();
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    std::fs::remove_file(dir.join("t.test.yaml")).unwrap();
    std::fs::write(&file, scene("$ % 2.5 == 0")).unwrap();
    let out = Command::new(BIN).args(["check", f]).output().unwrap();
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "{all}");
    assert!(
        all.contains("E-CEL-TYPE") && all.contains("`2.5` is not an integer"),
        "{all}"
    );
    assert!(!all.contains("E-CEL-PROFILE"), "{all}");
}

/// dsl 0.24.0 T3-12: a `<match>` subject and an arm guard print as the
/// author wrote them (`@weekday`, `@atLeast(3)`); `--expand` prints the
/// expansion the walk evaluated, with no parentheses around an atomic
/// argument; `--json` keeps the expansion and adds the authored text.
#[test]
fn trace_prints_authored_def_refs_and_expands_on_request() {
    let dir = lute_scratch::ScratchDir::named("authored-defs");
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("world.schema.yaml"),
        "state:\n  run.day: { type: int, default: 1 }\n\
         defs:\n  weekday: \"run.day == 1 ? 'mon' : 'tue'\"\n  \
         atLeast: { type: bool, cel: \"run.day >= n\", params: { n: int } }\n",
    )
    .unwrap();
    let scene = dir.join("scenes/m.lute");
    std::fs::write(
        &scene,
        "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nuses: [../world.schema.yaml]\n---\n\n## M\n\n\
         <match subject=\"@weekday\">\n<when is=\"'mon'\">\n@a: Monday.\n</when>\n\
         <otherwise>\n@a: Other.\n</otherwise>\n</match>\n\
         <match subject=\"true\">\n<when test=\"@atLeast(3)\">\n@a: Late.\n</when>\n\
         <otherwise>\n@a: Early.\n</otherwise>\n</match>\n",
    )
    .unwrap();
    let path = scene.to_str().unwrap();
    let traced = |extra: &[&str]| {
        let mut args = vec![path, "--state", "run.day=4"];
        args.extend_from_slice(extra);
        let out = trace(&args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    let human = |extra: &[&str]| String::from_utf8_lossy(&traced(extra).stdout).into_owned();

    let authored = human(&[]);
    assert!(
        authored.contains("<match @weekday>   -> otherwise"),
        "{authored}"
    );
    assert!(
        authored.contains("<match true>   -> arm 1 (@atLeast(3))"),
        "{authored}"
    );
    assert!(authored.contains("arms 1/2 (@weekday @"), "{authored}");
    assert!(!authored.contains("run.day"), "{authored}");

    let expanded = human(&["--expand"]);
    assert!(
        expanded.contains("<match (run.day == 1 ? 'mon' : 'tue')>   -> otherwise"),
        "{expanded}"
    );
    assert!(expanded.contains("-> arm 1 ((run.day >= 3))"), "{expanded}");

    let v = support::data(&traced(&["--json"]));
    let first = &v["decisions"][0];
    assert_eq!(first["id"], "(run.day == 1 ? 'mon' : 'tue')");
    assert_eq!(first["authoredId"], "@weekday");
    assert_eq!(v["decisions"][1]["guard"], "(run.day >= 3)");
    assert_eq!(v["decisions"][1]["authoredGuard"], "@atLeast(3)");
    // An unchanged construct carries no authored key.
    assert!(v["decisions"][1].get("authoredId").is_none(), "{v}");
}

/// Round-5 FS-F12: a line's delivery flag and attrs are part of how it is
/// said — `{mono}` is a thought, not speech — so the trace head shows them
/// as authored (`@wren{mono}`), like `lute play`, and `--json` carries them
/// as `delivery` (absent on a plain line).
#[test]
fn trace_shows_a_line_delivery_as_authored() {
    let dir = lute_scratch::ScratchDir::named("line-delivery");
    let scene = dir.join("s.lute");
    std::fs::write(
        &scene,
        "---\nkind: scene\nid: s\npov: wren\nenums:\n  emotion: [sad]\n---\n\n## S\n\n\
         @wren{mono}: I think.\n@wren{vo emotion=\"sad\"}: Over.\n@wren: I speak.\n",
    )
    .unwrap();
    let out = trace(&[scene.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    for expected in [
        "    @wren{mono}  I think.",
        "    @wren{vo emotion=\"sad\"}  Over.",
        "    @wren  I speak.",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing `{expected}`:\n{text}"
        );
    }

    let out = trace(&[scene.to_str().unwrap(), "--json"]);
    let v = support::data(&out);
    let lines: Vec<&serde_json::Value> = v["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "line")
        .collect();
    assert_eq!(lines[0]["delivery"], "mono", "{v}");
    assert_eq!(lines[1]["delivery"], "vo emotion=\"sad\"", "{v}");
    assert!(lines[2].get("delivery").is_none(), "{v}");
}

/// p28: a `<match>` a component expanded is covered at its own file, which
/// the summary and `--json` spelled as the canonical path the import
/// resolved (`/private/tmp/…/components/card.component.lute:9:1`). It reads
/// relative to the current directory, the way the traced file does.
#[test]
fn trace_names_a_component_site_relative_to_the_current_directory() {
    let dir = lute_scratch::ScratchDir::named("component-site");
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("components")).unwrap();
    std::fs::write(
        dir.join("components/card.component.lute"),
        "---\ncomponent: card\nparams:\n  day: { enum: [Mon, Tue] }\n---\n\n## Card\n\n\
         <match subject=\"@day\">\n  <when is=\"Mon\">\n    @n: Monday.\n  </when>\n  \
         <otherwise>\n    @n: Later.\n  </otherwise>\n</match>\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("scenes/s.lute"),
        "---\nkind: scene\nid: s\nstate:\n  run.day: { type: { enum: [Mon, Tue] }, default: Mon }\n\
         defs:\n  today: { type: { enum: [Mon, Tue] }, cel: \"run.day\" }\n\
         components: [../components/card.component.lute]\n---\n\n\
         ## S\n\n::use{component=\"card\" day=@today}\n",
    )
    .unwrap();
    let run = |json: bool| {
        let mut cmd = Command::new(BIN);
        cmd.current_dir(&dir).args(["trace", "scenes/s.lute"]);
        if json {
            cmd.arg("--json");
        }
        cmd.output().unwrap()
    };

    let out = run(false);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    let summary = text.lines().last().unwrap_or_default();
    assert!(
        summary.contains("@components/card.component.lute:9:1 (card#1)"),
        "{text}"
    );

    let out = run(true);
    let v = support::data(&out);
    assert!(
        v["coverage"]["arms"]
            .get("components/card.component.lute:9:1 (card#1)")
            .is_some(),
        "{v}"
    );
    let files: Vec<&serde_json::Value> = v["steps"]
        .as_array()
        .unwrap()
        .iter()
        .chain(v["decisions"].as_array().unwrap())
        .filter_map(|d| d.get("component")?.get("file"))
        .collect();
    assert!(!files.is_empty(), "{v}");
    assert!(
        files.iter().all(|f| *f == "components/card.component.lute"),
        "{v}"
    );
}

/// dsl 0.3.0 §7.1, "equality binds": a variable named only by `=` takes the
/// value of the constant or bound variable it equals, also through a chain
/// written before the literal that grounds it.
#[test]
fn a_variable_bound_only_through_equality_derives() {
    let dir = lute_scratch::ScratchDir::named("equality-binds");
    let file = dir.join("eq.lute");
    std::fs::write(
        &file,
        "---\nkind: scene\nid: eq\nentities:\n  item: { members: [a, b] }\n\
         relations:\n  s: { args: [item], tier: run }\n  \
         same: { args: [item, item], derive: true }\n  lead: { args: [item], derive: true }\n  \
         chain: { args: [item], derive: true }\nrules:\n  - \"same(A, B) :- s(A), B = A\"\n  \
         - \"lead(X) :- s(a), X = b\"\n  - \"chain(X) :- X = Y, b = Y\"\nfacts:\n  - \"s(a)\"\n\
         ---\n## S\n\n@narrator{when=\"holds('same', ['a', 'a'])\"}: same holds.\n\
         @narrator{when=\"holds('lead', ['b'])\"}: lead holds.\n\
         @narrator{when=\"holds('chain', ['b'])\"}: chain holds.\n",
    )
    .unwrap();
    let out = trace(&[file.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    for line in ["same holds.", "lead holds.", "chain holds."] {
        assert!(stdout.contains(line), "{line}: {stdout}");
    }
}
