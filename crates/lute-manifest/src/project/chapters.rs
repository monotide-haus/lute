//! The manifest's `chapters:`: chains, the keys they derive, their diagnostics.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::deps::DependencySink;

/// Source locations for one manifest `chapters:` chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChapterOrigin {
    /// The manifest file containing this chain.
    pub file: PathBuf,
    /// The chain's `on:` value, when it has one.
    pub on: Option<lute_core_span::Span>,
    /// Each accepted scene id and its YAML span.
    pub scenes: BTreeMap<String, lute_core_span::Span>,
}

/// dsl 0.28.0 §4: one chain of `chapters: [{ on: chapter, scenes: [a, b, c] }]`
/// — scenes answering one occasion, in play order. Each listed scene without
/// its own key gets `on: <occasion>`, `after: visited("<previous>")` (every
/// scene but the first) and a descending `priority:` (`10 × (n − i)`). On a
/// `select: sequence` occasion, which presents every eligible beat in one
/// raise, the chain is the order within that raise: no `after:` (it would be
/// judged before the raise that plays the previous scene).
/// `scenes` holds each id once across all chains, in order (a repeat is
/// [`E_CHAPTERS`] at load and dropped).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    /// The occasion every listed scene answers; empty when the chain names
    /// none it could read.
    pub on: String,
    pub scenes: Vec<String>,
    /// Whether the chain derives its scenes' keys. A malformed chain is
    /// reported and NOT applied — a half-understood chain must not silently
    /// reorder scenes — but its ids are kept, so a listed scene is never told
    /// to list itself, and they are still checked against the scenes.
    pub applied: bool,
}

impl Chain {
    /// The keys scene `id` derives, in `(key, YAML value)` form, or `None`
    /// when `id` is not listed or the chain is not applied: `on`, then
    /// `after` (not for the first scene, and only when `chained` — the
    /// occasion is not `select: sequence`), then `priority`.
    pub fn derived(
        &self,
        id: &str,
        chained: bool,
    ) -> Option<Vec<(&'static str, yaml_serde::Value)>> {
        if !self.applied {
            return None;
        }
        let i = self.scenes.iter().position(|s| s == id)?;
        let mut out = vec![("on", yaml_serde::Value::String(self.on.clone()))];
        if let Some(prev) = i
            .checked_sub(1)
            .map(|p| &self.scenes[p])
            .filter(|_| chained)
        {
            out.push((
                "after",
                yaml_serde::Value::String(format!("visited(\"{prev}\")")),
            ));
        }
        let priority =
            10 * i64::try_from(self.scenes.len() - i).expect("a length is at most isize::MAX");
        out.push(("priority", yaml_serde::Value::Number(priority.into())));
        Some(out)
    }
}

/// Where an `E-CHAPTERS` shape diagnostic points in the manifest (a
/// [`ResolveDiag`](super::ResolveDiag) has no span; `lute_check::chapters` locates it in the
/// text). Chain indexes count the `chapters:` list from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChapterAnchor {
    /// A top-level key: `chapters:` itself.
    Top(String),
    /// The `n`th chain's list item.
    Chain(usize),
    /// The `<key>:` inside the `n`th chain.
    Key(usize, String),
    /// The `nth` (0-based) occurrence of a `scenes:` entry's text inside
    /// the `n`th chain.
    Entry(usize, String, usize),
}

/// A malformed `chapters:` (dsl 0.28.0 §4), with where it points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChapterDiag {
    pub message: String,
    pub anchor: ChapterAnchor,
}

/// A malformed `chapters:` (dsl 0.28.0 §4): not a
/// list of `{ on, scenes }` chains, an occasion or entry that is no id, a
/// scene listed twice, two chains on one occasion, or (project-wide, whole-project
/// `lute check`) a listed id no scene declares, a listed scene whose own
/// `on:` names another occasion, or a scene of a targeted chain with no
/// `target:`.
pub const E_CHAPTERS: &str = "E-CHAPTERS";

/// The label a chain goes by in a message: its occasion when it names one,
/// else its 1-based place in the list.
pub fn chain_label(index: usize, on: &str) -> String {
    if on.is_empty() {
        format!("chain {} of `chapters:`", index + 1)
    } else {
        format!("the chain on `{on}`")
    }
}

/// Whether a `scenes:` entry can name a scene: one bare word (no spaces,
/// quotes, parentheses or commas). Which scenes exist is the project-wide
/// check's question.
fn is_scene_word(s: &str) -> bool {
    !s.is_empty()
        && !s
            .chars()
            .any(|c| c.is_whitespace() || "\"'(),[]{}:".contains(c))
}

/// The scene id inside an entry written as a condition (`visited("x")`).
fn entry_hint(text: &str) -> Option<&str> {
    let inner = text.split_once('(')?.1.strip_suffix(')')?;
    let inner = inner.trim().trim_matches(['"', '\'']);
    is_scene_word(inner).then_some(inner)
}

/// Resolve the `chapters:` value. Each
/// chain resolves on its own: a malformed one is reported and kept
/// unapplied, the others still apply; a repeated id alone is reported and
/// its later occurrence dropped. Each diagnostic carries its
/// [`ChapterAnchor`]; whole-project `lute check` reports them located, beside its
/// checks of the documents.
pub(crate) fn resolve_chapters(raw: Option<yaml_serde::Value>) -> (Vec<Chain>, Vec<ChapterDiag>) {
    let mut diags = Vec::new();
    let mut chains: Vec<Chain> = Vec::new();
    let Some(raw) = raw else {
        return (chains, diags);
    };
    let items: Vec<yaml_serde::Value> = match raw {
        yaml_serde::Value::Sequence(items) if !items.is_empty() => items,
        yaml_serde::Value::Mapping(map) => {
            diags.push(ChapterDiag {
                message: "`chapters:` is a list of chains — write this chain as a list item, \
                          `- on: …` in block style or `chapters: [{ on: <occasion>, scenes: \
                          [<scene id>, …] }]`"
                    .to_string(),
                anchor: ChapterAnchor::Top("chapters".to_string()),
            });
            let mut chain = resolve_chain(0, &yaml_serde::Value::Mapping(map), &[], &mut diags);
            chain.applied = false;
            chains.push(chain);
            return (chains, diags);
        }
        _ => {
            diags.push(ChapterDiag {
                message: "`chapters:` must be a non-empty list of chains `[{ on: <occasion>, \
                          scenes: [<scene id>, …] }]`"
                    .to_string(),
                anchor: ChapterAnchor::Top("chapters".to_string()),
            });
            return (chains, diags);
        }
    };
    for (i, item) in items.iter().enumerate() {
        let chain = resolve_chain(i, item, &chains, &mut diags);
        chains.push(chain);
    }
    (chains, diags)
}

/// One `chapters:` item, against the chains before it (a repeated occasion
/// or scene).
fn resolve_chain(
    index: usize,
    item: &yaml_serde::Value,
    earlier: &[Chain],
    diags: &mut Vec<ChapterDiag>,
) -> Chain {
    const KEYS: [&str; 2] = ["on", "scenes"];
    let mut err = |message: String, anchor: ChapterAnchor| {
        diags.push(ChapterDiag { message, anchor });
    };
    let mut chain = Chain::default();
    let yaml_serde::Value::Mapping(map) = item else {
        err(
            format!(
                "{} must be a mapping `{{ on: <occasion>, scenes: [<scene id>, …] }}`",
                chain_label(index, "")
            ),
            ChapterAnchor::Chain(index),
        );
        return chain;
    };
    let mut ok = true;
    // A misspelt key stands for the key it is close to: that key's own
    // "missing" error would only repeat it.
    let mut meant: Vec<&str> = Vec::new();
    let mut scenes_key = "scenes";
    let mut written_on: Option<&yaml_serde::Value> = map.get("on");
    for key in map.keys() {
        let name = key.as_str().unwrap_or("");
        if KEYS.contains(&name) {
            continue;
        }
        ok = false;
        let near = crate::suggest::nearest(name, KEYS.iter().copied(), 2)
            .filter(|n| !map.contains_key(*n));
        meant.extend(near);
        if near == Some("scenes") {
            scenes_key = name;
        }
        let message = if near == Some("on") {
            written_on = written_on.or_else(|| map.get(name));
            let on = map.get(name).and_then(|v| v.as_str()).unwrap_or("");
            format!(
                "{} names its occasion with `{name}:`, but a chain says `on:`, as a scene's \
                 frontmatter does — write `on: {}`",
                chain_label(index, on),
                if on.is_empty() { "<occasion>" } else { on }
            )
        } else {
            let why = near.map_or_else(
                || " — a chain declares `on:` and `scenes:`".to_string(),
                |n| format!(" — did you mean `{n}`?"),
            );
            format!("`{name}` is not a chain key{why}")
        };
        err(message, ChapterAnchor::Key(index, name.to_string()));
    }
    match written_on.map(|v| v.as_str()) {
        Some(Some(o)) if is_scene_word(o) && !o.contains(['.', '-']) => {
            chain.on = o.to_string();
        }
        Some(_) => {
            ok = false;
            err(
                format!(
                    "`on:` of {} must name an occasion, e.g. `on: chapter`",
                    chain_label(index, "")
                ),
                ChapterAnchor::Key(index, "on".to_string()),
            );
        }
        None => {
            ok = false;
            if !meant.contains(&"on") {
                err(
                    format!(
                        "{} needs `on:` — the occasion every listed scene answers, e.g. `on: \
                         chapter`",
                        chain_label(index, "")
                    ),
                    ChapterAnchor::Chain(index),
                );
            }
        }
    }
    let label = chain_label(index, &chain.on);
    if let Some(j) = earlier
        .iter()
        .position(|c| !chain.on.is_empty() && c.on == chain.on)
    {
        ok = false;
        err(
            format!(
                "{label} is the second chain on `{on}` (chain {} is the first) — one chain per \
                 occasion; merge the two `scenes:` lists (this one is not applied)",
                j + 1,
                on = chain.on
            ),
            ChapterAnchor::Key(index, "on".to_string()),
        );
    }
    match map.get(scenes_key) {
        Some(yaml_serde::Value::Sequence(items)) if !items.is_empty() => {
            for item in items {
                match item.as_str().map(str::trim) {
                    Some(id) if is_scene_word(id) => {
                        let elsewhere = earlier
                            .iter()
                            .enumerate()
                            .find(|(_, c)| c.scenes.iter().any(|s| s == id));
                        if chain.scenes.iter().any(|s| s == id) {
                            err(
                                format!(
                                    "{label} lists `{id}` twice — a scene has one place in the \
                                     chapters; the later entry is ignored, remove it"
                                ),
                                ChapterAnchor::Entry(index, id.to_string(), 1),
                            );
                        } else if let Some((j, other)) = elsewhere {
                            err(
                                format!(
                                    "{label} lists `{id}`, which {} already lists — a scene has \
                                     one place in the chapters; the later entry is ignored, \
                                     remove it",
                                    chain_label(j, &other.on)
                                ),
                                ChapterAnchor::Entry(index, id.to_string(), 0),
                            );
                        } else {
                            chain.scenes.push(id.to_string());
                        }
                    }
                    _ => {
                        ok = false;
                        let rendered = yaml_serde::to_string(item).unwrap_or_default();
                        let text = item.as_str().unwrap_or(rendered.trim());
                        let hint = entry_hint(text).map_or_else(
                            || "e.g. `prologue`".to_string(),
                            |id| format!("here `{id}`"),
                        );
                        err(
                            format!(
                                "{label} lists `{text}`, which is not a scene id — list each \
                                 scene's `id:`, {hint}"
                            ),
                            ChapterAnchor::Entry(index, text.to_string(), 0),
                        );
                    }
                }
            }
        }
        None if meant.contains(&"scenes") => ok = false,
        found => {
            ok = false;
            err(
                format!(
                    "`scenes:` of {label} must be a non-empty list of scene ids, in play order, \
                     e.g. `scenes: [prologue, counter, kitchen]`"
                ),
                if found.is_some() {
                    ChapterAnchor::Key(index, "scenes".to_string())
                } else {
                    ChapterAnchor::Chain(index)
                },
            );
        }
    }
    chain.applied = ok;
    chain
}

pub(crate) fn chapter_origins(
    text: &str,
    raw: Option<&yaml_serde::Value>,
    path: &Path,
    sink: &DependencySink,
) -> Vec<ChapterOrigin> {
    let Some(yaml_serde::Value::Sequence(items)) = raw else {
        return Vec::new();
    };
    let file = sink
        .canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf());
    use crate::yaml_text::{
        YamlStep::{Item, Key, Value},
        yaml_span,
    };
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let on = item
                .get("on")
                .and_then(yaml_serde::Value::as_str)
                .and_then(|_| yaml_span(text, &[Key("chapters"), Item(i), Key("on"), Value]));
            let mut scenes = BTreeMap::new();
            if let Some(values) = item.get("scenes").and_then(yaml_serde::Value::as_sequence) {
                for (j, value) in values.iter().enumerate() {
                    let Some(value) = value.as_str() else {
                        continue;
                    };
                    let Some(span) = yaml_span(
                        text,
                        &[Key("chapters"), Item(i), Key("scenes"), Item(j), Value],
                    ) else {
                        continue;
                    };
                    scenes.entry(value.to_string()).or_insert(span);
                }
            }
            ChapterOrigin {
                file: file.clone(),
                on,
                scenes,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::chapter_origins;
    use crate::deps::DependencySink;

    #[test]
    fn chapter_origins_anchor_flow_style_values() {
        let text = "defaultProfile: core\nprofiles: {core: {plugins: {}}}\nchapters: [{on: open, scenes: [first, second]}]\n";
        let value: yaml_serde::Value = yaml_serde::from_str(text).unwrap();
        let origins = chapter_origins(
            text,
            value.get("chapters"),
            Path::new("lute.project.yaml"),
            DependencySink::none(),
        );
        assert_eq!(origins.len(), 1);
        let on = origins[0].on.expect("flow `on` span");
        assert_eq!(&text[on.byte_start..on.byte_end], "open");
        assert_eq!(
            &text[origins[0].scenes["first"].byte_start..origins[0].scenes["first"].byte_end],
            "first"
        );
        assert_eq!(
            &text[origins[0].scenes["second"].byte_start..origins[0].scenes["second"].byte_end],
            "second"
        );
    }
}
