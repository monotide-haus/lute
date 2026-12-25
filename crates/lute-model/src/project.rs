use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
fn annotate_diagnostic(diagnostic: &mut Diagnostic) {
    lute_check::evidence::annotate(std::slice::from_mut(diagnostic));
    for related in &mut diagnostic.related {
        annotate_diagnostic(&mut related.diagnostic);
    }
}

use lute_check::{CheckInput, CheckResult, FoldedEnv, Mode, fold_env};
use lute_compile::index::{IndexInput, build_index};
use lute_compile::{ExecutionIr, SourceMap, compile_mapped_parsed};
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_ir::ProjectIndex;
use lute_manifest::project::{E_MANIFEST, ProjectLoadError};
use rayon::prelude::*;

use crate::revision::{ProjectRevision, project_revision};
use lute_load::{
    InputCache, ReadError, assemble_input_with_mode, find_lute_files, project_root_for,
    read_document,
};

pub type DocGroup = Vec<(PathBuf, lute_syntax::ast::Document, FoldedEnv)>;
pub type ByRoot = BTreeMap<PathBuf, DocGroup>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModelOptions {
    pub providers: Option<PathBuf>,
    pub permission_profile: Option<String>,
    pub mode: Mode,
    pub compile: bool,
    pub wip: bool,
}

impl Default for ModelOptions {
    fn default() -> Self {
        Self {
            providers: None,
            permission_profile: None,
            mode: Mode::Ci,
            compile: true,
            wip: false,
        }
    }
}

#[derive(Debug)]
pub enum ModelError {
    /// The project's files cannot be walked or hashed: the failure's kind,
    /// and the line that says so.
    Io {
        kind: std::io::ErrorKind,
        message: String,
    },
    /// A document of the project cannot be read.
    Read(ReadError),
    Input(String),
    Resolve(String),
    Compile {
        path: PathBuf,
        diagnostics: Vec<Diagnostic>,
    },
    Index(Vec<lute_compile::index::IndexError>),
}

impl ModelError {
    /// The kind of the I/O failure behind it; `InvalidData` when no file
    /// failed.
    pub(crate) fn io_kind(&self) -> std::io::ErrorKind {
        match self {
            Self::Io { kind, .. } => *kind,
            Self::Read(error) => error.source.kind(),
            Self::Input(_) | Self::Resolve(_) | Self::Compile { .. } | Self::Index(_) => {
                std::io::ErrorKind::InvalidData
            }
        }
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { message: s, .. } | Self::Input(s) | Self::Resolve(s) => f.write_str(s),
            Self::Read(error) => fmt::Display::fmt(error, f),
            Self::Compile { path, diagnostics } => write!(
                f,
                "cannot compile {} ({} diagnostics)",
                path.display(),
                diagnostics.len()
            ),
            Self::Index(errors) => {
                write!(f, "cannot build project index ({} conflicts)", errors.len())
            }
        }
    }
}
impl std::error::Error for ModelError {}

#[derive(Debug)]
pub struct ModelDocument {
    pub path: PathBuf,
    pub input: CheckInput,
    pub doc: lute_syntax::ast::Document,
    /// Desugared document before project-only component effects are spliced.
    /// Compilation starts from this boundary; codegen reparses raw CEL only
    /// where it needs expression trees, so no check-arena handles are needed.
    compile_doc: Option<lute_syntax::ast::Document>,
    pub folded: FoldedEnv,
    pub check: CheckResult,
    /// The reconciled analysis-only check when compilation changed
    /// [`Self::check`]; `None` while it did not ([`Self::analysis_check`]).
    analysis_check: Option<CheckResult>,
    pub artifact: Option<ExecutionIr>,
    pub source_map: Option<SourceMap>,
    pub resolve_error: bool,
    pub resolve_blocks: bool,
    pub resolve_diags: Vec<lute_manifest::project::ResolveDiag>,
    pub project_diags: Vec<String>,
}

impl ModelDocument {
    /// The reconciled analysis-only check: what a `compile: false` model
    /// reports for this document. Compilation appends compile-gate
    /// diagnostics to [`Self::check`] and can flip its `ok` (spec 0.49.0
    /// §9.6).
    pub fn analysis_check(&self) -> &CheckResult {
        self.analysis_check.as_ref().unwrap_or(&self.check)
    }
}

#[derive(Debug)]
pub struct ReconciledOutputs {
    pub checks: Vec<(PathBuf, CheckResult)>,
    pub diagnostics: Vec<(PathBuf, Diagnostic)>,
    pub nodes_by_path: BTreeMap<PathBuf, Vec<(lute_check::connectivity::NodeId, Span)>>,
    pub fact_envs: BTreeMap<PathBuf, lute_check::FactEnv>,
    pub scenarios: BTreeMap<PathBuf, crate::scenario::RootScenario>,
}

/// A `lute.project.yaml` that exists and does not load. The model is built
/// without it, so a command that answers from a model reports this and fails.
#[derive(Clone, Debug)]
pub struct ManifestError {
    /// The line whole-project `check` prints for it.
    pub line: String,
    /// `E-MANIFEST` at the position of the manifest the load failed at.
    pub diagnostic: Diagnostic,
}

impl ManifestError {
    fn of(root: &Path, error: &ProjectLoadError) -> Self {
        let (message, line, column) = match error {
            ProjectLoadError::Io { .. } => (error.to_string(), 1, 1),
            ProjectLoadError::Yaml {
                line,
                column,
                message,
                ..
            }
            | ProjectLoadError::Invalid {
                line,
                column,
                reason: message,
                ..
            } => (message.clone(), *line, *column),
        };
        let text = std::fs::read_to_string(root.join("lute.project.yaml")).unwrap_or_default();
        let offset = text
            .split_inclusive('\n')
            .take(line.saturating_sub(1))
            .map(str::len)
            .sum::<usize>();
        let offset = text[offset..]
            .char_indices()
            .nth(column.saturating_sub(1))
            .map_or(text.len(), |(i, _)| offset + i);
        let index = lute_core_span::TextIndex::new(&text);
        ManifestError {
            line: error.to_string(),
            diagnostic: Diagnostic {
                code: E_MANIFEST.to_string(),
                severity: Severity::Error,
                message,
                span: Span::from_bytes(&index, offset, offset),
                layer: Layer::Logic,
                fixits: Vec::new(),
                provenance: None,
                covered: Vec::new(),
                related: Vec::new(),
                evidence: None,
            },
        }
    }
}

#[derive(Debug)]
pub struct ProjectModel {
    root: PathBuf,
    manifest: Option<lute_manifest::project::ProjectConfig>,
    manifest_error: Option<Box<ManifestError>>,
    documents: Vec<ModelDocument>,
    project_diagnostics: Vec<(PathBuf, Diagnostic)>,
    /// The project diagnostics a `compile: false` model reports, when they
    /// differ from [`Self::project_diagnostics`]
    /// ([`Self::analysis_diagnostics`]).
    analysis_diagnostics: Option<Vec<(PathBuf, Diagnostic)>>,
    index: Option<ProjectIndex>,
    /// Resolved and graph-validated project identity migrations.
    identity_renames: crate::rename::ResolvedRenames,
    reconciled: ReconciledOutputs,
    revisions: ProjectRevision,
    /// Derived from the fields above and never invalidated: the model is
    /// immutable once built, so the graph is built at most once per model.
    graph: std::sync::OnceLock<lute_semantic::SemanticGraph>,
}

impl ProjectModel {
    pub fn build(root: &Path, opts: &ModelOptions) -> Result<Self, ModelError> {
        Self::build_impl(root, opts, false)
    }

    /// Build one explicit project root without discovering nested roots.
    /// Capabilities and connectivity resolve against this root for every
    /// document under it, matching `--project <dir>` semantics.
    pub fn build_single_root(root: &Path, opts: &ModelOptions) -> Result<Self, ModelError> {
        Self::build_impl(root, opts, true)
    }

    fn build_impl(
        root: &Path,
        opts: &ModelOptions,
        own_root_only: bool,
    ) -> Result<Self, ModelError> {
        let root = root.to_path_buf();
        let files = find_lute_files(&root).map_err(|e| ModelError::Io {
            kind: e.kind(),
            message: format!(
                "lute: cannot walk {}: {}",
                root.display(),
                lute_manifest::io_reason(&e)
            ),
        })?;
        let files: Vec<PathBuf> = if own_root_only {
            files
                .into_iter()
                .filter(|p| project_root_for(p, &root) == root)
                .collect()
        } else {
            files
        };
        let cache = InputCache::default();
        let (manifest, manifest_error) = match cache.project(&root).as_ref() {
            Ok(manifest) => (manifest.clone(), None),
            Err(error) => (None, Some(Box::new(ManifestError::of(&root, error)))),
        };
        let providers = opts.providers.as_deref();
        let permission_profile = opts.permission_profile.as_deref();
        let mut documents: Vec<ModelDocument> = files
            .into_par_iter()
            .map(|path| {
                let text = read_document(&path).map_err(ModelError::Read)?;
                let (built, parsed) = assemble_input_with_mode(
                    &cache,
                    &path,
                    text,
                    providers,
                    Some(&root),
                    permission_profile,
                    opts.mode,
                );
                let resolve_error = built.resolve_error;
                let resolve_blocks = built.resolve_blocks;
                let resolve_diags = built.resolve_diags.clone();
                let project_diags = built.project_diags.clone();
                let input = built.input;
                let mut doc = parsed.0.clone();
                let _ = lute_check::desugar_document(&mut doc, &input);
                let compile_doc = opts.compile.then(|| doc.clone());
                lute_check::splice_component_effects(&mut doc, &input.components, input.snapshot());
                let (folded, _, _) = fold_env(&doc, &input);
                let check = lute_check::check_parsed(&input, parsed);
                Ok(ModelDocument {
                    path,
                    input,
                    doc,
                    compile_doc,
                    folded,
                    check,
                    analysis_check: None,
                    artifact: None,
                    source_map: None,
                    resolve_error,
                    resolve_blocks,
                    resolve_diags,
                    project_diags,
                })
            })
            .collect::<Result<Vec<_>, ModelError>>()?;
        let initial_checks: Vec<_> = documents
            .iter()
            .map(|d| (d.path.clone(), d.check.clone()))
            .collect();
        let group: DocGroup = documents
            .iter()
            .map(|d| (d.path.clone(), d.doc.clone(), d.folded.clone()))
            .collect();
        let mut by_root = ByRoot::new();
        by_root.insert(root.clone(), group);
        // One reach fixpoint per root: the scenario assembly computes it and
        // the reconciliation reads it (spec 0.53.0 §3.10).
        let mut scenarios = BTreeMap::new();
        let mut fixpoints = BTreeMap::new();
        for (root, group) in &by_root {
            let (scenario, fixpoint) =
                crate::scenario::assemble_root_scenario_with_fixpoint(group, &initial_checks);
            scenarios.insert(root.clone(), scenario);
            fixpoints.insert(root.clone(), fixpoint);
        }
        let (mut checks, mut project_diagnostics, nodes_by_path, fact_envs) =
            crate::reconcile::reconcile_collected_with(
                initial_checks,
                &by_root,
                opts.wip,
                fixpoints,
            );
        crate::reconcile::rollup_component_body_diags(&mut checks);
        if let Some(config) = manifest.as_ref() {
            let manifest_path = root.join("lute.project.yaml");
            let text = std::fs::read_to_string(&manifest_path).unwrap_or_default();
            let idx = lute_core_span::TextIndex::new(&text);
            for item in &config.identity_rename_diags {
                let mut diagnostic =
                    resolution_diagnostic(&format!("{}: {}", item.code, item.message));
                if let Some(span) = &item.span {
                    diagnostic.span = lute_core_span::Span::from_bytes(&idx, span.start, span.end);
                }
                project_diagnostics.push((manifest_path.clone(), diagnostic));
            }
        }
        let mut gate_checks = checks.clone();
        let mut gate_project_diagnostics = project_diagnostics.clone();
        crate::reconcile::relocate_imported_diags(
            &mut gate_checks,
            &mut gate_project_diagnostics,
            &root,
        );
        let project_blocked = gate_project_diagnostics
            .iter()
            .any(|(_, diagnostic)| diagnostic.severity == Severity::Error);
        let mut document_ix = HashMap::with_capacity(documents.len());
        for (index, document) in documents.iter().enumerate() {
            document_ix.insert(document.path.clone(), index);
        }
        for (path, check) in &checks {
            if let Some(&index) = document_ix.get(path) {
                documents[index].check = check.clone();
            }
        }
        let mut check_indices = HashMap::with_capacity(checks.len());
        for (index, (path, _)) in checks.iter().enumerate() {
            check_indices.insert(path.as_path(), index);
        }
        if opts.compile {
            let identity = manifest.as_ref().map_or_default(|p| p.identity.clone());
            for document in &mut documents {
                let Some(&check_index) = check_indices.get(document.path.as_path()) else {
                    continue;
                };
                let raw_check = &checks[check_index].1;
                if project_blocked
                    || !raw_check.ok
                    || document.resolve_error
                    || document.folded.typed.component.is_some()
                {
                    continue;
                }
                let gate_diags = compile_gate_diags(&document.input);
                if !gate_diags.is_empty() {
                    document.analysis_check = Some(document.check.clone());
                    document.check.diagnostics.extend(gate_diags);
                    document.check.ok = false;
                    continue;
                }
                let mut gate = raw_check.clone();
                gate.diagnostics.extend(
                    project_diagnostics
                        .iter()
                        .filter(|(path, _)| path == &document.path)
                        .map(|(_, d)| d.clone()),
                );
                gate.ok = !gate
                    .diagnostics
                    .iter()
                    .any(|d| d.severity == Severity::Error);
                if !gate.ok {
                    continue;
                }
                let compile_doc = document.compile_doc.take().ok_or_else(|| {
                    ModelError::Input(format!(
                        "missing pre-splice compile document for {}",
                        document.path.display()
                    ))
                })?;
                match compile_mapped_parsed(
                    &document.input,
                    gate,
                    &identity,
                    compile_doc,
                    document.folded.clone(),
                ) {
                    Ok((artifact, source_map)) => {
                        document.artifact = Some(artifact);
                        document.source_map = Some(source_map);
                    }
                    Err(diagnostics) => {
                        document.analysis_check = Some(document.check.clone());
                        document.check.diagnostics.extend(diagnostics);
                        document.check.ok = false;
                    }
                }
            }
        }
        let mut index_diags = Vec::new();
        let index = if opts.compile {
            let inputs: Vec<IndexInput<'_>> = documents
                .iter()
                .filter_map(|d| {
                    let artifact = d.artifact.as_ref()?;
                    Some(IndexInput {
                        path: relative_path(&root, &d.path),
                        artifact_path: relative_path(&root, &d.path),
                        artifact,
                    })
                })
                .collect();
            if inputs.is_empty() {
                None
            } else {
                match build_index(lute_compile::LUTE_IR_VERSION, &inputs, &Default::default()) {
                    Ok(index) => Some(index),
                    Err(errors) => {
                        for error in errors {
                            let code = match error {
                                lute_compile::index::IndexError::CapabilityMismatch { .. } => {
                                    "E-CAPABILITY-MISMATCH"
                                }
                                lute_compile::index::IndexError::Conflict { .. } => {
                                    "E-USES-DUP-RELATION"
                                }
                                lute_compile::index::IndexError::SeedKeyConflict { .. } => {
                                    lute_check::rel_schema::E_FACT_KEY_CONFLICT
                                }
                            };
                            index_diags.push((
                                root.join("lute.project.yaml"),
                                resolution_diagnostic(&format!("{code}: {error}")),
                            ));
                        }
                        None
                    }
                }
            }
        } else {
            None
        };
        let ledger_entries = manifest
            .as_ref()
            .map_or_default(|config| config.identity_renames.clone());
        // What a `compile: false` model reports: no index errors, and the
        // rename ledger resolved on the graph without compiled lines.
        let mut analysis_diagnostics = (!index_diags.is_empty()
            || (opts.compile && !ledger_entries.is_empty()))
        .then(|| project_diagnostics.clone());
        project_diagnostics.extend(index_diags);
        if let Some(config) = manifest.as_ref() {
            let manifest_path = root.join("lute.project.yaml");
            let text = std::fs::read_to_string(&manifest_path).unwrap_or_default();
            let idx = lute_core_span::TextIndex::new(&text);
            for item in &config.constraint_diags {
                let mut diagnostic =
                    resolution_diagnostic(&format!("{}: {}", item.code, item.message));
                if let Some(span) = &item.span {
                    diagnostic.span = lute_core_span::Span::from_bytes(&idx, span.start, span.end);
                }
                if let Some(analysis) = analysis_diagnostics.as_mut() {
                    analysis.push((manifest_path.clone(), diagnostic.clone()));
                }
                project_diagnostics.push((manifest_path.clone(), diagnostic));
            }
        }
        for document in &mut documents {
            for diagnostic in &mut document.check.diagnostics {
                annotate_diagnostic(diagnostic);
            }
            if let Some(check) = document.analysis_check.as_mut() {
                for diagnostic in &mut check.diagnostics {
                    annotate_diagnostic(diagnostic);
                }
            }
        }
        for (_, diagnostic) in project_diagnostics
            .iter_mut()
            .chain(analysis_diagnostics.iter_mut().flatten())
        {
            annotate_diagnostic(diagnostic);
        }
        let checks = documents
            .iter()
            .map(|d| (d.path.clone(), d.check.clone()))
            .collect();
        let revisions =
            build_revisions(&root, &documents, manifest.as_ref(), opts).map_err(|error| {
                ModelError::Io {
                    kind: std::io::ErrorKind::InvalidData,
                    message: error.to_string(),
                }
            })?;
        let reconciled = ReconciledOutputs {
            checks,
            diagnostics: project_diagnostics.clone(),
            nodes_by_path,
            fact_envs,
            scenarios,
        };
        let mut model = Self {
            root,
            manifest,
            manifest_error,
            documents,
            project_diagnostics,
            analysis_diagnostics,
            index,
            identity_renames: Vec::new(),
            reconciled,
            revisions,
            graph: std::sync::OnceLock::new(),
        };
        let analysis = (!ledger_entries.is_empty())
            .then(|| model.analysis_diagnostics.take())
            .flatten();
        if let Some(mut analysis) = analysis {
            let compiled: Vec<_> = model
                .documents
                .iter_mut()
                .map(|d| (d.artifact.take(), d.source_map.take()))
                .collect();
            let graph = crate::graph::build(&model);
            for (document, (artifact, source_map)) in model.documents.iter_mut().zip(compiled) {
                document.artifact = artifact;
                document.source_map = source_map;
            }
            if let Err(errors) = crate::rename::resolve_ledger(&ledger_entries, &graph) {
                analysis.extend(ledger_diagnostics(&model.root, errors));
            }
            model.analysis_diagnostics = Some(analysis);
        }
        if !ledger_entries.is_empty() {
            match crate::rename::resolve_ledger(&ledger_entries, model.graph()) {
                Ok(ledger) => {
                    model.identity_renames = ledger.clone();
                    if !ledger.is_empty() {
                        for document in &mut model.documents {
                            if let Some(artifact) = document.artifact.as_mut() {
                                lute_compile::stamp_identity_renames(artifact, &ledger);
                            }
                        }
                        let inputs: Vec<IndexInput<'_>> = model
                            .documents
                            .iter()
                            .filter_map(|d| {
                                let artifact = d.artifact.as_ref()?;
                                Some(IndexInput {
                                    path: relative_path(&model.root, &d.path),
                                    artifact_path: relative_path(&model.root, &d.path),
                                    artifact,
                                })
                            })
                            .collect();
                        model.index = build_index(
                            lute_compile::LUTE_IR_VERSION,
                            &inputs,
                            &Default::default(),
                        )
                        .ok();
                    }
                }
                Err(errors) => {
                    let diagnostics = ledger_diagnostics(&model.root, errors);
                    model.project_diagnostics.extend(diagnostics);
                    model.index = None;
                    for document in &mut model.documents {
                        document.artifact = None;
                        document.source_map = None;
                    }
                }
            }
        }
        model.reconciled.diagnostics = model.project_diagnostics.clone();
        Ok(model)
    }
    /// Why the model lacks some of what its manifest configures, each error
    /// once: a manifest that does not load, or else a profile or plugin that
    /// does not. A name declared twice is none of them: the first declaration
    /// stands ([`ResolveDiag::stops_checking`]). Each comes with the line
    /// whole-project `check` prints.
    ///
    /// [`ResolveDiag::stops_checking`]: lute_manifest::project::ResolveDiag::stops_checking
    pub fn load_errors(&self) -> Vec<(String, Diagnostic)> {
        if let Some(error) = self.manifest_error() {
            return vec![(error.line.clone(), error.diagnostic.clone())];
        }
        let errors: BTreeSet<(&str, &str)> = self
            .documents
            .iter()
            .flat_map(|document| &document.resolve_diags)
            .filter(|diag| diag.stops_checking())
            .map(|diag| (diag.code.as_str(), diag.message.as_str()))
            .collect();
        errors
            .into_iter()
            .map(|(code, message)| {
                let raw = format!("{code}: {}", lute_core_span::plain_message(message));
                (
                    lute_load::project_diag_line(&raw),
                    resolution_diagnostic(&raw),
                )
            })
            .collect()
    }
    pub fn has_resolution_errors(&self) -> bool {
        self.documents.iter().any(|document| document.resolve_error)
    }

    pub fn roots_under(dir: &Path, opts: &ModelOptions) -> Result<Vec<ProjectModel>, ModelError> {
        Self::project_roots(dir)?
            .iter()
            .map(|root| Self::build_single_root(root, opts))
            .collect()
    }

    /// The project roots of the `.lute` files under `dir`, in order: each
    /// file's nearest manifest at or below `dir` ([`project_root_for`]).
    pub fn project_roots(dir: &Path) -> Result<BTreeSet<PathBuf>, ModelError> {
        let files = find_lute_files(dir).map_err(|e| ModelError::Io {
            kind: e.kind(),
            message: format!(
                "lute: cannot walk {}: {}",
                dir.display(),
                lute_manifest::io_reason(&e)
            ),
        })?;
        Ok(files
            .iter()
            .map(|file| project_root_for(file, dir))
            .collect())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    /// The root's manifest exists and does not load: [`Self::manifest`] is
    /// `None` and every document resolved without it.
    pub fn manifest_error(&self) -> Option<&ManifestError> {
        self.manifest_error.as_deref()
    }
    pub fn manifest(&self) -> Option<&lute_manifest::project::ProjectConfig> {
        self.manifest.as_ref()
    }
    pub fn documents(&self) -> &[ModelDocument] {
        &self.documents
    }
    /// Every document as a project view (path, AST, typed frontmatter),
    /// borrowed from the model.
    pub fn project_docs(&self) -> Vec<lute_check::ProjectDoc<'_>> {
        self.documents
            .iter()
            .map(|d| {
                lute_check::ProjectDoc::new(&d.path, &d.doc, &d.folded.typed, &d.folded.snapshot)
            })
            .collect()
    }
    pub fn project_diagnostics(&self) -> &[(PathBuf, Diagnostic)] {
        &self.project_diagnostics
    }
    /// The project diagnostics a `compile: false` model of this project
    /// reports: without index errors, and with the rename ledger resolved on
    /// the graph without compiled lines (spec 0.49.0 §9.6).
    pub fn analysis_diagnostics(&self) -> &[(PathBuf, Diagnostic)] {
        self.analysis_diagnostics
            .as_deref()
            .unwrap_or(&self.project_diagnostics)
    }
    /// Every document's [`ModelDocument::analysis_check`], in document order:
    /// the reconciled checks a `compile: false` model reports.
    pub fn analysis_checks(&self) -> impl Iterator<Item = (&PathBuf, &CheckResult)> {
        self.documents.iter().map(|d| (&d.path, d.analysis_check()))
    }
    pub fn index(&self) -> Option<&ProjectIndex> {
        self.index.as_ref()
    }
    pub fn identity_renames(&self) -> &[lute_manifest::project::IdentityRename] {
        &self.identity_renames
    }
    pub fn reconciled(&self) -> &ReconciledOutputs {
        &self.reconciled
    }
    pub fn revisions(&self) -> &ProjectRevision {
        &self.revisions
    }
    pub fn graph(&self) -> &lute_semantic::SemanticGraph {
        self.graph.get_or_init(|| crate::graph::build(self))
    }
}
fn build_revisions(
    root: &Path,
    documents: &[ModelDocument],
    manifest: Option<&lute_manifest::project::ProjectConfig>,
    opts: &ModelOptions,
) -> Result<ProjectRevision, crate::revision::RevisionError> {
    let mut paths = BTreeSet::new();
    for document in documents {
        let imports = &document.input.imports();
        paths.insert(document.path.clone());
        paths.extend(imports.files.iter().cloned());
        paths.extend(imports.def_origins.values().cloned());
        paths.extend(imports.imported_quest_ids.values().cloned());
        paths.extend(imports.imported_entry_ids.values().cloned());
        paths.extend(imports.clock.iter().map(|(path, _, _)| path.clone()));
        paths.extend(imports.seasons.iter().map(|(path, _, _)| path.clone()));
    }
    let manifest_path = root.join("lute.project.yaml");
    if manifest_path.is_file() {
        paths.insert(manifest_path);
    }
    if let Some(config) = manifest {
        paths.extend(yaml_files(&config.plugins_dir));
        paths.extend(yaml_files(&config.catalog_dir));
    }
    if let Some(providers) = opts.providers.as_deref() {
        paths.extend(yaml_files(providers));
    }
    let mut inputs = Vec::new();
    for path in paths {
        if let Ok(bytes) = std::fs::read(&path) {
            inputs.push((path, bytes));
        }
    }
    project_revision(root, &inputs)
}

fn yaml_files(dir: &Path) -> Vec<PathBuf> {
    if dir.is_file() {
        return vec![dir.to_path_buf()];
    }
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push(path);
            } else if matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("yaml" | "yml")
            ) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn ledger_diagnostics(
    root: &Path,
    errors: Vec<lute_semantic::RenameError>,
) -> impl Iterator<Item = (PathBuf, Diagnostic)> + '_ {
    errors.into_iter().map(move |error| {
        let mut diagnostic = resolution_diagnostic(&error.to_string());
        if let Some(span) = error.span {
            diagnostic.span = span;
        }
        (root.join("lute.project.yaml"), diagnostic)
    })
}

pub(crate) fn resolution_diagnostic(raw: &str) -> Diagnostic {
    let (code, message) = raw.split_once(": ").unwrap_or(("E-PROJECT-CONFIG", raw));
    Diagnostic {
        code: code.to_string(),
        severity: if code.starts_with("W-") {
            Severity::Warning
        } else {
            Severity::Error
        },
        message: message.to_string(),
        span: Span {
            byte_start: 0,
            byte_end: 0,
            line: 0,
            column: 0,
            utf16_range: (0, 0),
        },
        layer: Layer::Logic,
        evidence: None,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}
fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

fn compile_gate_diags(input: &CheckInput) -> Vec<Diagnostic> {
    let (mut doc, _) = lute_syntax::parse(&input.text);
    let mut arena = lute_cel::CelArena::default();
    let _ = lute_cel::fill_document(&mut arena, &mut doc);
    let (folded, _, _) = fold_env(&doc, input);
    let cast = lute_check::declared_cast(input.snapshot(), input.imports(), &folded.typed.cast);
    let mut diags = lute_compile::normalize::normalize_document(
        &mut doc,
        &input.components,
        &cast,
        &folded.env.domains,
        input.snapshot(),
        &folded.env.state,
        &folded.env.occasion_scopes,
    );
    let bodies = if folded.typed.component.is_some() {
        let mut bodies = folded.def_bodies.clone();
        for param in &folded.typed.params {
            bodies
                .entry(param.name.clone())
                .or_insert_with(|| param.name.clone());
        }
        Cow::Owned(bodies)
    } else {
        Cow::Borrowed(&folded.def_bodies)
    };
    let table = lute_check::DefTable {
        bodies: &bodies,
        params: &folded.env.def_params,
    };
    diags.extend(lute_compile::expand::expand_document(&mut doc, &table));
    diags
}

#[cfg(test)]
mod compile_equivalence_tests {
    use super::*;

    fn manifest_roots(root: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if path.join("lute.project.yaml").is_file() {
                out.push(path.clone());
            }
            manifest_roots(&path, out);
        }
    }

    fn project_roots() -> Vec<PathBuf> {
        let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let workspace = crate_root
            .parent()
            .and_then(Path::parent)
            .expect("lute-model is nested under the workspace");
        let games = workspace.join("docs/examples/games");
        let mut roots = std::fs::read_dir(&games)
            .expect("docs/examples/games must exist for compile equivalence")
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                path.is_dir().then_some(path)
            })
            .collect::<Vec<_>>();
        let mut conformance = Vec::new();
        manifest_roots(&workspace.join("conformance"), &mut conformance);
        roots.extend(conformance);
        roots.sort();
        roots.dedup();
        roots
    }

    #[test]
    fn precompiled_project_artifacts_match_standalone_compile() {
        let roots = project_roots();
        assert!(
            !roots.is_empty(),
            "compile equivalence corpus must not be empty"
        );
        let options = ModelOptions {
            compile: true,
            ..ModelOptions::default()
        };
        for root in roots {
            let model = ProjectModel::build_single_root(&root, &options)
                .unwrap_or_else(|error| panic!("cannot build {}: {error}", root.display()));
            let identity = model
                .manifest()
                .map_or_default(|config| config.identity.clone());
            for document in model.documents() {
                let Some(actual) = document.artifact.as_ref() else {
                    assert!(
                        document.folded.typed.component.is_some() || !document.check.ok,
                        "compile-equivalence document unexpectedly has no artifact: {}",
                        document.path.display()
                    );
                    continue;
                };
                let (mut expected, _) = lute_compile::compile_mapped(
                    &document.input,
                    document.check.clone(),
                    &identity,
                )
                .unwrap_or_else(|diagnostics| {
                    panic!(
                        "standalone compile failed for {}: {diagnostics:?}",
                        document.path.display()
                    )
                });
                if !model.identity_renames().is_empty() {
                    lute_compile::stamp_identity_renames(&mut expected, model.identity_renames());
                }
                let actual_json = serde_json::to_value(actual)
                    .expect("ExecutionIr must serialize in equivalence test");
                let expected_json = serde_json::to_value(expected)
                    .expect("ExecutionIr must serialize in equivalence test");
                assert_eq!(
                    actual_json,
                    expected_json,
                    "project/standalone artifact mismatch for {}",
                    document.path.display()
                );
            }
        }
    }
}
