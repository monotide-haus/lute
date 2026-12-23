//! The reconciled single-root project analysis behind the `--project`
//! gate of `compile`/`trace`/`test`/`play` (connectivity design spec §5).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lute_core_span::{Diagnostic, Severity, Span};

use crate::reconcile::relocate_imported_diags;
use crate::scenario::node_cycle_degraded;
use crate::{ModelError, ModelOptions, ProjectModel};
use lute_load::{ReadError, normalize_span_from_text};

/// Why a project gives no gate verdict for a document. `Display` is the line
/// the CLI prints.
#[derive(Debug)]
pub enum GateError {
    /// The project at `dir` does not build.
    Build {
        dir: PathBuf,
        error: Arc<ModelError>,
    },
    /// The document cannot be read.
    Unreadable(ReadError),
    /// The document is not part of the project at `dir`.
    Outside { file: PathBuf, dir: PathBuf },
}

impl std::fmt::Display for GateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GateError::Build { dir, error } => {
                write!(f, "lute: cannot build project {}: {error}", dir.display())
            }
            GateError::Unreadable(error) => error.fmt(f),
            GateError::Outside { file, dir } => write!(
                f,
                "lute: {} is not within --project {} (the connectivity gate requires the target to be part of the project)",
                file.display(),
                dir.display()
            ),
        }
    }
}

impl std::error::Error for GateError {}

/// The reconciled project analysis for the compile/trace project-aware gate
/// (connectivity design spec §5): per-document reconciled `CheckResult`s
/// (keyed by display path, [`BTreeMap`]-sorted for determinism) plus the
/// project-wide diagnostics. Produced by [`reconciled_project_results`] over a
/// SINGLE-ROOT collection (the whole `--project <dir>` is ONE root — §5's
/// single-root rule), reusing the SAME [`reconcile_collected`] analysis
#[derive(Debug)]
pub struct ReconciledProject {
    pub per_doc: BTreeMap<PathBuf, lute_check::CheckResult>,
    pub project_diagnostics: Vec<(PathBuf, Diagnostic)>,
    pub cycle_degraded: BTreeSet<lute_check::connectivity::NodeId>,
    pub nodes_by_path: BTreeMap<PathBuf, Vec<(lute_check::connectivity::NodeId, Span)>>,
}

impl ReconciledProject {
    /// The spec §5 gate verdict of `file` ([`gate_for_doc`]), matched in
    /// the project by canonical identity; `None` when `file` is not one of
    /// its documents. The one envelope `lute trace --project`, `lute test`
    /// and the differential harness gate a document on.
    pub fn gate(&self, file: &Path) -> Option<lute_check::CheckResult> {
        let canon = std::fs::canonicalize(file).ok()?;
        let (key, base) = self
            .per_doc
            .iter()
            .find(|(path, _)| std::fs::canonicalize(path).is_ok_and(|c| c == canon))?;
        Some(gate_for_doc(self, key, base))
    }

    /// Round-5 G-17: every error whose cause lies in a schema or plugin
    /// file (not a walked document), folded as whole-project `check` folds it
    /// ([`crate::project::reconcile::relocate_imported_diags`]) — one line
    /// at the fault's own position counting its importers, instead of one
    /// copy per importing document. `dir` is the project directory the
    /// lines are shown under.
    pub fn schema_faults(&self, dir: &Path) -> Vec<String> {
        let mut per_doc: Vec<_> = self
            .per_doc
            .iter()
            .map(|(path, result)| (path.clone(), result.clone()))
            .collect();
        let mut moved = self.project_diagnostics.clone();
        relocate_imported_diags(&mut per_doc, &mut moved, dir);
        moved
            .into_iter()
            .filter(|(path, d)| {
                d.severity == Severity::Error
                    && path.extension().and_then(|e| e.to_str()) != Some("lute")
            })
            .map(|(path, mut d)| {
                let count = per_doc.len();
                let message = d
                    .message
                    .split(" (imported by ")
                    .next()
                    .unwrap_or(&d.message);
                d.message = format!(
                    "{message} (imported by {count} document{})",
                    if count == 1 { "" } else { "s" }
                );
                format!(
                    "{}:{}:{}: error [{}] {}",
                    path.display(),
                    d.span.line,
                    d.span.column,
                    d.code,
                    d.text()
                )
            })
            .collect()
    }
}

/// Collect + reconcile every `.lute` under `dir`, treating `dir` itself as THE
/// single project root for every file (connectivity spec §5: `--project <dir>`
/// resolves BOTH capabilities and connectivity against exactly that `<dir>`,
/// `load_project(dir)`, no nested nearest-root search — that directory-walk
/// discovery is whole-project `check`'s alone). The reusable seam the compile/trace
/// gate pulls the target document's reconciled `CheckResult` from.
///
/// # Errors
///
/// [`GateError::Build`]: the project does not build.
pub fn reconciled_project_results(
    dir: &Path,
    providers: Option<&Path>,
    permission_profile: Option<&str>,
) -> Result<ReconciledProject, GateError> {
    reconciled_project_results_in(
        &crate::ModelMemo::default(),
        dir,
        providers,
        permission_profile,
    )
}

/// [`reconciled_project_results`] over `memo`'s model of `dir`.
pub fn reconciled_project_results_in(
    memo: &crate::ModelMemo,
    dir: &Path,
    providers: Option<&Path>,
    permission_profile: Option<&str>,
) -> Result<ReconciledProject, GateError> {
    let opts = ModelOptions {
        providers: providers.map(Path::to_path_buf),
        permission_profile: permission_profile.map(str::to_owned),
        mode: lute_check::Mode::Ci,
        compile: false,
        wip: false,
    };
    let model = memo
        .single_root(dir, &opts)
        .map_err(|error| GateError::Build {
            dir: dir.to_path_buf(),
            error,
        })?;
    Ok(ReconciledProject::analysis_of(&model))
}

impl ReconciledProject {
    /// The gate verdicts `model`'s reconciliation computed, with its
    /// compile-gated checks and diagnostics.
    pub fn of(model: &ProjectModel) -> Self {
        let outputs = model.reconciled();
        Self::from_parts(
            model,
            outputs.checks.iter().cloned().collect(),
            outputs.diagnostics.clone(),
        )
    }

    /// The gate verdicts a `compile: false` model of `model`'s project
    /// reports: its analysis-only checks and diagnostics (spec 0.49.0 §9.6),
    /// whatever options `model` was built with.
    pub fn analysis_of(model: &ProjectModel) -> Self {
        Self::from_parts(
            model,
            model
                .analysis_checks()
                .map(|(path, check)| (path.clone(), check.clone()))
                .collect(),
            model.analysis_diagnostics().to_vec(),
        )
    }

    fn from_parts(
        model: &ProjectModel,
        per_doc: BTreeMap<PathBuf, lute_check::CheckResult>,
        project_diagnostics: Vec<(PathBuf, Diagnostic)>,
    ) -> Self {
        let outputs = model.reconciled();
        let mut cycle_degraded: BTreeSet<lute_check::connectivity::NodeId> = BTreeSet::new();
        for scenario in outputs.scenarios.values() {
            for node in scenario.graph.nodes.keys() {
                if node_cycle_degraded(scenario, node) {
                    cycle_degraded.insert(node.clone());
                }
            }
        }
        ReconciledProject {
            per_doc,
            project_diagnostics,
            cycle_degraded,
            nodes_by_path: outputs.nodes_by_path.clone(),
        }
    }
}

/// The project-aware gate verdict for one `file` compiled/traced under
/// `--project <dir>` (connectivity design spec §5). Runs the SINGLE-ROOT
/// project reconciliation ([`reconciled_project_results`]) and returns the
/// TARGET document's own reconciled `CheckResult` MERGED with every
/// project-wide diagnostic anchored on that same file — so an
/// `E-STATE-MAYBE-UNAVAILABLE`/`E-CONN-*` fault on the target's OWN
/// `after`/reads blocks it, while a SIBLING document's project-only fault does
/// NOT (§5). Its `ok` is recomputed over the merged set.
///
/// **Out-of-tree (normative, §5):** if the canonicalized `file` is NOT within
/// `dir`'s recursively-collected `.lute` set, this errors EXPLICITLY
/// ([`GateError::Outside`]) rather than silently falling back to a standalone
/// `check` — a silent fallback would mask a mistyped path or wrong `--project`.
pub fn project_gate_result(
    file: &Path,
    dir: &Path,
    providers: Option<&Path>,
    permission_profile: Option<&str>,
) -> Result<lute_check::CheckResult, GateError> {
    project_gate_result_in(
        &crate::ModelMemo::default(),
        file,
        dir,
        providers,
        permission_profile,
    )
}

/// [`project_gate_result`] over `memo`'s model of `dir`.
pub fn project_gate_result_in(
    memo: &crate::ModelMemo,
    file: &Path,
    dir: &Path,
    providers: Option<&Path>,
    permission_profile: Option<&str>,
) -> Result<lute_check::CheckResult, GateError> {
    let reconciled = reconciled_project_results_in(memo, dir, providers, permission_profile)?;
    if let Err(source) = std::fs::canonicalize(file) {
        return Err(GateError::Unreadable(ReadError {
            path: file.to_path_buf(),
            source,
        }));
    }
    reconciled.gate(file).ok_or_else(|| GateError::Outside {
        file: file.to_path_buf(),
        dir: dir.to_path_buf(),
    })
}

/// The spec §5 gate verdict for ONE already-reconciled document: its own
/// reconciled `CheckResult`, MERGED with every project-wide diagnostic anchored
/// on that same file — so an `E-STATE-MAYBE-UNAVAILABLE`/`E-CONN-*` fault on
/// this document's OWN `after`/reads blocks it, while a SIBLING's project-only
/// fault does not. `ok` is recomputed over the merged set.
///
/// Split out of [`project_gate_result`] so whole-project `compile`
/// ([`compile_all::run`]) can gate EVERY document off ONE project
/// reconciliation instead of re-running the whole single-root collection once
/// per file (which would be quadratic in project size, and could in principle
/// observe a project mid-edit differently between passes).
///
/// [`compile_all::run`]: crate::compile_all::run
pub fn gate_for_doc(
    reconciled: &ReconciledProject,
    path: &PathBuf,
    base: &lute_check::CheckResult,
) -> lute_check::CheckResult {
    let mut result = base.clone();
    // §5: merge diagnostics anchored on the target. Schema/plugin/manifest
    // faults are global to every importing document, so they also block every
    // target rather than allowing compilation to reach malformed CEL.
    for (p, d) in &reconciled.project_diagnostics {
        let global = p.extension().and_then(|e| e.to_str()) != Some("lute");
        if p == path || global {
            result.diagnostics.push(d.clone());
        }
    }
    // Spec §5 (topological-order exclusion): a target that HOSTS a node ON or
    // DOWNSTREAM of an `after`-precedence cycle must block even when the ONE
    // emitted `E-CONN-CYCLE` was anchored to a DIFFERENT node's file — the
    // target may be a non-anchored cyclic/downstream node with no own read
    // fault, which the merge above would let through. Synthesize a
    // TARGET-anchored `E-CONN-CYCLE` (reusing `lute_check`'s own
    // constructor/code) so `ok` recomputes false. Guarded on `E_CONN_CYCLE` NOT
    // already present so an already-anchored node (or one already carrying a
    // retained `E-MAYBE-UNSET`) never double-reports the cycle. Membership is
    // `cycle_degraded` — absence from the sound topological order given a cycle
    // (`node_cycle_degraded`), COMPLETE (no under-approximation of overlapping
    // cycles) and, per spec §5, covering BOTH on-cycle and strictly-downstream
    // targets.
    let already_cyclic = result
        .diagnostics
        .iter()
        .any(|d| d.code == lute_check::connectivity::E_CONN_CYCLE);
    if !already_cyclic {
        if let Some((id, span)) = reconciled.nodes_by_path.get(path).and_then(|hosted| {
            hosted
                .iter()
                .find(|(id, _)| reconciled.cycle_degraded.contains(id))
        }) {
            // Normalize line/col from the target's own text (mirrors
            // `reconcile_collected`'s project-diag normalization) — the raw
            // `character:`-key node span carries zeroed line/col otherwise.
            let text = std::fs::read_to_string(path).unwrap_or_default();
            let span = normalize_span_from_text(&text, *span);
            result
                .diagnostics
                .push(lute_check::connectivity::cycle_diag(
                    format!(
                        "prerequisite cycle: this document hosts `{id}`, which is on or downstream \
                     of an `after`-precedence cycle (E-CONN-CYCLE); no evaluation order can \
                     satisfy every `after` (dsl §2.4/§4.1 §A)"
                    ),
                    span,
                ));
        }
    }
    result.ok = !result
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error);
    result
}
