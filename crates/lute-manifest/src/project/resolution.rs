//! The one document resolver: providers, permissions, capability snapshot.

use std::collections::BTreeMap;

use crate::core::load_core_snapshot;
use crate::deps::DependencySink;
use crate::loader::load_plugins_dir_in;
use crate::permissions::Permissions;
use crate::resolve::{
    ActivationMap, ResolveError, resolve_activation, validate_activation_options,
};
use crate::snapshot::CapabilitySnapshot;

use super::{ProjectConfig, ResolveDiag, plugin_options};

/// The ONE catalog-loading path both surfaces use (plugin §10). Given a resolved
/// project, load its pinned provider catalog from `project.catalog_dir`; given
/// `None` (a loose scene, or no project discovered), an empty [`ProviderSet`].
///
/// The CLI calls this when `--providers` is absent and the LSP calls it in every
/// analyze pass, so the two resolve the same provider ids for the same project
/// — the no-divergence invariant extended to catalog resolution. Never panics:
/// [`ProviderSet::load`] already tolerates a missing/corrupt catalog dir.
pub fn project_providers(project: Option<&ProjectConfig>) -> crate::provider::ProviderSet {
    project_providers_in(project, DependencySink::none())
}

/// [`project_providers`], recording the catalog listing and files in `sink`.
pub fn project_providers_in(
    project: Option<&ProjectConfig>,
    sink: &DependencySink,
) -> crate::provider::ProviderSet {
    match project {
        Some(p) => crate::provider::ProviderSet::load_in(&p.catalog_dir, sink),
        None => crate::provider::ProviderSet::default(),
    }
}

/// Resolve the project ceiling, global profile, ancestor profiles, and
/// selected profile into a retained conjunctive permission stack.
///
/// `global` is applied exactly once even when it appears in the selected
/// profile's inheritance chain. Missing profiles and inheritance cycles use
/// the same resolver errors as plugin activation.
pub fn resolve_permissions(
    project: &ProjectConfig,
    selected: &str,
) -> Result<Permissions, ResolveError> {
    let mut permissions = Permissions::default();
    permissions.push(project.permissions.clone());
    if let Some(global) = project.profile_permissions.get("global") {
        permissions.push(global.clone());
    }
    for name in project.graph.extends_chain(selected)? {
        if name == "global" {
            continue;
        }
        if let Some(layer) = project.profile_permissions.get(&name) {
            permissions.push(layer.clone());
        }
    }
    Ok(permissions)
}

/// The ONE resolution both CLI and LSP call (plugin §11). Given a project (or
/// `None` for core-only) and the scene's parsed frontmatter (profile + plugins),
/// resolve activation and assemble the snapshot deterministically. Returns the
/// snapshot plus any resolution diagnostics (load errors / unresolved depends /
/// cycles / assembly dup ids / `identity:` template errors). Never panics.
pub fn resolve_document_snapshot(
    project: Option<&ProjectConfig>,
    scene_profile: Option<&str>,
    scene_plugins: &BTreeMap<String, yaml_serde::Value>,
) -> (CapabilitySnapshot, Vec<ResolveDiag>) {
    resolve_document_snapshot_in(
        project,
        scene_profile,
        scene_plugins,
        DependencySink::none(),
    )
}

/// [`resolve_document_snapshot`], recording the plugins directory's listing
/// and every plugin file it read in `sink`.
pub fn resolve_document_snapshot_in(
    project: Option<&ProjectConfig>,
    scene_profile: Option<&str>,
    scene_plugins: &BTreeMap<String, yaml_serde::Value>,
    sink: &DependencySink,
) -> (CapabilitySnapshot, Vec<ResolveDiag>) {
    let Some(project) = project else {
        return (load_core_snapshot(), Vec::new());
    };
    let mut diags = project.identity_diags.clone();
    diags.extend(project.identity_rename_diags.clone());
    diags.extend(project.profile_diags.clone());
    // shared resolver remains the single reporting seam for both surfaces.

    // 1. Load every installed plugin package; surface load errors.
    let (registry, load_errs) = load_plugins_dir_in(&project.plugins_dir, sink);
    diags.extend(load_errs.into_iter().map(|e| ResolveDiag {
        span: None,
        code: e.code().into(),
        message: format!("{e}"),
    }));

    // 2. Pick the profile: scene override, else the graph's default.
    let selected = scene_profile.unwrap_or(project.graph.default_profile.as_str());

    // Permission resolution follows the same graph as activation, but remains
    // independent of plugin activation and source-local plugin additions.
    let permissions = match resolve_permissions(project, selected) {
        Ok(permissions) => permissions,
        Err(e) => {
            diags.push(ResolveDiag {
                span: None,
                code: e.code().into(),
                message: e.to_string(),
            });
            return (load_core_snapshot(), diags);
        }
    };

    // 3. Convert scene-local `plugins:` frontmatter to an ActivationMap. An
    //    entry that is neither `true` nor a map activates nothing; the
    //    document's own check reports it at the entry.
    let scene_local: ActivationMap = scene_plugins
        .iter()
        .filter_map(|(id, value)| Some((id.clone(), plugin_options(value)?)))
        .collect();

    // 4. Resolve activation (§11.1 order + §11.2 merge).
    let active = match resolve_activation(&project.graph, selected, &scene_local, &registry) {
        Ok(active) => active,
        Err(e) => {
            diags.push(ResolveDiag {
                span: None,
                code: e.code().into(),
                message: format!("{e}"),
            });
            // No conforming activation → keep the resolved permission ceiling
            // on the core-only fallback so ignoring diagnostics cannot widen it.
            let mut snapshot = load_core_snapshot();
            snapshot.restrict_permissions(&permissions);
            return (snapshot, diags);
        }
    };

    // 4b. plugin Appendix C1: reject an unknown option name / a value that is
    //     not valid for its declared type. Reported through THIS channel — the
    //     one both the CLI and the LSP read — so neither surface can diverge on
    //     an option the other rejects. Non-fatal: the activation ORDER is still
    //     conforming, so the snapshot below still assembles and the author sees
    //     the document's real diagnostics instead of core-only fallback noise.
    diags.extend(
        validate_activation_options(&active, &registry)
            .into_iter()
            .map(|e| ResolveDiag {
                span: None,
                code: e.code().into(),
                message: e.message(),
            }),
    );

    // 5. Assemble the merged snapshot; surface assembly errors.
    let (mut snapshot, assemble_errs) = crate::assemble::assemble_snapshot(&active, &registry);
    diags.extend(assemble_errs.into_iter().map(|e| ResolveDiag {
        span: None,
        code: e.code().into(),
        message: e.to_string(),
    }));
    snapshot.restrict_permissions(&permissions);

    (snapshot, diags)
}
