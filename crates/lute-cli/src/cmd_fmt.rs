//! `lute fmt`: deterministic, lossless canonical formatting for source inputs.

use crate::envelope::{self, CliError, ErrorCode, Outcome, outputs};
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_load::{manifest_context, normalize_span_from_text};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
fn is_yaml(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("yaml" | "yml")
    )
}

fn is_selected(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) == Some("lute") {
        return true;
    }
    if !is_yaml(path) {
        return false;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if (name == "lute.project.yaml" || name == "lute.project.yml")
        || name.ends_with(".schema.yaml")
        || name.ends_with(".schema.yml")
    {
        return true;
    }
    configured_plugin_file(path)
}

fn configured_plugin_file(path: &Path) -> bool {
    let mut ancestor = path.parent();
    while let Some(dir) = ancestor {
        if dir.join("lute.project.yaml").is_file() {
            return manifest_context(dir)
                .ok()
                .and_then(|context| context.project)
                .is_some_and(|config| path.starts_with(&config.plugins_dir));
        }
        ancestor = dir.parent();
    }
    false
}

fn collect(path: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_file() {
        if is_selected(path) {
            out.push(path.to_path_buf());
        }
        return Ok(());
    }
    if !meta.is_dir() {
        return Ok(());
    }
    let mut entries = std::fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::path);
    for entry in entries {
        collect(&entry.path(), out)?;
    }
    Ok(())
}

fn diagnostic(code: &str, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Content,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// The `E-FMT` of a fault the formatter cannot format past.
fn unformattable(cause: &str, message: &str, span: Span) -> Diagnostic {
    let message = format!("the file cannot be formatted: {message}");
    let message = if cause.is_empty() {
        message
    } else {
        format!("{message} [{cause}]")
    };
    diagnostic("E-FMT", message, span)
}

fn point(source: &str, at: usize) -> Span {
    let span = Span {
        byte_start: at,
        byte_end: at,
        line: 0,
        column: 0,
        utf16_range: (0, 0),
    };
    normalize_span_from_text(source, span)
}

/// `span` of the text the formatter reads, which is `source` without a
/// byte-order mark and with `\n` for every line end, as a span of `source`.
/// The line and column are the same in both.
fn in_file(source: &str, span: Span) -> Span {
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    let at = |read: usize| {
        let dropped = body
            .match_indices("\r\n")
            .enumerate()
            .take_while(|(before, (at, _))| at - before < read)
            .count();
        source.len() - body.len() + read + dropped
    };
    let found = Span {
        byte_start: at(span.byte_start),
        byte_end: at(span.byte_end),
        ..span
    };
    Span {
        line: span.line,
        column: span.column,
        ..normalize_span_from_text(source, found)
    }
}

/// The canonical text of the YAML file `source`, which must parse.
fn format_yaml(source: &str) -> Result<lute_syntax::FormatResult, Vec<Diagnostic>> {
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    if let Err(error) = yaml_serde::from_str::<yaml_serde::Value>(body) {
        let fault = lute_manifest::yaml_text::yaml_fault(body, &error);
        let at = source.len() - body.len() + fault.offset.min(body.len());
        return Err(vec![unformattable("", &fault.message, point(source, at))]);
    }
    Ok(lute_syntax::format_yaml_source(source))
}

/// The canonical text of the `.lute` document `source`, whose body and
/// frontmatter must parse.
fn format_document(source: &str) -> Result<lute_syntax::FormatResult, Vec<Diagnostic>> {
    let result = lute_syntax::format_source(source, &lute_syntax::FormatOptions::default())
        .map_err(|error| match error {
            lute_syntax::FormatError::InvalidSource(faults) => faults
                .into_iter()
                .map(|fault| {
                    unformattable(&fault.code, &fault.message, in_file(source, fault.span))
                })
                .collect::<Vec<_>>(),
            lute_syntax::FormatError::Preservation { span, reason } => {
                vec![unformattable("", &reason, in_file(source, span))]
            }
        })?;
    // The body parser keeps frontmatter as text; whether it is YAML is the
    // question `check` answers with `E-META-PARSE`.
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    let lines: std::borrow::Cow<'_, str> = if body.contains('\r') {
        body.replace("\r\n", "\n").into()
    } else {
        body.into()
    };
    let Ok((Some((raw_yaml, span)), _)) = lute_syntax::lex::peel_frontmatter(&lines) else {
        return Ok(result);
    };
    let meta = lute_syntax::ast::Meta { raw_yaml, span };
    if lute_check::meta::frontmatter_parses(&meta) {
        return Ok(result);
    }
    let (_, faults) = lute_check::meta::parse_meta_kind(
        &meta,
        &lute_manifest::snapshot::CapabilitySnapshot::default(),
        lute_check::meta::MetaKind::Scene,
    );
    Err(faults
        .into_iter()
        .filter(|fault| fault.code == "E-META-PARSE")
        .map(|fault| {
            let at = normalize_span_from_text(&lines, fault.span);
            unformattable(&fault.code, &fault.message, in_file(source, at))
        })
        .collect())
}

/// Where `source` first differs from `canonical`: from that byte to the end
/// of its line.
fn first_difference(source: &str, canonical: &str) -> Span {
    let mut start = source
        .bytes()
        .zip(canonical.bytes())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| source.len().min(canonical.len()));
    while !source.is_char_boundary(start) {
        start -= 1;
    }
    let end = source[start..]
        .find('\n')
        .map_or(source.len(), |n| start + n);
    let mut span = point(source, start);
    span.byte_end = end;
    normalize_span_from_text(source, span)
}

fn line_of(file: &Path, fault: &Diagnostic) -> String {
    format!(
        "{}:{}:{}: error [{}] {}",
        file.display(),
        fault.span.line,
        fault.span.column,
        fault.code,
        fault.message
    )
}

/// The refusal of a run in which some file cannot be formatted: every fault,
/// each a line in text mode and an item of `x-lute.diagnostics`.
fn refusal(faults: &[(PathBuf, Diagnostic)]) -> CliError {
    let message = faults
        .iter()
        .map(|(file, fault)| line_of(file, fault))
        .collect::<Vec<_>>()
        .join("\n");
    let items = faults
        .iter()
        .map(|(file, fault)| {
            serde_json::to_value(fault).map(|mut item| {
                item["file"] = file.display().to_string().into();
                item
            })
        })
        .collect::<Result<Vec<_>, _>>();
    match items {
        Ok(items) => {
            let error = CliError::new(ErrorCode::DocumentInvalid, message)
                .with_extra("diagnostic", "E-FMT")
                .with_extra("diagnostics", items);
            match faults.first() {
                Some((file, _)) => error.with_path(file),
                None => error,
            }
        }
        Err(e) => CliError::internal(format!("lute fmt: cannot serialize the diagnostics: {e}")),
    }
}

/// Run `lute fmt [--check] [<PATH>]… [--json]`.
///
/// Selection and output are sorted by path. Every file is read and formatted
/// before any is written, so a path that cannot be read, invalid UTF-8 or a
/// file that cannot be parsed (`E-FMT`, every one of them named) refuses the
/// run (exit 2) with nothing written. Check mode never writes and exits 1
/// when at least one selected input is noncanonical, saying where each one
/// first differs (`E-FMT-CHECK`); a file that cannot be written is reported,
/// the others are still written, and the run exits 1. `--json` answers one
/// report over every selected file.
pub(crate) fn run(paths: &[PathBuf], check: bool, json: bool) -> ExitCode {
    let roots: Vec<PathBuf> = if paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        paths.to_vec()
    };
    let mut files = Vec::new();
    for root in roots {
        if let Err(err) = collect(&root, &mut files) {
            let message = format!("lute fmt: {}: {err}", root.display());
            return envelope::fail(CliError::io(&root, err.kind(), message));
        }
    }
    files.sort();
    files.dedup();
    // Each file with, when it is not canonical, its canonical text and where
    // it first differs.
    let mut rows: Vec<(PathBuf, Option<(String, Span)>)> = Vec::with_capacity(files.len());
    let mut faults: Vec<(PathBuf, Diagnostic)> = Vec::new();
    for path in files {
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) => {
                let message = format!("lute fmt: {}: {err}", path.display());
                return envelope::fail(CliError::io(&path, err.kind(), message));
            }
        };
        let source = match std::str::from_utf8(&bytes) {
            Ok(source) => source,
            Err(err) => {
                let message = format!("lute fmt: {}: invalid UTF-8 ({err})", path.display());
                return envelope::fail(CliError::io(
                    &path,
                    std::io::ErrorKind::InvalidData,
                    message,
                ));
            }
        };
        let formatted = if is_yaml(&path) {
            format_yaml(source)
        } else {
            format_document(source)
        };
        match formatted {
            Ok(result) => {
                let change = result.changed.then(|| {
                    let at = first_difference(source, &result.text);
                    (result.text, at)
                });
                rows.push((path, change));
            }
            Err(found) => faults.extend(found.into_iter().map(|fault| (path.clone(), fault))),
        }
    }
    if !faults.is_empty() {
        return envelope::fail(refusal(&faults));
    }
    let not_canonical = |span: Span| {
        diagnostic(
            "E-FMT-CHECK",
            "not in canonical form from here; `lute fmt` rewrites the file".to_string(),
            span,
        )
    };
    let mut failure = None;
    let mut unwritten = false;
    for (path, change) in &mut rows {
        let Some((canonical, at)) = change else {
            continue;
        };
        if check {
            // The report's rows carry these.
            if !json {
                println!("{}", line_of(path, &not_canonical(*at)));
            }
        } else if let Err(err) = std::fs::write(&*path, canonical.as_bytes()) {
            let message = format!("lute fmt: {}: {err}", path.display());
            envelope::write_failed(&mut failure, CliError::output(path, message));
            // A row says `changed` only for a file that was written.
            *change = None;
            unwritten = true;
        }
    }
    let changed = rows.iter().any(|(_, change)| change.is_some());
    let outcome = Outcome::passed(!(unwritten || check && changed));
    if !json {
        return outcome.into();
    }
    let files = rows
        .iter()
        .map(
            |(path, change)| -> Result<serde_json::Value, serde_json::Error> {
                let mut row = serde_json::json!({
                    "path": path.display().to_string(),
                    "changed": change.is_some(),
                });
                if let (true, Some((_, at))) = (check, change) {
                    row["diagnostic"] = serde_json::to_value(not_canonical(*at))?;
                }
                Ok(row)
            },
        )
        .collect::<Result<Vec<_>, _>>();
    match files {
        Ok(files) => envelope::emit_report_failing(
            &outputs::FMT,
            outcome,
            failure,
            &serde_json::json!({ "applied": !check && changed, "files": files }),
        ),
        Err(e) => envelope::fail(CliError::internal(format!(
            "lute fmt: cannot serialize the report: {e}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_exit_codes_and_write_only_when_changed() {
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("lute-fmt");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("sample.lute");
        let original = "## S\n@narrator: hi  \n";
        std::fs::write(&file, original).unwrap();
        assert_eq!(
            run(std::slice::from_ref(&file), true, false),
            ExitCode::from(1)
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        assert_eq!(
            run(std::slice::from_ref(&file), false, false),
            ExitCode::SUCCESS
        );
        let canonical = std::fs::read_to_string(&file).unwrap();
        assert_ne!(canonical, original);
        assert_eq!(
            run(std::slice::from_ref(&file), true, false),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run(&[root.join("missing.lute")], false, false),
            ExitCode::from(2)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn collection_skips_symlink_loops() {
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("lute-fmt-loop");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("sample.lute");
        std::fs::write(&file, "## S\n@narrator: hi\n").unwrap();
        std::os::unix::fs::symlink(".", root.join("loop")).unwrap();
        let mut files = Vec::new();
        collect(&root, &mut files).unwrap();
        assert_eq!(files, vec![file]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn plugin_yaml_uses_manifest_plugins_dir() {
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("lute-fmt-plugin");
        std::fs::create_dir_all(root.join("extensions/pkg")).unwrap();
        std::fs::create_dir_all(root.join("plugins/pkg")).unwrap();
        std::fs::write(
            root.join("lute.project.yaml"),
            "defaultProfile: core\npluginsDir: extensions\nprofiles:\n  core:\n    plugins: {}\n",
        )
        .unwrap();
        let configured = root.join("extensions/pkg/plugin.yaml");
        let legacy = root.join("plugins/pkg/plugin.yaml");
        std::fs::write(&configured, "id: pkg\n").unwrap();
        std::fs::write(&legacy, "id: legacy\n").unwrap();
        let mut files = Vec::new();
        collect(&root, &mut files).unwrap();
        assert!(files.contains(&configured));
        assert!(!files.contains(&legacy));
        std::fs::remove_dir_all(root).unwrap();
    }
}
