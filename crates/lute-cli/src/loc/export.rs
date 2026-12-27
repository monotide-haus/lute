//! `lute loc export`: the units as JSON or RFC-4180 CSV.

use std::path::Path;
use std::process::ExitCode;

use super::collect::collect_units;
use super::units::Unit;
use crate::envelope::{Outcome, outputs};

/// Extract translatable lines to a localization export. See [`crate::LocCommand::Export`].
pub fn run_export(dir: &Path, format: &str, out: Option<&Path>, json: bool) -> ExitCode {
    if format != "json" && format != "csv" {
        let message = format!(
            "lute loc export: unknown format `{}` (expected `json` or `csv`)",
            crate::envelope::shown(format, "<FORMAT>")
        );
        return crate::envelope::fail(
            crate::envelope::CliError::usage(message)
                .with_argument("--format")
                .with_expected(["json", "csv"].map(str::to_string).into()),
        );
    }
    if json && out.is_none() && format == "csv" {
        return crate::envelope::fail(crate::envelope::CliError::conflict(
            "--format",
            "lute loc export: --json answers with the JSON units; --format csv needs \
             -o, --output to write the CSV file",
        ));
    }
    let units = match collect_units(dir) {
        Ok(u) => u,
        Err(code) => return code,
    };

    let untagged = units
        .iter()
        .filter(|u| matches!(u, Unit::Line { code: None, .. }))
        .count();
    let untagged_texts = units
        .iter()
        .filter(|u| matches!(u, Unit::Directive { code: None, .. }))
        .count();

    let render = || match format {
        "json" => render_json(&units),
        _ => render_csv(&units),
    };

    if let Some(path) = out {
        if let Err(e) = std::fs::write(path, render().as_bytes()) {
            let e = lute_manifest::io_reason(&e);
            let message = format!("lute loc export: cannot write {}: {e}", path.display());
            return crate::envelope::fail(crate::envelope::CliError::output(path, message));
        }
    } else if !json {
        let written = crate::envelope::emit_text(&render(), Outcome::Success);
        if written != ExitCode::SUCCESS {
            return written;
        }
    }

    if untagged > 0 {
        eprintln!("{untagged} lines untagged — run lute tag");
    }
    if untagged_texts > 0 {
        eprintln!("{untagged_texts} directive texts untagged — run lute tag");
    }
    if !json {
        return ExitCode::SUCCESS;
    }
    match out {
        Some(path) => crate::envelope::emit_report(
            &outputs::LOC_FILE,
            Outcome::Success,
            &serde_json::json!({
                "output": path.display().to_string(),
                "units": units.len(),
            }),
        ),
        None => {
            crate::envelope::emit_report(&outputs::LOC_UNITS, Outcome::Success, &units_json(&units))
        }
    }
}

/// Serialize the export as a stable JSON array (object keys are emitted in
/// `serde_json`'s sorted order — deterministic). `lineId` is `null` on a row
/// whose identity cannot be reproduced from source (module doc); every other
/// field is verbatim.
///
/// `source` is present on EVERY row, `null` when the line was authored in the
/// document itself, so the shape does not vary with authoring.
fn units_json(units: &[Unit]) -> serde_json::Value {
    let source_of = |u: &Unit| match u.source() {
        Some((file, line)) => serde_json::json!({ "file": file, "line": line }),
        None => serde_json::Value::Null,
    };
    let arr: Vec<serde_json::Value> = units
        .iter()
        .map(|u| match u {
            Unit::Line {
                file,
                line,
                line_id,
                code,
                speaker,
                text,
                ..
            } => serde_json::json!({
                "kind": "line",
                "file": file,
                "line": line,
                "lineId": line_id,
                "code": code,
                "speaker": speaker,
                "text": text,
                "source": source_of(u),
                "sourceHash": u.source_hash(),
            }),
            Unit::Choice {
                file,
                line,
                line_id,
                key,
                text,
                prompt,
                ..
            } => serde_json::json!({
                "kind": if *prompt { "prompt" } else { "choice" },
                "file": file,
                "line": line,
                "lineId": line_id,
                "key": key,
                "text": text,
                "source": source_of(u),
                "sourceHash": u.source_hash(),
            }),
            Unit::Directive {
                file,
                line,
                line_id,
                code,
                key,
                text,
                ..
            } => serde_json::json!({
                "kind": "directive",
                "file": file,
                "line": line,
                "lineId": line_id,
                "code": code,
                "key": key,
                "text": text,
                "source": source_of(u),
                "sourceHash": u.source_hash(),
            }),
        })
        .collect();
    serde_json::Value::Array(arr)
}

/// [`units_json`] as the export file holds it.
fn render_json(units: &[Unit]) -> String {
    let mut s = serde_json::to_string_pretty(&units_json(units))
        .expect("Value -> JSON serialization is infallible");
    s.push('\n');
    s
}

/// One RFC-4180 field: quote when it contains a comma, quote, CR, or LF;
/// escape an embedded quote by doubling it.
pub(crate) fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// The RFC-4180 column schema, shared by [`render_csv`] and the import parser
/// so a header rename can never desynchronize the two directions. ONE schema
/// covers every unit kind: a line row leaves `key` empty, a choice or prompt
/// row leaves `code`/`speaker` empty and carries its label in `text`, and a
/// directive text row (0.51.0 §5.5) fills `code` and `key` and leaves
/// `speaker` empty. The two `source*` columns are empty for a unit the
/// document authored itself; `sourceHash` (dsl 0.47.0 §3.2) is last and
/// always filled.
pub(crate) const CSV_COLUMNS: [&str; 11] = [
    "kind",
    "file",
    "line",
    "lineId",
    "code",
    "speaker",
    "key",
    "text",
    "sourceFile",
    "sourceLine",
    "sourceHash",
];

/// Serialize the export as RFC-4180 CSV over [`CSV_COLUMNS`]. `lineId` is empty
/// on a row whose identity cannot be reproduced from source (module doc) —
/// CSV has no `null`, and an empty cell is the same signal the import side
/// reads.
fn render_csv(units: &[Unit]) -> String {
    let mut s = CSV_COLUMNS.join(",");
    s.push_str("\r\n");
    for u in units {
        let (source_file, source_line) = match u.source() {
            Some((file, line)) => (file.clone(), line.to_string()),
            None => (String::new(), String::new()),
        };
        let row = match u {
            Unit::Line {
                file,
                line,
                line_id,
                code,
                speaker,
                text,
                ..
            } => [
                "line".to_string(),
                file.clone(),
                line.to_string(),
                line_id.clone().unwrap_or_default(),
                code.clone().unwrap_or_default(),
                speaker.clone(),
                String::new(),
                text.clone(),
                source_file,
                source_line,
                u.source_hash().to_string(),
            ],
            Unit::Choice {
                file,
                line,
                line_id,
                key,
                text,
                prompt,
                ..
            } => [
                if *prompt { "prompt" } else { "choice" }.to_string(),
                file.clone(),
                line.to_string(),
                line_id.clone().unwrap_or_default(),
                String::new(),
                String::new(),
                key.clone(),
                text.clone(),
                source_file,
                source_line,
                u.source_hash().to_string(),
            ],
            Unit::Directive {
                file,
                line,
                line_id,
                code,
                key,
                text,
                ..
            } => [
                "directive".to_string(),
                file.clone(),
                line.to_string(),
                line_id.clone().unwrap_or_default(),
                code.clone().unwrap_or_default(),
                String::new(),
                key.clone(),
                text.clone(),
                source_file,
                source_line,
                u.source_hash().to_string(),
            ],
        };
        let cells: Vec<String> = row.iter().map(|c| csv_field(c)).collect();
        s.push_str(&cells.join(","));
        s.push_str("\r\n");
    }
    s
}
