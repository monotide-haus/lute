//! Line scans of a frontmatter: where a key, a list member or a `state:` path is written.

use lute_core_span::Span;
use lute_syntax::ast::Meta;

use crate::meta::meta_key_span;
#[cfg(doc)]
use crate::rel_schema::check_member_dups;

/// Byte offset (in `yaml`) of the `<id>:` key of `id`'s entry under the
/// top-level `cast:` map of a schema or a plugin cast export — a line scan,
/// never a YAML re-parse; `None` when the shape is not recognized.
pub fn cast_entry_offset(yaml: &str, id: &str) -> Option<usize> {
    map_entry_offset(yaml, "cast", id)
}

/// Byte offset (in `yaml`) of the `<id>:` key of `id`'s entry under the
/// top-level `<top>:` map (`cast`, `occasions`) — a line scan, never a
/// YAML re-parse; `None` when the shape is not recognized.
pub fn map_entry_offset(yaml: &str, top: &str, id: &str) -> Option<usize> {
    let header = format!("{top}:");
    // `Some(indent of the entry keys)` inside `<top>:`, once the first
    // entry is seen; `Some(None)` right after the `<top>:` line.
    let mut in_map: Option<Option<usize>> = None;
    let mut off = 0;
    for line in yaml.split_inclusive('\n') {
        let at = off;
        off += line.len();
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        if indent == 0 {
            in_map = trimmed.starts_with(&header).then_some(None);
            continue;
        }
        let Some(entry_indent) = in_map else {
            continue;
        };
        let want = entry_indent.unwrap_or(indent);
        if want != indent {
            continue;
        }
        in_map = Some(Some(want));
        let key = trimmed
            .strip_prefix(['"', '\''])
            .unwrap_or(trimmed)
            .strip_prefix(id);
        if key.is_some_and(|rest| {
            rest.trim_start_matches(['"', '\''])
                .trim_start()
                .starts_with(':')
        }) {
            return Some(at + indent);
        }
    }
    None
}

/// [`cast_entry_offset`] of `id` in a schema's frontmatter, as a line-less
/// `meta`-document span (like [`kind_list_spans`]').
pub(crate) fn cast_entry_span(meta: &Meta, id: &str) -> Option<Span> {
    let (base, _) = frontmatter_base(meta);
    cast_entry_offset(&meta.raw_yaml, id).map(|o| Span {
        byte_start: base + o,
        byte_end: base + o + id.len(),
        line: 0,
        column: 0,
        utf16_range: (0, 0),
    })
}

/// The key at `path` inside entity kind `kind` in `meta`'s frontmatter
/// ([`crate::meta::meta_path_span`]: the deepest key of the path written).
pub(crate) fn kind_key_span(meta: &Meta, kind: &str, path: &[&str]) -> Option<Span> {
    let mut full = vec!["entities", kind];
    full.extend_from_slice(path);
    Some(crate::meta::meta_path_span(meta, &full))
}

/// dsl 0.26 §2.1: where the `state:` declaration of `path` sits in `meta` —
/// a flat `run.x:` key as written, a nested `run: { x: … }` at its last
/// segment's key.
pub fn state_key_span(meta: &Meta, path: &str) -> Span {
    STATE_KEY_SPANS.with(|n| n.set(n.get() + 1));
    let needle = if meta.raw_yaml.contains(path) {
        path
    } else {
        path.rsplit('.').next().unwrap_or(path)
    };
    meta_key_span(meta, needle)
}

thread_local! {
    /// How many times this thread ran [`state_key_span`], an O(file) scan.
    static STATE_KEY_SPANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times this thread has located a state path in its frontmatter
/// ([`state_key_span`]): a test bounds the work a check does with it.
#[doc(hidden)]
pub fn state_key_span_count() -> usize {
    STATE_KEY_SPANS.with(std::cell::Cell::get)
}

/// `span` (a [`meta_key_span`]-style, line-less document offset inside
/// `meta`'s frontmatter) with its 1-based line and character column filled in.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a position within one source text: `Span` positions are `u32`, and a text over 4 GiB wraps, as before"
)]
pub(crate) fn meta_position(meta: &Meta, span: Span) -> Span {
    let (base, first_line) = frontmatter_base(meta);
    let mut off = span
        .byte_start
        .saturating_sub(base)
        .min(meta.raw_yaml.len());
    while !meta.raw_yaml.is_char_boundary(off) {
        off -= 1;
    }
    let before = &meta.raw_yaml[..off];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    Span {
        line: (first_line + before.matches('\n').count()) as u32,
        column: before[line_start..].chars().count() as u32 + 1,
        ..span
    }
}

/// Where `meta.raw_yaml` starts in the document (byte offset) and its first
/// line number — [`meta_key_span`]'s envelope rule.
pub(crate) fn frontmatter_base(meta: &Meta) -> (usize, usize) {
    let enveloped = meta.span.byte_end.saturating_sub(meta.span.byte_start) != meta.raw_yaml.len();
    let base = meta.span.byte_start + if enveloped { 4 } else { 0 };
    (base, crate::meta::raw_yaml_first_line(meta, enveloped))
}

/// The members of the list declared under the key starting at `key_off` in
/// `raw` (a YAML frontmatter), as `(offset, member)` pairs in written order:
/// a flow `[a, b]` or block `- a` list directly under the key, or the
/// `members:` list of a `{ members: … }` / block-mapping long form. A line
/// scan, never a YAML re-parse; an unrecognized shape yields nothing.
pub(crate) fn member_list_offsets(raw: &str, key_off: usize) -> Vec<(usize, String)> {
    list_offsets_under(raw, key_off, "members:", true)
}

/// [`member_list_offsets`] for the list under `sub` (`members:` / `add:`)
/// inside the key at `key_off`; `direct` also reads a list written right
/// under the key when `sub` is absent.
fn list_offsets_under(raw: &str, key_off: usize, sub: &str, direct: bool) -> Vec<(usize, String)> {
    let Some((colon, end)) = value_region(raw, key_off) else {
        return Vec::new();
    };
    // Long form: the list is the value of the `sub` key inside it.
    let start = match find_sub_key(&raw[colon..end], sub) {
        Some(m) => colon + m,
        None if direct => colon,
        None => return Vec::new(),
    };
    list_items(raw, start, end)
}

/// The value of the YAML key starting at `key_off` in `raw`: from just past
/// its `:` to the end of the last line indented deeper than the key (blank
/// lines included). `None` when `key_off` is not inside `raw` or no `:`
/// follows.
fn value_region(raw: &str, key_off: usize) -> Option<(usize, usize)> {
    let line_start = raw.get(..key_off)?.rfind('\n').map_or(0, |i| i + 1);
    let key_indent = key_off - line_start;
    let colon = key_off + raw[key_off..].find(':')? + 1;
    let mut end = raw[colon..].find('\n').map_or(raw.len(), |i| colon + i);
    while end < raw.len() {
        let next = end + 1;
        let line_end = raw[next..].find('\n').map_or(raw.len(), |i| next + i);
        let line = &raw[next..line_end];
        let trimmed = line.trim_start();
        if !trimmed.is_empty() && line.len() - trimmed.len() <= key_indent {
            break;
        }
        end = line_end;
    }
    Some((colon, end))
}

/// Offset (in `region`) just past a `sub` key (`members:`), outside comments.
fn find_sub_key(region: &str, sub: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = region[from..].find(sub) {
        let at = from + i;
        let before = region[..at].chars().next_back();
        let line = &region[region[..at].rfind('\n').map_or(0, |n| n + 1)..at];
        if !line.contains('#') && before.is_none_or(|c| !c.is_alphanumeric() && c != '_') {
            return Some(at + sub.len());
        }
        from = at + 1;
    }
    None
}

/// dsl 0.26.0 §2.2 (prerelease N4): each item of entity kind `kind`'s
/// `members:` (`sub = "members:"`) or `add:` (`sub = "add:"`) list in `meta`,
/// as it is written, with its span — `meta`-document offsets, line-less,
/// like [`check_member_dups`]'s. Empty for a shape the line scan does not
/// recognize.
pub fn kind_list_spans(meta: &Meta, kind: &str, sub: &str) -> Vec<(String, Span)> {
    let key = meta_key_span(meta, kind);
    let (base, _) = frontmatter_base(meta);
    list_offsets_under(
        &meta.raw_yaml,
        key.byte_start.saturating_sub(base),
        sub,
        sub == "members:",
    )
    .into_iter()
    .map(|(o, m)| {
        let span = Span {
            byte_start: base + o,
            byte_end: base + o + m.len(),
            line: 0,
            column: 0,
            utf16_range: (0, 0),
        };
        (m, span)
    })
    .collect()
}

/// Where each of `members` (kind `kind`'s `add:` list as parsed) is written
/// in `meta`, index-aligned: the k-th listing of an id takes the k-th place
/// the line scan found it ([`kind_list_spans`]); `None` when it found fewer.
pub(crate) fn add_member_spans(meta: &Meta, kind: &str, members: &[String]) -> Vec<Option<Span>> {
    let written = kind_list_spans(meta, kind, "add:");
    // Each id's places, in written order; a listing takes the first left.
    let mut places: std::collections::HashMap<&str, std::collections::VecDeque<Span>> =
        std::collections::HashMap::new();
    for (w, span) in &written {
        places.entry(w.as_str()).or_default().push_back(*span);
    }
    members
        .iter()
        .map(|m| places.get_mut(m.as_str())?.pop_front())
        .collect()
}

/// The items of the flow or block list starting at `start` (just past its
/// key's `:`), bounded by `end`.
fn list_items(raw: &str, start: usize, end: usize) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<(usize, String)>, at: usize, tok: &str| {
        let lead = tok.len() - tok.trim_start().len();
        let t = tok.trim();
        let q = usize::from(t.starts_with(['"', '\'']));
        let bare = t.trim_matches(['"', '\'']);
        if !bare.is_empty() {
            out.push((at + lead + q, bare.to_string()));
        }
    };
    let text = &raw[start..end];
    let body = text.trim_start();
    if body.starts_with('[') {
        let open = start + (text.len() - body.len()) + 1;
        let mut i = open;
        let mut tok_start = open;
        let bytes = raw.as_bytes();
        while i < end {
            match bytes[i] {
                b'#' if i == 0 || bytes[i - 1].is_ascii_whitespace() => {
                    while i < end && bytes[i] != b'\n' {
                        i += 1;
                    }
                    tok_start = i;
                    continue;
                }
                b',' | b']' => {
                    push(&mut out, tok_start, &raw[tok_start..i]);
                    if bytes[i] == b']' {
                        break;
                    }
                    tok_start = i + 1;
                }
                _ => {}
            }
            i += 1;
        }
        return out;
    }
    // Block list: the run of `- item` lines (blank and comment lines skipped)
    // right under the key; the next other line ends it.
    let mut off = start;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(item) = trimmed.strip_prefix("- ") {
            let item_at = off + (line.len() - trimmed.len()) + 2;
            let item = item.split(" #").next().unwrap_or(item).trim_end();
            push(&mut out, item_at, item);
        } else if off != start && !trimmed.is_empty() && !trimmed.starts_with('#') {
            break;
        }
        off += line.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The k-th listing of an id takes the k-th place it is written at; a
    /// listing the line scan did not find has none.
    #[test]
    fn add_member_spans_pairs_repeated_ids_in_written_order() {
        let raw = "entities:\n  npc: { add: [a, b, a] }\n";
        let meta = Meta {
            raw_yaml: raw.to_string(),
            span: Span {
                byte_start: 0,
                byte_end: raw.len(),
                line: 1,
                column: 1,
                utf16_range: (0, 0),
            },
        };
        let members = ["a", "a", "b", "a", "c"].map(String::from);
        let starts: Vec<Option<usize>> = add_member_spans(&meta, "npc", &members)
            .into_iter()
            .map(|s| s.map(|s| s.byte_start))
            .collect();
        let at = |needle: &str, nth: usize| raw.match_indices(needle).nth(nth).map(|(i, _)| i);
        assert_eq!(
            starts,
            [
                at("a,", 0),
                at(" a]", 0).map(|i| i + 1),
                at("b", 0),
                None,
                None
            ]
        );
    }
}
