//! The 0.31 fact-query calls rewritten to standard CEL list-form calls.

use super::edits::{Rewrite, apply_edits};

/// Convert the 0.31 fact-query calls to standard CEL list-form calls. The
/// outer parser validates the complete slot; candidate spans are then found
/// lexically because cel-parser 0.10 does not retain successful node offsets.
#[cfg(test)]
fn rewrite_cel(raw: &str) -> Rewrite {
    rewrite_cel_with_quote(raw, '"')
}

pub(crate) fn rewrite_cel_with_quote(raw: &str, quote: char) -> Rewrite {
    let mut arena = lute_cel::CelArena::default();
    if lute_cel::parse_slot(&mut arena, raw, 0).is_err() {
        return Rewrite {
            text: raw.to_string(),
            changed: 0,
        };
    }
    let mut candidates = Vec::new();
    for (start, end) in call_spans(raw) {
        let name_end = raw[start..].find('(').unwrap_or(0) + start;
        let name = raw[start..name_end].trim();
        if !matches!(
            name,
            "holds" | "count" | "countDistinct" | "validAt" | "isSet"
        ) {
            continue;
        }
        let call = &raw[start..end];
        let mut call_arena = lute_cel::CelArena::default();
        let Ok(handle) = lute_cel::parse_slot(&mut call_arena, call, 0) else {
            continue;
        };
        let Some(root) = call_arena.get(handle) else {
            continue;
        };
        let Some(replacement) = rewrite_call(raw, start, end, name, &root.expr, quote) else {
            continue;
        };
        candidates.push((start, end, replacement));
    }
    // Keep an outer replacement when candidates overlap; an inner target call
    // is either part of that call's preserved expression or is not a valid
    // old-form argument shape.
    candidates.sort_by_key(|(start, end, _)| (*start, std::cmp::Reverse(*end)));
    let mut selected = Vec::new();
    for candidate in candidates {
        if selected
            .iter()
            .any(|(start, end, _): &(usize, usize, String)| {
                candidate.0 < *end && candidate.1 > *start
            })
        {
            continue;
        }
        selected.push(candidate);
    }
    apply_edits(raw, selected)
}

fn call_spans(raw: &str) -> Vec<(usize, usize)> {
    let bytes = raw.as_bytes();
    let mask = lute_manifest::text::cel_string_mask(raw);
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if mask[i] || !is_ident_start(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && is_ident_continue(bytes[i]) {
            i += 1;
        }
        let mut open = i;
        while open < bytes.len() && bytes[open].is_ascii_whitespace() {
            open += 1;
        }
        if open >= bytes.len() || bytes[open] != b'(' {
            continue;
        }
        let prev = raw[..start].chars().next_back();
        if prev == Some('.') {
            continue;
        }
        if let Some(end) = matching_delimiter(raw, open) {
            out.push((start, end));
        }
    }
    out
}

fn matching_delimiter(raw: &str, open: usize) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mask = lute_manifest::text::cel_string_mask(raw);
    let mut depth = 0;
    for i in open..bytes.len() {
        if mask[i] {
            continue;
        }
        match bytes[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

pub(crate) fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn rewrite_call(
    raw: &str,
    start: usize,
    end: usize,
    name: &str,
    expr: &cel_parser::ast::Expr,
    quote: char,
) -> Option<String> {
    use cel_parser::ast::Expr;
    let Expr::Call(call) = expr else {
        return None;
    };
    if call.target.is_some() {
        return None;
    }
    let args_text = split_call_args(&raw[start..end])?;
    match name {
        "holds" | "count" | "validAt" => {
            if args_text.len() != if name == "validAt" { 2 } else { 1 } {
                return None;
            }
            let Expr::Call(pattern) = &call.args.first()?.expr else {
                return None;
            };
            if pattern.target.is_some()
                || pattern.args.len() != split_inner_args(&args_text[0]).len()
            {
                return None;
            }
            let relation = pattern.func_name.as_str();
            if relation.is_empty() {
                return None;
            }
            let mut values = Vec::new();
            for (arg, source) in pattern.args.iter().zip(split_inner_args(&args_text[0])) {
                values.push(rewrite_fact_arg(arg, &source, quote)?);
            }
            let list = format!("[{}]", values.join(", "));
            if name == "validAt" {
                Some(format!(
                    "{}({}, {}, {})",
                    name,
                    cel_string(relation, quote),
                    list,
                    args_text[1].clone()
                ))
            } else {
                Some(format!(
                    "{}({}, {})",
                    name,
                    cel_string(relation, quote),
                    list
                ))
            }
        }
        "countDistinct" => {
            if args_text.len() != 2 {
                return None;
            }
            let Expr::Call(pattern) = &call.args.first()?.expr else {
                return None;
            };
            if pattern.target.is_some()
                || pattern.args.len() != split_inner_args(&args_text[0]).len()
            {
                return None;
            }
            let Expr::Ident(variable) = &call.args[1].expr else {
                return None;
            };
            if !variable.starts_with(|c: char| c.is_ascii_uppercase()) {
                return None;
            }
            let mut column = None;
            let mut values = Vec::new();
            for (idx, (arg, source)) in pattern
                .args
                .iter()
                .zip(split_inner_args(&args_text[0]))
                .enumerate()
            {
                if matches!(&arg.expr, Expr::Ident(name) if name == variable) {
                    if column.replace(idx).is_some() {
                        return None;
                    }
                    values.push(cel_string("_", quote));
                } else {
                    values.push(rewrite_fact_arg(arg, &source, quote)?);
                }
            }
            let column = column?;
            Some(format!(
                "countDistinct({}, [{}], {})",
                cel_string(&pattern.func_name, quote),
                values.join(", "),
                column
            ))
        }
        "isSet" => {
            if call.args.len() != 1 || args_text.len() != 1 {
                return None;
            }
            let path = &call.args[0].expr;
            let source = args_text[0].as_str();
            let segments = lute_cel::path::static_path(path)?;
            if segments.len() < 2 {
                return None;
            }
            if let Some((key, parent)) = quoted_final_index(source) {
                let replacement = format!("{} in {}", cel_string(&key, quote), parent);
                if needs_grouping(raw, start, end) {
                    Some(format!("({replacement})"))
                } else {
                    Some(replacement)
                }
            } else {
                Some(format!("has({source})"))
            }
        }
        _ => None,
    }
}

fn split_call_args(call: &str) -> Option<Vec<String>> {
    let open = call.find('(')?;
    let close = call.rfind(')')?;
    let mut args = Vec::new();
    let mut nested = 0i32;
    let mut quote = None;
    let mut start = open + 1;
    let bytes = call.as_bytes();
    for i in (open + 1)..close {
        match (quote, bytes[i]) {
            (None, b'\'' | b'"') => quote = Some(bytes[i]),
            (Some(q), b) if b == q && (i == 0 || bytes[i - 1] != b'\\') => quote = None,
            (None, b'(' | b'[' | b'{') => nested += 1,
            (None, b')' | b']' | b'}') => nested -= 1,
            (None, b',') if nested == 0 => {
                let value = call[start..i].trim();
                if !value.is_empty() {
                    args.push(value.to_string());
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let value = call[start..close].trim();
    if !value.is_empty() {
        args.push(value.to_string());
    }
    Some(args)
}

fn split_inner_args(call: &str) -> Vec<String> {
    split_call_args(call).unwrap_or_default()
}

fn rewrite_fact_arg(expr: &cel_parser::ast::IdedExpr, source: &str, quote: char) -> Option<String> {
    use cel_parser::ast::Expr;
    use cel_parser::reference::Val;
    if matches!(source.trim(), "true" | "false") {
        return Some(source.trim().to_string());
    }
    match &expr.expr {
        Expr::Ident(_) if source.starts_with('@') => Some(source.to_string()),
        Expr::Ident(name) if matches!(name.as_str(), "true" | "false") => Some(name.clone()),
        Expr::Literal(Val::String(value)) => Some(cel_string(value, quote)),
        Expr::Select(_) | Expr::Call(_) if lute_cel::path::static_path(&expr.expr).is_some() => {
            Some(source.to_string())
        }
        _ if source
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.')) =>
        {
            Some(cel_string(source, quote))
        }
        _ => None,
    }
}

fn cel_string(value: &str, quote: char) -> String {
    format!("{quote}{value}{quote}")
}

fn quoted_final_index(source: &str) -> Option<(String, String)> {
    let source = source.trim();
    if !source.ends_with(']') {
        return None;
    }
    let mask = lute_manifest::text::cel_string_mask(source);
    let open = source
        .bytes()
        .enumerate()
        .rev()
        .find(|(i, b)| *b == b'[' && !mask[*i])?
        .0;
    let key_text = source[open + 1..source.len() - 1].trim();
    let mut arena = lute_cel::CelArena::default();
    let handle = lute_cel::parse_slot(&mut arena, key_text, 0).ok()?;
    let cel_parser::ast::Expr::Literal(cel_parser::reference::Val::String(key)) =
        &arena.get(handle)?.expr
    else {
        return None;
    };
    Some((key.clone(), source[..open].trim().to_string()))
}

fn needs_grouping(raw: &str, start: usize, end: usize) -> bool {
    let before = raw[..start].trim_end().chars().next_back();
    let after = raw[end..].trim_start();
    before == Some('!')
        || after.starts_with('+')
        || after.starts_with('-')
        || after.starts_with('*')
        || after.starts_with('/')
        || after.starts_with('%')
        || after.starts_with('?')
        || after.starts_with(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cel(raw: &str) -> String {
        rewrite_cel(raw).text
    }

    #[test]
    fn rewrites_already_quoted_fact_args_once() {
        assert_eq!(cel("holds(rel('edith'))"), "holds(\"rel\", [\"edith\"])");
        assert_eq!(cel("holds(rel(\"edith\"))"), "holds(\"rel\", [\"edith\"])");
    }

    #[test]
    fn rewrites_fact_query_arguments_and_nested_calls() {
        assert_eq!(
            cel("holds(rel(elena, '001', true, occasion.target, _)) && count(rel(_))"),
            "holds(\"rel\", [\"elena\", \"001\", true, occasion.target, \"_\"]) && count(\"rel\", [\"_\"])"
        );
        assert_eq!(
            cel("!(holds(rel(a, b)))"),
            "!(holds(\"rel\", [\"a\", \"b\"]))"
        );
    }

    #[test]
    fn rewrites_count_distinct_column_and_valid_at_expression() {
        assert_eq!(
            cel("countDistinct(sawAt(W, _, x), W)"),
            "countDistinct(\"sawAt\", [\"_\", \"_\", \"x\"], 0)"
        );
        assert_eq!(
            cel("validAt(at(hall), now() + 2)"),
            "validAt(\"at\", [\"hall\"], now() + 2)"
        );
    }

    #[test]
    fn rewrites_presence_and_preserves_precedence() {
        assert_eq!(cel("isSet(run.tip)"), "has(run.tip)");
        assert_eq!(
            cel("isSet(run.visits[\"lab-b2\"]) || run.day == 2"),
            "\"lab-b2\" in run.visits || run.day == 2"
        );
    }

    #[test]
    fn leaves_unmatched_shapes_and_second_run_unchanged() {
        let source = "holds(rel(a, b), extra) /* keep */";
        assert_eq!(cel(source), source);
        let once = cel("holds(rel(a, b))");
        assert_eq!(cel(&once), once);
    }
}
