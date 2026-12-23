//! dsl 0.43.0 §5 (#91): `lute schema` describes the command tree the parser
//! uses — every command, argument and option `--help` shows — under `data`
//! with `--json`, narrowing one level per path word.

use crate::support;

use std::collections::BTreeSet;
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

/// The report of `lute schema <path> --json`.
fn schema(path: &[&str]) -> Value {
    let mut args = vec!["schema"];
    args.extend_from_slice(path);
    args.push("--json");
    let out = support::run_cli(&args);
    assert_eq!(out.status.code(), Some(0), "lute {args:?}: {out:?}");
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
    assert_eq!(code, 0);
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

#[test]
fn the_top_level_list_is_the_help_command_list() {
    let root = schema(&[]);
    let ids: Vec<String> = root["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, help_commands(&[]));
    assert!(ids.iter().any(|id| id == "schema"));
    let scenario = root["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "scenario")
        .unwrap();
    assert_eq!(scenario["hasSubcommands"], true);
    assert!(
        scenario["summary"]
            .as_str()
            .unwrap()
            .starts_with("Report project connectivity")
    );
}

#[test]
fn every_command_describes_every_option_its_help_lists() {
    let root = schema(&[]);
    let mut paths: Vec<Vec<String>> = Vec::new();
    for command in root["commands"].as_array().unwrap() {
        let id = command["id"].as_str().unwrap().to_string();
        paths.push(vec![id.clone()]);
        for sub in help_commands(&[&id]) {
            paths.push(vec![id.clone(), sub]);
        }
    }
    assert!(paths.len() > 30, "{paths:?}");
    for path in paths {
        let words: Vec<&str> = path.iter().map(String::as_str).collect();
        let described = schema(&words);
        assert_eq!(described["id"], path.join(" "));
        let options: BTreeSet<String> = described["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["name"].as_str().unwrap().to_string())
            .filter(|n| n.starts_with("--"))
            .collect();
        assert_eq!(
            options,
            help_options(&words),
            "options of `{}`",
            path.join(" ")
        );
        let subcommands: Vec<String> = described["subcommands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                s["id"]
                    .as_str()
                    .unwrap()
                    .rsplit(' ')
                    .next()
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(
            subcommands,
            help_commands(&words),
            "subcommands of `{}`",
            path.join(" ")
        );
        // dsl 0.47.0 §5.2: every description has `inputs`; only `patch`
        // reads a structured request.
        let inputs = described["inputs"]
            .as_array()
            .unwrap_or_else(|| panic!("`{}` has no inputs list", path.join(" ")));
        assert_eq!(
            inputs.len(),
            usize::from(path == ["patch"]),
            "inputs of `{}`",
            path.join(" ")
        );
    }
}

/// cli.schema.01: schema describes the commands inside the envelope.
#[test]
fn cli_schema_01_schema_lists_the_commands_and_describes_one() {
    let root = schema(&[]);
    assert!(
        root["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "check"),
        "{root}"
    );
    let check = schema(&["check"]);
    assert_eq!(check["arguments"][0]["name"], "FILE");
    assert_eq!(check["arguments"][0]["required"], false);
    assert_eq!(check["arguments"][0]["repeatable"], true);
    let options = check["options"].as_array().unwrap();
    let json = options.iter().find(|o| o["name"] == "--json").unwrap();
    assert_eq!(json["takesValue"], false);
    assert_eq!(json["required"], false);
    let deny = options.iter().find(|o| o["name"] == "--deny").unwrap();
    assert_eq!(deny["repeatable"], true);
    assert_eq!(deny["valueName"], "CODE");
    assert_eq!(check["subcommands"], json!([]));
    assert_eq!(
        check["outputs"],
        json!([{"name": "check", "flag": "--json", "kind": "report", "schemaVersion": "1.0"}])
    );

    let reach = schema(&["scenario", "reach"]);
    assert!(
        reach["options"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["name"] == "--format"),
        "global options propagate"
    );
    assert_eq!(reach["outputs"][0]["name"], "scenarioReach");
    assert_eq!(reach["outputs"][0]["schemaVersion"], "1.0");

    let play = schema(&["play"]);
    let kinds: Vec<&str> = play["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["report", "stream"]);
    for (path, name, version) in [
        (&["tag"][..], "tag", "1.0"),
        (&["fix"][..], "fix", "1.0"),
        (&["fmt"][..], "fmt", "1.1"),
        (&["catalog", "refresh"][..], "catalogRefresh", "1.0"),
        (&["init"][..], "init", "1.0"),
        (&["new", "scene"][..], "new", "1.0"),
        (&["new", "quest"][..], "new", "1.0"),
        (&["new", "lore"][..], "new", "1.0"),
        (&["new", "schema"][..], "new", "1.0"),
        (&["loc", "import"][..], "locImport", "1.0"),
        (&["constraints"][..], "constraints", "1.0"),
    ] {
        assert_eq!(
            schema(path)["outputs"],
            json!([{"name": name, "flag": "--json", "kind": "report", "schemaVersion": version}]),
            "{path:?}"
        );
    }
    // An option whose value may be omitted says so (0.48.0 §6 arity).
    let endings = schema(&["scenario", "reach"])["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["name"] == "--endings")
        .unwrap()
        .clone();
    assert_eq!(endings["valueOptional"], true);
    assert_eq!(schema(&["version"])["outputs"][0]["kind"], "artifact");
}

/// 0.48.0 §4: the outputs rows of the commands the grammar cutover moved —
/// `scenario*` reports are selected by `--json`, `context`'s node report by
/// `--json --node`, `loc export` writes its artifact raw unless `--json`
/// (its CSV form is `--format csv`) — and `new`'s kinds are subcommands.
#[test]
fn the_moved_outputs_and_subcommands_are_listed() {
    for (path, name) in [
        (&["scenario"][..], "scenario"),
        (&["scenario", "reach"][..], "scenarioReach"),
        (&["scenario", "envelope"][..], "scenarioEnvelope"),
        (&["scenario", "knowledge"][..], "scenarioKnowledge"),
    ] {
        assert_eq!(
            schema(path)["outputs"],
            json!([{"name": name, "flag": "--json", "kind": "report", "schemaVersion": "1.0"}]),
            "{path:?}"
        );
    }
    let context = schema(&["context"]);
    let outputs: Vec<(&str, &str, &str)> = context["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["flag"].as_str().unwrap(),
                o["name"].as_str().unwrap(),
                o["schemaVersion"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        outputs,
        [
            ("--json", "surface", "1.0"),
            ("--json --node", "node", "1.0"),
            ("--json --at", "position", "1.0"),
        ]
    );
    let export = schema(&["loc", "export"]);
    assert_eq!(
        export["outputs"],
        json!([
            {"name": "units", "flag": "--json", "kind": "artifact", "schemaVersion": "1.0"},
            {"name": "file", "flag": "--json --output", "kind": "report", "schemaVersion": "1.0"},
            {"name": "rawUnits", "flag": null, "kind": "artifact", "schemaVersion": null},
            {"name": "csv", "flag": "--format csv", "kind": "artifact", "schemaVersion": null}
        ])
    );
    assert!(
        export["options"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["name"] == "--json"),
        "loc export takes --json"
    );
    let new = schema(&["new"]);
    let ids: Vec<&str> = new["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["new scene", "new quest", "new lore", "new schema"]);
    for id in ids {
        let path: Vec<&str> = id.split(' ').collect();
        let options = schema(&path)["options"].clone();
        assert!(
            options
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["name"] == "--project"),
            "{id} takes --project"
        );
    }
}

/// cli.schema.02: schema refuses a path that names no command.
#[test]
fn cli_schema_02_schema_refuses_a_path_that_names_no_command() {
    for (path, listed) in [
        (&["chek"][..], "check"),
        (&["nope"][..], "check"),
        (&["scenario", "nope"][..], "scenario.reach"),
    ] {
        let mut args = vec!["schema"];
        args.extend_from_slice(path);
        args.push("--json");
        let out = support::run_cli(&args);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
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
                .contains(&listed.into()),
            "{answer}"
        );
        // The message does not repeat the path that was given.
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .starts_with("lute schema: there is no command `<COMMAND>`"),
            "{answer}"
        );
    }
    // In text mode the refusal is a line on stderr, naming the path.
    let (code, stdout, stderr) = lute(&["schema", "nope"]);
    assert_eq!(code, 2);
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("lute schema: there is no command `nope`"),
        "{stderr}"
    );
}
