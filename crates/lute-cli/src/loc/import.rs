//! `lute loc import`: translated exports canonicalized into a locale bundle.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lute_compile::locale::{E_L10N_MARKERS, LocaleBundle};

use super::import_rows::{parse_csv_rows, parse_json_rows};
use crate::envelope::{Outcome, outputs};

// ===========================================================================
// `lute loc import` (dsl 0.8.0 §7) — the reverse of `export`.
// ===========================================================================

/// A translation round trip is a round TRIP: `export` extracted content and
/// nothing brought it back. This canonicalizes translated exports into the
/// locale bundle `lute compile --locale-bundle` merges.
pub const E_LOCALE_BUNDLE: &str = "E-LOCALE-BUNDLE";

/// Canonicalize translated exports into a locale bundle. See
/// [`crate::LocCommand::Import`].
///
/// ## Accepted input — exactly what `export` emits
/// Both of `loc export`'s own output formats, chosen by file extension
/// (`.csv` → CSV, anything else → JSON):
/// - **JSON** — the array `render_json` writes. Every row kind (`line`,
///   `choice`, `prompt`, `directive`) carries its translation in `text`; the
///   join key is `lineId`.
/// - **CSV** — the [`CSV_COLUMNS`](super::export::CSV_COLUMNS) table `render_csv` writes, read BY HEADER
///   NAME (so column order is free). Only `lineId` and `text` are required —
///   in CSV every unit kind already carries its translatable string in `text`.
///
/// ## Source hashes (dsl 0.47.0 §3.2)
/// A row's `sourceHash` (JSON field or CSV column, optional) is stored per
/// `(lineId, locale)` under the bundle's `sourceHashes`; `compile --locale-bundle`
/// compares it with the record's current source. The bundle is always written
/// as `schemaVersion: 2`.
///
/// ## Where the locale tag comes from
/// `export` emits no locale (it extracts the SOURCE language), so the normal
/// workflow is **one file per locale**: copy the export to `ja-JP.json`,
/// translate the `text`/`label` values, and the file STEM is the locale tag.
/// A single merged file is also accepted: any row carrying a non-empty
/// `locale` field (JSON) or `locale` column (CSV) overrides the stem for that
/// row, so one file may span every locale.
///
/// ## `E-LOCALE-BUNDLE` (exit 1)
/// A file that is not valid JSON/CSV or does not match the shape above; a
/// `lineId` appearing twice within ONE locale (which translation is the real
/// one is unanswerable); or an empty locale tag. Every defect found is
/// reported, each naming the offending file and id/row — never just the first.
///
/// A row with NO `lineId` is skipped, not rejected: an untagged line simply has
/// no stable identity yet, and a single stderr summary points at `lute tag`
/// exactly as `export`'s own untagged advisory does.
///
/// ## `E-L10N-MARKERS` (exit 1, 0.53.0 §8.1)
/// A translated text whose `{{…}}` markers do not parse as its source's
/// would: a `{{` with no `}}`, or a marker that opens on a literal brace
/// (`{{{run.a}}`, with the `E-INTERP-BRACE` advice). Every one is reported
/// and no bundle is written. Whether the markers are the source's is
/// judged by `compile --locale-bundle`, which has the source text.
///
/// Exit `0` on success; `1` on `E-LOCALE-BUNDLE` or `E-L10N-MARKERS`, or when
/// the bundle cannot be written; `2` on a refusal (an unreadable input, or
/// `--json` without `-o`, `--output`).
pub fn run_import(files: &[PathBuf], out: Option<&Path>, json: bool) -> ExitCode {
    if json && out.is_none() {
        return crate::envelope::fail(crate::envelope::CliError::missing(
            "--output",
            "lute loc import: --json needs -o, --output: the bundle is the artifact and \
             goes to the file, stdout carries the report",
        ));
    }
    let mut diagnostics: Vec<serde_json::Value> = Vec::new();
    let mut errors = 0usize;
    let mut skipped = 0usize;
    let mut marker_errors = 0usize;
    let mut triples: Vec<(String, String, String)> = Vec::new();
    let mut hashes: Vec<(String, String, String)> = Vec::new();
    // `(locale, lineId)` already claimed — the duplicate guard is per LOCALE,
    // so the same id legitimately recurs once per translated language.
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();

    for file in files {
        let text = match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) => {
                let kind = e.kind();
                let e = lute_manifest::io_reason(&e);
                let message = format!("lute loc import: cannot read {}: {e}", file.display());
                return crate::envelope::fail(crate::envelope::CliError::io(file, kind, message));
            }
        };
        let is_csv = file
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        let parsed = if is_csv {
            parse_csv_rows(&text)
        } else {
            parse_json_rows(&text)
        };
        let rows = match parsed {
            Ok(rows) => rows,
            Err(msg) => {
                bundle_error(&mut diagnostics, file, &msg);
                errors += 1;
                continue;
            }
        };

        // The file's default locale tag, used only by rows that DECLARE none —
        // so a fully `locale`-columned file needs no meaningful name.
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();

        for row in rows {
            // Keys are trimmed (values never are — leading space in a
            // translation is the translator's, not noise): a spreadsheet round
            // trip routinely pads cells, and a padded key would silently join
            // to nothing.
            let Some(line_id) = row
                .line_id
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty())
            else {
                skipped += 1;
                continue;
            };
            // A row that DECLARES a locale is held to it, empty included — the
            // stem is a fallback for rows with no locale field at all, never a
            // silent repair for one the input got wrong.
            let locale = row
                .locale
                .map_or_else(|| stem.trim().to_string(), |l| l.trim().to_string());
            if locale.is_empty() {
                bundle_error(
                    &mut diagnostics,
                    file,
                    &format!(
                        "row {} has an empty locale tag — give the row a `locale` value, or \
                         name the file after its locale (e.g. `ja-JP.json`)",
                        row.row
                    ),
                );
                errors += 1;
                continue;
            }
            if !seen.insert((locale.clone(), line_id.clone())) {
                bundle_error(
                    &mut diagnostics,
                    file,
                    &format!(
                        "row {}: duplicate `{line_id}` for locale `{locale}` — one lineId \
                         carries exactly one translation per locale",
                        row.row
                    ),
                );
                errors += 1;
                continue;
            }
            // 0.53.0 §8.1: a translation's markers parse as its source
            // surface's would. Whether they are the source's markers needs
            // the source text, so `compile --locale-bundle` judges that.
            if let Some(why) = lute_compile::locale::marker_syntax_fault(&row.text, row.grammar) {
                markers_error(
                    &mut diagnostics,
                    file,
                    &format!(
                        "row {}: `{locale}` text for `{line_id}` cannot be merged: its markers do \
                         not parse ({why})",
                        row.row
                    ),
                );
                marker_errors += 1;
                continue;
            }
            if let Some(hash) = row.source_hash {
                hashes.push((line_id.clone(), locale.clone(), hash));
            }
            triples.push((line_id, locale, row.text));
        }
    }

    let locales: Vec<String> = triples
        .iter()
        .map(|(_, locale, _)| locale.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let lines = triples.len();
    let report = |output: Option<&Path>, outcome: Outcome| {
        crate::envelope::emit_report(
            &outputs::LOC_IMPORT,
            outcome,
            &serde_json::json!({
                "output": output.map(|p| p.display().to_string()),
                "locales": locales,
                "lines": lines,
                "skipped": skipped,
                "diagnostics": diagnostics,
            }),
        )
    };

    if errors > 0 || marker_errors > 0 {
        if json {
            return report(None, Outcome::Failed);
        }
        if errors > 0 {
            eprintln!("{errors} {E_LOCALE_BUNDLE} error(s); no bundle emitted");
        }
        if marker_errors > 0 {
            eprintln!("{marker_errors} {E_L10N_MARKERS} error(s); no bundle emitted");
        }
        return ExitCode::FAILURE;
    }

    let mut bundle = LocaleBundle::from_triples(triples);
    for (line_id, locale, hash) in hashes {
        bundle
            .source_hashes
            .entry(line_id)
            .or_default()
            .insert(locale, hash);
    }
    let rendered = bundle.to_json();
    if let Some(path) = out {
        if let Err(e) = std::fs::write(path, rendered.as_bytes()) {
            let e = lute_manifest::io_reason(&e);
            let message = format!("lute loc import: cannot write {}: {e}", path.display());
            return crate::envelope::fail(crate::envelope::CliError::output(path, message));
        }
    } else {
        // `--json` without `--output` was refused above.
        let written = crate::envelope::emit_text(&rendered, Outcome::Success);
        if written != ExitCode::SUCCESS {
            return written;
        }
    }

    if json {
        return report(out, Outcome::Success);
    }
    if skipped > 0 {
        eprintln!("{skipped} rows skipped (no lineId) — run lute tag, then re-export");
    }
    ExitCode::SUCCESS
}

/// One `E-LOCALE-BUNDLE` line, naming the offending file. Mirrors
/// `print_diagnostics`'s `severity [CODE] message` tail; the head is the file
/// rather than a `line:column` because an export row has no source span (the
/// row number lives in `message` instead).
fn bundle_error(diagnostics: &mut Vec<serde_json::Value>, file: &Path, message: &str) {
    // In JSON mode the report's `diagnostics` carry the same line.
    if !crate::envelope::json_mode() {
        eprintln!("{}: error [{E_LOCALE_BUNDLE}] {message}", file.display());
    }
    diagnostics.push(serde_json::json!({
        "path": file.display().to_string(),
        "code": E_LOCALE_BUNDLE,
        "message": message,
    }));
}

/// One `E-L10N-MARKERS` line (0.53.0 §8.1), naming the file like
/// [`bundle_error`].
fn markers_error(diagnostics: &mut Vec<serde_json::Value>, file: &Path, message: &str) {
    if !crate::envelope::json_mode() {
        eprintln!("{}: error [{E_L10N_MARKERS}] {message}", file.display());
    }
    diagnostics.push(serde_json::json!({
        "path": file.display().to_string(),
        "code": E_L10N_MARKERS,
        "message": message,
    }));
}
