//! Source discovery and parse-only project helpers.
//!
//! Discovery runs before any cache is consulted (which files a command or
//! request reads, which root governs them) and is redone by every command
//! and request, so its probes are not dependency records.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use lute_core_span::{Diagnostic, Span, TextIndex};
use lute_manifest::deps::DependencySink;
use rayon::prelude::*;

use crate::cache::InputCache;

pub fn find_lute_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let sink = DependencySink::none();
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in sink.read_dir(&d)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("lute") {
                out.push(path);
            }
        }
    }
    out.sort();
    let mut deduped = Vec::with_capacity(out.len());
    let mut seen = BTreeSet::new();
    for path in out {
        let canon = sink.canonicalize(&path)?;
        if seen.insert(canon) {
            deduped.push(path);
        }
    }
    Ok(deduped)
}

/// The project root `file` belongs to under `walk_root`: the nearest
/// directory at or above `file`'s that holds a `lute.project.yaml`, stopping
/// at `walk_root` (returned when none does). The empty parent of a relative
/// path is `.` (dsl 0.49.0 §7.4, #188), never a root of its own.
pub fn project_root_for(file: &Path, walk_root: &Path) -> PathBuf {
    let sink = DependencySink::none();
    let mut dir = match file.parent() {
        Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
        Some(parent) => parent,
        None => walk_root,
    };
    loop {
        if sink.is_file(&dir.join("lute.project.yaml")) {
            return dir.to_path_buf();
        }
        if dir == walk_root {
            return walk_root.to_path_buf();
        }
        dir = match dir.parent() {
            Some(parent) if parent.as_os_str().is_empty() && dir != Path::new(".") => {
                Path::new(".")
            }
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => return walk_root.to_path_buf(),
        };
    }
}

pub fn parse_project_docs(
    dir: &Path,
    files: &[PathBuf],
) -> Vec<std::io::Result<(lute_syntax::ast::Document, Vec<Diagnostic>)>> {
    let cache = InputCache::default();
    let sink = DependencySink::none();
    files
        .par_iter()
        .map(|file| {
            let text = sink.read_to_string(file)?;
            let root = project_root_for(file, dir);
            let (built, (mut doc, diags)) =
                crate::input::assemble_input(&cache, file, text, None, Some(&root), None);
            let _ = lute_check::desugar_document(&mut doc, &built.input);
            Ok((doc, diags))
        })
        .collect()
}

pub fn normalize_span_from_text(text: &str, span: Span) -> Span {
    let len = text.len();
    let mut start = span.byte_start.min(len);
    let mut end = span.byte_end.min(len).max(start);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    while end < len && !text.is_char_boundary(end) {
        end += 1;
    }
    let idx = TextIndex::new(text);
    Span::from_bytes(&idx, start, end)
}

pub fn nearest_manifest_dir(file: &Path) -> Option<PathBuf> {
    let sink = DependencySink::none();
    let abs = sink.canonicalize(file).ok()?;
    let start = if sink.is_dir(&abs) {
        abs.as_path()
    } else {
        abs.parent()?
    };
    start
        .ancestors()
        .find(|d| sink.is_file(&d.join("lute.project.yaml")))
        .map(Path::to_path_buf)
}
