//! Authoritative project semantic model.
//!
//! This crate owns the checked, compiled, and analyzed project snapshot. Source
//! discovery and input assembly live in `lute-load`.

pub mod constraints;
pub mod derivation;
pub mod diff;
pub mod gate;
pub mod graph;
pub mod impact;
pub mod memo;
pub mod patch;
pub mod project;
pub mod reconcile;
pub mod rename;
pub mod revision;
pub mod scenario;
pub mod scripts;
pub mod stats;

pub use gate::{
    GateError, ReconciledProject, gate_for_doc, project_gate_result, project_gate_result_in,
    reconciled_project_results, reconciled_project_results_in,
};
pub use project::{
    ByRoot, DocGroup, ManifestError, ModelDocument, ModelError, ModelOptions, ProjectModel,
    ReconciledOutputs,
};
pub use reconcile::{
    compute_conn_fixpoint, reconcile_collected, relocate_imported_diags,
    rollup_component_body_diags,
};
pub use scenario::{
    ReachClaim, ReachVerdict, ResolvedRaise, RootScenario, assemble_root_scenario,
    node_cycle_degraded, project_docs, reach_claim,
};

pub use diff::{ChangeKind, DiffError, SemanticChange, SemanticDiff, diff_models};
pub use impact::{ImpactItem, ImpactReport, ImpactTarget, ImpactTargetError};
pub use memo::{Built, ModelMemo};
pub use patch::{
    PatchBase, PatchEdit, PatchRefusal, PatchReport, PatchRequest, Preserve, apply_patch,
    apply_patch_to,
};
pub use rename::{ResolvedRenames, resolve_ledger};
pub use revision::{FileRevision, ProjectRevision, RevisionError, project_revision};
pub use stats::{ProjectWorkStats, project_work_stats};
