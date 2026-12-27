//! Building a `CelPair`, and printing an expression back as CEL text.

use lute_ir::{CelPair, ExprNode, LitVal};

/// Compiler-side constructors of a [`CelPair`]: they lower CEL.
pub trait CelPairExt {
    /// Build a pair from a checked, possibly expanded syntax slot.
    fn from_slot(slot: &lute_syntax::ast::CelSlot) -> Self;
    /// Build a pair from a raw CEL fragment used by synthetic/test helpers.
    fn from_raw(raw: &str) -> Self;
    /// Build a pair for a compiler-synthesized condition.
    fn from_expr(expr: ExprNode, authored: Option<String>) -> Self;
}

impl CelPairExt for CelPair {
    fn from_slot(slot: &lute_syntax::ast::CelSlot) -> Self {
        let cel = slot.raw.clone();
        Self {
            raw: cel,
            expr: crate::expr::lower_expr(&slot.raw)
                .unwrap_or_else(|| panic!("invalid CEL slot reached compilation: {}", slot.raw)),
            authored: slot.authored.clone(),
        }
    }

    fn from_raw(raw: &str) -> Self {
        CelPair {
            raw: raw.to_string(),
            expr: crate::expr::lower_expr(raw)
                .unwrap_or_else(|| panic!("invalid CEL slot reached compilation: {raw}")),
            authored: None,
        }
    }

    fn from_expr(expr: ExprNode, authored: Option<String>) -> Self {
        let raw = expr_to_cel(&expr);
        Self {
            raw,
            expr,
            authored,
        }
    }
}

fn expr_to_cel(expr: &ExprNode) -> String {
    match expr {
        ExprNode::Lit { lit } => match lit {
            LitVal::Int(v) => v.to_string(),
            LitVal::Num(v) => {
                let text = v.to_string();
                if v.is_finite() && v.fract() == 0.0 && !text.contains('.') {
                    format!("{text}.0")
                } else {
                    text
                }
            }
            LitVal::Bool(v) => v.to_string(),
            LitVal::Str(v) => cel_quote(v),
        },
        // A segment that is not an identifier is a quoted index (`quest["find-key"].state`).
        ExprNode::Path { path } => lute_manifest::text::bracket_spelling_of(path),
        ExprNode::Param { param } => param.clone(),
        ExprNode::Unary { op, l } => format!("({op}{})", expr_to_cel(l)),
        ExprNode::Binary { op, l, r } => {
            format!("({} {op} {})", expr_to_cel(l), expr_to_cel(r))
        }
        ExprNode::Cond {
            cond,
            then,
            otherwise,
        } => format!(
            "({} ? {} : {})",
            expr_to_cel(cond),
            expr_to_cel(then),
            expr_to_cel(otherwise)
        ),
        ExprNode::List { list } => format!(
            "[{}]",
            list.iter().map(expr_to_cel).collect::<Vec<_>>().join(", ")
        ),
        ExprNode::Index { index, key } => {
            format!("{}[{}]", expr_to_cel(index), expr_to_cel(key))
        }
        ExprNode::Call { call, args } => format!(
            "{call}({})",
            args.iter().map(expr_to_cel).collect::<Vec<_>>().join(", ")
        ),
        ExprNode::Has { has } => has_to_cel(has),
    }
}

/// `has(<path>)` as CEL text: `has(a.b)` when every segment after the root
/// is an identifier; a last segment that is not one is a member test,
/// `('<m>' in <family>)` (0.49.0 §5.3); an earlier one is a quoted index
/// (`has(a["x-y"].b)`).
fn has_to_cel(path: &str) -> String {
    let Some((family, member)) = path.rsplit_once('.') else {
        return format!("has({path})");
    };
    let spelled = lute_manifest::text::bracket_spelling_of(family);
    if lute_manifest::ident::is_ident(member) {
        format!("has({spelled}.{member})")
    } else {
        format!("({} in {spelled})", cel_quote(member))
    }
}

fn cel_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}
