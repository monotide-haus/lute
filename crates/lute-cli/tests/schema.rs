//! ATIP 2.0 CLI L1 `lute schema`: describes the projected command tree,
//! collections, operations, arguments, constraints, outputs, schemas, and
//! error/warning registries under `data` with `--json`.

use crate::support;

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn lute(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(BIN).args(args).output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// The `data` of `lute schema <args...> --json`.
fn schema(args: &[&str]) -> Value {
    let mut full = vec!["schema"];
    full.extend_from_slice(args);
    full.push("--json");
    let out = support::run_cli(&full);
    assert_eq!(out.status.code(), Some(0), "lute {full:?}: {out:?}");
    let answer = support::answer(&out);
    assert_eq!(answer["meta"]["operation"], "schema", "{answer}");
    assert_eq!(answer["meta"]["schemaVersion"], "2.0", "{answer}");
    answer["data"].clone()
}

/// The `--long` options a `--help` page lists (minus `--help`/`--version`).
fn help_options(path: &[&str]) -> BTreeSet<String> {
    let mut args: Vec<&str> = path.to_vec();
    args.push("--help");
    let (code, stdout, _) = lute(&args);
    assert_eq!(code, 0, "lute {args:?}");
    let options = stdout.split("\nOptions:\n").nth(1).unwrap_or_default();
    options
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let line = line
                .strip_prefix('-')
                .filter(|l| l.len() > 1 && l.as_bytes()[1] == b',')
                .map_or(line, |l| l[2..].trim_start());
            line.strip_prefix("--")
                .map(|rest| format!("--{}", rest.split([' ', '<', '[', '=']).next().unwrap()))
        })
        .filter(|o| o != "--help" && o != "--version")
        .collect()
}

/// The command names a `--help` page lists (minus `help`).
fn help_commands(path: &[&str]) -> Vec<String> {
    let mut args: Vec<&str> = path.to_vec();
    args.push("--help");
    let (_, stdout, _) = lute(&args);
    let Some(section) = stdout.split("\nCommands:\n").nth(1) else {
        return Vec::new();
    };
    section
        .lines()
        .take_while(|l| l.starts_with("  "))
        .map(|l| l.split_whitespace().next().unwrap().to_string())
        .filter(|name| name != "help")
        .collect()
}

fn camel_to_kebab(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

#[test]
fn the_top_level_tree_matches_the_help_command_list() {
    let tree = schema(&[]);
    assert_eq!(tree["kind"], "tree", "{tree}");
    assert_eq!(tree["level"], "L1", "{tree}");
    assert_eq!(tree["binding"], "cli", "{tree}");
    assert_eq!(tree["surface"], "v1", "{tree}");

    let mut catalog_top: BTreeSet<String> = tree["collections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["collection"].as_str().unwrap().to_string())
        .collect();
    for op in tree["operations"].as_array().unwrap() {
        let op_id = op["operation"].as_str().unwrap();
        if !op_id.contains('.') {
            catalog_top.insert(op_id.to_string());
        }
    }
    let help_top: BTreeSet<String> = help_commands(&[]).into_iter().collect();
    assert_eq!(catalog_top, help_top);
    assert!(catalog_top.contains("schema"));
    assert!(catalog_top.contains("explain"));

    let scenario = tree["collections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["collection"] == "scenario")
        .unwrap();
    assert!(
        scenario["summary"]
            .as_str()
            .unwrap()
            .starts_with("Report project connectivity")
    );
}

#[test]
fn every_operation_describes_every_option_its_help_lists() {
    let tree = schema(&[]);
    let shared: BTreeMap<String, Value> = tree["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["name"].as_str().unwrap().to_string(), a.clone()))
        .collect();

    let mut ops: Vec<String> = tree["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["operation"].as_str().unwrap().to_string())
        .filter(|op| !op.contains('.'))
        .collect();
    for col in tree["collections"].as_array().unwrap() {
        let name = col["collection"].as_str().unwrap();
        let col_doc = schema(&["--collection", name]);
        let col_ops: Vec<String> = col_doc["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["operation"].as_str().unwrap().to_string())
            .collect();
        let mut expected_subs: Vec<String> = col_ops
            .iter()
            .map(|op| op.split('.').nth(1).unwrap().to_string())
            .collect();
        expected_subs.sort();
        let mut help_subs = help_commands(&[name]);
        help_subs.sort();
        assert_eq!(expected_subs, help_subs, "subcommands of `{name}`");
        ops.extend(col_ops);
    }
    assert!(ops.len() > 30, "{ops:?}");

    for op_id in ops {
        let doc = schema(&[&op_id]);
        assert_eq!(doc["kind"], "operation", "{op_id}: {doc}");
        assert_eq!(doc["operation"], op_id);

        let mut options: BTreeSet<String> = BTreeSet::from(["--json".into(), "--input".into()]);
        for raw in doc["arguments"].as_array().map_or(&[][..], Vec::as_slice) {
            let arg = match raw {
                Value::String(name) => &shared[name],
                obj => obj,
            };
            if arg["cli"]["position"].is_number() {
                continue;
            }
            let flag = format!("--{}", camel_to_kebab(arg["name"].as_str().unwrap()));
            options.insert(flag);
        }
        let words: Vec<&str> = op_id.split('.').collect();
        assert_eq!(options, help_options(&words), "options of `{op_id}`");

        let has_patch_inputs = doc
            .get("x-lute")
            .and_then(|x| x.get("inputs"))
            .and_then(Value::as_array)
            .is_some_and(|inputs| inputs.len() == 1);
        assert_eq!(
            has_patch_inputs,
            op_id == "patch",
            "x-lute.inputs of `{op_id}`"
        );
    }
}

/// cli.schema.01: schema describes operations, arguments, effects, and outputs.
#[test]
fn cli_schema_01_schema_lists_the_commands_and_describes_one() {
    let tree = schema(&[]);
    assert!(
        tree["operations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["operation"] == "check"),
        "{tree}"
    );
    let check = schema(&["check"]);
    assert_eq!(check["effect"], "read");
    assert!(check.get("idempotency").is_none(), "{check}");
    let files = check["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str) == Some("files"))
        .unwrap();
    assert_eq!(files["cli"]["valueName"], "FILE");
    assert_eq!(files["cli"]["position"], 0);
    assert_eq!(files["repeatable"], true);
    assert!(
        check["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "deny"),
        "shared deny argument referenced: {check}"
    );
    assert_eq!(
        check["outputs"][0]
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("report"),
        "report"
    );
    assert_eq!(
        check["outputs"][0]
            .get("schemaVersion")
            .and_then(Value::as_str)
            .unwrap_or("1.0"),
        "1.0"
    );

    let reach = schema(&["scenario.reach"]);
    let args = reach["arguments"].as_array().unwrap();
    assert!(
        args.iter()
            .any(|a| a.get("name").and_then(Value::as_str) == Some("format")),
        "scenario.reach has format: {reach}"
    );
    let endings = args
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str) == Some("endings"))
        .unwrap();
    assert_eq!(endings["valueType"], "boolean");
    assert!(
        args.iter()
            .any(|a| a.get("name").and_then(Value::as_str) == Some("occasion")),
        "scenario.reach has --occasion: {reach}"
    );

    for (op, effect, idempotency, version) in [
        ("tag", "write", Some("replay-safe"), "1.0"),
        ("fix", "write", Some("replay-safe"), "1.0"),
        ("fmt", "write", Some("replay-safe"), "1.1"),
        ("catalog.refresh", "write", Some("replay-safe"), "1.0"),
        ("init", "write", Some("once"), "1.0"),
        ("new.scene", "write", Some("once"), "1.0"),
        ("new.quest", "write", Some("once"), "1.0"),
        ("new.lore", "write", Some("once"), "1.0"),
        ("new.schema", "write", Some("once"), "1.0"),
        ("loc.import", "write", Some("replay-safe"), "1.0"),
        ("constraints", "read", None, "1.0"),
        ("explain", "read", None, "1.0"),
    ] {
        let doc = schema(&[op]);
        assert_eq!(doc["effect"], effect, "{op}: {doc}");
        assert_eq!(
            doc.get("idempotency").and_then(Value::as_str),
            idempotency,
            "{op}: {doc}"
        );
        assert_eq!(
            doc["outputs"][0]
                .get("schemaVersion")
                .and_then(Value::as_str)
                .unwrap_or("1.0"),
            version,
            "{op}: {doc}"
        );
    }
    assert_eq!(schema(&["version"])["outputs"][0]["kind"], "artifact");
}

/// Multi-output operations and singleton collections are described accurately.
#[test]
fn the_moved_outputs_and_subcommands_are_listed() {
    for op in [
        "scenario.graph",
        "scenario.reach",
        "scenario.envelope",
        "scenario.knowledge",
    ] {
        let doc = schema(&[op]);
        assert_eq!(
            doc["outputs"][0]
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("report"),
            "report",
            "{op}: {doc}"
        );
        assert_eq!(
            doc["outputs"][0]
                .get("schemaVersion")
                .and_then(Value::as_str)
                .unwrap_or("1.0"),
            "1.0",
            "{op}: {doc}"
        );
    }
    let context = schema(&["context"]);
    let refs: Vec<&str> = context["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["schemaRef"].as_str().unwrap())
        .collect();
    assert_eq!(
        refs,
        ["#/schemas/surface", "#/schemas/node", "#/schemas/position"]
    );
    let export = schema(&["loc.export"]);
    let export_refs: Vec<(&str, &str)> = export["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o.get("kind").and_then(Value::as_str).unwrap_or("report"),
                o["schemaRef"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        export_refs,
        [
            ("artifact", "#/schemas/units"),
            ("report", "#/schemas/file")
        ]
    );

    let new = schema(&["--collection", "new"]);
    let ids: Vec<&str> = new["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["operation"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["new.lore", "new.quest", "new.scene", "new.schema"]);
    for id in ids {
        let doc = schema(&[id]);
        assert!(
            doc["arguments"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a == "project"),
            "{id} takes --project: {doc}"
        );
    }
}

/// cli.schema.02: schema refuses an unknown operation with `OPERATION_NOT_FOUND`.
#[test]
fn cli_schema_02_schema_refuses_a_path_that_names_no_command() {
    for (op, listed) in [
        ("chek", "check"),
        ("nope", "check"),
        ("scenario.nope", "scenario"),
    ] {
        let out = support::run_cli(["schema", op, "--json"]);
        assert_eq!(out.status.code(), Some(2), "{op}: {out:?}");
        let answer = support::answer(&out);
        assert!(answer.get("data").is_none(), "{answer}");
        assert_eq!(answer["meta"]["operation"], "schema", "{answer}");
        assert_eq!(answer["meta"]["schemaVersion"], "2.0", "{answer}");
        let error = &answer["error"];
        assert_eq!(error["code"], "OPERATION_NOT_FOUND", "{answer}");
        assert!(
            error["expected"]
                .as_array()
                .unwrap()
                .contains(&json!(listed)),
            "{answer}"
        );
    }
    let (code, stdout, stderr) = lute(&["schema", "nope"]);
    assert_eq!(code, 2);
    assert_eq!(stdout, "");
    assert!(!stderr.is_empty(), "{stderr}");
}
