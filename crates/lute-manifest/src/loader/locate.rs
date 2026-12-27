//! Where in a plugin YAML file a fault is written.

use super::At;

/// Byte offset of the mapping key at `path` in YAML `text`.
pub(crate) fn key_offset(text: &str, path: &[&str]) -> Option<usize> {
    crate::yaml_text::key_span(text, path).map(|r| r.start)
}

/// (line, column) of the mapping key at `path` in YAML `text`.
pub(crate) fn key_at(text: &str, path: &[&str]) -> At {
    key_offset(text, path).map(|o| crate::yaml_text::line_col(text, o))
}

/// Byte offset of the value `value` of the `n`th (0-based) `field:` key
/// holding it in `text` — a list entry `- name: use` or a flow entry
/// `{ name: use, … }`, quoted or not.
pub(crate) fn field_value_at(text: &str, field: &str, value: &str, n: usize) -> Option<usize> {
    let key = format!("{field}:");
    let mut from = 0;
    let mut seen = 0;
    while let Some(i) = text[from..].find(&key) {
        let at = from + i;
        from = at + key.len();
        if text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            continue;
        }
        let rest = &text[from..];
        let pad = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let v = &rest[pad..];
        let quote = v.chars().next().filter(|c| *c == '"' || *c == '\'');
        let body = if quote.is_some() { &v[1..] } else { v };
        let Some(after) = body.strip_prefix(value) else {
            continue;
        };
        let closed = match quote {
            Some(q) => after.starts_with(q),
            None => {
                after.is_empty() || after.starts_with([',', '}', ']', ' ', '\t', '\r', '\n', '#'])
            }
        };
        if closed {
            if seen == n {
                return Some(from + pad + usize::from(quote.is_some()));
            }
            seen += 1;
        }
    }
    None
}

/// `(line, column)` (1-based) of what an effect error names — its first
/// backticked token after the directive's name, e.g. `holding(@itm)` —
/// inside directive `directive`'s entry of `text`; `None` when not found.
pub(crate) fn effect_error_line(
    text: &str,
    directive: &str,
    message: &str,
) -> Option<(usize, usize)> {
    let entry = text.split_inclusive('\n').scan(0usize, |off, line| {
        let at = *off;
        *off += line.len();
        Some((at, line))
    });
    let from = entry
        .filter(|(_, l)| {
            let t = l.trim_start().trim_start_matches("- ").trim_start();
            t.strip_prefix("name:")
                .is_some_and(|r| r.trim().trim_matches(['"', '\'']) == directive)
        })
        .map(|(at, _)| at)
        .next()?;
    // Skip the leading `directive `::give` effects.asserts:` tokens.
    let detail = message.split_once(": ").map_or(message, |(_, d)| d);
    let needle = detail.split('`').nth(1).filter(|n| !n.is_empty())?;
    let at = from + text[from..].find(needle)?;
    Some(crate::yaml_text::line_col(text, at))
}

/// `(line, column)` (1-based) of what a reward effect error names — the
/// effect, its second backticked token after `reward kind `K``, e.g.
/// `met(@rarity)` — inside kind `kind`'s entry of `text`; the kind's key
/// when the effect is not found; `None` when neither is.
pub(crate) fn reward_effect_line(text: &str, kind: &str, message: &str) -> Option<(usize, usize)> {
    let from = key_offset(text, &["rewardKinds", kind])?;
    let at = message
        .split('`')
        .nth(3)
        .filter(|n| !n.is_empty())
        .and_then(|needle| text[from..].find(needle))
        .map_or(from, |i| from + i);
    Some(crate::yaml_text::line_col(text, at))
}
