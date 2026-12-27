//! The CEL slots, frontmatter and `only=` attributes of a `.lute` document.

use super::cel::rewrite_cel_with_quote;
use super::edits::{Rewrite, apply_edits};
use super::yaml_cel::rewrite_yaml_cel;

/// Rewrite every parsed CEL-bearing AST slot, applying replacements in reverse
/// byte order so comments and bytes outside a call remain untouched.
pub(crate) fn rewrite_lute_cel(text: &str) -> Rewrite {
    let (doc, _) = lute_syntax::parse(text);
    let mut slots = Vec::new();
    lute_syntax::walk::for_each_cel_slot(&doc, &mut |slot| {
        let start = slot.span.byte_start;
        let end = slot.span.byte_end;
        if end <= text.len() && start <= end && text.get(start..end) == Some(slot.raw.as_str()) {
            slots.push((start, end, slot.raw.clone()));
        }
    });
    let mut edits = Vec::new();
    for (start, end, raw) in slots {
        let quote = match (
            text.as_bytes().get(start.wrapping_sub(1)),
            text.as_bytes().get(end),
        ) {
            (Some(&b'\''), Some(&b'\'')) => '"',
            (Some(&b'"'), Some(&b'"')) => '\'',
            _ => '"',
        };
        let rewritten = rewrite_cel_with_quote(&raw, quote);
        if rewritten.text != raw {
            edits.push((start, end, rewritten.text));
        }
    }
    let mut result = apply_edits(text, edits);
    if let Some((start, end)) = frontmatter_range(&result.text) {
        let old = result.text[start..end].to_string();
        let fm = rewrite_yaml_cel(&old);
        if fm.text != old {
            result.text = format!(
                "{}{}{}",
                &result.text[..start],
                fm.text,
                &result.text[end..]
            );
            result.changed += fm.changed;
        }
    }
    rewrite_lute_attribute(result)
}

fn rewrite_lute_attribute(mut result: Rewrite) -> Rewrite {
    let mut text = result.text;
    let mut offset = 0;
    while let Some(rel) = text[offset..].find(" only=") {
        let start = offset + rel + 6;
        let Some(q) = text.as_bytes().get(start).copied() else {
            break;
        };
        if q != b'\'' && q != b'"' {
            offset = start;
            continue;
        }
        let end = match text[start + 1..].find(q as char) {
            Some(i) => start + 1 + i,
            None => break,
        };
        let raw = text[start + 1..end].to_string();
        let rewritten = rewrite_cel_with_quote(&raw, if q == b'"' { '\'' } else { '"' });
        if rewritten.text != raw {
            let replacement = rewritten.text;
            text.replace_range(start + 1..end, &replacement);
            offset = start + 1 + replacement.len();
            result.changed += 1;
        } else {
            offset = end + 1;
        }
    }
    result.text = text;
    result
}

pub(crate) fn frontmatter_range(text: &str) -> Option<(usize, usize)> {
    if !text.starts_with("---") {
        return None;
    }
    let first_end = text.find('\n')? + 1;
    let close_rel = text[first_end..].find("\n---")?;
    Some((first_end, first_end + close_rel + 4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_quote_is_safe() {
        let t = "<entry id=\"x\" when=\"holds(rel(a, b))\">\n</entry>\n";
        assert_eq!(
            rewrite_lute_cel(t).text,
            "<entry id=\"x\" when=\"holds('rel', ['a', 'b'])\">\n</entry>\n"
        );
    }

    #[test]
    fn rewrites_inline_yaml_raised_when_and_beat_only_attributes() {
        let yaml = r#"occasions:
  talk: { raisedWhen: "holds(fell(occasion.target))" }
"#;
        assert!(
            rewrite_yaml_cel(yaml)
                .text
                .contains(r#"raisedWhen: "holds('fell', [occasion.target])""#)
        );
        let lute = r#"<beat id="x" only="holds(fell(occasion.target))">
</beat>
"#;
        assert!(
            rewrite_lute_cel(lute)
                .text
                .contains(r#"only="holds('fell', [occasion.target])""#)
        );
    }
}
