//! The JSON contract of the CLI (dsl 0.54.0): what every `--json` answer
//! looks like, on success, on a negative answer and on a refusal. Every test
//! reads its answers through [`support::answer`], which holds the rules all
//! answers share.

use crate::support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use support::{BIN, TempProject, answer, data, run_cli};

const PROJECT: &str = "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n";
const SCENE: &str =
    "---\nkind: scene\nid: hall\ntitle: Hall\n---\n\n## Start\n\n@narrator: hello\n";
const BROKEN: &str =
    "---\nkind: scene\nid: hall\ntitle: Hall\n---\n\n## Start\n\n@narrator: {{run.missing}}\n";

/// Run in the repository root, where the example projects are.
fn lute(args: &[&str]) -> Output {
    Command::new(BIN)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .expect("run lute CLI")
}

fn path(path: &Path) -> &str {
    path.to_str().expect("UTF-8 path")
}

/// A project of one clean scene.
fn project(tag: &str) -> (TempProject, PathBuf) {
    let project = TempProject::new(tag);
    project.write("lute.project.yaml", PROJECT);
    let scene = project.write("scene.lute", SCENE);
    (project, scene)
}

/// The answer to `args`, which lute refuses with `code`: no `data`, and the
/// refusal on stderr alone when the call is not in JSON mode, in the same
/// words unless it is of the command line, whose values only the text repeats.
#[track_caller]
fn refused(args: &[&str], code: &str) -> Value {
    let value = answer(&lute(args));
    assert_eq!(value["error"]["code"], code, "{args:?}: {value}");
    assert_eq!(value["error"]["refused"], true, "{args:?}: {value}");
    assert_eq!(value["error"]["retryable"], false, "{args:?}: {value}");
    assert!(value.get("data").is_none(), "{args:?}: {value}");

    let text: Vec<&str> = args.iter().copied().filter(|a| *a != "--json").collect();
    let text = lute(&text);
    assert_eq!(text.status.code(), Some(2), "{args:?}");
    assert!(text.stdout.is_empty(), "{args:?}: a refusal is on stderr");
    let stderr = String::from_utf8_lossy(&text.stderr);
    let message = value["error"]["message"].as_str().expect("a message");
    if code == "INPUT_INVALID" || code.starts_with("OPERATION_") {
        assert!(!stderr.is_empty(), "{args:?}");
    } else {
        assert!(
            stderr.contains(message),
            "{args:?}: {message:?} in {stderr}"
        );
    }
    value
}

/// cli.json.01
#[test]
fn cli_json_01_a_success_is_one_compact_line() {
    let (project, _) = project("envelope-success");
    let output = run_cli(["check", "--project", path(&project), "--json"]);
    assert_eq!(output.status.code(), Some(0));
    let value = answer(&output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).len(),
        value.to_string().len() + 1,
        "no space outside a string: {value}"
    );
    assert_eq!(value["ok"], true);
    assert!(value.get("error").is_none(), "{value}");
    assert_eq!(value["data"]["files"][0]["ok"], true, "{value}");
    assert_eq!(
        value["meta"],
        json!({
            "contract": "atip/2",
            "contractVersion": "2.0",
            "schemaVersion": "1.0",
            "tool": "lute",
            "toolVersion": env!("CARGO_PKG_VERSION"),
            "operation": "check",
        })
    );
    for gone in ["command", "schemaVersion", "ok"] {
        assert!(value["data"].get(gone).is_none(), "{gone}: {value}");
    }
}

/// cli.json.01: every command that reports answers the same way.
#[test]
fn cli_json_01_every_report_names_its_operation() {
    let arcia = "docs/examples/arcia-project";
    let league = "docs/examples/games/monster-league";
    let north = format!("{league}/plays/north.play.yaml");
    let cases: &[(&[&str], &str, &str)] = &[
        (&["beats", "--project", arcia], "beats", "roots"),
        (
            &["refs", "--project", arcia, "--reward", "ITEM"],
            "refs",
            "queries",
        ),
        (&["lore", "--project", "docs/examples"], "lore", "targets"),
        (
            &["loc", "report", "--project", arcia],
            "loc.report",
            "documents",
        ),
        (&["test", "--project", arcia], "test", "tests"),
        (
            &["scenario", "graph", "--project", arcia],
            "scenario.graph",
            "roots",
        ),
        (
            &["doctor", "--project", "docs/examples"],
            "doctor",
            "checks",
        ),
        (
            &["play", "--project", league, "--script", &north],
            "play",
            "steps",
        ),
        (
            &[
                "trace",
                "conformance/choice-basic/source.lute",
                "--mock",
                "conformance/choice-basic/mock.yaml",
            ],
            "trace",
            "steps",
        ),
        (&["version"], "version", "toolchain"),
    ];
    for (args, operation, member) in cases {
        let value = answer(&lute(&[*args, &["--json"]].concat()));
        assert_eq!(value["meta"]["operation"], *operation, "{args:?}: {value}");
        assert!(
            value["data"].get(member).is_some(),
            "{args:?} has `{member}`: {value}"
        );
    }
}

/// cli.json.02
#[test]
fn cli_json_02_a_command_with_several_outputs_names_the_one_it_gave() {
    let (project, scene) = project("envelope-outputs");
    let (dir, scene) = (path(&project), path(&scene));
    let at = format!("{scene}:7:1");
    for (select, output) in [
        (&[][..], "surface"),
        (&["--node", "scene:hall"], "node"),
        (&["--at", &at], "position"),
    ] {
        let base = ["context", scene, "--project", dir, "--json"];
        let value = answer(&run_cli([&base[..], select].concat()));
        assert_eq!(value["ok"], true, "{select:?}: {value}");
        assert_eq!(value["meta"]["output"], output, "{select:?}: {value}");
    }

    let single = answer(&run_cli(["check", scene, "--json"]));
    assert!(single["meta"].get("output").is_none(), "{single}");
}

/// cli.json.03
#[test]
fn cli_json_03_a_line_beside_the_report_is_a_warning() {
    let (_project, scene) = project("envelope-note");
    let text = run_cli(["check", path(&scene)]);
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(stderr.contains("using project"), "{stderr}");

    let value = answer(&run_cli(["check", path(&scene), "--json"]));
    let warnings = value["meta"]["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 1, "{value}");
    assert_eq!(warnings[0]["code"], "COMMAND_NOTED");
    assert_eq!(warnings[0]["message"], stderr.trim_end());
}

/// cli.json.04
#[test]
fn cli_json_04_an_artifact_is_enveloped_and_a_written_file_is_not() {
    let (project, scene) = project("envelope-artifact");
    let scene = path(&scene);
    let plain = project.path().join("plain.json");
    let beside = project.path().join("beside.json");

    let ir = data(&run_cli(["compile", scene, "--json"]));
    assert!(ir["irVersion"].is_string(), "{ir}");

    let output = run_cli(["compile", scene, "-o", path(&plain)]);
    assert_eq!(output.status.code(), Some(0));
    let written = data(&run_cli(["compile", scene, "-o", path(&beside), "--json"]));
    assert_eq!(written["output"], path(&beside), "{written}");
    let bytes = std::fs::read(&beside).unwrap();
    assert_eq!(bytes, std::fs::read(&plain).unwrap());
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), ir);

    let run = data(&run_cli(["run", path(&plain), "--json"]));
    assert_eq!(run["exit"], "complete", "{run}");
}

/// cli.json.05
#[test]
fn cli_json_05_only_json_before_a_double_dash_selects_json_mode() {
    let (_project, scene) = project("envelope-mode");
    let after = run_cli(["check", path(&scene), "--", "--json"]);
    assert_eq!(after.status.code(), Some(2), "`--json` is an operand here");
    assert!(after.stdout.is_empty());
    assert!(!after.stderr.is_empty());

    for args in [
        &["schema"][..],
        &["scenario", "graph", "--project", ".", "--format", "json"],
    ] {
        let stdout = run_cli(args).stdout;
        assert!(
            serde_json::from_slice::<Value>(&stdout).is_err(),
            "{args:?} prints no JSON"
        );
    }

    // The mode is read before the command line is.
    let value = answer(&run_cli(["check", "--json", "--no-such-option"]));
    assert_eq!(value["error"]["reason"], "UNKNOWN_ARGUMENT", "{value}");
}

/// cli.json.06: the line protocols are outside the claim.
#[test]
fn cli_json_06_a_stream_is_refused_in_json_mode() {
    let session = "conformance/session/hub-once/project";
    let script = format!("{session}/script.play.yaml");
    let play = ["play", "--project", session, "--script", &script];
    let events = lute(&[&play[..], &["--events"]].concat());
    assert_eq!(events.status.code(), Some(0));
    for line in String::from_utf8(events.stdout).unwrap().lines() {
        let event: Value = serde_json::from_str(line).unwrap();
        assert!(event.get("output").is_some(), "{line}");
    }

    let play = [&play[..], &["--events", "--json"]].concat();
    for args in [
        play.as_slice(),
        &["compile", "--stream", "a.lute", "--json"],
    ] {
        let output = lute(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let value = answer(&output);
        assert_eq!(value["error"]["code"], "INPUT_INVALID", "{value}");
        assert_eq!(value["error"]["reason"], "CONSTRAINT", "{value}");
    }
}

/// cli.failure.01
#[test]
fn cli_failure_01_a_negative_answer_keeps_its_report() {
    let project = TempProject::new("envelope-negative");
    let scene = project.write("broken.lute", BROKEN);
    for (command, code) in [("check", "CHECK_FAILED"), ("trace", "TRACE_FAILED")] {
        let output = run_cli([command, path(&scene), "--json"]);
        assert_eq!(output.status.code(), Some(1));
        let value = answer(&output);
        assert_eq!(value["ok"], false);
        assert_eq!(value["error"]["code"], code, "{value}");
        assert_eq!(value["error"]["refused"], false, "{value}");
        let report = &value["data"];
        let diagnostics = if command == "check" {
            &report["files"][0]["diagnostics"]
        } else {
            &report["diagnostics"]
        };
        assert!(!diagnostics.as_array().unwrap().is_empty(), "{value}");
    }
}

/// cli.failure.02
#[test]
fn cli_failure_02_a_malformed_command_line_says_how() {
    let cases: &[(&[&str], &str, &str)] = &[
        (
            &["trace", "a.lute", "--target", "hero"],
            "UNKNOWN_ARGUMENT",
            "/target",
        ),
        (&["trace"], "MISSING_ARGUMENT", "/file"),
        (
            &[
                "context",
                "conformance/choice-basic/source.lute",
                "--max-items",
                "many",
            ],
            "INVALID_VALUE",
            "/maxItems",
        ),
        (
            &["run", "a.json", "--entry", "one", "--beat", "two"],
            "CONSTRAINT",
            "/beat",
        ),
        (&["trace", "a.lute", "--mock"], "SYNTAX", ""),
        (
            &["test", ".", "--project", "one", "--project", "two"],
            "SYNTAX",
            "",
        ),
    ];
    for (args, reason, field) in cases {
        let value = refused(&args.to_vec_json(), "INPUT_INVALID");
        assert_eq!(value["error"]["reason"], *reason, "{args:?}: {value}");
        assert_eq!(value["error"]["field"], *field, "{args:?}: {value}");
        assert_eq!(value["meta"]["operation"], args[0], "{args:?}: {value}");
    }

    // A caller that named a wrong argument is told the right ones.
    let value = answer(&lute(&["check", "--projet", ".", "--json"]));
    let expected = value["error"]["expected"].as_array().unwrap();
    assert!(expected.contains(&"project".into()), "{value}");
    assert_eq!(value["error"]["suggestions"], json!(["project"]), "{value}");
}

/// A project with one occasion that is raised for no target.
fn occasions_project(tag: &str) -> TempProject {
    let project = TempProject::new(tag);
    project.write(
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { demo.occasions: true }\n",
    );
    project.write(
        "plugins/demo.occasions/plugin.yaml",
        "id: demo.occasions\nversion: 0.3.0\nkind: capability\ndepends: [ { id: lute.core, range: \"^0.0.1\" } ]\nexports:\n  occasions: occasions/\n",
    );
    project.write(
        "plugins/demo.occasions/occasions/game.yaml",
        "occasions:\n  hubVisit: { select: first }\n",
    );
    project
}

/// A refusal of the command line names the argument and the rule, never the
/// value: it may be a secret (ATIP-0006 1.1).
#[test]
fn a_refused_command_line_repeats_no_value() {
    const VALUE: &str = "sw0rdf1sh";
    let range = format!("run.day=1..{VALUE}");
    let axes = format!("{VALUE}@run.day");
    let attached = format!("--json={VALUE}");
    let one_word = format!("--token {VALUE}");
    let colon = format!("--token:{VALUE}");
    let comma = format!("--token,{VALUE}");
    let node = format!("{VALUE}:hall");
    let targeted = format!("hubVisit@{VALUE}");
    let axis = format!("{VALUE}=1");
    let cel = format!("{VALUE} (");

    let project = occasions_project("envelope-refusals");
    let scene = project.write("scene.lute", SCENE);
    let lore = project.write(
        format!("{VALUE}.lute"),
        "---\nkind: lore\nid: notes\n---\n\n<entry id=\"one\" on=\"hubVisit\" category=\"bark\">\n  @narrator: hi\n</entry>\n",
    );
    let script = project.write("plays/x.play.yaml", "steps:\n  - occasion: hubVisit\n");
    project.write("scenes/.keep", "");
    let nested = project.path().join("scenes");
    let ir = project.path().join("scene.json");
    let lore_ir = project.path().join(format!("{VALUE}.json"));
    for (source, artifact) in [(&scene, &ir), (&lore, &lore_ir)] {
        let output = run_cli(["compile", path(source), "-o", path(artifact)]);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
    }
    let outside = TempProject::new("envelope-outside");
    let outside_scene = outside.write(format!("{VALUE}.lute"), SCENE);
    let outside_text = outside.write(format!("{VALUE}.txt"), "");
    outside.write(format!("{VALUE}/scene.lute"), SCENE);
    let outside_dir = outside.path().join(VALUE);
    let fresh = outside.path().join("fresh");
    let p = path(&project);

    let cases: &[&[&str]] = &[
        &[VALUE],
        &["loc", VALUE],
        &["loc", "--password", VALUE],
        &["version", VALUE],
        &["version", &attached],
        &["--explain", VALUE],
        &["explain", "E-SW0RDF1SH"],
        &["check", "--deny", VALUE],
        &["lint", "--deny", VALUE],
        &["context", "a.lute", "--max-items", VALUE],
        &["trace", "a.lute", "--state", VALUE],
        &["trace", "a.lute", "--choice", VALUE],
        &["calendar", "--format", VALUE],
        &["calendar", "--axis", VALUE],
        &["calendar", "--axis", &range],
        &["calendar", "--occasion-axes", VALUE],
        // Spellings 0.48 removed.
        &["check-project", VALUE],
        &["compile-stream", VALUE, "--providers", VALUE],
        &["compile", "--all", VALUE, "-o", VALUE],
        &["calendar", "--occasion", &axes],
        &["impact", VALUE],
        &["new", "scene", VALUE, "--dir", VALUE],
        // An option and its value typed as one word.
        &["check", &one_word],
        &["check-project", &one_word],
        &["check", &colon],
        &["check", &comma],
        // Refused by the command itself, with no name to look up.
        &["schema", VALUE],
        &["schema", "loc", VALUE],
        &["beats", "--project", p, "--occasion", &targeted],
        &["loc", "export", "--project", p, "--format", VALUE],
        &["init", path(&fresh), "--template", VALUE],
        &["refs", "--project", p, "--attr", VALUE],
        &["check", path(&outside_dir)],
        &["compile", path(&outside_scene), "--project", p],
        &["lint", path(&outside_dir), "--project", p],
        &["test", path(&outside_text), "--project", p],
        &["expr", "true", "--project", path(&outside_dir)],
        &["trace", path(&lore)],
        &["context", path(&scene), "--project", p, "--node", &node],
        &["new", "scene", "a", "--project", p, "--target", VALUE],
        &[
            "new",
            "scene",
            "a",
            "--project",
            p,
            "--occasion",
            "hubVisit",
            "--target",
            VALUE,
        ],
        &[
            "new",
            "scene",
            "a",
            "--project",
            path(&outside_dir),
            "--occasion",
            VALUE,
        ],
        &["new", "scene", VALUE, "--project", path(&nested)],
        &["calendar", "--project", p, "--axis", &axis, "--axis", &axis],
        &[
            "calendar",
            "--project",
            p,
            "--axis",
            "run.day=1",
            "--filter",
            &cel,
        ],
        &["run", path(&lore_ir)],
        &["run", path(&ir), "--entry", VALUE],
        &[
            "play",
            "--project",
            p,
            "--script",
            path(&script),
            "--derivation",
            VALUE,
        ],
    ];
    for args in cases {
        let output = lute(&args.to_vec_json());
        let value = answer(&output);
        assert_eq!(value["error"]["refused"], true, "{args:?}: {value}");
        // Refused for its arguments, not for something met before them.
        let code = value["error"]["code"].as_str().unwrap();
        assert!(
            ["INPUT_INVALID", "OPERATION_NOT_FOUND", "OPERATION_REQUIRED"].contains(&code),
            "{args:?}: {value}"
        );
        let line = String::from_utf8_lossy(&output.stdout).to_lowercase();
        assert!(!line.contains(VALUE), "{args:?}: {line}");
    }

    // The option is named without what was typed after it, and the known
    // values of one that has them are listed.
    let unknown = lute(&["check", "--token", VALUE, "--json"]);
    let unknown_stdout = String::from_utf8_lossy(&unknown.stdout).to_lowercase();
    assert!(!unknown_stdout.contains(VALUE), "{unknown_stdout}");
    let value = answer(&unknown);
    assert_eq!(value["error"]["field"], "/token", "{value}");

    let value = answer(&lute(&["check", &one_word, "--json"]));
    assert_eq!(value["error"]["reason"], "SYNTAX", "{value}");
    assert_eq!(value["error"]["field"], "", "{value}");
    let value = answer(&lute(&[
        "init",
        path(&fresh),
        "--template",
        VALUE,
        "--json",
    ]));
    assert_eq!(
        value["error"]["expected"],
        json!(["minimal", "investigation", "beats"]),
        "{value}"
    );
}

/// The same for the axes, occasions and filter of `calendar`, over a project
/// that declares what the options name.
#[test]
fn a_refused_calendar_repeats_no_value() {
    const VALUE: &str = "sw0rdf1sh";
    let clock = "conformance/session/clock-raises/project";
    let day = "run.day=1";
    let cases: [(&[&str], String); 10] = [
        // A value the axis does not take.
        (&["--axis"], format!("clock={VALUE}")),
        (&["--axis"], format!("run.day={VALUE}")),
        (&["--axis"], format!("run.day=1,{VALUE}")),
        // What an occasion's axes list names or holds.
        (&["--axis", day, "--occasion-axes"], format!("tick={VALUE}")),
        (
            &["--axis", day, "--occasion-axes"],
            format!("tick=run.day={VALUE}"),
        ),
        (
            &["--axis", day, "--occasion-axes"],
            format!("tick={VALUE},,"),
        ),
        (
            &["--axis", "clock", "--occasion-axes"],
            format!("tick=clock.day={VALUE}"),
        ),
        (
            &["--axis", "clock", "--occasion-axes"],
            format!("tick=clock.slot={VALUE}"),
        ),
        // The filter: one that does not parse, and one no cell decides.
        (&["--axis", day, "--filter"], format!("({VALUE}")),
        (&["--axis", day, "--filter"], format!("{VALUE} == 1")),
    ];
    for (options, value) in &cases {
        let mut args = vec!["calendar", "--project", clock, "--json"];
        args.extend_from_slice(options);
        args.push(value);
        let output = lute(&args);
        let answer = answer(&output);
        assert_eq!(
            answer["error"]["code"], "INPUT_INVALID",
            "{args:?}: {answer}"
        );
        let line = String::from_utf8_lossy(&output.stdout);
        assert!(!line.contains(VALUE), "{args:?}: {line}");
    }
}

/// `lute explain <CODE> --json` answers in an ATIP envelope, and the removed
/// root `--explain` spelling is refused cleanly at exit 2.
#[test]
fn explain_subcommand_answers_in_json_and_old_flag_is_refused() {
    let ok = answer(&lute(&["explain", "E-SET-SHAPE", "--json"]));
    assert_eq!(ok["ok"], true, "{ok}");
    assert_eq!(ok["meta"]["operation"], "explain", "{ok}");
    assert_eq!(ok["data"]["code"], "E-SET-SHAPE", "{ok}");

    for args in [
        ["--explain", "E-SET-SHAPE", "--json"],
        ["--json", "--explain", "E-SET-SHAPE"],
    ] {
        let out = lute(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let value = answer(&out);
        assert_eq!(value["error"]["refused"], true, "{value}");
    }
}

/// A name looked up in the project is refused under the option that carried
/// it.
#[test]
fn a_name_the_project_does_not_have_is_refused_under_its_option() {
    let arcia = "docs/examples/arcia-project";
    let cases: [(&[&str], &str); 3] = [
        (
            &["beats", "--project", arcia, "--occasion", "nope"],
            "/occasion",
        ),
        (
            &[
                "scenario",
                "reach",
                "--project",
                arcia,
                "--node",
                "scene:nope",
            ],
            "/node",
        ),
        (
            &["calendar", "--project", arcia, "--filter", "("],
            "/filter",
        ),
    ];
    for (args, field) in cases {
        let value = refused(&args.to_vec_json(), "INPUT_INVALID");
        assert_eq!(value["error"]["reason"], "INVALID_VALUE", "{value}");
        assert_eq!(value["error"]["field"], field, "{value}");
    }
}

/// An answer nobody can read fails a command that ran; a refusal stays one.
#[cfg(target_os = "linux")]
#[test]
fn an_answer_that_cannot_be_written_fails_the_call() {
    let (project, _) = project("envelope-full");
    let ran = ["check", "--project", path(&project), "--json"];
    let refused = ["check", "--json", "--no-such-option"];
    for (args, exit) in [(&ran[..], 1), (&refused[..], 2)] {
        let full = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("open /dev/full");
        let status = Command::new(BIN)
            .args(args)
            .stdout(full)
            .status()
            .expect("run lute CLI");
        assert_eq!(status.code(), Some(exit), "{args:?}");
    }
}

/// cli.failure.03
#[test]
fn cli_failure_03_an_unknown_or_missing_command_lists_the_commands() {
    let value = refused(&["chek", "--json"], "OPERATION_NOT_FOUND");
    let expected = value["error"]["expected"].as_array().unwrap();
    assert!(expected.contains(&"check".into()), "{value}");
    assert!(value["meta"].get("operation").is_none(), "{value}");
    assert!(value["error"].get("field").is_none(), "{value}");

    let value = answer(&lute(&["--json"]));
    assert_eq!(value["error"]["code"], "OPERATION_REQUIRED", "{value}");
    assert!(
        value["error"]["expected"]
            .as_array()
            .unwrap()
            .contains(&"check".into())
    );

    let value = answer(&lute(&["loc", "--json"]));
    assert_eq!(value["error"]["code"], "OPERATION_REQUIRED", "{value}");
    assert_eq!(
        value["error"]["expected"],
        json!(["loc.export", "loc.import", "loc.report"])
    );
}

/// cli.failure.04
#[test]
fn cli_failure_04_a_path_that_cannot_be_read_is_named() {
    let project = TempProject::new("envelope-paths");
    project.write("lute.project.yaml", PROJECT);
    let dir = path(&project);
    let absent = project.path().join("absent");
    let absent = path(&absent);
    let malformed = project.write("bad.play.yaml", "steps: [");
    let malformed = path(&malformed);
    let ir = project.write("bad.json", "{");
    let ir = path(&ir);
    let mock = project.write("bad.mock.yaml", "facts: [");
    let mock = path(&mock);
    let scene = project.write("scene.lute", SCENE);
    let scene = path(&scene);

    let cases: &[(&[&str], &str, &str)] = &[
        (&["check", absent], "PATH_NOT_FOUND", absent),
        (&["check", "--project", absent], "PATH_NOT_FOUND", absent),
        (&["trace", absent], "PATH_NOT_FOUND", absent),
        (&["compile", absent], "PATH_NOT_FOUND", absent),
        (&["run", absent], "PATH_NOT_FOUND", absent),
        (
            &["play", "--project", dir, "--script", absent],
            "PATH_NOT_FOUND",
            absent,
        ),
        (&["calendar", "--project", absent], "PATH_NOT_FOUND", absent),
        (&["test", "--project", absent], "PATH_NOT_FOUND", absent),
        (&["lore", "--project", absent], "PATH_NOT_FOUND", absent),
        (&["doctor", "--project", absent], "PATH_NOT_FOUND", absent),
        (
            &["loc", "report", "--project", absent],
            "PATH_NOT_FOUND",
            absent,
        ),
        (&["trace", dir], "PATH_INVALID", dir),
        (&["run", dir], "PATH_INVALID", dir),
        (&["run", ir], "DOCUMENT_INVALID", ir),
        (&["trace", scene, "--mock", mock], "DOCUMENT_INVALID", mock),
        (
            &["play", "--project", dir, "--script", malformed],
            "DOCUMENT_INVALID",
            malformed,
        ),
        (
            &["calendar", "--project", dir, "--script", malformed],
            "DOCUMENT_INVALID",
            malformed,
        ),
        (&["patch", "--project", dir, ir], "PATCH_EDIT_INVALID", ir),
    ];
    for (args, code, named) in cases {
        let value = refused(&args.to_vec_json(), code);
        let message = value["error"]["message"].as_str().unwrap();
        assert!(message.contains(named), "{args:?}: {message}");
        assert_eq!(
            value["error"]["x-lute"]["path"], *named,
            "{args:?}: {value}"
        );
    }
}

/// A project that does not resolve fails `check --project` with the cause in
/// the report, not only beside it.
#[test]
fn a_project_that_does_not_resolve_is_named_in_the_check_report() {
    let cases = [
        (
            "defaultProfile: absent\nprofiles:\n  core:\n    plugins: {}\n",
            "E-PROFILE-UNKNOWN",
        ),
        (
            "pluginsDir: plugins/\ndefaultProfile: core\nprofiles:\n  core:\n    plugins: { absent.plugin: true }\n",
            "E-PLUGIN-MISSING-ACTIVE",
        ),
    ];
    for (manifest, code) in cases {
        let project = TempProject::new("envelope-unresolved");
        project.write("lute.project.yaml", manifest);
        project.write("scene.lute", SCENE);
        let output = run_cli(["check", "--project", path(&project), "--json"]);
        assert_eq!(output.status.code(), Some(1));
        let value = answer(&output);
        assert_eq!(value["error"]["code"], "CHECK_FAILED", "{value}");
        let rows = value["data"]["project_diagnostics"].as_array().unwrap();
        let named: Vec<&Value> = rows.iter().filter(|d| d["code"] == code).collect();
        assert_eq!(named.len(), 1, "{value}");
        assert!(
            named[0]["path"]
                .as_str()
                .unwrap()
                .ends_with("lute.project.yaml"),
            "{value}"
        );
        // What the report carries is not a warning beside it.
        assert!(
            !value["meta"]["warnings"].to_string().contains(code),
            "{value}"
        );
    }
}

/// cli.failure.06
#[test]
fn cli_failure_06_a_walk_that_stops_short_keeps_its_transcript() {
    let project = TempProject::new("envelope-incomplete");
    let scene = project.write(
        "scene.lute",
        "---\nkind: scene\nid: hall\ntitle: Hall\nstate:\n  run.y: { type: string }\n---\n\n\
         ## Start\n\n<match subject=\"run.y\">\n<when test=\"$ == 'x'\">\n@narrator: x\n</when>\n\
         <otherwise>\n@narrator: y\n</otherwise>\n</match>\n",
    );
    let output = run_cli(["trace", path(&scene), "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let value = answer(&output);
    assert_eq!(value["error"]["code"], "TRACE_INCOMPLETE", "{value}");
    assert_eq!(value["error"]["refused"], false, "{value}");
    assert!(
        !value["data"]["unresolved"].as_array().unwrap().is_empty(),
        "{value}"
    );
}

/// cli.failure.08
#[test]
fn cli_failure_08_a_text_mode_refusal_is_on_stderr() {
    for args in [&["chek"][..], &["check", "/no/such.lute"], &["loc"]] {
        let output = lute(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
    }
}

/// `args` with `--json` after them.
trait InJsonMode<'a> {
    fn to_vec_json(&self) -> Vec<&'a str>;
}

impl<'a> InJsonMode<'a> for [&'a str] {
    fn to_vec_json(&self) -> Vec<&'a str> {
        let mut args = self.to_vec();
        args.push("--json");
        args
    }
}

/// #445: a report without what a plugin that does not load declares is not
/// one to read, so each command says why and answers negatively.
#[test]
fn a_plugin_that_does_not_load_fails_every_project_report() {
    let project = TempProject::new("envelope-broken-plugin");
    project.write(
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: g\nprofiles:\n  g:\n    plugins: { p: true }\n",
    );
    project.write(
        "plugins/p/plugin.yaml",
        "id: p\nversion: 0.1.0\nkind: capability\ndepends: [ { id: lute.core, range: \"^0.0.1\" } ]\n\
         exports:\n  occasions: missing/\n",
    );
    for name in ["a", "b"] {
        project.write(
            format!("{name}.lute"),
            &format!(
                "---\nkind: scene\nid: {name}\nstate:\n  run.{name}: {{ type: bool, default: false }}\n\
                 ---\n## Shot 1.\n@narrator: Hi.\n"
            ),
        );
    }
    let p = path(&project);
    let cases: &[&[&str]] = &[
        &["beats", "--project", p],
        &["scenario", "graph", "--project", p],
        &["lore", "--project", p],
        &["constraints", "--project", p],
        &["impact", "--project", p, "--node", "state:run.a"],
    ];
    for args in cases {
        let output = run_cli(args.iter().copied().chain(["--json"]));
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let value = answer(&output);
        let codes: Vec<&str> = value["data"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["code"].as_str().unwrap())
            .collect();
        assert_eq!(
            codes,
            ["E-PLUGIN-MISSING-ACTIVE", "E-PLUGIN-MISSING-EXPORT"],
            "{args:?}: {value}"
        );
        let text = run_cli(args.iter().copied());
        assert_eq!(text.status.code(), Some(1), "{args:?}");
        assert!(
            String::from_utf8_lossy(&text.stdout).contains("E-PLUGIN-MISSING-EXPORT"),
            "{args:?}: {text:?}"
        );
    }
}

/// #349: a manifest that does not load is a negative answer, with its
/// diagnostic, from every command that reports on the project's model.
#[test]
fn a_manifest_that_does_not_load_fails_beats_scenario_lore_and_impact() {
    let project = TempProject::new("envelope-broken-manifest");
    project.write("lute.project.yaml", "x: [\n");
    project.write(
        "a.lute",
        "---\nkind: lore\nid: notes\n---\n\n<entry id=\"a\" on=\"visit\">\n  @narrator: A.\n</entry>\n",
    );
    let p = path(&project);
    let cases: &[(&[&str], &str)] = &[
        (&["beats", "--project", p], "BEATS_FAILED"),
        (&["scenario", "graph", "--project", p], "SCENARIO_FAILED"),
        (&["lore", "--project", p], "LORE_FAILED"),
        (
            &["impact", "--project", p, "--node", "occasion:visit"],
            "IMPACT_FAILED",
        ),
    ];
    for (args, code) in cases {
        let output = run_cli(args.iter().copied().chain(["--json"]));
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let value = answer(&output);
        assert_eq!(value["error"]["code"], *code, "{args:?}: {value}");
        let diagnostic = &value["data"]["diagnostics"][0];
        assert_eq!(diagnostic["code"], "E-MANIFEST", "{args:?}: {value}");
        assert!(
            diagnostic["path"]
                .as_str()
                .is_some_and(|path| path.ends_with("lute.project.yaml")),
            "{args:?}: {value}"
        );

        let text = run_cli(*args);
        assert_eq!(text.status.code(), Some(1), "{args:?}");
        assert!(
            String::from_utf8_lossy(&text.stdout).contains("error [E-MANIFEST]"),
            "{args:?}: {text:?}"
        );
    }
}
