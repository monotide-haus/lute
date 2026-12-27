//! The 0.42 `volume` member rename and which files get it.

use std::path::{Path, PathBuf};

use super::cel::is_ident_continue;
use super::cel_slots::frontmatter_range;
use super::edits::{Rewrite, apply_edits};
use super::yaml_spans::{balanced_end, flow_map_keys, yaml_key_is, yaml_key_value, yaml_value_end};

/// 0.42.0 §3.3: the documented `volume` scale before 0.42, in order — the
/// only folded `volume` domain `lute fix` migrates.
const OLD_VOLUME: [&str; 5] = ["silent", "down", "normal", "up", "full"];

/// The 0.42 member for an old relative-sounding `volume` member.
fn new_volume_member(old: &str) -> Option<&'static str> {
    match old {
        "down" => Some("quiet"),
        "up" => Some("loud"),
        _ => None,
    }
}

pub(crate) fn is_old_volume(members: Vec<String>) -> bool {
    members.iter().map(String::as_str).eq(OLD_VOLUME)
}

/// The nearest directory at or above `file` holding a `lute.project.yaml`.
pub(crate) fn project_root(file: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(file).ok()?;
    absolute
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("lute.project.yaml").is_file())
        .map(Path::to_path_buf)
}

/// Whether `model` folds exactly [`OLD_VOLUME`] wherever a document sees a
/// `volume` domain (and at least one does). Documents that disagree make the
/// project ineligible: its declarations are not the old scale alone.
pub(crate) fn has_old_volume(model: &lute_model::ProjectModel) -> bool {
    let mut seen = false;
    for document in model.documents() {
        if let Some(domain) = document.folded.domains.get("volume") {
            if !domain.members.iter().map(String::as_str).eq(OLD_VOLUME) {
                return false;
            }
            seen = true;
        }
    }
    seen
}

/// A `.lute` document's own frontmatter `enums: volume:` members.
pub(crate) fn frontmatter_volume(text: &str) -> Option<Vec<String>> {
    let (start, end) = frontmatter_range(text)?;
    let yaml = text[start..end]
        .strip_suffix("\n---")
        .unwrap_or(&text[start..end]);
    let value: yaml_serde::Value = yaml_serde::from_str(yaml).ok()?;
    let volume = value.get("enums")?.get("volume")?;
    let members = volume.get("members").unwrap_or(volume);
    members
        .as_sequence()?
        .iter()
        .map(|m| m.as_str().map(str::to_string))
        .collect()
}

/// 0.42.0 §3.3: in a file whose project folds the old scale, rename `down`
/// → `quiet` and `up` → `loud` where they are `volume` members — the
/// `volume:` entry of a top-level `enums:` (a YAML file's, or a document's
/// frontmatter), the keys of a bindings file's top-level `volumes:`, and a
/// directive's `volume=` value. Spans are spliced in place; each renamed
/// token is one fix.
pub(crate) fn rewrite_volume(text: &str, yaml: bool) -> Rewrite {
    if yaml {
        return apply_edits(text, volume_yaml_edits(text, 0));
    }
    let mut edits = Vec::new();
    let body_from = match frontmatter_range(text) {
        Some((start, end)) => {
            edits.extend(volume_yaml_edits(&text[start..end], start));
            end
        }
        None => 0,
    };
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if offset >= body_from && line.trim_start().starts_with("::") {
            edits.extend(volume_attr_edits(line, offset));
        }
        offset += line.len();
    }
    apply_edits(text, edits)
}

/// The `volume=<member>` attribute values of one directive line.
fn volume_attr_edits(line: &str, offset: usize) -> Vec<(usize, usize, String)> {
    let bytes = line.as_bytes();
    let mut edits = Vec::new();
    let mut from = 0;
    while let Some(rel) = line[from..].find("volume=") {
        let at = from + rel;
        from = at + "volume=".len();
        if at > 0 && (is_ident_continue(bytes[at - 1]) || bytes[at - 1] == b'-') {
            continue;
        }
        let quote = bytes
            .get(from)
            .copied()
            .filter(|c| *c == b'"' || *c == b'\'');
        let start = from + usize::from(quote.is_some());
        let mut end = start;
        while end < bytes.len() && is_ident_continue(bytes[end]) {
            end += 1;
        }
        let closes = match quote {
            Some(q) => bytes.get(end) == Some(&q),
            None => bytes
                .get(end)
                .is_none_or(|c| !is_ident_continue(*c) && *c != b'-'),
        };
        if let (true, Some(new)) = (closes, new_volume_member(&line[start..end])) {
            edits.push((offset + start, offset + end, new.to_string()));
        }
    }
    edits
}

/// The old members in a YAML text's `enums: volume:` entry and its
/// `volumes:` keys, as edits at `base` + their offset.
fn volume_yaml_edits(text: &str, base: usize) -> Vec<(usize, usize, String)> {
    let lines: Vec<(usize, &str)> = text
        .split_inclusive('\n')
        .scan(0, |offset, line| {
            let at = *offset;
            *offset += line.len();
            Some((at, line.strip_suffix('\n').unwrap_or(line)))
        })
        .collect();
    let mut edits = Vec::new();
    let mut push = |at: usize, token: &str| {
        if let Some(new) = new_volume_member(token) {
            edits.push((base + at, base + at + token.len(), new.to_string()));
        }
    };
    for (i, &(line_at, body)) in lines.iter().enumerate() {
        let Some((0, end, value)) = yaml_key_value(body) else {
            continue;
        };
        let section = &body[..end];
        let enums = yaml_key_is(section, "enums");
        if !enums && !yaml_key_is(section, "volumes") {
            continue;
        }
        // The entries of the section: (key offset, key, value region).
        let mut entries: Vec<(usize, &str, std::ops::Range<usize>)> = Vec::new();
        if body[value..].starts_with('{') {
            let close = line_at + value + balanced_end(&text[line_at + value..]);
            let keys = flow_map_keys(text, line_at + value);
            for (k, &(at, key)) in keys.iter().enumerate() {
                let next = keys.get(k + 1).map_or(close, |&(n, _)| n);
                entries.push((at, key, at + key.len()..next));
            }
        } else if yaml_value_end(body, value) == value {
            let mut child_indent = None;
            let mut j = i + 1;
            while j < lines.len() {
                let (at, child) = lines[j];
                let trimmed = child.trim_start();
                let indent = child.len() - trimmed.len();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    j += 1;
                    continue;
                }
                if indent == 0 {
                    break;
                }
                if *child_indent.get_or_insert(indent) != indent {
                    j += 1;
                    continue;
                }
                let Some((start, end, _)) = yaml_key_value(child) else {
                    j += 1;
                    continue;
                };
                let raw = &child[start..end];
                let (key, inner) = match raw.as_bytes() {
                    [q @ (b'"' | b'\''), .., last] if last == q => {
                        (&raw[1..raw.len() - 1], start + 1)
                    }
                    _ => (raw, start),
                };
                // The entry's value: the rest of its line and every deeper line.
                let mut stop = j + 1;
                while stop < lines.len() {
                    let (_, next) = lines[stop];
                    let t = next.trim_start();
                    if !t.is_empty() && !t.starts_with('#') && next.len() - t.len() <= indent {
                        break;
                    }
                    stop += 1;
                }
                let region_end = lines.get(stop).map_or(text.len(), |&(at, _)| at);
                entries.push((at + inner, key, at + end..region_end));
                j = stop;
            }
        }
        for (at, key, region) in entries {
            if enums && key == "volume" {
                for (token_at, token) in member_tokens(&text[region.clone()]) {
                    push(region.start + token_at, token);
                }
            } else if !enums {
                push(at, key);
            }
        }
    }
    edits
}

/// The member references of a `volume:` declaration's value region, outside
/// comments: a list item (`[a, b]`, `- a`), a mapping key (`labels: { a: … }`)
/// and a `default:` value. A quoted string counts when its content is one
/// identifier. Other scalars — a `description:`, say — are prose.
fn member_tokens(region: &str) -> Vec<(usize, &str)> {
    let b = region.as_bytes();
    let ident = |c: u8| is_ident_continue(c) || c == b'-';
    let blank = |c: u8| c == b' ' || c == b'\t';
    // Is the token spanning `outer` (quotes included) a member position?
    let member = |outer: std::ops::Range<usize>| {
        let mut p = outer.start;
        while p > 0 && b[p - 1].is_ascii_whitespace() {
            p -= 1;
        }
        let prev = p.checked_sub(1).map(|i| b[i]);
        let mut n = outer.end;
        while n < b.len() && blank(b[n]) {
            n += 1;
        }
        let next = b.get(n).copied();
        let ends_item = matches!(next, None | Some(b',' | b']' | b'#' | b'\n' | b'\r'));
        let dash_item = prev == Some(b'-')
            && region[..p - 1]
                .bytes()
                .rev()
                .take_while(|c| *c != b'\n')
                .all(blank);
        let default_value = prev == Some(b':') && region[..p - 1].trim_end().ends_with("default");
        next == Some(b':')
            || (ends_item && (matches!(prev, Some(b'[' | b',')) || dash_item))
            || default_value
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'#' if i == 0 || b[i - 1].is_ascii_whitespace() => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            q @ (b'"' | b'\'') => {
                let start = i + 1;
                let mut end = start;
                while end < b.len() && b[end] != q && b[end] != b'\n' {
                    end += 1;
                }
                let one = end > start && region[start..end].bytes().all(ident);
                if one && member(i..(end + 1).min(b.len())) {
                    out.push((start, &region[start..end]));
                }
                i = end + 1;
            }
            c if ident(c) => {
                let start = i;
                while i < b.len() && ident(b[i]) {
                    i += 1;
                }
                if member(start..i) {
                    out.push((start, &region[start..i]));
                }
            }
            _ => i += 1,
        }
    }
    out
}
