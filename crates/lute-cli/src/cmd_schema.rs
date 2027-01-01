//! `lute schema [OPERATION] [--collection COLLECTION] [--schemas] [--errors]
//! [--error CODE] [--warnings] [--warning CODE] [--search TASK]`:
//! serves the projected ATIP 2.0 CLI L1 catalog via [`atip::Catalog::schema_answer`].

use std::process::ExitCode;

use serde_json::{Map, Value};

use crate::envelope::{self, CliError, Outcome, emit_report, emit_text, outputs};
use crate::spec;

pub(crate) fn run(arguments: &Map<String, Value>, json: bool) -> ExitCode {
    let catalog = spec::catalog();
    let payload = match catalog.schema_answer(arguments) {
        Ok(data) => data,
        Err(refusal) => {
            return envelope::fail(CliError::from_atip(refusal.error(catalog)));
        }
    };
    if json {
        emit_report(&outputs::SCHEMA, Outcome::Success, &payload)
    } else {
        emit_text(&render(&payload), Outcome::Success)
    }
}

/// Human-readable text view of an ATIP `schema` answer.
fn render(payload: &Value) -> String {
    match payload["kind"].as_str() {
        Some("tree") => render_tree(payload),
        Some("collection") => render_collection(payload),
        Some("operation") => render_operation(payload),
        Some("schemas") => render_schemas(payload),
        Some("errors") => render_errors(payload),
        Some("error") => render_error_entry(&payload["error"]),
        Some("warnings") => render_warnings(payload),
        Some("warning") => render_warning_entry(&payload["warning"]),
        _ => serde_json::to_string_pretty(payload).unwrap_or_default(),
    }
}

fn text_of(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn list_of(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn render_rows(rows: &[(String, String)]) -> String {
    let width = rows.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    let mut out = String::new();
    for (name, about) in rows {
        outln!(out, "{}", format!("  {name:width$}  {about}").trim_end());
    }
    out
}

fn render_tree(payload: &Value) -> String {
    let mut out = String::new();
    if let Some(query) = payload["query"].as_str() {
        outln!(out, "Matches for `{query}`:");
    }
    let collections: Vec<(String, String)> = list_of(&payload["collections"])
        .iter()
        .map(|c| {
            (
                text_of(&c["collection"]).to_string(),
                text_of(&c["summary"]).to_string(),
            )
        })
        .collect();
    if !collections.is_empty() {
        outln!(out, "Collections:");
        out.push_str(&render_rows(&collections));
    }
    let operations: Vec<(String, String)> = list_of(&payload["operations"])
        .iter()
        .map(|op| {
            (
                text_of(&op["operation"]).to_string(),
                format!("[{}] {}", text_of(&op["effect"]), text_of(&op["summary"])),
            )
        })
        .collect();
    if !operations.is_empty() {
        outln!(out, "Operations:");
        out.push_str(&render_rows(&operations));
    }
    out
}

fn render_collection(payload: &Value) -> String {
    let mut out = String::new();
    outln!(
        out,
        "lute {}: {}",
        text_of(&payload["collection"]),
        text_of(&payload["summary"])
    );
    let operations: Vec<(String, String)> = list_of(&payload["operations"])
        .iter()
        .map(|op| {
            (
                text_of(&op["operation"]).to_string(),
                format!("[{}] {}", text_of(&op["effect"]), text_of(&op["summary"])),
            )
        })
        .collect();
    if !operations.is_empty() {
        outln!(out, "Operations:");
        out.push_str(&render_rows(&operations));
    }
    out
}

fn render_operation(payload: &Value) -> String {
    let mut out = String::new();
    outln!(
        out,
        "lute {}: {}",
        text_of(&payload["operation"]).replace('.', " "),
        text_of(&payload["summary"])
    );
    if let Some(idem) = payload["idempotency"].as_str() {
        outln!(out, "Effect: {} ({idem})", text_of(&payload["effect"]));
    } else {
        outln!(out, "Effect: {}", text_of(&payload["effect"]));
    }
    let shared = list_of(&spec::catalog().tree["arguments"]);
    let args: Vec<(String, String)> = list_of(&payload["arguments"])
        .iter()
        .filter_map(|item| {
            if let Some(name) = item.as_str() {
                shared
                    .iter()
                    .find(|arg| arg["name"].as_str() == Some(name))
                    .cloned()
                    .or_else(|| Some(serde_json::json!({ "name": name })))
            } else {
                Some(item.clone())
            }
        })
        .map(|arg| {
            let mut name = text_of(&arg["name"]).to_string();
            if let Some(vt) = arg["valueType"].as_str() {
                name.push_str(&format!(" ({vt})"));
            }
            if arg["repeatable"] == true {
                name.push_str("...");
            }
            let required = if arg["required"] == true {
                "(required) "
            } else {
                ""
            };
            (name, format!("{required}{}", text_of(&arg["help"])))
        })
        .collect();
    if !args.is_empty() {
        outln!(out, "Arguments:");
        out.push_str(&render_rows(&args));
    }
    let outputs: Vec<(String, String)> = list_of(&payload["outputs"])
        .iter()
        .map(|o| {
            let kind = o["kind"].as_str().unwrap_or("report");
            let version = o["schemaVersion"].as_str().unwrap_or("1.0");
            let label = format!("{} ({kind}, {version})", text_of(&o["schemaRef"]));
            (label, text_of(&o["when"]).to_string())
        })
        .collect();
    if !outputs.is_empty() {
        outln!(out, "Outputs:");
        out.push_str(&render_rows(&outputs));
    }
    out
}

fn render_schemas(payload: &Value) -> String {
    serde_json::to_string_pretty(payload).unwrap_or_default()
}

fn render_errors(payload: &Value) -> String {
    let rows: Vec<(String, String)> = list_of(&payload["errors"])
        .iter()
        .map(|e| {
            (
                text_of(&e["code"]).to_string(),
                text_of(&e["meaning"]).to_string(),
            )
        })
        .collect();
    render_rows(&rows)
}

fn render_error_entry(entry: &Value) -> String {
    let mut out = String::new();
    outln!(
        out,
        "{}: {}",
        text_of(&entry["code"]),
        text_of(&entry["meaning"])
    );
    outln!(
        out,
        "  refused: {}, retryable: {}",
        entry["refused"],
        entry["retryable"]
    );
    outln!(out, "  fix: {}", text_of(&entry["fix"]));
    let reasons: Vec<(String, String)> = list_of(&entry["reasons"])
        .iter()
        .map(|r| {
            (
                text_of(&r["reason"]).to_string(),
                text_of(&r["meaning"]).to_string(),
            )
        })
        .collect();
    if !reasons.is_empty() {
        outln!(out, "Reasons:");
        out.push_str(&render_rows(&reasons));
    }
    out
}

fn render_warnings(payload: &Value) -> String {
    let rows: Vec<(String, String)> = list_of(&payload["warnings"])
        .iter()
        .map(|w| {
            (
                text_of(&w["code"]).to_string(),
                text_of(&w["meaning"]).to_string(),
            )
        })
        .collect();
    render_rows(&rows)
}

fn render_warning_entry(entry: &Value) -> String {
    let mut out = String::new();
    outln!(
        out,
        "{}: {}",
        text_of(&entry["code"]),
        text_of(&entry["meaning"])
    );
    outln!(out, "  fix: {}", text_of(&entry["fix"]));
    out
}
