//! Reading `lute.project.yaml` into a `ProjectConfig`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::constraints::parse_constraints;
use crate::deps::DependencySink;
use crate::permissions::PermissionSet;
use crate::resolve::{ActivationMap, Profile, ProfileGraph};

use super::chapters::{chapter_origins, resolve_chapters};
use super::defaults::resolve_defaults;
use super::identity::{RawIdentity, resolve_identity, resolve_identity_renames};
use super::{
    DEFAULTABLE_KEYS, E_PROFILE_PLUGIN_VALUE, ProjectConfig, ResolveDiag, plugin_options,
    plugin_value_message,
};

/// An unknown key of `lute.project.yaml` (dsl 0.28.0 §1): a top-level key,
/// a profile's key or an `identity:` key outside the ones the manifest
/// defines. The key's value never applied.
pub const E_MANIFEST_KEY: &str = "E-MANIFEST-KEY";

/// `lute.project.yaml` that cannot be read as a manifest at all: it does not
/// parse, is not a mapping, lacks `defaultProfile:`, or a value has the wrong
/// shape. The load fails.
pub const E_MANIFEST: &str = "E-MANIFEST";

/// The top-level keys of `lute.project.yaml`. The removed `sequence:` is
/// [`E_REMOVED_PROJECT_KEY`], refused before the unknown-key pass.
pub const MANIFEST_KEYS: [&str; 10] = [
    "defaultProfile",
    "profiles",
    "pluginsDir",
    "catalogDir",
    "identity",
    "defaults",
    "chapters",
    "permissions",
    "constraints",
    "diagnostics",
];

/// dsl 0.37.0 §2.2/§4: the removed project key `sequence:`. It is never
/// read; the message names `chapters:`, where every chain is declared.
pub const E_REMOVED_PROJECT_KEY: &str = "E-REMOVED-PROJECT-KEY";

/// The keys of one `profiles:` entry.
const PROFILE_KEYS: [&str; 3] = ["extends", "plugins", "permissions"];

/// Keys accepted below `identity:`.
const IDENTITY_KEYS: [&str; 4] = ["lineId", "voiceKey", "requireStable", "renames"];

/// Keys a schema declares, which a manifest cannot (dsl 0.28.0 §1: "an
/// engine-only key written in the wrong layer names the layer that owns
/// it").
const SCHEMA_ONLY_KEYS: [&str; 12] = [
    "terminal",
    "seasons",
    "clock",
    "cast",
    "state",
    "relations",
    "rules",
    "entities",
    "enums",
    "facts",
    "defs",
    "occasions",
];

/// Raw `lute.project.yaml` shape (plugin §11). `profiles` is a map of name →
/// `{ extends?, plugins: map<id, true|options-map> }`.
#[derive(Debug, Deserialize)]
struct RawProject {
    #[serde(rename = "pluginsDir")]
    plugins_dir: Option<String>,
    #[serde(rename = "catalogDir", default)]
    catalog_dir: Option<String>,
    #[serde(rename = "defaultProfile")]
    default_profile: String,
    #[serde(default)]
    profiles: BTreeMap<String, RawProfile>,
    #[serde(default)]
    identity: Option<RawIdentity>,
    #[serde(default)]
    defaults: Option<yaml_serde::Mapping>,
    #[serde(default)]
    chapters: Option<yaml_serde::Value>,
    #[serde(default)]
    constraints: Option<yaml_serde::Value>,
    #[serde(default)]
    diagnostics: Option<yaml_serde::Value>,
    #[serde(default)]
    permissions: PermissionSet,
}

#[derive(Debug, Deserialize)]
struct RawProfile {
    #[serde(default)]
    extends: Option<String>,
    /// Each entry activates a plugin: `true` (presence-only) or a mapping of
    /// option values. Kept as raw YAML so `true` and a map coexist under one key.
    #[serde(default)]
    plugins: BTreeMap<String, yaml_serde::Value>,
    #[serde(default)]
    permissions: PermissionSet,
}

/// dsl 0.28.0 §1 (T1-1): the message for a top-level manifest key outside
/// [`MANIFEST_KEYS`] — the layer that owns it when another layer does (a
/// schema key, a document key that `defaults:` can supply, a profile key),
/// otherwise the nearest manifest key.
fn manifest_key_message(key: &str) -> String {
    if SCHEMA_ONLY_KEYS.contains(&key) {
        return format!(
            "`{key}:` belongs in a schema (a `*.schema.yaml` your documents list in `uses:`), \
             not in lute.project.yaml"
        );
    }
    if DEFAULTABLE_KEYS.contains(&key) {
        return format!(
            "`{key}:` is a document key — to give it to every document, write it under \
             `defaults:`"
        );
    }
    if crate::suggest::nearest(key, ["sequences"], 2).is_some() {
        return format!(
            "`{key}:` is not a manifest key — every chain goes in the one `chapters:` list"
        );
    }
    if matches!(key, "plugins" | "extends") {
        return format!("`{key}:` belongs to a profile — `profiles: {{ <name>: {{ {key}: … }} }}`");
    }
    let current = &MANIFEST_KEYS[..];
    let hint = crate::suggest::did_you_mean(key, current.iter().copied());
    format!(
        "unknown key `{key}` in lute.project.yaml{hint} (it takes {})",
        current
            .iter()
            .map(|k| format!("`{k}:`"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Remove every key of `map` outside `known` (so the rest still loads) and
/// report each as [`E_MANIFEST_KEY`] at `path` + the key.
fn drop_unknown_keys(
    map: &mut yaml_serde::Mapping,
    known: &[&str],
    path: &[&str],
    message: &dyn Fn(&str) -> String,
    locate: &dyn Fn(&[&str]) -> Option<std::ops::Range<usize>>,
    diags: &mut Vec<ResolveDiag>,
) {
    let unknown: Vec<yaml_serde::Value> = map
        .keys()
        .filter(|k| !k.as_str().is_some_and(|k| known.contains(&k)))
        .cloned()
        .collect();
    for k in unknown {
        map.remove(&k);
        let key = match &k {
            yaml_serde::Value::String(s) => s.clone(),
            other => yaml_serde::to_string(other)
                .unwrap_or_default()
                .trim()
                .to_string(),
        };
        let mut at: Vec<&str> = path.to_vec();
        at.push(&key);
        diags.push(ResolveDiag {
            span: locate(&at).or_else(|| locate(path)),
            code: E_MANIFEST_KEY.to_string(),
            message: message(&key),
        });
    }
}

/// An error loading a project manifest.
#[derive(Debug)]
pub enum ProjectLoadError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Yaml {
        path: PathBuf,
        line: usize,
        column: usize,
        message: String,
        source: Box<yaml_serde::Error>,
    },
    Invalid {
        path: PathBuf,
        line: usize,
        column: usize,
        reason: String,
    },
}

impl std::fmt::Display for ProjectLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(
                    f,
                    "cannot read {}: {}",
                    path.display(),
                    crate::io_reason(source)
                )
            }
            Self::Yaml {
                path,
                line,
                column,
                message,
                ..
            }
            | Self::Invalid {
                path,
                line,
                column,
                reason: message,
            } => write!(
                f,
                "{}:{line}:{column}: error [{E_MANIFEST}] {message}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for ProjectLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Yaml { source, .. } => Some(source.as_ref()),
            Self::Io { source, .. } => Some(source),
            Self::Invalid { .. } => None,
        }
    }
}

/// Read `<project_dir>/lute.project.yaml` into a [`ProjectConfig`].
///
/// Distinguishes an absent config from a broken one (plugin §11): a missing
/// file → `Ok(None)` (the document legitimately resolves core-only); a read
/// error, a file that does not parse, is not a mapping or lacks
/// `defaultProfile:` → `Err(msg)` so the caller can surface it instead of
/// silently mis-validating (dsl 0.28.0: `<path>:<line>:<col>: error
/// [E-MANIFEST] …`, in plain words); a valid file → `Ok(Some(cfg))`.
pub fn load_project(project_dir: &Path) -> Result<Option<ProjectConfig>, ProjectLoadError> {
    load_project_in(project_dir, DependencySink::none())
}

/// [`load_project`], recording into `sink` what it read (spec 0.53.0 §3.5):
/// the manifest file, the `pluginsDir`/`catalogDir` and `defaults:` paths it
/// names, and the directories its `defaults:` globs listed.
pub fn load_project_in(
    project_dir: &Path,
    sink: &DependencySink,
) -> Result<Option<ProjectConfig>, ProjectLoadError> {
    let path = project_dir.join("lute.project.yaml");
    // The manifest's own path, as a lookup: a symlinked manifest retargeted
    // fails it even when both targets read the same.
    if sink.is_recording() {
        let _manifest_target = sink.canonicalize(&path);
    }
    let text = match sink.read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(ProjectLoadError::Io {
                path: path.clone(),
                source: e,
            });
        }
    };
    let fail = |offset: usize, message: &str| {
        let (line, col) = crate::yaml_text::line_col(&text, offset);
        ProjectLoadError::Invalid {
            path: path.clone(),
            line,
            column: col,
            reason: message.to_string(),
        }
    };
    let value: yaml_serde::Value = match yaml_serde::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            let fault = crate::yaml_text::yaml_fault(&text, &e);
            let (line, column) = crate::yaml_text::line_col(&text, fault.offset);
            return Err(ProjectLoadError::Yaml {
                path: path.clone(),
                line,
                column,
                message: fault.message,
                source: Box::new(e),
            });
        }
    };
    let mut map = match value {
        yaml_serde::Value::Mapping(m) => m,
        yaml_serde::Value::Null => yaml_serde::Mapping::new(),
        _ => {
            return Err(fail(
                0,
                "lute.project.yaml must be a mapping of keys, starting with \
                 `defaultProfile:` and `profiles:`",
            ));
        }
    };
    let locate = |at: &[&str]| crate::yaml_text::key_span(&text, at);
    let mut key_diags = Vec::new();
    if map.remove("sequence").is_some() {
        key_diags.push(ResolveDiag {
            span: locate(&["sequence"]),
            code: E_REMOVED_PROJECT_KEY.to_string(),
            message: "`sequence:` was removed from lute.project.yaml (dsl 0.37.0 §2.2) and is \
                      never read; 0.37 has no replacement key — declare each chain in \
                      `chapters: [{ on: <occasion>, scenes: [<scene id>, …] }]`"
                .to_string(),
        });
    }
    drop_unknown_keys(
        &mut map,
        &MANIFEST_KEYS,
        &[],
        &manifest_key_message,
        &locate,
        &mut key_diags,
    );
    if let Some(yaml_serde::Value::Mapping(profiles)) = map.get_mut("profiles") {
        for (name, profile) in profiles.iter_mut() {
            let (Some(name), yaml_serde::Value::Mapping(profile)) = (name.as_str(), profile) else {
                continue;
            };
            let message = |key: &str| {
                format!(
                    "profile `{name}`: unknown key `{key}`{} (a profile takes `extends:`, \
                     `plugins:` and `permissions:`)",
                    crate::suggest::did_you_mean(key, PROFILE_KEYS)
                )
            };
            drop_unknown_keys(
                profile,
                &PROFILE_KEYS,
                &["profiles", name],
                &message,
                &locate,
                &mut key_diags,
            );
        }
    }
    if let Some(yaml_serde::Value::Mapping(identity)) = map.get_mut("identity") {
        let message = |key: &str| {
            format!(
                "`identity:` has no key `{key}`{} (it takes `lineId:` and `voiceKey:`)",
                crate::suggest::did_you_mean(key, IDENTITY_KEYS)
            )
        };
        drop_unknown_keys(
            identity,
            &IDENTITY_KEYS,
            &["identity"],
            &message,
            &locate,
            &mut key_diags,
        );
    }
    if !map.contains_key("defaultProfile") {
        return Err(fail(
            0,
            "lute.project.yaml needs `defaultProfile:` naming the profile a document uses \
             when it names none — e.g. `defaultProfile: core` with `profiles: { core: { \
             plugins: {} } }`",
        ));
    }
    // Through text, not `from_value`: `Value`'s deserializer reads a `null`
    // as an empty mapping, which would accept `permissions: null`.
    let cleaned = yaml_serde::to_string(&yaml_serde::Value::Mapping(map)).map_err(|e| {
        fail(
            0,
            &format!("could not normalize manifest: {}", plain_serde(&e)),
        )
    })?;
    let raw: RawProject = yaml_serde::from_str(&cleaned).map_err(|e| {
        fail(
            0,
            &format!("a value has the wrong shape: {}", plain_serde(&e)),
        )
    })?;

    let mut profiles = BTreeMap::new();
    let mut profile_permissions = BTreeMap::new();
    let mut profile_diags = Vec::new();
    for (name, rp) in raw.profiles {
        let mut plugins = ActivationMap::new();
        for (id, value) in &rp.plugins {
            match plugin_options(value) {
                Some(options) => {
                    plugins.insert(id.clone(), options);
                }
                None => profile_diags.push(ResolveDiag {
                    span: locate(&["profiles", &name, "plugins", id]),
                    code: E_PROFILE_PLUGIN_VALUE.to_string(),
                    message: plugin_value_message(&format!("profiles.{name}.plugins.{id}"), value),
                }),
            }
        }
        profile_permissions.insert(name.clone(), rp.permissions);
        profiles.insert(
            name,
            Profile {
                extends: rp.extends,
                plugins,
            },
        );
    }

    let graph = ProfileGraph {
        profiles,
        default_profile: raw.default_profile,
    };
    let plugins_dir = crate::join_authored(
        project_dir,
        raw.plugins_dir.as_deref().unwrap_or("plugins/"),
    );
    let catalog_dir = crate::join_authored(
        project_dir,
        raw.catalog_dir.as_deref().unwrap_or("catalog/"),
    );
    if sink.is_recording() {
        sink.exists(&plugins_dir);
        sink.exists(&catalog_dir);
    }
    let identity_raw = raw.identity.clone();
    let identity_require_stable = identity_raw.as_ref().is_some_and(|i| i.require_stable);
    let (identity, identity_diags) = resolve_identity(identity_raw.clone(), &locate);
    let (identity_renames, identity_rename_diags) =
        resolve_identity_renames(identity_raw.and_then(|i| i.renames), &text, &locate);
    let chapter_origins = chapter_origins(&text, raw.chapters.as_ref(), &path, sink);
    let (chapters, chapter_diags) = resolve_chapters(raw.chapters);
    let (constraints, constraint_diags) = parse_constraints(raw.constraints.as_ref(), &text);
    let (diagnostics, diagnostics_diags) =
        crate::diagnostic_levels::resolve_diagnostics(raw.diagnostics.as_ref(), &locate);
    let (defaults, defaults_diags) = resolve_defaults(project_dir, raw.defaults, &locate, sink);
    let mut defaults = defaults.with_chapters(chapters);
    if defaults.get("questTier").is_some()
        && let Some(r) = locate(&["defaults", "questTier"])
    {
        let idx = lute_core_span::TextIndex::new(&text);
        let file = sink.canonicalize(&path).unwrap_or_else(|_| path.clone());
        defaults.quest_tier_home =
            Some((file, lute_core_span::Span::from_bytes(&idx, r.start, r.end)));
    }
    Ok(Some(ProjectConfig {
        graph,
        permissions: raw.permissions,
        profile_permissions,
        plugins_dir,
        catalog_dir,
        identity,
        identity_diags,
        identity_require_stable,
        identity_renames,
        identity_rename_diags,
        defaults,
        chapter_origins,
        defaults_diags,
        chapter_diags,
        key_diags,
        profile_diags,
        constraints,
        constraint_diags,
        diagnostics,
        diagnostics_diags,
    }))
}

/// A `serde` deserialization error of a manifest value, without the
/// library's line/column marks (the manifest's own key is named instead)
/// and without a Rust type name.
fn plain_serde(e: &yaml_serde::Error) -> String {
    let s = e.to_string();
    let s = s.split(" at line ").next().unwrap_or(&s);
    s.replace("invalid type: ", "")
        .replace("a map", "a mapping")
        .replace("struct ", "")
}
