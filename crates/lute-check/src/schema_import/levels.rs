//! Picking the winning declaration of a name across composition depths, and its duplicates.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lute_core_span::{Diagnostic, Span};
use lute_manifest::deps::DependencySink;

#[cfg(doc)]
use super::graph::import_order;
use super::uses_diag;

#[derive(Clone, Copy)]
pub(crate) struct LevelDupItem<'a> {
    pub(crate) code: &'a str,
    pub(crate) noun: &'a str,
    pub(crate) name: &'a str,
}

#[derive(Clone, Copy)]
pub(crate) struct LevelDupCtx<'a> {
    pub(crate) order: &'a BTreeMap<PathBuf, usize>,
    pub(crate) at: Span,
    pub(crate) sink: &'a DependencySink,
}

/// Report `E-USES-DUP-*`/`E-KIND-NAME-CLASH` for every depth level at which
/// >= 2 DISTINCT files declare `name`, and return those levels. The two named
/// > files are the first pair in import `order` ([`import_order`]); dsl 0.26
/// > §2.7: reported at the later one's declaration line
/// > ([`crate::rel_schema::at_origin`]), naming the earlier by its
/// > project-relative path and line ([`crate::rel_schema::origin_display`]),
/// > so the project roll-up folds every importer's copy into one report;
/// > `origin_of` locates `name` in a file (`None` keeps the importer anchor).
pub(crate) fn emit_level_dups<T>(
    item: &LevelDupItem<'_>,
    entries: &[(PathBuf, usize, T)],
    origin_of: &dyn Fn(&Path) -> Option<crate::rel_schema::DeclOrigin>,
    ctx: &LevelDupCtx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Vec<usize> {
    let LevelDupItem { code, noun, name } = *item;
    let LevelDupCtx { order, at, sink } = *ctx;
    let mut by_depth: BTreeMap<usize, Vec<&PathBuf>> = BTreeMap::new();
    for (file, depth, _) in entries {
        by_depth.entry(*depth).or_default().push(file);
    }
    let mut levels = Vec::new();
    for (depth, mut files) in by_depth {
        files.sort_by_key(|f| (order.get(*f).copied().unwrap_or(usize::MAX), *f));
        files.dedup();
        if files.len() >= 2 {
            let first = origin_of(files[0]);
            let line = first
                .as_ref()
                .filter(|o| o.span.line > 0)
                .map_or(String::new(), |o| format!(":{}", o.span.line));
            let d = uses_diag(
                code,
                format!(
                    "{noun} `{name}` is declared by two imports (`{}{line}` and `{}`); keep one",
                    crate::rel_schema::origin_display(files[0], sink),
                    crate::rel_schema::origin_display(files[1], sink),
                ),
                at,
            );
            diags.push(crate::rel_schema::at_origin(
                d,
                origin_of(files[1]).as_ref(),
            ));
            levels.push(depth);
        }
    }
    levels
}

/// The winning declaration for a name: the MIN-depth decl, breaking a tie (a
/// same-min-depth dup, already reported) by the byte-sorted-first file for a
/// stable, order-independent result. `None` only for an (impossible) empty group.
pub(crate) fn pick_winner<T: Clone>(entries: &[(PathBuf, usize, T)]) -> Option<(T, usize)> {
    entries
        .iter()
        .min_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
        .map(|w| (w.2.clone(), w.1))
}
