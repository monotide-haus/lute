//! Byte spans of keys and values in YAML text, so a splice keeps comments and layout.

/// Whether the YAML mapping key spelled `raw` — plain, `'single'` or
/// `"double"`-quoted — is `name`.
pub(crate) fn yaml_key_is(raw: &str, name: &str) -> bool {
    match raw.as_bytes() {
        [q @ (b'"' | b'\''), .., last] if last == q => &raw[1..raw.len() - 1] == name,
        _ => raw == name,
    }
}

/// The text of the plain or quoted YAML scalar starting at byte `start` of
/// `line` (quotes excluded); `None` for a collection, block scalar, anchor,
/// alias, tag, empty or unterminated value.
pub(crate) fn yaml_scalar_span(line: &str, start: usize) -> Option<(usize, usize)> {
    let end = yaml_value_end(line, start);
    let raw = line.get(start..end)?.trim_end();
    match raw.as_bytes() {
        [q @ (b'"' | b'\''), .., last] if last == q => Some((start + 1, start + raw.len() - 1)),
        []
        | [
            b'"' | b'\'' | b'{' | b'[' | b'|' | b'>' | b'&' | b'*' | b'!',
            ..,
        ] => None,
        _ => Some((start, start + raw.len())),
    }
}

/// The first-level keys of the YAML flow mapping opening at byte `open` of
/// `text` (`{ a: [x], "b": { c: y } }` → `a`, `b`), each with its unquoted
/// byte offset. Nested mappings and sequences, quoted scalars and comments
/// are skipped, so a nested value is never taken for a key.
pub(crate) fn flow_map_keys(text: &str, open: usize) -> Vec<(usize, &str)> {
    let b = text.as_bytes();
    let mut keys = Vec::new();
    let mut depth = 0usize;
    let mut expect_key = false;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            q @ (b'"' | b'\'') => {
                let start = i + 1;
                i = start;
                while i < b.len() && b[i] != q {
                    i += if q == b'"' && b[i] == b'\\' { 2 } else { 1 };
                }
                if expect_key && depth == 1 {
                    keys.push((start, &text[start..i.min(b.len())]));
                    expect_key = false;
                }
            }
            b'#' if b[i - 1].is_ascii_whitespace() => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            c @ (b'{' | b'[') => {
                depth += 1;
                expect_key = depth == 1 && c == b'{';
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            b',' if depth == 1 => expect_key = true,
            c if c.is_ascii_whitespace() => {}
            _ if expect_key && depth == 1 => {
                let start = i;
                while i < b.len()
                    && !matches!(b[i], b':' | b',' | b'}')
                    && !b[i].is_ascii_whitespace()
                {
                    i += 1;
                }
                keys.push((start, &text[start..i]));
                expect_key = false;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    keys
}

/// The byte length of the balanced `{…}` / `[…]` opening `text`.
pub(crate) fn balanced_end(text: &str) -> usize {
    let mut depth = 0usize;
    let mut quote = None;
    for (i, b) in text.bytes().enumerate() {
        match (quote, b) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'{' | b'[') => depth += 1,
            (None, b'}' | b']') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

pub(crate) fn yaml_key_value(line: &str) -> Option<(usize, usize, usize)> {
    let mut quote = None;
    for (i, b) in line.bytes().enumerate() {
        match (quote, b) {
            (None, b'\'' | b'"') => quote = Some(b),
            (Some(q), b) if b == q => quote = None,
            (None, b':') => {
                let key_start = line[..i].rfind([' ', '\t']).map_or(0, |x| x + 1);
                let key = line[key_start..i].trim();
                let start = i + 1 + line[i + 1..].len() - line[i + 1..].trim_start().len();
                return (!key.is_empty()).then_some((key_start, key_start + key.len(), start));
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn yaml_value_end(line: &str, start: usize) -> usize {
    let bytes = line.as_bytes();
    if start >= bytes.len() {
        return start;
    }
    let quote = matches!(bytes[start], b'\'' | b'"').then_some(bytes[start]);
    if let Some(q) = quote {
        let mut i = start + 1;
        while i < bytes.len() {
            if bytes[i] == b'\\' && q == b'"' {
                i += 2;
            } else if bytes[i] == q {
                return i + 1;
            } else {
                i += 1;
            }
        }
        return bytes.len();
    }
    let mut quote = None;
    for i in start..bytes.len() {
        match (quote, bytes[i]) {
            (None, b'\'' | b'"') => quote = Some(bytes[i]),
            (Some(q), b) if b == q => quote = None,
            (None, b'#') if i == start || bytes[i - 1].is_ascii_whitespace() => return i,
            _ => {}
        }
    }
    bytes.len()
}
