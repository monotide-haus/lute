//! Path globs of `defaults: uses:`.

use std::path::{Path, PathBuf};

use crate::deps::{DependencySink, ListFilter};

pub(crate) fn is_glob(s: &str) -> bool {
    s.contains(['*', '?'])
}

/// The files under `dir` matching `pattern` (`/`-separated; `*`/`?` within a
/// segment, `**` for any number of directories), as `dir`-relative paths in
/// path order. A glob matching nothing — an existing directory with no match
/// yet, or a directory not created yet (an area not written; git keeps no
/// empty directory) — expands to nothing (dsl 0.26.0 §2.4, prerelease N7).
/// Only a literal (glob-free) entry must exist.
/// Each directory read is a [`crate::deps::Dependency::Listing`] in `sink`.
pub(crate) fn expand_glob(dir: &Path, pattern: &str, sink: &DependencySink) -> Vec<String> {
    let segments: Vec<&str> = pattern
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    let fixed = segments.iter().take_while(|s| !is_glob(s)).count();
    let prefix: PathBuf = segments[..fixed].iter().collect();
    let mut out = Vec::new();
    walk_glob(dir, &prefix, &segments[fixed..], sink, &mut out);
    out.sort();
    out.dedup();
    out
}

fn walk_glob(root: &Path, at: &Path, rest: &[&str], sink: &DependencySink, out: &mut Vec<String>) {
    let Some((seg, tail)) = rest.split_first() else {
        if sink.is_file(&root.join(at)) {
            out.push(at.to_string_lossy().replace('\\', "/"));
        }
        return;
    };
    if *seg == "**" {
        walk_glob(root, at, tail, sink, out);
        let Ok(listing) = sink.list(&root.join(at), ListFilter::GlobDirs) else {
            return;
        };
        for entry in listing.entries {
            walk_glob(root, &at.join(&entry.name), rest, sink, out);
        }
        return;
    }
    let Ok(listing) = sink.list(&root.join(at), ListFilter::GlobSegment((*seg).to_string())) else {
        return;
    };
    for entry in listing.entries {
        walk_glob(root, &at.join(&entry.name), tail, sink, out);
    }
}

/// `*` (any run) and `?` (one char) within one path segment.
pub(crate) fn segment_matches(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}
