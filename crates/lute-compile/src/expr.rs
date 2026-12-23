//! Portable expression AST (`expr`) for CEL slots (IR addendum A7).
//!
//! The compiled artifact must be self-contained for engines that ship NO CEL
//! parser: every CEL slot on a record (a `<match>` arm `test`, a `<choice>`
//! `when`, a `::set` `value`) carries a parallel **`expr` AST** that a plain
//! JSON walker can evaluate. The raw CEL string field stays alongside it for
//! debug/provenance.
//!
//! [`lower_expr`] parses a raw CEL fragment via `lute_cel::parse_slot` — exactly
//! like `lute_check::match_check::parse_expr` — performing the DSL token
//! substitution (`$`->`_`, `@`->space) and panic-guarding malformed CEL, then
//! walks the `cel_parser::ast::Expr` tree into an [`ExprNode`]. Anything outside
//! the closed Lute-CEL profile (dsl §8.4) — a `null`/bytes literal, a map/struct/
//! comprehension, an unknown call — lowers to `None`; a `None` child poisons its
//! parent, so a partially-unlowerable slot omits `expr` entirely rather than
//! emitting a half-tree.
//!
//! ## Serialized shape (byte-stability contract)
//! [`ExprNode`] is a serde **`untagged`** enum: each variant serializes as its
//! bare struct body (no discriminant), producing exactly these JSON shapes —
//! field declaration order = serialized order:
//! - literal   → `{"lit": <int|double|bool|string>}` (numeric literals retain
//!   their `int` or `double` kind)
//! - path      → `{"path": "user.level"}`
//! - unary     → `{"op": "!"|"-", "l": <node>}`
//! - binary    → `{"op": "<sym>", "l": <node>, "r": <node>}` where `<sym>` ∈
//!   `&& || == != < <= > >= + - * / % in` (`%` is integer remainder, dsl
//!   0.24.0 §1)
//! - ternary   → `{"cond": <node>, "then": <node>, "else": <node>}`
//! - list      → `{"list": [<node>, ...]}`
//! - `has(p)`  → `{"has": "<path>"}`

use cel_parser::ast::{CallExpr, Expr};
use cel_parser::reference::Val;
use lute_cel::CelArena;
use lute_ir::{ExprNode, LitVal};
use lute_syntax::is_pattern::{IsLiteral, NumRange, classify_is_literal, is_alternatives};

/// Parse a raw CEL fragment and lower it to a portable [`ExprNode`].
///
/// Mirrors `lute_check::match_check::parse_expr`: a fresh [`CelArena`] +
/// `lute_cel::parse_slot` (DSL token substitution + malformed-CEL panic guard).
/// Returns `None` for empty/malformed input or any construct outside the
/// Lute-CEL profile — the raw string field still carries the CEL for debug.
pub fn lower_expr(raw: &str) -> Option<ExprNode> {
    if raw.trim().is_empty() {
        return None;
    }
    let mut arena = CelArena::default();
    let handle = lute_cel::parse_slot(&mut arena, raw, 0).ok()?;
    let root = arena.get(handle)?;
    lower(&root.expr)
}

/// 0.41.0 §4.3: [`lower_expr`] of a def body (already `@def`-expanded),
/// each identifier naming one of the def's `params` lowered to a `param`
/// node instead of a path. A parameter is a bare identifier, so only a
/// one-segment `path` names one.
pub fn lower_with_params(raw: &str, params: &[&str]) -> Option<ExprNode> {
    let mut node = lower_expr(raw)?;
    if !params.is_empty() {
        bind_params(&mut node, params);
    }
    Some(node)
}

fn bind_params(node: &mut ExprNode, params: &[&str]) {
    match node {
        ExprNode::Path { path } => {
            if params.contains(&path.as_str()) {
                let param = std::mem::take(path);
                *node = ExprNode::Param { param };
            }
        }
        ExprNode::Unary { l, .. } => bind_params(l, params),
        ExprNode::Binary { l, r, .. } => {
            bind_params(l, params);
            bind_params(r, params);
        }
        ExprNode::Cond {
            cond,
            then,
            otherwise,
        } => {
            bind_params(cond, params);
            bind_params(then, params);
            bind_params(otherwise, params);
        }
        ExprNode::List { list: items } | ExprNode::Call { args: items, .. } => {
            for item in items {
                bind_params(item, params);
            }
        }
        ExprNode::Index { index, key } => {
            bind_params(index, params);
            bind_params(key, params);
        }
        ExprNode::Lit { .. } | ExprNode::Has { .. } | ExprNode::Param { .. } => {}
    }
}

/// Outcome of synthesizing a `<match>` arm's executable expr (IR A13).
#[derive(Debug)]
pub(crate) enum ArmExpr {
    /// The synthesized arm expr, or `None` when nothing lowers (a `test`-only
    /// guard outside the CEL profile, or a malformed/empty pattern). The arm
    /// carries no `expr` in that case — identical to the C1 behavior.
    Lowered(Option<ExprNode>),
    /// A `<when is="unset">` alternative whose `<match>` subject is NOT a bare
    /// path (a compound expr): the arm cannot be lowered to an executable expr
    /// (A13 rule 5). The caller MUST emit a compile diagnostic and leave the
    /// arm's `expr` as `None` — never silently drop the arm.
    UnsetOnCompoundSubject,
}

/// Synthesize a `<match>` arm's executable `expr` (IR A13) by inlining the
/// match `subject` into the arm's `is` literal-pattern and/or `test` guard, so
/// the runtime never parses/evaluates `subject` (it stays a debug-only string).
///
/// - `is` is the `<when is="…">` value (trimmed), or `None` when absent.
/// - `test_raw` is the `test` guard CEL — empty when there is no `test` attr.
/// - `subject_raw` is the `<match subject="…">` subject CEL (a state path).
///
/// Mirrors `lute_check::match_check::analyze_is_pattern`: every alternative of
/// the `is` value ([`is_alternatives`]) is classified by the shared
/// [`classify_is_literal`] — `true`/`false` (bool), a number literal (f64), a
/// numeric range (dsl 0.18.0), `unset`, or an enum/string member — lowered to a
/// comparison against the inlined subject, then the alternatives are
/// left-folded with `||`. With a `test` guard the `is` expr is `&&`-joined to
/// `lower_expr(test_raw)`. Reuses [`lower_expr`] for the subject and the guard
/// — no hand-rolled CEL parsing.
#[cfg(test)]
pub(crate) fn synth_arm_expr(is: Option<&str>, test_raw: &str, subject_raw: &str) -> ArmExpr {
    synth_arm_expr_typed(is, test_raw, subject_raw, false)
}

pub(crate) fn synth_arm_expr_typed(
    is: Option<&str>,
    test_raw: &str,
    subject_raw: &str,
    subject_is_double: bool,
) -> ArmExpr {
    // Rule 2: no `is` → the arm expr is exactly the lowered `test` guard; the
    // subject is NOT inlined for a pure `test` guard (empty guard → `None`).
    let Some(is_raw) = is else {
        return ArmExpr::Lowered(lower_expr(test_raw));
    };
    // The subject inlined into every `is` comparison (A13). `None` when the
    // subject itself is outside the CEL profile — then no comparison lowers.
    let subject = lower_expr(subject_raw);
    let is_expr = match synth_is_expr(is_raw, subject.as_ref(), subject_is_double) {
        IsSynth::Unlowerable => return ArmExpr::UnsetOnCompoundSubject,
        IsSynth::Expr(node) => node,
    };
    if test_raw.trim().is_empty() {
        // Rule 4: `is` only.
        return ArmExpr::Lowered(is_expr);
    }
    // Rule 3: `is` + `test` → `<is-expr> && <test-expr>`. Either side failing to
    // lower poisons the arm expr (a well-formed arm never hits this).
    let joined = match (is_expr, lower_expr(test_raw)) {
        (Some(l), Some(r)) => Some(ExprNode::Binary {
            op: "&&",
            l: Box::new(l),
            r: Box::new(r),
        }),
        _ => None,
    };
    ArmExpr::Lowered(joined)
}

/// Result of lowering the `is` literal-pattern alone (before any `test` join).
enum IsSynth {
    /// The folded `is` expr, or `None` when the subject is out of profile so no
    /// comparison could be built.
    Expr(Option<ExprNode>),
    /// An `unset` alternative whose subject is not a bare path (A13 rule 5).
    Unlowerable,
}

/// Lower a `<when is="…">` literal pattern (dsl §7.3.1) against the inlined
/// `subject`: classify each alternative via the shared
/// [`classify_is_literal`] (`true`/`false` → bool, number → f64, `unset` →
/// `!has(path)`, range → bound comparisons, else → string), build a
/// comparison per alternative, then left-fold with `||`.
/// Mirrors `lute_check::match_check::analyze_is_pattern`.
///
/// A malformed or empty range alternative (`E-WHEN-RANGE`, dsl 0.18.0) never
/// reaches compile in a checked document; should one slip through it is a
/// malformed pattern, so the whole `is` expr lowers to `None` (the arm carries
/// no `expr`, exactly like any other unlowerable pattern — see [`ArmExpr`]).
fn synth_is_expr(is_raw: &str, subject: Option<&ExprNode>, subject_is_double: bool) -> IsSynth {
    let mut nodes: Vec<ExprNode> = Vec::new();
    for lit in is_alternatives(is_raw) {
        let Ok(class) = classify_is_literal(lit) else {
            return IsSynth::Expr(None);
        };
        let node = match class {
            IsLiteral::Bool(b) => subject_eq(subject, LitVal::Bool(b)),
            IsLiteral::Unset => match subject {
                // `unset` → `!has(<subject-path>)`; requires a static path —
                // a bare one, or a quoted member index (`user.stepRank
                // ['look-around']`, 0.49.0 §5.3), the canonical dotted path.
                Some(node) => match static_path(node) {
                    // 0.21.1 T1-1: `quest.<id>.state` is always assigned —
                    // the engine stores the MEMBER `"unset"` before
                    // activation — so `unset` there is `<subject> ==
                    // "unset"`; `!has` would never hold.
                    Some(path) if is_quest_state_path(&path) => {
                        subject_eq(subject, LitVal::Str("unset".to_string()))
                    }
                    Some(path) => Some(ExprNode::Unary {
                        op: "!",
                        l: Box::new(ExprNode::Has { has: path }),
                    }),
                    None => return IsSynth::Unlowerable,
                },
                None => return IsSynth::Unlowerable,
            },
            IsLiteral::Num(n) => subject_eq(subject, pattern_num(n, subject_is_double)),
            IsLiteral::Range(range) => subject_in_range(subject, range, subject_is_double),
            IsLiteral::Str(s) => subject_eq(subject, LitVal::Str(s)),
        };
        match node {
            Some(n) => nodes.push(n),
            // Subject out of profile → no comparison lowers, so neither does the
            // whole `is` pattern.
            None => return IsSynth::Expr(None),
        }
    }
    let mut it = nodes.into_iter();
    let Some(first) = it.next() else {
        // Every alternative was empty (a stray `|` or blank `is`).
        return IsSynth::Expr(None);
    };
    let folded = it.fold(first, |acc, n| ExprNode::Binary {
        op: "||",
        l: Box::new(acc),
        r: Box::new(n),
    });
    IsSynth::Expr(Some(folded))
}

/// The canonical dotted path a lowered subject names: a path, or a string
/// literal index of one (`run.visits["lab-b2"]` is `run.visits.lab-b2`).
fn static_path(node: &ExprNode) -> Option<String> {
    match node {
        ExprNode::Path { path } => Some(path.clone()),
        ExprNode::Index { index, key } => match key.as_ref() {
            ExprNode::Lit {
                lit: LitVal::Str(member),
            } => Some(format!("{}.{member}", static_path(index)?)),
            _ => None,
        },
        _ => None,
    }
}

/// `quest.<id>.state` exactly (a non-empty id; `quest.<id>.objectives.…` and
/// `activatedAt` are not the lifecycle enum).
fn is_quest_state_path(path: &str) -> bool {
    matches!(
        path.split('.').collect::<Vec<&str>>().as_slice(),
        ["quest", id, "state"] if !id.is_empty()
    )
}

/// `<subject> == <lit>` with the subject node inlined; `None` when the subject
/// is out of the CEL profile (it never lowered to an [`ExprNode`]).
fn subject_eq(subject: Option<&ExprNode>, lit: LitVal) -> Option<ExprNode> {
    subject_cmp(subject, "==", lit)
}

/// `<subject> <op> <lit>` with the subject node inlined; `None` when the
/// subject is out of the CEL profile.
fn subject_cmp(subject: Option<&ExprNode>, op: &'static str, lit: LitVal) -> Option<ExprNode> {
    Some(ExprNode::Binary {
        op,
        l: Box::new(subject?.clone()),
        r: Box::new(ExprNode::Lit { lit }),
    })
}

/// A numeric pattern bound keeps CEL's integer/double distinction.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a whole finite double at most 2^53 in magnitude (checked by the guard), so the cast is exact"
)]
fn pattern_num(n: f64, subject_is_double: bool) -> LitVal {
    if !subject_is_double && n.is_finite() && n.fract() == 0.0 && n.abs() <= (1u64 << 53) as f64 {
        LitVal::Int(n as i64)
    } else {
        LitVal::Num(n)
    }
}

/// A numeric range literal (dsl 0.18.0) as bound comparisons against the
/// inlined subject, both ends inclusive.
fn subject_in_range(
    subject: Option<&ExprNode>,
    range: NumRange,
    subject_is_double: bool,
) -> Option<ExprNode> {
    let lo = range
        .lo
        .map(|lo| subject_cmp(subject, ">=", pattern_num(lo, subject_is_double)));
    let hi = range
        .hi
        .map(|hi| subject_cmp(subject, "<=", pattern_num(hi, subject_is_double)));
    match (lo, hi) {
        (Some(l), Some(r)) => Some(ExprNode::Binary {
            op: "&&",
            l: Box::new(l?),
            r: Box::new(r?),
        }),
        (Some(bound), None) | (None, Some(bound)) => bound,
        // `classify_is_literal` never yields a range without a bound.
        (None, None) => None,
    }
}

fn lower(expr: &Expr) -> Option<ExprNode> {
    match expr {
        Expr::Literal(v) => lower_literal(v),
        Expr::Ident(name) => Some(ExprNode::Path { path: name.clone() }),
        Expr::Select(sel) => {
            let path = select_path(expr)?;
            if sel.test {
                Some(ExprNode::Has { has: path })
            } else {
                Some(ExprNode::Path { path })
            }
        }
        Expr::List(list) => {
            let mut items = Vec::with_capacity(list.elements.len());
            for el in &list.elements {
                items.push(lower(&el.expr)?);
            }
            Some(ExprNode::List { list: items })
        }
        Expr::Call(c) => lower_call(c),
        _ => None,
    }
}

/// Lower a receiverless `Call`: a synthetic operator (`cel_parser` lowers every
/// operator to a fixed `func_name`), the ternary, indexing, or an admitted host
/// function. Anything else → `None`.
fn lower_call(c: &CallExpr) -> Option<ExprNode> {
    use cel_parser::ast::operators as op;
    let name = c.func_name.as_str();

    if name == op::INDEX && c.args.len() == 2 {
        return Some(ExprNode::Index {
            index: Box::new(lower(&c.args[0].expr)?),
            key: Box::new(lower(&c.args[1].expr)?),
        });
    }

    // Binary operators (exactly two operands under `l`/`r`).
    if let Some(sym) = binary_symbol(name) {
        if c.args.len() != 2 {
            return None;
        }
        let l = Box::new(lower(&c.args[0].expr)?);
        let r = Box::new(lower(&c.args[1].expr)?);
        return Some(ExprNode::Binary { op: sym, l, r });
    }

    if name == op::LOGICAL_NOT && c.args.len() == 1 {
        return Some(ExprNode::Unary {
            op: "!",
            l: Box::new(lower(&c.args[0].expr)?),
        });
    }
    if name == op::NEGATE && c.args.len() == 1 {
        return Some(ExprNode::Unary {
            op: "-",
            l: Box::new(lower(&c.args[0].expr)?),
        });
    }
    if name == op::CONDITIONAL && c.args.len() == 3 {
        return Some(ExprNode::Cond {
            cond: Box::new(lower(&c.args[0].expr)?),
            then: Box::new(lower(&c.args[1].expr)?),
            otherwise: Box::new(lower(&c.args[2].expr)?),
        });
    }
    let arity = match name {
        "int" | "double" | "visited" => 1,
        "holds" | "count" => 2,
        "countDistinct" | "validAt" => 3,
        "now" => 0,
        _ => return None,
    };
    if c.args.len() != arity {
        return None;
    }
    Some(ExprNode::Call {
        call: name.to_string(),
        args: c
            .args
            .iter()
            .map(|arg| lower(&arg.expr))
            .collect::<Option<_>>()?,
    })
}

/// Map a `cel_parser` synthetic operator `func_name` to its binary symbol, or
/// `None` when it is not an in-profile binary operator. The optional operators
/// are deliberately excluded (indexing is handled directly by `lower_call`).
fn binary_symbol(name: &str) -> Option<&'static str> {
    use cel_parser::ast::operators as op;
    let sym = if name == op::EQUALS {
        "=="
    } else if name == op::NOT_EQUALS {
        "!="
    } else if name == op::LESS {
        "<"
    } else if name == op::LESS_EQUALS {
        "<="
    } else if name == op::GREATER {
        ">"
    } else if name == op::GREATER_EQUALS {
        ">="
    } else if name == op::ADD {
        "+"
    } else if name == op::SUBSTRACT {
        "-"
    } else if name == op::MULTIPLY {
        "*"
    } else if name == op::DIVIDE {
        "/"
    } else if name == op::MODULO {
        "%"
    } else if name == op::LOGICAL_AND {
        "&&"
    } else if name == op::LOGICAL_OR {
        "||"
    } else if name == op::IN {
        "in"
    } else {
        return None;
    };
    Some(sym)
}

/// Lower a scalar literal while preserving CEL's int/double distinction.
fn lower_literal(v: &Val) -> Option<ExprNode> {
    let lit = match v {
        Val::Int(i) if i.unsigned_abs() <= (1u64 << 53) => LitVal::Int(*i),
        Val::Int(_) | Val::UInt(_) => return None,
        Val::Double(d) => LitVal::Num(*d),
        Val::String(s) => LitVal::Str(s.clone()),
        Val::Boolean(b) => LitVal::Bool(*b),
        Val::Bytes(_) | Val::Null => return None,
    };
    Some(ExprNode::Lit { lit })
}

/// The canonical dotted path of a static path chain (`a.b.c`,
/// `quest["zero-coke-001"].state` → `quest.zero-coke-001.state`); `None` if
/// the chain bottoms out in anything but a bare `Ident`.
fn select_path(expr: &Expr) -> Option<String> {
    lute_cel::path::static_path_string(expr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lowered(raw: &str) -> serde_json::Value {
        serde_json::to_value(lower_expr(raw).expect("expected a lowered expr")).unwrap()
    }

    #[test]
    fn binary_relational_with_parens() {
        // Parens are transparent in the CEL AST.
        assert_eq!(
            lowered("user.level >= (1)"),
            json!({"op": ">=", "l": {"path": "user.level"}, "r": {"int": 1}})
        );
    }

    #[test]
    fn subject_equality_string() {
        // `$` is token-substituted to `_`.
        assert_eq!(
            lowered("$ == 'gold'"),
            json!({"op": "==", "l": {"path": "_"}, "r": {"string": "gold"}})
        );
    }

    #[test]
    fn has_macro() {
        assert_eq!(lowered("has(scene.x)"), json!({"has": "scene.x"}));
    }

    #[test]
    fn subject_in_list() {
        assert_eq!(
            lowered("$ in ['a','b']"),
            json!({
                "op": "in",
                "l": {"path": "_"},
                "r": {"list": [{"string": "a"}, {"string": "b"}]}
            })
        );
    }

    #[test]
    fn not_has() {
        assert_eq!(
            lowered("!has(scene.x)"),
            json!({"op": "!", "l": {"has": "scene.x"}})
        );
    }

    #[test]
    fn not_isset() {
        assert!(lower_expr("!isSet(scene.x)").is_none());
    }

    #[test]
    fn logical_and_paths() {
        assert_eq!(
            lowered("a && b"),
            json!({"op": "&&", "l": {"path": "a"}, "r": {"path": "b"}})
        );
    }

    #[test]
    fn malformed_is_none() {
        assert!(lower_expr("1 +").is_none());
    }

    #[test]
    fn empty_is_none() {
        assert!(lower_expr("").is_none());
        assert!(lower_expr("   ").is_none());
    }

    #[test]
    fn bool_and_numeric_literals() {
        assert_eq!(lowered("true"), json!({"bool": true}));
        assert_eq!(lowered("false"), json!({"bool": false}));
        // Integer literal preserves int distinction under 0.32.
        assert_eq!(lowered("42"), json!({"int": 42}));
        assert_eq!(lowered("42.0"), json!({"double": 42.0}));
    }

    #[test]
    fn negate_and_conditional() {
        assert_eq!(
            lowered("-run.hp"),
            json!({"op": "-", "l": {"path": "run.hp"}})
        );
        assert_eq!(
            lowered("$ ? 1 : 2"),
            json!({"cond": {"path": "_"}, "then": {"int": 1}, "else": {"int": 2}})
        );
    }

    #[test]
    fn isset_direct_and_null_out_of_profile() {
        // `isSet` is out of profile under 0.32 → not lowerable.
        assert!(lower_expr("isSet(scene.x)").is_none());
        // A bare `null` literal is out of profile → not lowerable.
        assert!(lower_expr("null").is_none());
    }

    #[test]
    fn out_of_profile_call_is_none() {
        // `size(x)` is not in the closed profile.
        assert!(lower_expr("size(run.items)").is_none());
    }

    /// Serialize the lowered arm expr; panics on any non-`Lowered(Some(_))`
    /// outcome so a missing/`None`/error case surfaces as a clear failure.
    fn arm_json(is: Option<&str>, test_raw: &str, subject_raw: &str) -> serde_json::Value {
        match synth_arm_expr(is, test_raw, subject_raw) {
            ArmExpr::Lowered(Some(node)) => serde_json::to_value(node).unwrap(),
            other => panic!("expected a lowered arm expr, got {other:?}"),
        }
    }

    fn arm_json_typed(
        is: Option<&str>,
        test_raw: &str,
        subject_raw: &str,
        subject_is_double: bool,
    ) -> serde_json::Value {
        match synth_arm_expr_typed(is, test_raw, subject_raw, subject_is_double) {
            ArmExpr::Lowered(Some(node)) => serde_json::to_value(node).unwrap(),
            other => panic!("expected a lowered arm expr, got {other:?}"),
        }
    }

    #[test]
    fn double_subject_ranges_preserve_double_bounds() {
        assert_eq!(
            arm_json_typed(Some("1..3"), "", "run.score", true),
            json!({
                "op": "&&",
                "l": {"op": ">=", "l": {"path": "run.score"}, "r": {"double": 1.0}},
                "r": {"op": "<=", "l": {"path": "run.score"}, "r": {"double": 3.0}}
            })
        );
    }

    #[test]
    fn is_string_member_inlines_subject_equality() {
        assert_eq!(
            arm_json(Some("gold"), "", "scene.serve.debut.rank"),
            json!({"op": "==", "l": {"path": "scene.serve.debut.rank"}, "r": {"string": "gold"}})
        );
    }

    #[test]
    fn is_alternation_folds_with_or() {
        assert_eq!(
            arm_json(Some("silver|bronze"), "", "scene.serve.debut.rank"),
            json!({
                "op": "||",
                "l": {"op": "==", "l": {"path": "scene.serve.debut.rank"}, "r": {"string": "silver"}},
                "r": {"op": "==", "l": {"path": "scene.serve.debut.rank"}, "r": {"string": "bronze"}}
            })
        );
    }

    #[test]
    fn is_true_lowers_to_bool_equality() {
        assert_eq!(
            arm_json(Some("true"), "", "scene.flags.curious"),
            json!({"op": "==", "l": {"path": "scene.flags.curious"}, "r": {"bool": true}})
        );
    }

    #[test]
    fn is_number_lowers_to_f64_equality() {
        assert_eq!(
            arm_json(Some("3"), "", "run.rank"),
            json!({"op": "==", "l": {"path": "run.rank"}, "r": {"int": 3}})
        );
        assert_eq!(
            arm_json(Some("3.5"), "", "run.rank"),
            json!({"op": "==", "l": {"path": "run.rank"}, "r": {"double": 3.5}})
        );
    }

    #[test]
    fn is_unset_on_path_lowers_to_not_has() {
        assert_eq!(
            arm_json(Some("unset"), "", "scene.choices.barConvo"),
            json!({"op": "!", "l": {"has": "scene.choices.barConvo"}})
        );
    }

    // 0.21.1 T1-1: a quest's state is always assigned (`"unset"` before
    // activation), so `is="unset"` on it must compare the member; the
    // `!isSet` lowering never held at runtime.
    #[test]
    fn is_unset_on_quest_state_lowers_to_member_equality() {
        assert_eq!(
            arm_json(Some("unset | failed"), "", "quest.lost.state"),
            json!({"op": "||",
                "l": {"op": "==", "l": {"path": "quest.lost.state"}, "r": {"string": "unset"}},
                "r": {"op": "==", "l": {"path": "quest.lost.state"}, "r": {"string": "failed"}}})
        );
    }
    #[test]
    fn computed_index_lowers_recursively() {
        assert_eq!(
            lowered("user.bond[occasion.target]"),
            json!({
                "index": {"path": "user.bond"},
                "key": {"path": "occasion.target"}
            })
        );
    }

    #[test]
    fn is_and_test_join_with_and() {
        assert_eq!(
            arm_json(Some("gold"), "run.coins > 0", "scene.serve.debut.rank"),
            json!({
                "op": "&&",
                "l": {"op": "==", "l": {"path": "scene.serve.debut.rank"}, "r": {"string": "gold"}},
                "r": {"op": ">", "l": {"path": "run.coins"}, "r": {"int": 0}}
            })
        );
    }

    #[test]
    fn test_only_arm_does_not_inline_subject() {
        // No `is`: the arm expr is exactly the lowered guard (subject not inlined).
        assert_eq!(
            arm_json(None, "run.coins > 0", "scene.serve.debut.rank"),
            json!({"op": ">", "l": {"path": "run.coins"}, "r": {"int": 0}})
        );
    }
    #[test]
    fn is_unset_on_compound_subject_is_unlowerable() {
        // A non-path subject cannot back an `unset` isSet(path) — signal the
        // caller to emit a compile diagnostic; the arm's expr stays `None`.
        assert!(matches!(
            synth_arm_expr(Some("unset"), "", "scene.a == scene.b"),
            ArmExpr::UnsetOnCompoundSubject
        ));
    }

    #[test]
    fn is_closed_range_lowers_to_inclusive_bounds() {
        // `N..M` → `subject >= N && subject <= M` (dsl 0.18.0).
        assert_eq!(
            arm_json(Some("1..3"), "", "run.rank"),
            json!({
                "op": "&&",
                "l": {"op": ">=", "l": {"path": "run.rank"}, "r": {"int": 1}},
                "r": {"op": "<=", "l": {"path": "run.rank"}, "r": {"int": 3}}
            })
        );
    }

    #[test]
    fn is_open_ranges_lower_to_single_bound_in_alternation() {
        // `..M` → `subject <= M`, `N..` → `subject >= N`, OR'd like points.
        assert_eq!(
            arm_json(Some("..-0.5 | 2 | 5.."), "", "run.rank"),
            json!({
                "op": "||",
                "l": {
                    "op": "||",
                    "l": {"op": "<=", "l": {"path": "run.rank"}, "r": {"double": -0.5}},
                    "r": {"op": "==", "l": {"path": "run.rank"}, "r": {"int": 2}}
                },
                "r": {"op": ">=", "l": {"path": "run.rank"}, "r": {"int": 5}}
            })
        );
    }

    #[test]
    fn malformed_or_empty_range_lowers_no_expr() {
        // `E-WHEN-RANGE` literals poison the whole pattern (no half-tree).
        for is in ["1..2..3", "3..1", "..", "a..b | 1"] {
            assert!(
                matches!(
                    synth_arm_expr(Some(is), "", "run.rank"),
                    ArmExpr::Lowered(None)
                ),
                "{is}"
            );
        }
    }
}
