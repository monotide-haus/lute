//! The manifest's `defaults:`: the defaultable keys and their resolution.

use std::path::{Path, PathBuf};

use crate::deps::DependencySink;

use super::globs::{expand_glob, is_glob};
use super::{Chain, ResolveDiag};

/// 0.10.0 §6.1 (D-P): the CLOSED set of frontmatter keys `defaults:` may
/// supply. Sorted, so `E-DEFAULTS-KEY`'s did-you-mean and its "one of …"
/// listing are both deterministic.
///
/// Everything else is excluded with a reason. `episodeId` is derived
/// identity — defaulting it gives every scene under the root the same
/// `{prefix}` and a silent `lineId` collision. `mode` is a legal core key
/// that nothing reads (the analysis mode comes from the check invocation),
/// and a defaultable key that changes nothing is a trap. `title`/`after` are
/// per-document content and routing. `enums`/`state`/`entities`/`relations`/
/// `facts`/`rules`/`defs` already have a composition mechanism — hoist them
/// into a schema and default `uses:`. `profile`/`plugins` are already
/// project-level. `component`/`params` are per-file identity.
pub const DEFAULTABLE_KEYS: [&str; 13] = [
    "character",
    "components",
    "contentLang",
    "episode",
    "extends",
    "extra",
    "kind",
    "luteVersion",
    "monoSpeakers",
    "pov",
    "questTier",
    "season",
    "uses",
];

/// The three defaultable keys holding PATHS. A path in a manifest is not a
/// path in a document (D-Y): these resolve against the MANIFEST's directory,
/// and Task 4 canonicalises them here at load time (D-Z).
pub const DEFAULTABLE_PATH_KEYS: [&str; 3] = ["components", "extends", "uses"];

/// A `defaults:` key outside [`DEFAULTABLE_KEYS`], or a value whose shape
/// cannot inhabit that key's core type (0.10.0 §6.1). Spanless and anchored
/// at the manifest: `ResolveDiag` has no span and spanned YAML parsing is not
/// in scope for one diagnostic (D-Z).
pub const E_DEFAULTS_KEY: &str = "E-DEFAULTS-KEY";

/// A manifest's resolved `defaults:` block (0.10.0 §6): frontmatter every
/// document under the root would otherwise retype.
///
/// **Not `Serialize`, deliberately.** After Task 4 the `uses`/`extends`/
/// `components` entries hold CANONICAL absolute paths, which are
/// machine-specific. An absolute path in a stamp means two developers on one
/// commit compute different versions and the drift guard fires on nothing.
/// Pre-resolution is for resolution only; anything that renders or hashes
/// keeps the authored string (D-Z).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetaDefaults {
    entries: std::collections::BTreeMap<String, yaml_serde::Value>,
    /// dsl 0.28.0 §4: the manifest's `chapters:` — carried with the
    /// defaults because it is frontmatter the listed scenes did not have to
    /// write (`on:` / `after:` / `priority:`), applied by the same parse-time
    /// pass that applies `questTier` (`lute_check::chapters::apply_chapters`).
    chapters: Vec<Chain>,
    /// Where `defaults.questTier` is written: the manifest file and the
    /// key's span in it — where a problem with the default itself is
    /// reported once, not at every quest it applies to.
    pub(crate) quest_tier_home: Option<(PathBuf, lute_core_span::Span)>,
}

impl MetaDefaults {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// The default for `key`, or `None` when the manifest supplies none.
    /// A key present with an empty or null value IS present and returns
    /// `Some` — §6.2's "present-but-empty counts as present".
    pub fn get(&self, key: &str) -> Option<&yaml_serde::Value> {
        self.entries.get(key)
    }
    /// Every supplied key, sorted.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(std::string::String::as_str)
    }
    /// Every chain the manifest's `chapters:` declares, in order — the ones
    /// a malformed block keeps unapplied ([`Chain::applied`]) included.
    pub fn chapters(&self) -> &[Chain] {
        &self.chapters
    }
    /// The chain that lists scene `id`, applied or not.
    pub fn chain_of(&self, id: &str) -> Option<&Chain> {
        self.chapters
            .iter()
            .find(|c| c.scenes.iter().any(|s| s == id))
    }
    /// These defaults with `chapters` attached — the manifest load's own
    /// step, and a unit test's way to stage one without a file.
    pub fn with_chapters(mut self, chapters: Vec<Chain>) -> Self {
        self.chapters = chapters;
        self
    }
    /// Where `defaults.questTier` is written, when loaded from a manifest.
    pub fn quest_tier_home(&self) -> Option<&(PathBuf, lute_core_span::Span)> {
        self.quest_tier_home.as_ref()
    }
}

/// Build a defaults set directly from `(key, YAML value)` pairs, without
/// going through a `lute.project.yaml` on disk. Used by downstream crates'
/// unit tests (`lute-check`) to exercise the defaults-merge path in
/// `parse_meta_kind_with_defaults` without staging a temp manifest.
impl FromIterator<(String, yaml_serde::Value)> for MetaDefaults {
    fn from_iter<I: IntoIterator<Item = (String, yaml_serde::Value)>>(iter: I) -> Self {
        Self {
            entries: iter.into_iter().collect(),
            chapters: Vec::new(),
            quest_tier_home: None,
        }
    }
}

/// Which core type a defaultable key's value must be able to inhabit. This
/// is the subset of frontmatter typing that is decidable WITHOUT a document,
/// and it is the only shape check `defaults:` can make at the manifest.
///
/// The rest — per-kind legality, required keys, plugin-declared schemas —
/// happens where it already happens, at the document, because a defaulted
/// value flows through the identical `parse_meta_kind` path as an authored
/// one (§6.2, Task 5).
fn defaults_shape_ok(key: &str, v: &yaml_serde::Value) -> Result<(), &'static str> {
    match key {
        "season" | "episode" => v.as_i64().map(|_| ()).ok_or("an integer"),
        "kind" => match v.as_str() {
            Some("scene" | "quest") => Ok(()),
            _ => Err("`scene` or `quest`"),
        },
        "character" | "pov" | "luteVersion" | "contentLang" => {
            v.as_str().map(|_| ()).ok_or("a string")
        }
        // dsl 0.37.0 §3.4: the speakers beside the POV who may speak `mono`.
        "monoSpeakers" => match v.as_sequence() {
            Some(items) if items.iter().all(yaml_serde::Value::is_string) => Ok(()),
            _ => Err("a list of speaker ids"),
        },
        // dsl 0.26.0 §2.4: the `tier=` a `<quest>` without one takes;
        // dsl 0.28.0 §5: any tier a `<quest tier=>` takes, `season:<name>`
        // included (the season itself is checked at each quest).
        "questTier" => match v.as_str() {
            Some("run" | "user") => Ok(()),
            Some(t) if crate::season::season_ref(t).is_some_and(crate::ident::is_name) => Ok(()),
            _ => Err("`run`, `user` or `season:<name>`"),
        },
        // `uses`/`extends`/`components` take one string or a sequence of
        // strings, exactly as authored frontmatter does. A null or empty
        // sequence is a PRESENT value meaning "none" (§6.2) and is legal.
        "uses" | "extends" | "components" => match v {
            yaml_serde::Value::Null | yaml_serde::Value::String(_) => Ok(()),
            yaml_serde::Value::Sequence(items) => {
                if items.iter().all(yaml_serde::Value::is_string) {
                    Ok(())
                } else {
                    Err("a string or a list of strings")
                }
            }
            _ => Err("a string or a list of strings"),
        },
        // dsl 0.15.0 §3: the manifest-supplied descriptive block. Only the
        // top-level shape is checked at the manifest — inner scalar/list
        // enforcement runs at the document (through the identical `extra:`
        // lift path that an authored block takes), same discipline as the
        // `uses`/`extends`/`components` string-list check above.
        "extra" => match v {
            yaml_serde::Value::Mapping(_) | yaml_serde::Value::Null => Ok(()),
            _ => Err("a mapping"),
        },
        _ => Ok(()),
    }
}

/// What a refused `defaults:` value most likely meant: a quest tier's
/// nearest legal spelling (`Run` → `run`), a bare season name for
/// `season:<name>`, and a season name in the legacy `season:` (the episode
/// number) the way a scene is tied to a season instead. Empty otherwise.
fn defaults_value_hint(key: &str, v: &yaml_serde::Value) -> String {
    let Some(raw) = v.as_str() else {
        return String::new();
    };
    let name = raw
        .strip_prefix(crate::season::SEASON_PREFIX)
        .or_else(|| raw.strip_prefix("season."))
        .unwrap_or(raw);
    match key {
        "questTier" => {
            let near = crate::suggest::did_you_mean(raw, ["run", "user"]);
            // `scene` / `app` / `quest` are state tiers, not season names.
            if !near.is_empty()
                || !crate::ident::is_name(name)
                || ["scene", "app", "quest"].contains(&name)
            {
                return near;
            }
            format!(" — if `{name}` is a declared season, write `season:{name}`")
        }
        // A quoted episode number (`season: "3"`) is not a season name.
        "season" if crate::ident::is_name(name) && !name.bytes().all(|b| b.is_ascii_digit()) => {
            format!(
                " — `season:` is the legacy episode number; to tie a scene to season `{name}`, \
                 write `once: season:{name}` on the scene and/or gate its `when:` on the \
                 season's `live:` condition"
            )
        }
        _ => String::new(),
    }
}

/// Canonicalise one `defaults:` path entry against the manifest's directory
/// (D-Y: a path resolves relative to the file that contains it; D-Z:
/// pre-resolved at load, so the import resolvers keep their single
/// `base_dir` and are not touched).
///
/// Documents under one root sit at different depths — `scenes/`, `quests/`,
/// a nested subdirectory — so a manifest default resolved document-relative
/// would be correct only while every consumer shared a depth, and would
/// break when a single file moved. That is worse than the boilerplate §6
/// exists to delete.
fn canonical_default_path(
    manifest_dir: &Path,
    rel: &str,
    sink: &DependencySink,
) -> Result<String, String> {
    match sink.canonicalize(&manifest_dir.join(rel)) {
        Ok(p) => Ok(p.display().to_string()),
        Err(e) => {
            // `- a.lute, b.lute` is one item naming one (missing) path.
            let split = if rel.contains(',') {
                " — a list item holds one path; write each path as its own `- ` item"
            } else {
                ""
            };
            Err(format!(
                "`{rel}` does not resolve against {}: {}{split}",
                manifest_dir.display(),
                crate::io_reason(&e)
            ))
        }
    }
}

/// Canonicalise every path inside one `defaults:` value, preserving its
/// authored shape (a scalar stays a scalar, a sequence stays a sequence).
/// The FIRST failure is reported and the whole entry is dropped: a partly
/// resolved import list is worse than none, because it silently changes what
/// a document imports.
///
/// dsl 0.26.0 §2.4: with `globs`, an entry containing `*`, `?` or `**` is a
/// glob, expanded in path order in its place (the value becomes a sequence);
/// a file listed twice is imported once, at its first position.
fn canonicalise_entry(
    manifest_dir: &Path,
    v: &yaml_serde::Value,
    globs: bool,
    sink: &DependencySink,
) -> Result<yaml_serde::Value, String> {
    let items: Vec<&str> = match v {
        yaml_serde::Value::Null => return Ok(v.clone()),
        yaml_serde::Value::String(s) if !(globs && is_glob(s)) => {
            return Ok(yaml_serde::Value::String(canonical_default_path(
                manifest_dir,
                s,
                sink,
            )?));
        }
        yaml_serde::Value::String(s) => vec![s.as_str()],
        yaml_serde::Value::Sequence(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                let Some(value) = item.as_str() else {
                    return Err("defaults entry must contain only string paths".to_string());
                };
                values.push(value);
            }
            values
        }
        _ => return Err("defaults entry must be a path or list of paths".to_string()),
    };
    let mut out: Vec<yaml_serde::Value> = Vec::with_capacity(items.len());
    let mut push = |p: String| {
        let p = yaml_serde::Value::String(p);
        if !out.contains(&p) {
            out.push(p);
        }
    };
    for s in items {
        if globs && is_glob(s) {
            for rel in expand_glob(manifest_dir, s, sink) {
                push(canonical_default_path(manifest_dir, &rel, sink)?);
            }
        } else {
            push(canonical_default_path(manifest_dir, s, sink)?);
        }
    }
    Ok(yaml_serde::Value::Sequence(out))
}

/// Resolve `defaults:` (0.10.0 §6.1): reject every key outside the closed
/// set with a did-you-mean, reject every value whose shape cannot inhabit
/// its key, and keep the rest. A rejected entry is NOT applied — a default
/// nobody can act on must not silently reach a document.
pub(crate) fn resolve_defaults(
    manifest_dir: &Path,
    raw: Option<yaml_serde::Mapping>,
    locate: &dyn Fn(&[&str]) -> Option<std::ops::Range<usize>>,
    sink: &DependencySink,
) -> (MetaDefaults, Vec<ResolveDiag>) {
    let mut out = MetaDefaults::default();
    let mut diags = Vec::new();
    let Some(raw) = raw else { return (out, diags) };
    for (k, v) in raw {
        let Some(key) = k.as_str() else {
            diags.push(ResolveDiag {
                span: locate(&["defaults"]),
                code: E_DEFAULTS_KEY.to_string(),
                message: "every `defaults:` key must be a string".to_string(),
            });
            continue;
        };
        let span = locate(&["defaults", key]);
        if !DEFAULTABLE_KEYS.contains(&key) {
            let hint = crate::suggest::did_you_mean(key, DEFAULTABLE_KEYS);
            diags.push(ResolveDiag {
                span,
                code: E_DEFAULTS_KEY.to_string(),
                message: format!(
                    "`defaults.{key}` is not a defaultable frontmatter key{hint}. \
                     The defaultable set is closed: {}",
                    DEFAULTABLE_KEYS.join(", ")
                ),
            });
            continue;
        }
        if let Err(want) = defaults_shape_ok(key, &v) {
            diags.push(ResolveDiag {
                span,
                code: E_DEFAULTS_KEY.to_string(),
                message: format!(
                    "`defaults.{key}` must be {want}{}",
                    defaults_value_hint(key, &v)
                ),
            });
            continue;
        }
        if DEFAULTABLE_PATH_KEYS.contains(&key) {
            match canonicalise_entry(manifest_dir, &v, key == "uses", sink) {
                Ok(resolved) => {
                    out.entries.insert(key.to_string(), resolved);
                }
                Err(why) => diags.push(ResolveDiag {
                    span,
                    code: E_DEFAULTS_KEY.to_string(),
                    message: format!("`defaults.{key}`: {why}"),
                }),
            }
            continue;
        }
        out.entries.insert(key.to_string(), v);
    }
    (out, diags)
}
