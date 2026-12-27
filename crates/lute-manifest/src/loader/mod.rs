//! Plugin package loader (plugin §4). Reads a `plugins/<id>/` directory into a
//! `LoadedPlugin`, honoring `exports`, sorting files byte-wise, and rejecting
//! per-package duplicate ids within a kind. Never panics: every failure is a
//! `LoadError` in the returned vec.

use std::collections::BTreeMap;
use std::path::Path;

use crate::schema::{
    AssetKindDecl, BridgeCapability, CastMember, DefDecl, DirectiveDecl, EventDecl, HostTokenType,
    OccasionDecl, PluginManifest, ProviderDecl, RewardKindDecl, StateShape, StateTemplate,
};
use crate::types::Type;

mod data_error;
mod declared_types;
mod error;
mod export_checks;
mod export_file;
mod locate;
mod manifest;
mod merge;
mod package;

pub use error::{At, LoadError};

use error::rel_site;
use locate::key_at;
use package::load_package;

#[derive(Clone, Debug)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub directives: Vec<DirectiveDecl>,
    pub enums: BTreeMap<String, crate::snapshot::Domain>,
    pub state_shapes: Vec<StateShape>,
    pub state_templates: Vec<StateTemplate>,
    pub providers: Vec<ProviderDecl>,
    pub bridge: Vec<BridgeCapability>,
    pub defs: Vec<DefDecl>,
    pub frontmatter: BTreeMap<String, Type>,
    pub asset_kinds: Vec<AssetKindDecl>,
    pub events: Vec<EventDecl>,
    /// plugin §14.1 `stampAttrs` export: stamp attributes, lowered into the
    /// record's stamp rather than its own fields. Each keeps its raw `on:`
    /// names; assembly resolves them (0.50.0 §3.2).
    pub stamp_attrs: Vec<crate::stamps::DeclaredStampAttr>,
    /// dsl 0.16.0 §4 `rewardKinds` export: capability-declared reward
    /// vocabulary. Each entry carries the id (map key), optional `target`
    /// (`providerRef` pattern — assembly rejects a kind whose provider is
    /// absent), and optional extra `attrs` for game-specific slots. Folded
    /// into [`crate::snapshot::CapabilitySnapshot::reward_kinds`] at
    /// assembly, participating in `capabilitySnapshot` via the guarded
    /// hash section.
    pub reward_kinds: Vec<RewardKindDecl>,
    /// dsl 0.21.0 §2 `occasions/*.yaml`: engine occasion vocabulary (name,
    /// `select`, `target`). Folded into
    /// [`crate::snapshot::CapabilitySnapshot::occasions`] at assembly as a
    /// guarded `capabilitySnapshot` section, the `rewardKinds` precedent.
    pub occasions: Vec<OccasionDecl>,
    /// lint-system design §6 `lints/*.yaml`: DECLARATIVE lint rules a
    /// plugin publishes. Stored with RAW ids; a consumer namespaces each
    /// as `<plugin-id>/<id>` via [`crate::lint::namespace_active_lints`].
    /// DELIBERATELY not folded into
    /// [`crate::snapshot::CapabilitySnapshot`] or `capabilitySnapshot` —
    /// lints are advisory and must never change artifact identity
    /// (design §1 non-goals).
    pub lints: Vec<crate::lint::LintRuleDecl>,
    /// dsl 0.23.0 §7 `cast/*.yaml`: the declared speaker ids and display
    /// names. Folded into [`crate::snapshot::CapabilitySnapshot::cast`] at
    /// assembly as a guarded `capabilitySnapshot` section.
    pub cast: Vec<CastMember>,
    /// 0.50.0 §4.1 `hosttokens/*.yaml`: the bare `{{name}}` tokens the
    /// engine substitutes, by name. Each name is an identifier; assembly
    /// refuses a reserved one and one another plugin (or `lute.core`)
    /// declares, and folds the rest into
    /// [`crate::snapshot::CapabilitySnapshot::host_tokens`].
    pub host_tokens: BTreeMap<String, HostTokenType>,
    /// Where each named declaration sits in the package's files — kind
    /// (`directive`, `event`, `occasion`, `rewardKind`, `cast`, …) → name →
    /// `path:line:column` of its FIRST declaration — so an error assembly
    /// raises about ONE declaration points at its line ([`LoadedPlugin::site`]).
    pub sites: Sites,
    /// 0.41.0 §3.2: declarations dropped from the lists above because they
    /// are invalid (a `type: number`, or a reference to such a
    /// declaration of this package), by `(kind, name)` — kept by name so a
    /// use is attributed to them rather than reported unknown.
    pub invalid: Vec<((&'static str, String), crate::snapshot::InvalidDecl)>,
    /// plugin §6.7 `docs/*.md`: hover documentation, by file stem — the name
    /// of the declaration it documents. Non-normative: assembly hands it to
    /// [`crate::snapshot::CapabilitySnapshot::docs`], outside
    /// `capabilitySnapshot`.
    pub docs: BTreeMap<String, String>,
}

/// [`LoadedPlugin::sites`]: kind → name → `path:line:column`.
pub type Sites = BTreeMap<&'static str, BTreeMap<String, String>>;

impl LoadedPlugin {
    /// `path:line:column` of the `kind` declaration `name`, when it came from
    /// a file.
    pub fn site(&self, kind: &str, name: &str) -> Option<&str> {
        self.sites.get(kind)?.get(name).map(String::as_str)
    }
}

/// One export file being merged into its package.
struct Source<'a> {
    /// The package directory: a duplicate names its earlier declaration
    /// relative to it.
    pkg: &'a Path,
    file: &'a Path,
    text: &'a str,
}

/// The export kinds a manifest's `exports:` may name (plugin §4).
pub const EXPORT_KINDS: &[&str] = &[
    "directives",
    "state",
    "providers",
    "bridge",
    "defs",
    "enums",
    "frontmatter",
    "docs",
    "assetKinds",
    "events",
    "stampAttrs",
    "rewardKinds",
    "occasions",
    "lints",
    "cast",
    "hostTokens",
];

/// Read one plugin package. `dir` MUST contain `plugin.yaml`. Any error —
/// even a duplicate name [`load_plugins_dir`] loads past — is `Err`.
pub fn load_plugin_dir(dir: &Path) -> Result<LoadedPlugin, Vec<LoadError>> {
    match load_package(dir, crate::deps::DependencySink::none()) {
        Ok((loaded, dups)) if dups.is_empty() => Ok(loaded),
        Ok((_, dups)) => Err(dups),
        Err((_, errs)) => Err(errs),
    }
}

/// Scan `dir` for plugin packages (each immediate subdirectory containing a
/// `plugin.yaml`), in sorted order, and index by manifest id. A duplicate id
/// across packages is a `LoadError::DuplicateId { kind: "plugin", .. }` (the
/// later package is dropped); a duplicate name within a package is reported
/// and the package still installed, its first declaration kept. A package
/// whose manifest parsed but whose exports failed lands in
/// [`crate::resolve::InstalledPlugins::failed`], so assembly can say it
/// failed to load rather than that it is not installed. A missing `dir`
/// yields an empty registry.
pub fn load_plugins_dir(dir: &Path) -> (crate::resolve::InstalledPlugins, Vec<LoadError>) {
    load_plugins_dir_in(dir, crate::deps::DependencySink::none())
}

/// [`load_plugins_dir`], recording the directory listing and every package
/// file it read in `sink` (spec 0.53.0 §3.5).
pub fn load_plugins_dir_in(
    dir: &Path,
    sink: &crate::deps::DependencySink,
) -> (crate::resolve::InstalledPlugins, Vec<LoadError>) {
    use crate::resolve::{InstalledPlugin, InstalledPlugins};
    let mut reg = InstalledPlugins::default();
    let mut errs = Vec::new();
    let Ok(listing) = sink.list(dir, crate::deps::ListFilter::Dirs) else {
        return (reg, errs);
    };
    // The manifest each installed id came from, for a later duplicate.
    let mut homes: BTreeMap<String, std::path::PathBuf> = BTreeMap::new();
    for sub in listing.entries.into_iter().map(|e| e.path) {
        if !sink.is_file(&sub.join("plugin.yaml")) {
            continue;
        }
        match load_package(&sub, sink) {
            Ok((loaded, mut dups)) => {
                errs.append(&mut dups);
                let id = loaded.manifest.id.clone();
                let manifest = sub.join("plugin.yaml");
                let id_at = |file: &Path| {
                    let text = sink.read_to_string(file).unwrap_or_default();
                    key_at(&text, &["id"])
                };
                match reg.by_id.entry(id) {
                    std::collections::btree_map::Entry::Occupied(e) => {
                        let first = homes
                            .get(e.key())
                            .map(|home| rel_site(dir, home, id_at(home)));
                        errs.push(LoadError::DuplicateId {
                            kind: "plugin".into(),
                            id: e.key().clone(),
                            at: id_at(&manifest),
                            file: manifest.display().to_string(),
                            first,
                            shared: Vec::new(),
                        });
                    }
                    std::collections::btree_map::Entry::Vacant(e) => {
                        homes.insert(e.key().clone(), manifest);
                        e.insert(InstalledPlugin { loaded });
                    }
                }
            }
            Err((id, mut e)) => {
                if let Some(id) = id {
                    let codes = reg.failed.entry(id.clone()).or_default();
                    for err in &e {
                        if !codes.contains(&err.code()) {
                            codes.push(err.code());
                        }
                    }
                    if let Some(first) = e.first() {
                        reg.failed_causes.insert(
                            id.clone(),
                            crate::snapshot::InvalidDecl {
                                cause: id,
                                code: first.code().to_string(),
                                site: first.site_in(dir),
                                seen: Vec::new(),
                            },
                        );
                    }
                }
                errs.append(&mut e);
            }
        }
    }
    (reg, errs)
}
