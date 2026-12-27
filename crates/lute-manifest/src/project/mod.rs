//! `lute.project.yaml` loader + the single shared document resolver (plugin §11).
//!
//! This module is the one place both the CLI and the LSP resolve a scene's
//! capability surface, so they build byte-identical snapshots — the
//! no-divergence linchpin (plugin §11). `load_project` reads a project's
//! `profiles` graph + `defaultProfile` + optional `pluginsDir` into a
//! [`ProfileGraph`] plus a resolved plugins directory; `resolve_document_snapshot`
//! composes the already-built pieces (`load_plugins_dir` → `resolve_activation`
//! → `validate_activation_options` → `assemble_snapshot`) into a deterministic
//! snapshot, folding every `LoadError`/`ResolveError`/`OptionError`/
//! `AssembleError` into a [`ResolveDiag`]. It never panics.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::constraints::ConstraintDecl;
use crate::diagnostic_levels::DiagnosticLevels;
use crate::permissions::PermissionSet;
use crate::resolve::ProfileGraph;

mod chapters;
mod defaults;
mod globs;
mod identity;
mod load;
mod plugin_entry;
mod resolution;

pub use chapters::*;
pub use defaults::*;
pub(crate) use globs::segment_matches;
pub use identity::*;
pub use load::*;
pub use plugin_entry::*;
pub use resolution::*;

/// A loaded `lute.project.yaml`: the resolved profile graph plus the absolute
/// plugins directory the registry loads from.
#[derive(Clone, Debug)]
pub struct ProjectConfig {
    pub graph: ProfileGraph,
    /// Project-wide permission ceiling, applied before every profile layer.
    pub permissions: PermissionSet,
    /// Permission ceiling authored on each profile. Kept separate from
    /// [`Profile`](crate::resolve::Profile) so the existing public profile API remains compatible.
    pub profile_permissions: BTreeMap<String, PermissionSet>,
    /// Resolved plugins dir (`project_dir.join(pluginsDir)`; defaults to
    /// `project_dir/plugins/`).
    pub plugins_dir: PathBuf,
    /// Resolved pinned provider catalog dir (`project_dir.join(catalogDir)`;
    /// defaults to `project_dir/catalog/`). Both the CLI (when `--providers`
    /// is absent) and the LSP resolve provider ids against this via
    /// [`project_providers`], so the two surfaces resolve the same ids for the
    /// same project (plugin §10).
    pub catalog_dir: PathBuf,
    /// Resolved `lineId`/`voiceKey` templates (0.8.0 §9, adoption G4). Absent
    /// or malformed entries fall back to [`IdentityTemplates::default`], which
    /// is the default pair ([`DEFAULT_LINE_ID_TEMPLATE`], [`DEFAULT_VOICE_KEY_TEMPLATE`]).
    pub identity: IdentityTemplates,
    /// `E-IDENTITY-TEMPLATE` diagnostics raised while resolving `identity:`.
    /// Held on the config rather than failing the load, so a bad template
    /// degrades to the default instead of collapsing the whole project
    /// to core-only; [`resolve_document_snapshot`] replays them so BOTH the
    /// CLI and the LSP report them (the no-divergence invariant).
    pub identity_diags: Vec<ResolveDiag>,
    /// Whether the project opts into stable-identity diagnostics for untagged
    /// lines and component uses. Defaults to false for the transition period.
    pub identity_require_stable: bool,
    /// Authored identity migration entries, retained with their source spans
    /// until project graph resolution can validate their endpoints.
    pub identity_renames: Vec<IdentityRenameDecl>,
    /// Malformed ledger declarations that can be reported before graph
    /// resolution. Endpoint existence and graph-dependent rules are validated
    /// by `lute-model`.
    pub identity_rename_diags: Vec<ResolveDiag>,
    /// The manifest's resolved `defaults:` block (0.10.0 §6). Empty when the
    /// manifest supplies none, which is every manifest written before this
    /// release.
    pub defaults: MetaDefaults,
    /// Source locations retained from the manifest's `chapters:` YAML.
    pub chapter_origins: Vec<ChapterOrigin>,
    /// `E-DEFAULTS-KEY` diagnostics raised while resolving `defaults:`. Held
    /// on the config rather than failing the load — same treatment as
    /// `identity_diags`, for the same reason: a bad `defaults:` must not
    /// collapse the project to core-only. Reported ONCE per manifest by
    /// `lute-cli`'s manifest pass (0.10.0 §7), never once per inheriting
    /// document (D-Z).
    pub defaults_diags: Vec<ResolveDiag>,
    /// dsl 0.28.0 §4: `E-CHAPTERS` diagnostics of a malformed `chapters:`
    /// (its shape; the ids are checked project-wide against the scenes).
    /// Reported once per manifest,
    /// located: by whole-project `check` beside the documents (never fatal to
    /// their check), by the commands that build a project (whole-project `compile`,
    /// `play`) as a gate.
    pub chapter_diags: Vec<ChapterDiag>,
    /// dsl 0.28.0 §1 (T1-1): `E-MANIFEST-KEY` — every key of the manifest
    /// outside the ones it defines (top level, a profile, `identity:`),
    /// located — and `E-REMOVED-PROJECT-KEY` for the removed `sequence:`
    /// (dsl 0.37.0 §2.2). The key is dropped, so the rest of the manifest
    /// still loads; the manifest is invalid.
    pub key_diags: Vec<ResolveDiag>,
    /// `E-PROFILE-PLUGIN-VALUE` (plugin §11): each profile `plugins:` entry
    /// that is neither `true` nor an option map, located; the entry activates
    /// nothing. Replayed by [`resolve_document_snapshot`] like
    /// `identity_diags`, so every command that reads a document reports it.
    pub profile_diags: Vec<ResolveDiag>,
    /// Typed project-level constraints and declaration diagnostics.
    pub constraints: Vec<ConstraintDecl>,
    pub constraint_diags: Vec<ResolveDiag>,
    /// dsl 0.50.0 §6: the `diagnostics:` levels, and the
    /// `E-DIAGNOSTICS-CONFIG` shape faults of the entries it dropped. Codes
    /// are validated by `lute_check::diagnostics_config`; both are reported
    /// once per manifest (the CLI manifest pass, the LSP).
    pub diagnostics: DiagnosticLevels,
    pub diagnostics_diags: Vec<ResolveDiag>,
}

impl ProjectConfig {
    /// Whether stable identity warnings are enabled for this project.
    pub fn identity_require_stable(&self) -> bool {
        self.identity_require_stable
    }
}

/// A resolution diagnostic surfaced to the caller (folded into the check
/// result). `code` is the stable, machine-readable `E-*` code of the underlying
/// `LoadError`/`ResolveError`/`OptionError`/`AssembleError` (so a consumer can
/// key on it); the message is that error's rendered [`std::fmt::Display`] prose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolveDiag {
    pub code: String,
    pub message: String,
    /// The byte range in `lute.project.yaml` the diagnostic concerns — set
    /// only for a manifest-scoped diagnostic (`E-MANIFEST-KEY`,
    /// `E-DEFAULTS-KEY`, `E-IDENTITY-TEMPLATE`, `E-PROFILE-PLUGIN-VALUE`),
    /// `None` for the rest.
    pub span: Option<std::ops::Range<usize>>,
}

impl ResolveDiag {
    /// Whether this error leaves no snapshot worth checking documents
    /// against. A name declared twice — within one plugin package, across
    /// two plugins, or a domain two plugins declare — is resolved by keeping
    /// the first declaration, so documents still check against what their
    /// plugins declare; so does a catalog id outside its provider's
    /// `idShape`. The error still fails the run.
    pub fn stops_checking(&self) -> bool {
        self.code.starts_with("E-")
            && !matches!(
                self.code.as_str(),
                "E-PLUGIN-DUP-ID" | "E-PLUGIN-DUP-ACROSS" | "E-DOMAIN-DUP" | E_PROVIDER_ID_SHAPE
            )
    }
}

/// A catalog id outside the `idShape` its provider declares (plugin §6.4).
pub const E_PROVIDER_ID_SHAPE: &str = "E-PROVIDER-ID-SHAPE";
