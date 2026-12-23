//! Semantic project diff command.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::envelope::{self, outputs, CliError, ErrorCode, Outcome};
use crate::project::model_cli_error_with_message;
use lute_model::{diff, ModelOptions, ProjectModel};
struct Materialized {
    /// The project root the model is built from.
    root: PathBuf,
    /// The temporary directory a `git:` side was extracted into.
    temp: Option<PathBuf>,
}
impl Drop for Materialized {
    fn drop(&mut self) {
        if let Some(temp) = &self.temp {
            let _ = std::fs::remove_dir_all(temp);
        }
    }
}

/// Where a `git:` side is archived from (dsl 0.47.0 §5.3): when the other
/// side is a directory inside the current work tree, that subtree of the
/// work tree's top level; otherwise the current directory's tree (0.46).
struct GitSource {
    /// `git -C` directory; `None` archives from the current directory.
    toplevel: Option<PathBuf>,
    /// The other side's toplevel-relative path (empty: the whole tree).
    subtree: PathBuf,
}

fn git_source(other: &Path) -> GitSource {
    let cwd_tree = GitSource {
        toplevel: None,
        subtree: PathBuf::new(),
    };
    if other.to_string_lossy().starts_with("git:") {
        return cwd_tree;
    }
    let Ok(output) = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
    else {
        return cwd_tree;
    };
    if !output.status.success() {
        return cwd_tree;
    }
    let toplevel = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim_end());
    let (Ok(toplevel), Ok(other)) = (toplevel.canonicalize(), other.canonicalize()) else {
        return cwd_tree;
    };
    match other.strip_prefix(&toplevel) {
        Ok(subtree) if other.is_dir() => GitSource {
            subtree: subtree.to_path_buf(),
            toplevel: Some(toplevel),
        },
        _ => cwd_tree,
    }
}
struct ArchiveCleanup(PathBuf);
impl Drop for ArchiveCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn validate_archive_entries(listing: &[u8], detailed: &[u8]) -> Result<(), String> {
    for raw in String::from_utf8_lossy(listing).lines() {
        let name = raw.trim_end_matches('/');
        let path = Path::new(name);
        if path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(format!("unsafe git archive entry `{name}`"));
        }
    }
    for raw in String::from_utf8_lossy(detailed).lines() {
        let Some(kind) = raw.as_bytes().first().copied() else {
            continue;
        };
        if !matches!(kind, b'd' | b'-') {
            return Err("git archive contains a symlink, submodule, or special file".into());
        }
    }
    Ok(())
}

/// Why a side of the diff cannot be read.
enum SideError {
    /// The revision, or the directory in it, does not exist.
    Absent(String),
    /// It exists and cannot be used.
    Unusable(String),
    /// The temporary copy of the revision cannot be written at this path.
    Unwritten(PathBuf, String),
}
impl From<String> for SideError {
    fn from(message: String) -> Self {
        SideError::Unusable(message)
    }
}
impl From<&str> for SideError {
    fn from(message: &str) -> Self {
        SideError::Unusable(message.to_owned())
    }
}

fn materialize(side: &Path, other: &Path) -> Result<Materialized, CliError> {
    let text = side.to_string_lossy();
    let Some(revision) = text.strip_prefix("git:") else {
        if !side.is_dir() {
            return Err(CliError::not_a_directory(
                side,
                format!(
                    "lute diff: E-DIFF-INPUT: {} is not a project directory",
                    side.display()
                ),
            ));
        }
        return Ok(Materialized {
            root: side.to_path_buf(),
            temp: None,
        });
    };
    materialize_revision(revision, other).map_err(|error| {
        let (code, message) = match error {
            SideError::Absent(message) => (ErrorCode::PathNotFound, message),
            SideError::Unusable(message) => (ErrorCode::PathInvalid, message),
            SideError::Unwritten(path, message) => {
                return CliError::output(&path, format!("lute diff: {message}"));
            }
        };
        CliError::new(code, format!("lute diff: E-DIFF-INPUT: {message}")).with_path(side)
    })
}

/// The model of one side, built from `root` and named by the operand `given`.
/// A side that does not parse, or does not build into a complete model, is
/// refused: compared as it stands, its missing story would read as a change.
fn side_model(
    side: &str,
    given: &Path,
    root: &Path,
    opts: &ModelOptions,
) -> Result<ProjectModel, CliError> {
    let model = ProjectModel::build_single_root(root, opts).map_err(|e| {
        model_cli_error_with_message(
            root,
            &e,
            format!("lute diff: E-DIFF-INPUT: cannot build {side} model: {e}"),
        )
    })?;
    let Some(diff::Incomplete { code, faults }) = diff::incomplete(&model) else {
        return Ok(model);
    };
    let what = if code == "E-DIFF-INPUT" {
        "cannot be parsed"
    } else {
        "does not build into a complete model"
    };
    let mut message = format!(
        "lute diff: {code}: the {side} side {} {what}",
        given.display()
    );
    let mut diagnostics = Vec::with_capacity(faults.len());
    for (file, diagnostic) in &faults {
        message.push_str(&format!(
            "\n{}:{}:{}: error [{}] {}",
            file.display(),
            diagnostic.span.line,
            diagnostic.span.column,
            diagnostic.code,
            diagnostic.text()
        ));
        let mut item = serde_json::to_value(diagnostic).map_err(|e| {
            CliError::internal(format!("lute diff: cannot serialize the diagnostics: {e}"))
        })?;
        item["file"] = file.display().to_string().into();
        diagnostics.push(item);
    }
    Err(CliError::new(ErrorCode::DocumentInvalid, message)
        .with_path(given)
        .with_extra("diagnostic", code)
        .with_extra("diagnostics", diagnostics))
}

fn materialize_revision(revision: &str, other: &Path) -> Result<Materialized, SideError> {
    if revision.is_empty() {
        return Err("empty git revision".into());
    }
    let source = git_source(other);
    let pathspec = source
        .subtree
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let git = || {
        let mut git = Command::new("git");
        // Directory names are paths, never pathspec magic or globs.
        git.arg("--literal-pathspecs");
        if let Some(toplevel) = &source.toplevel {
            git.arg("-C").arg(toplevel);
        }
        git
    };
    if !pathspec.is_empty() {
        // A revision that resolves but lacks the compared directory gets a
        // message naming both; an unknown revision is git archive's error.
        let resolves = |object: &str| {
            git()
                .args(["cat-file", "-t", object])
                .output()
                .ok()
                .filter(|out| out.status.success())
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        };
        if resolves(&format!("{revision}^{{tree}}")).is_some()
            && resolves(&format!("{revision}:{pathspec}")).as_deref() != Some("tree")
        {
            return Err(SideError::Absent(format!(
                "`{pathspec}` is not a directory at git revision `{revision}`"
            )));
        }
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let root = std::env::temp_dir().join(format!("lute-diff-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&root).map_err(|e| {
        SideError::Unwritten(
            root.clone(),
            format!("cannot create temporary directory: {e}"),
        )
    })?;
    let archive = root.with_extension("tar");
    let _archive_cleanup = ArchiveCleanup(archive.clone());
    let mut git = git();
    git.args(["archive", "--format=tar", revision]);
    if !pathspec.is_empty() {
        git.args(["--", &pathspec]);
    }
    let status = git
        .output()
        .map_err(|e| format!("cannot invoke git archive: {e}"))?;
    if !status.status.success() {
        let _ = std::fs::remove_dir_all(&root);
        return Err(SideError::Absent(format!(
            "git archive {revision} failed: {}",
            String::from_utf8_lossy(&status.stderr).trim()
        )));
    }
    std::fs::write(&archive, status.stdout).map_err(|e| {
        SideError::Unwritten(archive.clone(), format!("cannot write git archive: {e}"))
    })?;
    let listing = Command::new("tar")
        .args(["-tf"])
        .arg(&archive)
        .output()
        .map_err(|e| e.to_string())?;
    if !listing.status.success() {
        let _ = std::fs::remove_dir_all(&root);
        return Err("cannot inspect git archive".into());
    }
    let detailed = Command::new("tar")
        .args(["-tvf"])
        .arg(&archive)
        .output()
        .map_err(|e| e.to_string())?;
    if !detailed.status.success() {
        let _ = std::fs::remove_dir_all(&root);
        return Err("cannot inspect git archive entry types".into());
    }
    if let Err(error) = validate_archive_entries(&listing.stdout, &detailed.stdout) {
        let _ = std::fs::remove_dir_all(&root);
        return Err(error.into());
    }
    let status = Command::new("tar")
        .args(["-xf"])
        .arg(&archive)
        .args(["-C"])
        .arg(&root)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&root);
        return Err("cannot extract git archive".into());
    }
    let _ = std::fs::remove_file(&archive);
    let mut expected = String::from_utf8_lossy(&listing.stdout)
        .lines()
        .map(|s| s.trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    expected.sort();
    let mut actual = Vec::new();
    let mut verify = vec![root.clone()];
    while let Some(dir) = verify.pop() {
        for entry in std::fs::read_dir(&dir)
            .map_err(|e| e.to_string())?
            .flatten()
        {
            let path = entry.path();
            let relative = path
                .strip_prefix(&root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .to_string();
            actual.push(relative);
            if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                verify.push(path);
            }
        }
    }
    actual.sort();
    if expected != actual {
        let _ = std::fs::remove_dir_all(&root);
        return Err("materialized git archive does not match validated input set".into());
    }
    // The archive itself is not a materialized project entry.
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)
            .map_err(|e| e.to_string())?
            .flatten()
        {
            let path = entry.path();
            let metadata = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if metadata.file_type().is_symlink() || (!metadata.is_file() && !metadata.is_dir()) {
                let _ = std::fs::remove_dir_all(&root);
                return Err(SideError::Unusable(format!(
                    "unsafe materialized archive entry `{}`",
                    path.display()
                )));
            }
            if metadata.is_dir() {
                stack.push(path);
            }
        }
    }
    Ok(Materialized {
        root: root.join(&source.subtree),
        temp: Some(root),
    })
}

pub(crate) fn run(before: &Path, after: &Path, json: bool) -> ExitCode {
    let before_side = match materialize(before, after) {
        Ok(side) => side,
        Err(error) => return envelope::fail(error),
    };
    let after_side = match materialize(after, before) {
        Ok(side) => side,
        Err(error) => return envelope::fail(error),
    };
    let opts = ModelOptions {
        compile: true,
        ..ModelOptions::default()
    };
    let before_model = match side_model("before", before, &before_side.root, &opts) {
        Ok(model) => model,
        Err(error) => return envelope::fail(error),
    };
    let after_model = match side_model("after", after, &after_side.root, &opts) {
        Ok(model) => model,
        Err(error) => return envelope::fail(error),
    };
    let report = match diff::diff_models(&before_model, &after_model) {
        Ok(report) => report,
        Err(e) => {
            return envelope::fail(CliError::input_without_path(format!(
                "lute diff: E-DIFF-MODEL: {e}"
            )));
        }
    };
    if json {
        envelope::emit_report(&outputs::DIFF, Outcome::Success, &report)
    } else {
        envelope::emit_text(&diff::human(&report), Outcome::Success)
    }
}

#[cfg(test)]
mod tests {
    use super::validate_archive_entries;

    #[test]
    fn archive_validator_rejects_unsafe_names_and_types() {
        assert!(validate_archive_entries(b"/absolute\n", b"-rw-r--r-- x x 1 file\n").is_err());
        assert!(validate_archive_entries(b"../escape\n", b"-rw-r--r-- x x 1 file\n").is_err());
        assert!(validate_archive_entries(b"safe\n", b"lrwxrwxrwx x x 1 link\n").is_err());
        validate_archive_entries(b"safe/\n", b"drwxr-xr-x x x 1 safe/\n").unwrap();
    }
}
