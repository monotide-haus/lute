//! The `luteVersion` and `bindingsVersion` stamps raised to the toolchain's line.

use std::path::Path;

use super::cel_slots::frontmatter_range;
use super::edits::{Rewrite, apply_edits};
use super::yaml_spans::{
    flow_map_keys, yaml_key_is, yaml_key_value, yaml_scalar_span, yaml_value_end,
};

/// 0.41.1 §3.2: raise an existing language stamp older than the toolchain's
/// [`lute_check::LUTE_LANG_VERSION`] to it — `defaults.luteVersion` in a
/// `lute.project.yaml`, a `.lute` document's top-level frontmatter
/// `luteVersion`. Only the scalar's text is spliced (quotes, comments and
/// layout survive); a missing stamp is never added, and a current, newer or
/// non-`MAJOR.MINOR.PATCH` stamp is left alone, so a second run changes
/// nothing.
pub(crate) fn rewrite_lute_version(text: &str, file: &Path) -> Rewrite {
    let span = if file
        .file_name()
        .is_some_and(|name| name == "lute.project.yaml")
    {
        manifest_stamp_span(text)
    } else if file.extension().is_some_and(|ext| ext == "lute") {
        frontmatter_range(text).and_then(|(start, end)| {
            let (s, e) = top_level_scalar_span(&text[start..end], "luteVersion")?;
            Some((start + s, start + e))
        })
    } else {
        None
    };
    let current = lute_check::LUTE_LANG_VERSION;
    let older = |stamp: &str| {
        matches!(
            (lute_check::check::version_triple(stamp), lute_check::check::version_triple(current)),
            (Some(s), Some(c)) if s < c
        )
    };
    let edits = span
        .filter(|&(s, e)| older(&text[s..e]))
        .map(|(s, e)| (s, e, current.to_string()))
        .into_iter()
        .collect();
    apply_edits(text, edits)
}

/// Whether `lute fix` raises the `bindingsVersion` of `file` (text `text`):
/// the stale-value warning names `lute fix` only then.
pub(crate) fn fixes_bindings_version(text: &str, file: &Path) -> bool {
    rewrite_bindings_version(text, file).changed > 0
}

/// 0.47.0 §4.2: raise the `bindingsVersion` of a `player.bindings.yaml` that
/// is an older `MAJOR.MINOR` than the toolchain line to that line. Only the
/// scalar's text is spliced (quotes, comments and layout survive); a current,
/// newer or non-`MAJOR.MINOR` value is left alone, so a second run changes
/// nothing.
pub(crate) fn rewrite_bindings_version(text: &str, file: &Path) -> Rewrite {
    let line = crate::bindings::toolchain_line();
    let span = file
        .file_name()
        .is_some_and(|name| name == "player.bindings.yaml")
        .then(|| top_level_scalar_span(text, "bindingsVersion"))
        .flatten();
    let older = |value: &str| {
        matches!(
            (crate::bindings::bindings_line(value), crate::bindings::bindings_line(&line)),
            (Some(v), Some(l)) if v < l
        )
    };
    let edits = span
        .filter(|&(s, e)| older(&text[s..e]))
        .map(|(s, e)| (s, e, line.clone()))
        .into_iter()
        .collect();
    apply_edits(text, edits)
}

/// The byte span of the scalar text of the top-level `key:` in a YAML
/// mapping written in block style (quotes excluded).
fn top_level_scalar_span(yaml: &str, key: &str) -> Option<(usize, usize)> {
    let mut offset = 0;
    for line in yaml.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        if let Some((0, end, value)) = yaml_key_value(body)
            && yaml_key_is(&body[..end], key)
        {
            let (s, e) = yaml_scalar_span(body, value)?;
            return Some((offset + s, offset + e));
        }
        offset += line.len();
    }
    None
}

/// The byte span of the scalar text of `defaults.luteVersion` in a project
/// manifest — a block mapping under the top-level `defaults:` key, or a flow
/// mapping `defaults: { luteVersion: … }` (quotes excluded).
fn manifest_stamp_span(text: &str) -> Option<(usize, usize)> {
    let lines: Vec<(usize, &str)> = text
        .split_inclusive('\n')
        .scan(0, |offset, line| {
            let at = *offset;
            *offset += line.len();
            Some((at, line.strip_suffix('\n').unwrap_or(line)))
        })
        .collect();
    let (i, (line_at, body, value)) =
        lines
            .iter()
            .enumerate()
            .find_map(|(i, &(at, body))| match yaml_key_value(body) {
                Some((0, end, value)) if yaml_key_is(&body[..end], "defaults") => {
                    Some((i, (at, body, value)))
                }
                _ => None,
            })?;
    if body[value..].starts_with('{') {
        let (at, key) = flow_map_keys(text, line_at + value)
            .into_iter()
            .find(|(_, key)| *key == "luteVersion")?;
        let b = text.as_bytes();
        let mut v = at + key.len();
        // A quoted key's closing quote, then the `:` and its spaces.
        while v < b.len() && matches!(b[v], b'"' | b'\'' | b' ' | b'\t') {
            v += 1;
        }
        if b.get(v) != Some(&b':') {
            return None;
        }
        v += 1;
        while v < b.len() && matches!(b[v], b' ' | b'\t') {
            v += 1;
        }
        return match b.get(v) {
            Some(&q @ (b'"' | b'\'')) => {
                let close = text[v + 1..].find(q as char)? + v + 1;
                Some((v + 1, close))
            }
            _ => {
                let mut e = v;
                while e < b.len()
                    && !matches!(b[e], b',' | b'}' | b'#' | b'\n' | b'\r' | b' ' | b'\t')
                {
                    e += 1;
                }
                (e > v).then_some((v, e))
            }
        };
    }
    if yaml_value_end(body, value) != value {
        return None;
    }
    let mut child_indent = None;
    for &(offset, body) in &lines[i + 1..] {
        let trimmed = body.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = body.len() - trimmed.len();
        if indent == 0 {
            break;
        }
        if *child_indent.get_or_insert(indent) != indent {
            continue;
        }
        if let Some((start, end, value)) = yaml_key_value(body)
            && start == indent
            && yaml_key_is(&body[start..end], "luteVersion")
        {
            let (s, e) = yaml_scalar_span(body, value)?;
            return Some((offset + s, offset + e));
        }
    }
    None
}
