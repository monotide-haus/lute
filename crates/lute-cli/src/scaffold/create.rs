//! Writing one new document without overwriting, and reporting it.

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use super::blocker;
use crate::envelope::{self, CliError, Outcome, emit_report, outputs};

/// Create `path` with `content` (creating parent dirs), refusing to overwrite
/// an existing file. `Err` is the exit code of the reported failure: `2` for
/// a refusal (nothing written), `1` when the file system cannot write.
pub(crate) fn create(path: &Path, content: &str) -> Result<(), ExitCode> {
    if path.exists() {
        return Err(envelope::fail(CliError::exists(
            path,
            format!(
                "lute new: `{}` already exists — refusing to overwrite",
                path.display()
            ),
        )));
    }
    if let Some(blocker) = blocker(path) {
        return Err(envelope::fail(CliError::exists(
            blocker,
            format!(
                "lute new: `{}` exists and is not a directory, so `{}` cannot be created",
                blocker.display(),
                path.display()
            ),
        )));
    }
    if let Some(parent) = path.parent()
        && let Err(e) = fs::create_dir_all(parent)
    {
        let e = lute_manifest::io_reason(&e);
        return Err(envelope::fail(CliError::output(
            parent,
            format!("lute new: cannot create `{}`: {e}", parent.display()),
        )));
    }
    if let Err(e) = fs::write(path, content) {
        let e = lute_manifest::io_reason(&e);
        return Err(envelope::fail(CliError::output(
            path,
            format!("lute new: cannot write `{}`: {e}", path.display()),
        )));
    }
    Ok(())
}

/// The success lines of `lute new <kind>` or, with `--json`, its
/// `{kind, id, path}` report. `note` is what the report does not carry.
pub(crate) fn created(
    kind: &str,
    id: &str,
    path: &Path,
    hint: &str,
    note: Option<&str>,
) -> ExitCode {
    if envelope::json_mode() {
        if let Some(note) = note {
            eprintln!("{note}");
        }
        return emit_report(
            &outputs::NEW,
            Outcome::Success,
            &serde_json::json!({
                "kind": kind,
                "id": id,
                "path": path.display().to_string(),
            }),
        );
    }
    println!("created {}", path.display());
    println!("  {hint}");
    if let Some(note) = note {
        println!("  {note}");
    }
    ExitCode::SUCCESS
}
