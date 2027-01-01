//! ATIP 2.0 CLI L1 acceptance tests (`cli-atip-l1`, flows F1–F4).

use crate::support;

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::json;
use support::{BIN, TempProject, answer, run_cli};

const PROJECT_YAML: &str = "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n";
const SCENE_LUTE: &str =
    "---\nkind: scene\nid: intro\ntitle: Intro\n---\n\n## Start\n\n@narrator: Hello.\n";

fn sample_project(tag: &str) -> (TempProject, String) {
    let dir = TempProject::new(tag);
    dir.write("lute.project.yaml", PROJECT_YAML);
    let scene = dir.write("scenes/intro.lute", SCENE_LUTE);
    let scene_str = scene.to_str().expect("UTF-8 path").to_string();
    (dir, scene_str)
}

/// F1: `lute schema --json` and every L1 query returns the projected catalog,
/// schemas, effect/idempotency metadata, and error/warning registries.
#[test]
fn cli_l1_01_schema_queries_return_projected_l1_catalog() {
    let tree = answer(&run_cli(["schema", "--json"]));
    assert_eq!(tree["ok"], true, "{tree}");
    assert_eq!(tree["meta"]["contract"], "atip/2");
    assert_eq!(tree["meta"]["contractVersion"], "2.0");
    assert_eq!(tree["meta"]["schemaVersion"], "2.0");
    assert_eq!(tree["meta"]["operation"], "schema");
    assert_eq!(tree["data"]["kind"], "tree");
    assert_eq!(tree["data"]["level"], "L1");
    assert_eq!(tree["data"]["binding"], "cli");
    assert_eq!(tree["data"]["surface"], "v1");

    let op = answer(&run_cli(["schema", "tag", "--json"]));
    assert_eq!(op["data"]["kind"], "operation", "{op}");
    assert_eq!(op["data"]["operation"], "tag");
    assert_eq!(op["data"]["effect"], "write");
    assert_eq!(op["data"]["idempotency"], "replay-safe");
    assert!(op["data"]["input"]["maxBytes"].is_number(), "{op}");

    let col = answer(&run_cli(["schema", "--collection", "scenario", "--json"]));
    assert_eq!(col["data"]["kind"], "collection", "{col}");
    assert_eq!(col["data"]["collection"], "scenario");
    let ops: Vec<&str> = col["data"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["operation"].as_str().unwrap())
        .collect();
    assert_eq!(
        ops,
        [
            "scenario.envelope",
            "scenario.graph",
            "scenario.knowledge",
            "scenario.reach"
        ]
    );

    let schemas = answer(&run_cli(["schema", "check", "--schemas", "--json"]));
    assert_eq!(schemas["data"]["kind"], "schemas", "{schemas}");
    assert!(schemas["data"]["schemas"].is_object(), "{schemas}");

    let errors = answer(&run_cli(["schema", "--errors", "--json"]));
    assert_eq!(errors["data"]["kind"], "errors", "{errors}");
    let codes: Vec<&str> = errors["data"]["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"INPUT_CONFLICT"), "{codes:?}");
    assert!(codes.contains(&"INPUT_TOO_LARGE"), "{codes:?}");

    let one_err = answer(&run_cli(["schema", "--error", "INPUT_CONFLICT", "--json"]));
    assert_eq!(one_err["data"]["kind"], "error", "{one_err}");
    assert_eq!(one_err["data"]["error"]["code"], "INPUT_CONFLICT");

    let warnings = answer(&run_cli(["schema", "--warnings", "--json"]));
    assert_eq!(warnings["data"]["kind"], "warnings", "{warnings}");
    let one_warn = answer(&run_cli(["schema", "--warning", "COMMAND_NOTED", "--json"]));
    assert_eq!(one_warn["data"]["kind"], "warning", "{one_warn}");
    assert_eq!(one_warn["data"]["warning"]["code"], "COMMAND_NOTED");

    let search = answer(&run_cli(["schema", "--search", "validate scene", "--json"]));
    assert_eq!(search["data"]["kind"], "tree", "{search}");
    assert_eq!(search["data"]["query"], "validate scene", "{search}");
    assert!(
        !search["data"]["operations"].as_array().unwrap().is_empty(),
        "{search}"
    );
}

/// F1 failure paths: unknown operation, unknown collection, unknown error,
/// unknown warning, and invalid flag combinations all refuse at exit 2.
#[test]
fn cli_l1_02_schema_unknown_targets_and_conflicts_refuse() {
    let cases: &[(&[&str], &str)] = &[
        (&["schema", "no-such-op", "--json"], "OPERATION_NOT_FOUND"),
        (
            &["schema", "--collection", "nope", "--json"],
            "OPERATION_NOT_FOUND",
        ),
        (&["schema", "--error", "NO_SUCH", "--json"], "INPUT_INVALID"),
        (
            &["schema", "--warning", "NO_SUCH", "--json"],
            "INPUT_INVALID",
        ),
        (&["schema", "--schemas", "--json"], "INPUT_INVALID"),
        (
            &["schema", "--errors", "--warnings", "--json"],
            "INPUT_INVALID",
        ),
    ];
    for (args, code) in cases {
        let out = run_cli(args.iter().copied());
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
        let body = answer(&out);
        assert_eq!(body["error"]["code"], *code, "{args:?}: {body}");
        assert_eq!(body["error"]["refused"], true, "{args:?}: {body}");
    }
}

/// F2: `--input <JSON|FILE|->` works inline, from a file, and from stdin,
/// and merges disjoint flags with `--input`.
#[test]
fn cli_l1_03_input_inline_file_stdin_and_flag_merge() {
    let (project, scene) = sample_project("l1-input-ok");
    let dir = project.path().to_str().unwrap();

    // Inline JSON
    let inline = run_cli([
        "check",
        "--input",
        &json!({ "project": dir }).to_string(),
        "--json",
    ]);
    assert_eq!(inline.status.code(), Some(0), "{inline:?}");
    assert_eq!(answer(&inline)["ok"], true);

    // File path
    let input_file = project.write("req.json", &json!({ "files": [scene] }).to_string());
    let from_file = run_cli([
        "check",
        "--input",
        input_file.to_str().unwrap(),
        "--project",
        dir,
        "--json",
    ]);
    assert_eq!(from_file.status.code(), Some(0), "{from_file:?}");
    assert_eq!(answer(&from_file)["ok"], true);

    // Stdin (`-`) with disjoint flag merge
    let mut child = Command::new(BIN)
        .args([
            "scenario",
            "reach",
            "--project",
            dir,
            "--input",
            "-",
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(br#"{"node":"scene:intro"}"#)
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let body = answer(&out);
    assert_eq!(body["ok"], true, "{body}");
    assert_eq!(body["meta"]["operation"], "scenario.reach");
}

/// F2 failure paths: conflicts return `INPUT_CONFLICT`; framing errors return
/// `INPUT_INVALID` with the exact ATIP-0034 reasons (`UNREADABLE`, `EMPTY`,
/// `NOT_JSON`, `BATCH_UNSUPPORTED`, `NOT_OBJECT`).
#[test]
fn cli_l1_04_input_conflict_and_framing_refusals() {
    let (project, _) = sample_project("l1-input-err");
    let dir = project.path().to_str().unwrap();

    // Disjoint overlap with differing values -> INPUT_CONFLICT
    let conflict = run_cli([
        "check",
        "--project",
        dir,
        "--input",
        r#"{"project":"other"}"#,
        "--json",
    ]);
    assert_eq!(conflict.status.code(), Some(2));
    let body = answer(&conflict);
    assert_eq!(body["error"]["code"], "INPUT_CONFLICT", "{body}");
    assert_eq!(body["error"]["field"], "/project", "{body}");

    // Framing refusals via inline JSON and file
    let empty_file = project.write("empty.json", "");
    let not_obj_file = project.write("not_obj.json", "42");
    let missing_file = project.path().join("missing.json");
    let cases: &[(&[&str], &str)] = &[
        (
            &["check", "--input", missing_file.to_str().unwrap(), "--json"],
            "UNREADABLE",
        ),
        (
            &["check", "--input", empty_file.to_str().unwrap(), "--json"],
            "EMPTY",
        ),
        (&["check", "--input", "{bad json", "--json"], "NOT_JSON"),
        (&["check", "--input", "[{}]", "--json"], "BATCH_UNSUPPORTED"),
        (
            &["check", "--input", not_obj_file.to_str().unwrap(), "--json"],
            "NOT_OBJECT",
        ),
    ];
    for (args, reason) in cases {
        let out = run_cli(args.iter().copied());
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
        let body = answer(&out);
        assert_eq!(body["error"]["code"], "INPUT_INVALID", "{args:?}: {body}");
        assert_eq!(body["error"]["reason"], *reason, "{args:?}: {body}");
    }
}

/// F3: All six cleaned CLI surfaces work as specified.
#[test]
fn cli_l1_05_six_cleaned_cli_surfaces_work() {
    let (project, scene) = sample_project("l1-surface");
    let dir = project.path().to_str().unwrap();

    // 1. `lute explain <CODE> [--json]`
    let exp = answer(&run_cli(["explain", "E-SET-SHAPE", "--json"]));
    assert_eq!(exp["ok"], true, "{exp}");
    assert_eq!(exp["meta"]["operation"], "explain");
    assert_eq!(exp["data"]["code"], "E-SET-SHAPE");

    // 2. `lute scenario graph [--facts]`
    let graph = answer(&run_cli([
        "scenario",
        "graph",
        "--project",
        dir,
        "--facts",
        "--json",
    ]));
    assert_eq!(graph["ok"], true, "{graph}");
    assert_eq!(graph["meta"]["operation"], "scenario.graph");

    // 3. `lute scenario reach --endings`
    let endings = answer(&run_cli([
        "scenario",
        "reach",
        "--project",
        dir,
        "--endings",
        "--json",
    ]));
    assert_eq!(endings["ok"], true, "{endings}");
    assert_eq!(endings["meta"]["operation"], "scenario.reach");

    // 4. `lute calendar --filter <EXPR>`
    let cal = run_cli(["calendar", "--project", dir, "--filter", "true", "--json"]);
    assert_eq!(cal.status.code(), Some(0), "{cal:?}");
    assert_eq!(answer(&cal)["meta"]["operation"], "calendar");

    // 5. `lute tag --renumber --apply`
    let tag = run_cli(["tag", &scene, "--renumber", "--apply", "--json"]);
    assert_eq!(tag.status.code(), Some(0), "{tag:?}");
    assert_eq!(answer(&tag)["meta"]["operation"], "tag");

    // 6. `lute constraints --scripts` & `lute context --scripts`
    let script = project.write("s.play.yaml", "steps: []\n");
    let script_str = script.to_str().unwrap();
    let con = run_cli([
        "constraints",
        "--project",
        dir,
        "--scripts",
        script_str,
        "--json",
    ]);
    assert_eq!(con.status.code(), Some(0), "{con:?}");
    let ctx = run_cli([
        "context",
        &scene,
        "--project",
        dir,
        "--scripts",
        script_str,
        "--json",
    ]);
    assert_eq!(ctx.status.code(), Some(0), "{ctx:?}");
}

/// F3 failure paths: bare `scenario --json` refuses with `OPERATION_REQUIRED`;
/// removed spellings refuse at exit 2 with a hint.
#[test]
fn cli_l1_06_bare_scenario_and_removed_spellings_refuse() {
    let bare = run_cli(["scenario", "--json"]);
    assert_eq!(bare.status.code(), Some(2));
    assert!(bare.stderr.is_empty());
    let body = answer(&bare);
    assert_eq!(body["error"]["code"], "OPERATION_REQUIRED", "{body}");
    assert_eq!(
        body["error"]["expected"],
        json!([
            "scenario.envelope",
            "scenario.graph",
            "scenario.knowledge",
            "scenario.reach"
        ])
    );

    let removed_flags: &[&[&str]] = &[
        &["calendar", "--where", "true", "--json"],
        &["tag", "a.lute", "--renumber", "--commit", "--json"],
        &["constraints", "--script", "a.yaml", "--json"],
        &["context", "a.lute", "--script", "a.yaml", "--json"],
    ];
    for args in removed_flags {
        let out = run_cli(args.iter().copied());
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
        let body = answer(&out);
        assert_eq!(body["error"]["code"], "INPUT_INVALID", "{args:?}: {body}");
        assert!(body["error"].get("hint").is_some(), "{args:?}: {body}");
    }

    let endings_val = run_cli(["scenario", "reach", "--endings=foo", "--json"]);
    assert_eq!(endings_val.status.code(), Some(2));
    assert!(endings_val.stderr.is_empty());
    let body = answer(&endings_val);
    assert_eq!(body["error"]["code"], "INPUT_INVALID", "{body}");
    assert_eq!(body["error"]["reason"], "SYNTAX", "{body}");
}

/// F3 help & version: `--help` names `lute schema --json` (ATIP-0035 §1.3),
/// and `--help --json` / `--version --json` return ATIP-0035 §1.2 refusals.
#[test]
fn cli_l1_07_help_points_to_schema_and_help_json_refuses() {
    for help_args in [
        &["--help"][..],
        &["check", "--help"],
        &["scenario", "--help"],
    ] {
        let out = run_cli(help_args.iter().copied());
        assert_eq!(out.status.code(), Some(0), "{help_args:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let first = stdout.lines().next().unwrap_or_default();
        assert!(
            first.contains("lute schema --json"),
            "{help_args:?}: first line must point at `lute schema --json`, got: {first}"
        );
    }

    // Bare `lute` in text mode prints help (while bare `lute --json` refuses with OPERATION_REQUIRED).
    let bare_text = run_cli(std::iter::empty::<&str>());
    assert_eq!(bare_text.status.code(), Some(2));
    let bare_stderr = String::from_utf8_lossy(&bare_text.stderr);
    assert!(
        bare_stderr.contains("lute schema --json") && bare_stderr.contains("Usage:"),
        "bare `lute` should print help text, got stderr: {bare_stderr}"
    );
    let bare_json = run_cli(["--json"]);
    assert_eq!(bare_json.status.code(), Some(2));
    assert_eq!(answer(&bare_json)["error"]["code"], "OPERATION_REQUIRED");

    for json_help in [
        &["--help", "--json"][..],
        &["check", "--help", "--json"],
        &["--version", "--json"],
    ] {
        let out = run_cli(json_help.iter().copied());
        assert_eq!(out.status.code(), Some(2), "{json_help:?}");
        assert!(out.stderr.is_empty(), "{json_help:?}");
        let body = answer(&out);
        assert_eq!(
            body["error"]["code"], "INPUT_INVALID",
            "{json_help:?}: {body}"
        );
        assert_eq!(body["error"]["refused"], true, "{json_help:?}: {body}");
    }
}
