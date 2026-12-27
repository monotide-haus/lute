//! Reading `plugin.yaml`.

use std::path::Path;

use crate::schema::PluginManifest;

use super::data_error::data_error;
use super::locate::key_at;
use super::{At, LoadError};

/// The keys `plugin.yaml` takes (plugin §5).
const MANIFEST_KEYS: &[&str] = &["id", "version", "kind", "depends", "exports", "options"];

/// Read `plugin.yaml` at `path`: every key it holds is one it takes, its
/// `kind:` is `capability`, and each `depends:`/`options:` entry holds only
/// its own keys. Returns the manifest and its text; a failure carries the
/// manifest id when the file names one.
pub(crate) fn read_manifest(
    path: &Path,
    sink: &crate::deps::DependencySink,
) -> Result<(PluginManifest, String), (Option<String>, Vec<LoadError>)> {
    use yaml_serde::Value;
    let file = path.display().to_string();
    let fail = |at: At, msg: String| {
        vec![LoadError::Manifest {
            file: file.clone(),
            at,
            msg,
        }]
    };
    let text = sink.read_to_string(path).map_err(|e| {
        (
            None,
            fail(None, format!("`plugin.yaml` could not be read: {e}")),
        )
    })?;
    let doc: Value = yaml_serde::from_str(&text).map_err(|e| {
        let fault = crate::yaml_text::yaml_fault(&text, &e);
        let at = crate::yaml_text::line_col(&text, fault.offset);
        (None, fail(Some(at), fault.message))
    })?;
    let shape = "`plugin.yaml` declares `id: <plugin id>`, `version: <version>`, \
                 `kind: capability` and `exports: { <kind>: <path> }`";
    let Some(map) = doc.as_mapping() else {
        return Err((None, fail(None, shape.to_string())));
    };
    let id = map.get("id").and_then(Value::as_str).map(str::to_string);
    let shown = |v: &Value| {
        yaml_serde::to_string(v)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let mut errs = Vec::new();
    let mut key_error = |at: At, msg: String| {
        errs.push(LoadError::Key {
            file: file.clone(),
            at,
            msg,
        });
    };
    for k in map.keys() {
        let key = shown(k);
        if !MANIFEST_KEYS.contains(&key.as_str()) {
            key_error(
                key_at(&text, &[&key]),
                format!(
                    "`plugin.yaml` has no key `{key}`{} (its keys: {})",
                    crate::suggest::did_you_mean(&key, MANIFEST_KEYS.iter().copied()),
                    MANIFEST_KEYS.join(", ")
                ),
            );
        }
    }
    if let Some(kind) = map.get("kind").filter(|k| k.as_str() != Some("capability")) {
        key_error(
            key_at(&text, &["kind"]),
            format!(
                "`kind: {}` is not a plugin kind — a plugin package declares `kind: capability`",
                shown(kind)
            ),
        );
    }
    for (list, keys, entry) in [
        (
            "depends",
            &["id", "range"][..],
            "`{ id: <plugin id>, range: <version range> }`",
        ),
        (
            "options",
            &["name", "type", "default"][..],
            "`{ name: <option>, type: <type>, default: <value> }`",
        ),
    ] {
        let items = map.get(list).and_then(Value::as_sequence);
        for item in items.into_iter().flatten().filter_map(Value::as_mapping) {
            for k in item.keys() {
                let key = shown(k);
                if !keys.contains(&key.as_str()) {
                    key_error(
                        key_at(&text, &[list, &key]),
                        format!(
                            "a `{list}:` entry has no key `{key}`{} — an entry is {entry}",
                            crate::suggest::did_you_mean(&key, keys.iter().copied())
                        ),
                    );
                }
            }
        }
    }
    if !errs.is_empty() {
        return Err((id, errs));
    }
    for (key, example) in [
        ("id", "id: <plugin id>"),
        ("version", "version: 0.1.0"),
        ("kind", "kind: capability"),
        ("exports", "exports: { directives: directives/ }"),
    ] {
        if map.get(key).is_none() {
            errs.extend(fail(
                None,
                format!("`plugin.yaml` names no `{key}:` — add `{example}`"),
            ));
        }
    }
    if !errs.is_empty() {
        return Err((id, errs));
    }
    // 0.41.0 §3.2: an option typed `number` is this manifest's own error,
    // and a package whose `plugin.yaml` fails does not load.
    let numbers = crate::types::number_type_sites(&doc);
    if !numbers.is_empty() {
        let errs = numbers
            .iter()
            .map(|site| LoadError::TypeNumber {
                file: file.clone(),
                at: site
                    .range_in(&text)
                    .map(|r| crate::yaml_text::line_col(&text, r.start)),
                msg: crate::types::number_type_message(site.default.as_slice()),
                entry: None,
            })
            .collect();
        return Err((id, errs));
    }
    match yaml_serde::from_str::<PluginManifest>(&text) {
        Ok(m) => Ok((m, text)),
        Err(e) => {
            let (at, msg) = data_error(&text, &e);
            Err((id, fail(at, format!("`plugin.yaml`: {msg}"))))
        }
    }
}
