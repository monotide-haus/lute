//! `lute tag` / `lute fix` — the in-place source rewrites, over `.lute` files
//! and directories (dsl 0.22.0 §13; operands and `--check`/`--renumber`,
//! 0.48.0 §3.7, §3.8).
//!
//! A directory is walked recursively (`tag`: the SAME walk `check` uses,
//! [`crate::find_lute_files`]: byte-sorted, symlink aliases deduplicated; `fix`:
//! `.lute` and YAML files), so the files rewritten are exactly the files the
//! project checks, in a deterministic order. Each file is rewritten
//! independently: a refused or unwritable file is reported and the walk
//! continues, so one draft with structural errors does not leave the rest of
//! the tree untagged.
//!
//! Every file is read once before any is rewritten, so a path that cannot be
//! read refuses the run with nothing written.
//!
//! Exit codes: `0` when every file succeeded (changed or not), `1` when some
//! file was refused (`--renumber --commit` on a `codesLocked:` or structurally
//! broken document), `--check` found a change or a file could not be written,
//! `2` on an unreadable path. With `--json` the answer is the one report over
//! every file, beside the failure of the first that could not be written.

mod cel;
mod cel_slots;
mod domain_renames;
mod edits;
mod fix;
mod fix_inputs;
mod tag;
mod tag_sources;
mod version_stamps;
mod volume;
mod yaml_cel;
mod yaml_spans;

use std::path::{Path, PathBuf};

use crate::envelope::{self, CliError};

pub(crate) use fix::fix_long_about;
pub use fix::run_fix;
pub use tag::{TagOptions, run_tag};
pub(crate) use version_stamps::fixes_bindings_version;

/// How one file fared. Ordered by severity so a tree's exit code is the max.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Outcome {
    Unchanged,
    Changed,
    Refused,
    Failed,
}

/// One human line of the text-mode result; the JSON report carries the same
/// facts.
fn out(line: &str) {
    if !envelope::json_mode() {
        println!("{line}");
    }
}

/// Where a file's messages go: a lone file keeps the historical bare
/// `lute: <message>` lines; inside a tree every line names its file, and a
/// file with nothing to do stays silent (the summary counts it).
#[derive(Clone, Copy)]
enum Scope<'a> {
    Single,
    Tree(&'a Path),
}

impl Scope<'_> {
    fn line(self, msg: &str) -> String {
        match self {
            Scope::Single => format!("lute: {msg}"),
            Scope::Tree(file) => format!("lute: {}: {msg}", file.display()),
        }
    }

    fn say(self, msg: &str) {
        out(&self.line(msg));
    }

    /// A line the report does not carry: in JSON mode it is noted on the
    /// answer.
    fn warn(self, msg: &str) {
        if envelope::json_mode() {
            eprintln!("{}", self.line(msg));
        } else {
            println!("{}", self.line(msg));
        }
    }

    /// A no-op report: printed for a lone file only.
    fn say_unchanged(self, msg: &str) {
        if let Scope::Single = self {
            out(&format!("lute: {msg}"));
        }
    }
}

/// `lute: cannot <verb> <path>: <reason>`.
fn io_message(path: &Path, verb: &str, e: &std::io::Error) -> String {
    let e = lute_manifest::io_reason(e);
    format!("lute: cannot {verb} {}: {e}", path.display())
}

/// The refusal of a `path` that cannot be read or walked.
fn io_failure(path: &Path, verb: &str, e: &std::io::Error) -> CliError {
    CliError::io(path, e.kind(), io_message(path, verb, e))
}

fn read(file: &Path) -> Result<String, CliError> {
    std::fs::read_to_string(file).map_err(|e| io_failure(file, "read", &e))
}

fn write(file: &Path, text: &str) -> Result<(), CliError> {
    std::fs::write(file, text).map_err(|e| CliError::output(file, io_message(file, "write", &e)))
}

/// Read every one of `files` before any is rewritten: a refusal leaves the
/// tree as it was.
fn require_readable(files: &[PathBuf]) -> Result<(), CliError> {
    for file in files {
        read(file)?;
    }
    Ok(())
}

/// The files an operand list selects (`dir_files` expands a directory), and
/// whether it is one lone file operand (whose messages stay unprefixed). No
/// operand means `.`. `dedup` keeps the first occurrence of a file named by
/// several operands (`tag`); `fix` counts per operand, as 0.47.2 did.
fn selected(
    paths: &[PathBuf],
    dir_files: impl Fn(&Path) -> std::io::Result<Vec<PathBuf>>,
    dedup: bool,
) -> Result<(Vec<PathBuf>, bool), CliError> {
    let default = [PathBuf::from(".")];
    let paths = if paths.is_empty() {
        &default[..]
    } else {
        paths
    };
    let single = matches!(paths, [path] if !path.is_dir());
    let mut files: Vec<PathBuf> = Vec::new();
    for path in paths {
        let found = if path.is_dir() {
            dir_files(path).map_err(|e| io_failure(path, "walk", &e))?
        } else {
            vec![path.clone()]
        };
        for file in found {
            if !dedup || !files.contains(&file) {
                files.push(file);
            }
        }
    }
    Ok((files, single))
}
