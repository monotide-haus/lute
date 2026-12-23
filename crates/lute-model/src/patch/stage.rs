use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::PatchRefusal;

pub(crate) struct Stage {
    pub(crate) root: PathBuf,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(crate) fn rel(root: &Path, path: &Path) -> PathBuf {
    PathBuf::from(
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/"),
    )
}

fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let kind = std::fs::symlink_metadata(&from)?;
        if kind.is_dir() {
            copy_tree(&from, &to)?;
        } else if kind.is_file() {
            std::fs::copy(&from, &to)?;
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                format!("unsupported special file {}", from.display()),
            ));
        }
    }
    Ok(())
}

/// A copy of the project under `root` in the temporary directory, removed
/// with the value returned, or at once when it cannot be made.
pub(crate) fn make_stage(root: &Path) -> Result<Stage, PatchRefusal> {
    static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);
    let unread = |error: std::io::Error| PatchRefusal::Io {
        path: root.to_path_buf(),
        kind: error.kind(),
        message: error.to_string(),
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| unread(std::io::Error::other(error)))?
        .as_nanos();
    let serial = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "lute-patch-{}-{stamp}-{serial}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).map_err(|error| PatchRefusal::Commit {
        message: format!("cannot create the staging directory: {error}"),
        path: path.clone(),
    })?;
    // Held before the copy: what a failed one leaves goes with it.
    let stage = Stage { root: path };
    copy_tree(root, &stage.root).map_err(unread)?;
    Ok(stage)
}

pub(crate) fn all_files(root: &Path) -> std::io::Result<BTreeSet<PathBuf>> {
    let mut files = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                files.insert(rel(root, &path));
            }
        }
    }
    Ok(files)
}

pub(crate) fn changed_files(root: &Path, stage: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths = all_files(root)?;
    paths.extend(all_files(stage)?);
    let mut changed = Vec::new();
    for path in paths {
        let before = std::fs::read(root.join(&path)).ok();
        let after = std::fs::read(stage.join(&path)).ok();
        if before != after {
            changed.push(path);
        }
    }
    Ok(changed)
}
