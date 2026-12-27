//! The CEL-valued scalars and `cel("…")` rule guards of a YAML file.

use super::cel::rewrite_cel_with_quote;
use super::edits::{Rewrite, apply_edits};
use super::yaml_spans::{yaml_key_value, yaml_value_end};

/// Rewrite CEL-valued YAML scalars without serializing the YAML document. This
/// intentionally recognizes the manifest/schema condition keys and `defs:`
/// bodies, plus Datalog `cel("…")` guards in rule strings.
pub(crate) fn rewrite_yaml_cel(text: &str) -> Rewrite {
    let mut edits = Vec::new();
    let mut in_defs_indent = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let indent = body.len() - body.trim_start().len();
        let trimmed = body.trim_start();
        if trimmed.starts_with("defs:") {
            in_defs_indent = Some(indent);
        } else if in_defs_indent.is_some_and(|base| indent <= base) && !trimmed.is_empty() {
            in_defs_indent = None;
        }
        if (trimmed.contains("present:")
            || trimmed.contains("assume:")
            || trimmed.contains("raisedWhen:"))
            && let Some(replacement) = rewrite_yaml_quoted_segments(body)
            && replacement != body
        {
            edits.push((offset, offset + body.len(), replacement));
            offset += line.len();
            continue;
        }
        if let Some((key_start, key_end, value_start)) = yaml_key_value(body) {
            let key = &body[key_start..key_end];
            let key_cel = matches!(
                key,
                "cel"
                    | "terminal"
                    | "live"
                    | "raisedWhen"
                    | "when"
                    | "condition"
                    | "test"
                    | "done"
                    | "visibleWhen"
                    | "by"
                    | "until"
                    | "start"
                    | "fail"
                    | "rearm"
                    | "spentBy"
                    | "guard"
                    | "present"
                    | "assume"
            ) || in_defs_indent.is_some_and(|base| indent > base && !key.is_empty());
            let value_end = yaml_value_end(body, value_start);
            if key_cel
                && !body[value_start..value_end].starts_with(['"', '\''])
                && let Some(replacement) = rewrite_yaml_quoted_segments(body)
                && replacement != body
            {
                edits.push((offset, offset + body.len(), replacement));
                offset += line.len();
                continue;
            }
            if value_start < value_end
                && (key_cel || body[value_start..value_end].contains("cel(\""))
                && let Some(replacement) =
                    rewrite_yaml_scalar(&body[value_start..value_end], key_cel)
                && replacement != body[value_start..value_end]
            {
                edits.push((offset + value_start, offset + value_end, replacement));
            }
        } else if trimmed.contains("cel(\"") {
            // Sequence entries such as `- 'rel(x) :- cel("run.day > 0")'`.
            if let Some(replacement) = rewrite_yaml_quoted_segments(body)
                && replacement != body
            {
                edits.push((offset, offset + body.len(), replacement));
            }
        }
        offset += line.len();
    }
    apply_edits(text, edits)
}

fn rewrite_yaml_quoted_segments(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    let mut edits = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\'' && bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let quote = bytes[i];
        let start = i;
        i += 1;
        while i < bytes.len() {
            if quote == b'"' && bytes[i] == b'\\' {
                i += 2;
            } else if bytes[i] == quote {
                let end = i + 1;
                let raw = &line[start..end];
                let decoded = if quote == b'\'' {
                    raw[1..raw.len() - 1].replace("''", "'")
                } else {
                    yaml_serde::from_str::<String>(raw).ok()?
                };
                let cel_quote = if decoded.contains("cel(\"") {
                    '\''
                } else if quote == b'\'' {
                    '"'
                } else {
                    '\''
                };
                let rewritten = if decoded.contains("cel(\"") {
                    rewrite_rule_guards(&decoded, cel_quote).unwrap_or(decoded.clone())
                } else {
                    rewrite_cel_with_quote(&decoded, cel_quote).text
                };
                if rewritten != decoded {
                    let value = if quote == b'\'' {
                        format!("'{}'", rewritten.replace('\'', "''"))
                    } else {
                        format!(
                            "\"{}\"",
                            rewritten.replace('\\', "\\\\").replace('"', "\\\"")
                        )
                    };
                    edits.push((start, end, value));
                }
                i = end;
                break;
            } else {
                i += 1;
            }
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = line.to_string();
    for (start, end, value) in edits.into_iter().rev() {
        out.replace_range(start..end, &value);
    }
    Some(out)
}

fn rewrite_yaml_scalar(raw: &str, cel_key: bool) -> Option<String> {
    let (decoded, quote) = if raw.starts_with('"') && raw.ends_with('"') {
        (yaml_serde::from_str::<String>(raw).ok()?, Some(b'"'))
    } else if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        (raw[1..raw.len() - 1].replace("''", "'"), Some(b'\''))
    } else {
        (raw.trim().to_string(), None)
    };
    let cel_quote = if cel_key {
        match quote {
            Some(b'\'') => '"',
            Some(b'"') => '\'',
            _ => '"',
        }
    } else {
        '\''
    };
    let rewritten = if cel_key {
        rewrite_cel_with_quote(&decoded, cel_quote)
    } else {
        rewrite_rule_guards(&decoded, cel_quote).map_or(
            Rewrite {
                text: decoded.clone(),
                changed: 0,
            },
            |s| Rewrite {
                changed: usize::from(s != decoded),
                text: s,
            },
        )
    };
    (rewritten.text != decoded).then(|| match quote {
        Some(b'\'') => format!("'{}'", rewritten.text.replace('\'', "''")),
        Some(b'"') => format!(
            "\"{}\"",
            rewritten.text.replace('\\', "\\\\").replace('"', "\\\"")
        ),
        _ => format!("'{}'", rewritten.text.replace('\'', "''")),
    })
}

fn rewrite_rule_guards(text: &str, quote: char) -> Option<String> {
    let mut out = text.to_string();
    let mut at = 0;
    let mut changed = false;
    while let Some(rel) = out[at..].find("cel(\"") {
        let start = at + rel + 5;
        let end = out[start..].find('"')? + start;
        let body = &out[start..end];
        let next = rewrite_cel_with_quote(body, quote);
        if next.text != body {
            out.replace_range(start..end, &next.text);
            changed = true;
            at = start + next.text.len();
        } else {
            at = end + 1;
        }
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_yaml_scalars_without_comments() {
        let source = "defs:\n  ready: \"holds(rel(a, b))\" # keep this comment\n";
        let out = rewrite_yaml_cel(source);
        assert!(
            out.text
                .contains(r#"ready: "holds('rel', ['a', 'b'])" # keep this comment"#)
        );
        assert_eq!(rewrite_yaml_cel(&out.text).text, out.text);
    }

    #[test]
    fn rewrites_plain_yaml_scalars_and_returns_the_computed_value() {
        let out = rewrite_yaml_cel("defs:\n  ready: holds(rel(a, b))\n");
        assert!(out.text.contains("ready: 'holds(\"rel\", [\"a\", \"b\"])'"));
        assert_eq!(rewrite_yaml_cel(&out.text).text, out.text);
    }

    #[test]
    fn rewrites_rule_guard_to_yaml_and_datalog_round_trip() {
        let source = "rules:\n  - 'foo(a) :- cel(\"holds(rel(a, b))\")'\n";
        let out = rewrite_yaml_cel(source);
        let yaml: yaml_serde::Value = yaml_serde::from_str(&out.text).expect("YAML");
        let body = yaml["rules"][0].as_str().expect("rule string");
        assert!(lute_syntax::datalog::parse_rule(body).is_ok(), "{body}");
        assert_eq!(rewrite_yaml_cel(&out.text).text, out.text);
    }
}
