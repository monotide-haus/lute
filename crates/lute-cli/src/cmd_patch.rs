//! Atomic source patch command.

use std::path::{Component, Path};
use std::process::ExitCode;

use lute_model::{apply_patch, ModelOptions, PatchRefusal, PatchReport, PatchRequest};
use serde::Serialize;

use crate::envelope::{self, outputs, CliError, ErrorCode, Outcome};

/// The JSON `data` of an accepted patch.
#[derive(Serialize)]
struct Accepted<'a> {
    accepted: bool,
    #[serde(flatten)]
    report: &'a PatchReport,
}

/// The failure a refused patch answers with: its message is the text-mode
/// stderr line, its detail is in `error.x-lute`.
fn refusal_error(dir: &Path, refusal: PatchRefusal) -> CliError {
    let message = format!("lute patch: {refusal}");
    match refusal {
        PatchRefusal::Stale { expected, actual } => CliError::new(ErrorCode::PatchStale, message)
            .with_extra("expected", expected)
            .with_extra("actual", actual),
        PatchRefusal::Target { node, reason } => {
            CliError::new(ErrorCode::PatchTargetInvalid, message)
                .with_extra("target", node.canonical())
                .with_extra("reason", reason)
        }
        PatchRefusal::Edit { index, reason } => CliError::new(ErrorCode::PatchEditInvalid, message)
            .with_extra("index", index)
            .with_extra("reason", reason),
        PatchRefusal::Check(diagnostics) => match serde_json::to_value(diagnostics) {
            Ok(diagnostics) => CliError::new(ErrorCode::PatchResultInvalid, message)
                .with_extra("diagnostics", diagnostics),
            Err(e) => {
                CliError::internal(format!("lute patch: cannot serialize the diagnostics: {e}"))
            }
        },
        PatchRefusal::Preserve(changes) => {
            let changes = changes
                .iter()
                .map(|(preserve, change)| {
                    serde_json::to_value(change).map(|mut item| {
                        item["preserve"] = preserve.as_str().into();
                        item
                    })
                })
                .collect::<Result<Vec<_>, _>>();
            match changes {
                Ok(changes) => CliError::new(ErrorCode::PatchPreserveConflict, message)
                    .with_extra("changes", changes),
                Err(e) => {
                    CliError::internal(format!("lute patch: cannot serialize the changes: {e}"))
                }
            }
        }
        PatchRefusal::Manifest { diagnostic, .. } => match serde_json::to_value(diagnostic) {
            Ok(diagnostic) => CliError::new(ErrorCode::DocumentInvalid, message)
                .with_path(&dir.join("lute.project.yaml"))
                .with_extra("diagnostic", "E-DIFF-INPUT")
                .with_extra("diagnostics", vec![diagnostic]),
            Err(e) => {
                CliError::internal(format!("lute patch: cannot serialize the diagnostics: {e}"))
            }
        },
        PatchRefusal::Format { path } => {
            CliError::new(ErrorCode::PatchFormatInvalid, message).with_path(&path)
        }
        PatchRefusal::Io { path, kind, .. } => {
            // A file of the project is named by its path inside it. Every
            // other path (the root, the removed staging copy) is a fault of
            // the project.
            let inside =
                path != dir && path.components().all(|c| matches!(c, Component::Normal(_)));
            if inside {
                CliError::io(&dir.join(path), kind, message)
            } else {
                CliError::io(dir, kind, message)
            }
        }
        PatchRefusal::Commit { path, .. } => CliError::output(&dir.join(path), message),
    }
}

/// Run `lute patch` after parsing the strict request schema. An accepted
/// patch or dry run answers with its report and `accepted: true`; it is exit
/// `0` when it changes no meaning and `1` when it does. A refused patch or a
/// malformed request is exit `2`, and a result that could not be written is
/// exit `1`.
pub(crate) fn run(
    dir: &Path,
    patch: &Path,
    dry_run: bool,
    json: bool,
    opts: &ModelOptions,
) -> ExitCode {
    let input = match std::fs::read_to_string(patch) {
        Ok(input) => input,
        Err(error) => {
            return envelope::fail(CliError::io(
                patch,
                error.kind(),
                format!("lute patch: cannot read {}: {error}", patch.display()),
            ));
        }
    };
    let request: PatchRequest = match serde_json::from_str(&input) {
        Ok(request) => request,
        Err(error) => {
            return envelope::fail(
                CliError::new(
                    ErrorCode::PatchEditInvalid,
                    format!(
                        "lute patch: {}: E-PATCH-EDIT: invalid patch JSON: {error}",
                        patch.display()
                    ),
                )
                .with_path(patch)
                .with_extra("reason", error.to_string()),
            );
        }
    };
    let report = match apply_patch(dir, request, dry_run, opts) {
        Ok(report) => report,
        Err(refusal) => return envelope::fail(refusal_error(dir, refusal)),
    };
    let outcome = Outcome::passed(report.diff.changes.is_empty());
    if json {
        let data = Accepted {
            accepted: true,
            report: &report,
        };
        return envelope::emit_report(&outputs::PATCH, outcome, &data);
    }
    let writes = report
        .writes
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let text = format!(
        "before: sha256:{}\nafter: sha256:{}\nwrites: {writes}\nchanges: {}\n",
        report.before.sha256,
        report.after.sha256,
        report.diff.changes.len()
    );
    envelope::emit_text(&text, outcome)
}
