//! `ImportCache`: the per-run memo of import graphs, vocabularies, components and files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use lute_core_span::{Diagnostic, Span};
use lute_manifest::deps::{Dependency, DependencySink, Recorded};

use super::parse::ParsedDoc;
#[cfg(doc)]
use super::parse::read_and_parse;
use super::resolve::resolve_imports_in;
#[cfg(doc)]
use crate::schema_import::resolve_imports;
use crate::schema_import::{Memo, SchemaImports};

/// The importer-span placeholder [`ImportCache`] resolves with: no real span
/// has `usize::MAX` offsets, so every diagnostic span equal to it is exactly
/// one `resolve_imports` anchored at its `at` argument.
pub(crate) const AT_PLACEHOLDER: Span = Span {
    byte_start: usize::MAX,
    byte_end: usize::MAX,
    line: u32::MAX,
    column: u32::MAX,
    utf16_range: (u32::MAX, u32::MAX),
};

/// Per-run memo of [`resolve_imports`] — each import graph resolved into a
/// [`ProjectVocab`] per [`ProjectBase`] — and of
/// [`crate::component_import::resolve_components`]: every document of a
/// project that names the same `uses:`/`extends:` (or `components:`) lists
/// from the same directory resolves the same import DAG, so a batch caller (a
/// project check over thousands of scenes) reads and parses each imported file
/// once, and folds what the graph declares once, instead of once per
/// document (spec 0.49.0 §9.2).
///
/// Each result depends on the importing document only through `at`, which is
/// copied verbatim into diagnostic spans; the memo resolves once against
/// [`AT_PLACEHOLDER`] and returns each caller its diagnostics anchored at its
/// `at`, so the shared value is exactly what the uncached resolvers return.
/// Holds no invalidation of its own: a one-shot command assumes the files do
/// not change while it runs. A [`Self::tracked`] cache (the language
/// server's, spec 0.53.0 §3.5) records, per memo entry, the entries it was
/// built from and the filesystem [`Dependency`] records its build observed,
/// so its owner can revalidate ([`Self::revalidate`]) and reclaim
/// ([`Self::mark`], [`Self::sweep`]) it.
///
/// [`ProjectVocab`]: crate::ProjectVocab
/// [`ProjectBase`]: crate::ProjectBase
#[derive(Default)]
pub struct ImportCache {
    imports: Memo<ImportKey, SchemaImports, Recorded<ImportNode>>,
    vocabs: Memo<VocabKey, crate::ProjectVocab, Recorded<ImportNode>>,
    components: Memo<ComponentKey, crate::ComponentSet, Recorded<ImportNode>>,
    /// Each imported file, read once: [`ImportCache::resolve`] is keyed by
    /// the importer's directory, and importers in different directories
    /// reach the same schema files.
    files: Memo<PathBuf, ParsedFile, Recorded<ImportNode>>,
    /// [`crate::ProjectVocab::build`] calls: one per distinct `vocabs` key.
    vocab_builds: AtomicUsize,
    /// Whether entries record their children and dependencies.
    tracked: bool,
}

/// An [`ImportCache`] `imports` key: the importer's directory, `uses:`,
/// `extends:`.
pub type ImportKey = (PathBuf, Vec<String>, Vec<String>);
/// An [`ImportCache`] `vocabs` key: the base's [`crate::ProjectBase::id`]
/// and the [`ImportKey`].
pub type VocabKey = (u64, PathBuf, Vec<String>, Vec<String>);
/// An [`ImportCache`] `components` key: the importer's directory and
/// `components:`.
pub type ComponentKey = (PathBuf, Vec<String>);

/// One entry of one [`ImportCache`] memo.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImportNode {
    Imports(ImportKey),
    Vocab(VocabKey),
    Components(ComponentKey),
    /// A parsed imported file (canonical path).
    File(PathBuf),
}

/// How many entries each [`ImportCache`] memo holds and how many dependency
/// records they own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportCounts {
    pub imports: usize,
    pub vocabs: usize,
    pub components: usize,
    pub files: usize,
    pub dependencies: usize,
}

impl std::fmt::Debug for ImportCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportCache").finish_non_exhaustive()
    }
}

/// One imported file as [`read_and_parse`] reads it against
/// [`AT_PLACEHOLDER`]: the parse, its own edges, and the diagnostics it adds.
#[derive(Clone)]
pub(crate) struct ParsedFile {
    pub(crate) doc: ParsedDoc,
    pub(crate) uses: Vec<String>,
    pub(crate) extends: Vec<String>,
    pub(crate) diags: Vec<Diagnostic>,
}

/// The files memo [`resolve_imports_in`] reads through, and whether its
/// entries record dependencies.
#[derive(Clone, Copy)]
pub(crate) struct FileMemo<'a> {
    pub(crate) memo: &'a Memo<PathBuf, ParsedFile, Recorded<ImportNode>>,
    pub(crate) tracked: bool,
}

impl ImportCache {
    /// A cache whose entries record their children and the dependency
    /// records their builds observed (spec 0.53.0 §3.5).
    pub fn tracked() -> Self {
        Self {
            tracked: true,
            ..Self::default()
        }
    }

    /// The `imports` key of `(base_dir, uses, extends)`.
    pub fn import_key(base_dir: &Path, uses: &[String], extends: &[String]) -> ImportKey {
        (base_dir.to_path_buf(), uses.to_vec(), extends.to_vec())
    }

    /// The `vocabs` key of `(base_dir, uses, extends)` against `base`.
    pub fn vocab_key(
        base: &crate::ProjectBase,
        base_dir: &Path,
        uses: &[String],
        extends: &[String],
    ) -> VocabKey {
        (
            base.id(),
            base_dir.to_path_buf(),
            uses.to_vec(),
            extends.to_vec(),
        )
    }

    /// The `components` key of `(base_dir, components)`.
    pub fn components_key(base_dir: &Path, components: &[String]) -> ComponentKey {
        (base_dir.to_path_buf(), components.to_vec())
    }

    fn record(&self, children: Vec<ImportNode>, sink: DependencySink) -> Recorded<ImportNode> {
        if self.tracked {
            Recorded::new(children, sink)
        } else {
            Recorded::default()
        }
    }

    /// [`resolve_imports`], memoized on `(base_dir, uses, extends)`, with
    /// its diagnostics anchored at [`AT_PLACEHOLDER`].
    fn resolve(&self, base_dir: &Path, uses: &[String], extends: &[String]) -> Arc<SchemaImports> {
        let key = Self::import_key(base_dir, uses, extends);
        self.imports.get_or_init_with(key, || {
            let sink = DependencySink::new(self.tracked);
            let mut reached = Vec::new();
            let files = FileMemo {
                memo: &self.files,
                tracked: self.tracked,
            };
            let imports = resolve_imports_in(
                base_dir,
                uses,
                extends,
                AT_PLACEHOLDER,
                Some(files),
                &sink,
                self.tracked.then_some(&mut reached),
            );
            let children = reached.into_iter().map(ImportNode::File).collect();
            (imports, self.record(children, sink))
        })
    }

    /// The [`crate::ProjectVocab`] of `(base_dir, uses, extends)` against
    /// `base`, memoized on both, and the import diagnostics anchored at `at`.
    pub fn vocab(
        &self,
        base: &crate::ProjectBase,
        base_dir: &Path,
        uses: &[String],
        extends: &[String],
        at: Span,
    ) -> (Arc<crate::ProjectVocab>, Vec<Diagnostic>) {
        let key = Self::vocab_key(base, base_dir, uses, extends);
        let vocab = self.vocabs.get_or_init_with(key, || {
            self.vocab_builds.fetch_add(1, Ordering::Relaxed);
            let sink = DependencySink::new(self.tracked);
            let vocab =
                crate::ProjectVocab::build(base, self.resolve(base_dir, uses, extends), &sink);
            let children = if self.tracked {
                vec![ImportNode::Imports(Self::import_key(
                    base_dir, uses, extends,
                ))]
            } else {
                Vec::new()
            };
            (vocab, self.record(children, sink))
        });
        let mut diags = vocab.imports.diags.clone();
        anchor_at(&mut diags, at);
        (vocab, diags)
    }

    /// [`crate::component_import::resolve_components`], memoized on
    /// `(base_dir, components)`, and its diagnostics anchored at `at`.
    pub fn resolve_components(
        &self,
        base_dir: &Path,
        components: &[String],
        at: Span,
    ) -> (Arc<crate::ComponentSet>, Vec<Diagnostic>) {
        let key = Self::components_key(base_dir, components);
        let cached = self.components.get_or_init_with(key, || {
            let sink = DependencySink::new(self.tracked);
            let set = crate::component_import::resolve_components_in(
                base_dir,
                components,
                AT_PLACEHOLDER,
                &sink,
            );
            (set, self.record(Vec::new(), sink))
        });
        let mut diags = cached.diags.clone();
        anchor_at(&mut diags, at);
        (cached, diags)
    }

    /// How many vocabularies [`Self::vocab`] built: one per distinct
    /// `(base, base_dir, uses, extends)`, however many documents asked.
    pub fn vocab_builds(&self) -> usize {
        self.vocab_builds.load(Ordering::Relaxed)
    }

    /// Every entry reachable from `roots` through the recorded children: the
    /// closure a sweep keeps.
    pub fn mark(&self, roots: impl IntoIterator<Item = ImportNode>) -> HashSet<ImportNode> {
        let mut marked = HashSet::new();
        let mut todo: Vec<ImportNode> = roots.into_iter().collect();
        while let Some(node) = todo.pop() {
            if marked.contains(&node) {
                continue;
            }
            let children = match &node {
                ImportNode::Imports(k) => self.imports.meta(k, |m| m.children.clone()),
                ImportNode::Vocab(k) => self.vocabs.meta(k, |m| m.children.clone()),
                ImportNode::Components(k) => self.components.meta(k, |m| m.children.clone()),
                ImportNode::File(k) => self.files.meta(k, |m| m.children.clone()),
            };
            todo.extend(children.into_iter().flatten());
            marked.insert(node);
        }
        marked
    }

    /// Remove every built entry not in `marked`, with its dependency records.
    pub fn sweep(&self, marked: &HashSet<ImportNode>) {
        // The keys are cloned to probe the set: only a tracked cache sweeps,
        // and it holds a handful of configurations.
        self.imports
            .retain(|k| marked.contains(&ImportNode::Imports(k.clone())));
        self.vocabs
            .retain(|k| marked.contains(&ImportNode::Vocab(k.clone())));
        self.components
            .retain(|k| marked.contains(&ImportNode::Components(k.clone())));
        self.files
            .retain(|k| marked.contains(&ImportNode::File(k.clone())));
    }

    /// Every dependency record of every entry.
    pub fn dependencies(&self) -> Vec<Dependency> {
        let mut out = Vec::new();
        let mut collect = |m: &Recorded<ImportNode>| out.extend(m.records());
        self.imports.for_each_meta(&mut collect);
        self.vocabs.for_each_meta(&mut collect);
        self.components.for_each_meta(&mut collect);
        self.files.for_each_meta(&mut collect);
        out
    }

    /// The entries each memo holds and the dependency records they own.
    pub fn counts(&self) -> ImportCounts {
        let mut dependencies = 0;
        let mut count = |m: &Recorded<ImportNode>| dependencies += m.dependency_count();
        let imports = self.imports.for_each_meta(&mut count);
        let vocabs = self.vocabs.for_each_meta(&mut count);
        let components = self.components.for_each_meta(&mut count);
        let files = self.files.for_each_meta(&mut count);
        ImportCounts {
            imports,
            vocabs,
            components,
            files,
            dependencies,
        }
    }

    /// Whether every dependency record still holds
    /// ([`Recorded::revalidate`]); `dirty` says which records a notification
    /// marked.
    pub fn revalidate(&self, dirty: &dyn Fn(&Dependency) -> bool) -> bool {
        let mut ok = true;
        let mut check = |m: &Recorded<ImportNode>| ok = ok && m.revalidate(dirty);
        self.imports.for_each_meta(&mut check);
        self.vocabs.for_each_meta(&mut check);
        self.components.for_each_meta(&mut check);
        self.files.for_each_meta(&mut check);
        ok
    }

    /// Whether any dependency record names `path` ([`Dependency::names`]).
    pub fn names(&self, path: &Path) -> bool {
        let mut hit = false;
        let mut probe = |m: &Recorded<ImportNode>| hit = hit || m.names(path);
        self.imports.for_each_meta(&mut probe);
        self.vocabs.for_each_meta(&mut probe);
        self.components.for_each_meta(&mut probe);
        self.files.for_each_meta(&mut probe);
        hit
    }
}

/// Replace every [`AT_PLACEHOLDER`] span (outer or `related`) with `at`.
pub(crate) fn anchor_at(diags: &mut [Diagnostic], at: Span) {
    for d in diags {
        if d.span == AT_PLACEHOLDER {
            d.span = at;
        }
        for r in &mut d.related {
            anchor_at(std::slice::from_mut(&mut r.diagnostic), at);
        }
    }
}
