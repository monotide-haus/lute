//! `lute schema [COMMAND]...` (dsl 0.43.0 §5, 0.54.0 §3): the command tree,
//! narrowing one level per path word: `data` with `--json`, else text.
//! Arguments come from the clap command the parser uses; outputs from [`envelope::outputs`]; structured inputs
//! (dsl 0.47.0 §5.2) from the table the request parser reads — none can drift
//! from the CLI.

use std::process::ExitCode;

use clap::{Arg, ArgAction, Command, CommandFactory};
use serde_json::{json, Map, Value};

use crate::cli::Cli;
use crate::envelope::{self, emit_report, emit_text, outputs, CliError, Outcome};

pub(crate) fn run(path: &[String], json: bool) -> ExitCode {
    let mut root = Cli::command();
    root.build();
    let payload = if path.is_empty() {
        json!({ "commands": visible_subcommands(&root).map(|c| json!({
            "id": c.get_name(),
            "summary": summary(c),
            "hasSubcommands": c.has_subcommands(),
        })).collect::<Vec<_>>() })
    } else {
        let mut command = &root;
        let mut id = String::new();
        for word in path {
            let Some(next) = visible_subcommands(command).find(|c| c.get_name() == word) else {
                let unknown = format!("{id} {word}");
                return envelope::fail(CliError::operation_not_found(
                    &id,
                    format!(
                        "lute schema: there is no command `{}`; `lute schema` lists them",
                        envelope::shown(unknown.trim_start(), "<COMMAND>")
                    ),
                ));
            };
            if !id.is_empty() {
                id.push(' ');
            }
            id.push_str(next.get_name());
            command = next;
        }
        describe(&id, command)
    };
    if json {
        emit_report(&outputs::SCHEMA, Outcome::Success, &payload)
    } else {
        emit_text(&render(&payload), Outcome::Success)
    }
}

/// `payload` as text: one line per command, or a command's arguments,
/// options, subcommands and outputs.
fn render(payload: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let rows = |rows: Vec<(String, String)>| {
        let width = rows.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
        let mut out = String::new();
        for (name, about) in rows {
            outln!(out, "{}", format!("  {name:width$}  {about}").trim_end());
        }
        out
    };
    let list = |key: &str| {
        payload[key]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    if payload["commands"].is_array() {
        let commands = list("commands")
            .iter()
            .map(|c| (text(&c["id"]), text(&c["summary"])))
            .collect();
        return rows(commands);
    }
    let mut out = String::new();
    outln!(
        out,
        "lute {}: {}",
        text(&payload["id"]),
        text(&payload["summary"])
    );
    for (key, title) in [("arguments", "Arguments"), ("options", "Options")] {
        let described: Vec<(String, String)> = list(key)
            .iter()
            .map(|a| {
                let mut name = text(&a["name"]);
                if let Some(value) = a["valueName"].as_str() {
                    name.push_str(&format!(" <{value}>"));
                }
                if a["repeatable"] == true {
                    name.push_str("...");
                }
                let required = if a["required"] == true {
                    "(required) "
                } else {
                    ""
                };
                (name, format!("{required}{}", text(&a["help"])))
            })
            .collect();
        if !described.is_empty() {
            outln!(out, "{title}:");
            out.push_str(&rows(described));
        }
    }
    let subcommands: Vec<(String, String)> = list("subcommands")
        .iter()
        .map(|c| (text(&c["id"]), text(&c["summary"])))
        .collect();
    if !subcommands.is_empty() {
        outln!(out, "Subcommands:");
        out.push_str(&rows(subcommands));
    }
    let outputs: Vec<(String, String)> = list("outputs")
        .iter()
        .map(|o| {
            let version = o["schemaVersion"].as_str();
            (
                format!("{} ({})", text(&o["name"]), text(&o["kind"])),
                [o["flag"].as_str(), version]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("  "),
            )
        })
        .collect();
    if !outputs.is_empty() {
        outln!(out, "Outputs:");
        out.push_str(&rows(outputs));
    }
    out
}

/// Subcommands an author can type: not hidden, and not clap's `help`.
fn visible_subcommands(command: &Command) -> impl Iterator<Item = &Command> {
    command
        .get_subcommands()
        .filter(|c| !c.is_hide_set() && c.get_name() != "help")
}

/// The one-sentence summary `lute --help` shows.
fn summary(command: &Command) -> String {
    command
        .get_about()
        .map(ToString::to_string)
        .unwrap_or_default()
}

fn describe(id: &str, command: &Command) -> Value {
    let arguments: Vec<&Arg> = command
        .get_arguments()
        .filter(|a| !a.is_hide_set() && !matches!(a.get_id().as_str(), "help" | "version"))
        .collect();
    let outputs: Vec<Value> = envelope::outputs(id)
        .iter()
        .map(|o| {
            json!({
                "name": o.name,
                "flag": o.flag,
                "kind": o.kind.as_str(),
                "schemaVersion": o.schema_version,
            })
        })
        .collect();
    json!({
        "id": id,
        "summary": summary(command),
        "arguments": arguments.iter().filter(|a| a.is_positional()).map(|a| argument(a)).collect::<Vec<_>>(),
        "options": arguments.iter().filter(|a| !a.is_positional()).map(|a| argument(a)).collect::<Vec<_>>(),
        "subcommands": visible_subcommands(command).map(|c| json!({
            "id": format!("{id} {}", c.get_name()),
            "summary": summary(c),
        })).collect::<Vec<_>>(),
        "outputs": outputs,
        "inputs": inputs(id),
    })
}

/// Structured inputs a command reads (dsl 0.47.0 §5.2): `patch`'s `FILE`
/// request, described from the table its parser reads; none elsewhere.
fn inputs(id: &str) -> Vec<Value> {
    match id {
        "patch" => {
            let mut request = json!({
                "argument": "FILE",
                "kind": "request",
                "format": "json",
            });
            if let (Value::Object(target), Value::Object(description)) = (
                &mut request,
                lute_model::patch::request::patch_request_description(),
            ) {
                target.extend(description);
            }
            vec![request]
        }
        _ => Vec::new(),
    }
}

fn argument(arg: &Arg) -> Value {
    let mut map = Map::new();
    let value_names: Vec<String> = arg
        .get_value_names()
        .map(|names| names.iter().map(ToString::to_string).collect())
        .unwrap_or_default();
    let name = match (arg.is_positional(), arg.get_long(), arg.get_short()) {
        (true, _, _) => value_names
            .first()
            .cloned()
            .unwrap_or_else(|| arg.get_id().as_str().to_ascii_uppercase()),
        (false, Some(long), _) => format!("--{long}"),
        (false, None, Some(short)) => format!("-{short}"),
        (false, None, None) => arg.get_id().as_str().to_string(),
    };
    let takes_value = arg.get_action().takes_values();
    let repeatable = matches!(arg.get_action(), ArgAction::Append | ArgAction::Count)
        || arg.get_num_args().is_some_and(|n| n.max_values() > 1);
    map.insert("name".into(), Value::String(name));
    map.insert("required".into(), Value::Bool(arg.is_required_set()));
    map.insert("repeatable".into(), Value::Bool(repeatable));
    map.insert("takesValue".into(), Value::Bool(takes_value));
    if let (false, Some(short)) = (arg.is_positional(), arg.get_short()) {
        if arg.get_long().is_some() {
            map.insert("short".into(), Value::String(format!("-{short}")));
        }
    }
    if takes_value && !arg.is_positional() {
        if let Some(first) = value_names.first() {
            map.insert("valueName".into(), Value::String(first.clone()));
        }
    }
    // `--endings[=<OCCASION>]`: the value may be omitted (0.48.0 §6 arity).
    if takes_value
        && !arg.is_positional()
        && arg.get_num_args().is_some_and(|n| n.min_values() == 0)
    {
        map.insert("valueOptional".into(), Value::Bool(true));
    }
    let possible: Vec<Value> = arg
        .get_possible_values()
        .iter()
        .filter(|v| !v.is_hide_set())
        .map(|v| Value::String(v.get_name().to_string()))
        .collect();
    if takes_value && !possible.is_empty() {
        map.insert("possibleValues".into(), Value::Array(possible));
    }
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|v| v.to_string_lossy().into_owned())
        .collect();
    if takes_value {
        match defaults.as_slice() {
            [] => {}
            [one] => {
                map.insert("default".into(), Value::String(one.clone()));
            }
            many => {
                map.insert(
                    "default".into(),
                    Value::Array(many.iter().cloned().map(Value::String).collect()),
                );
            }
        }
    }
    if let Some(help) = arg.get_help() {
        let help = help.to_string();
        if let Some(first) = help.lines().next().filter(|l| !l.trim().is_empty()) {
            map.insert("help".into(), Value::String(first.trim().to_string()));
        }
    }
    Value::Object(map)
}
