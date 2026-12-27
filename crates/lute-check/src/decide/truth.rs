//! One literal read as a solution set over one path.

use super::chain::{chain_literals, connective};
use super::{Chain, Constant, DecideCtx, Decided, DollarBinding, const_side, flip_comparison};
use crate::fact_env::QueryPattern;
use crate::match_check::{DomainValue, infer_domain};
use crate::solution::{
    Kind, PathDomain, REALS, SolutionSet, Truth, covers, domain_value, finite_set, holds_member,
    meet_spans, number_set, number_spans,
};
use cel_parser::ast::{Expr, operators as op};
use cel_parser::reference::Val;
use lute_manifest::types::Type;

/// One literal read with `positive` polarity as a solution set over one
/// path: its key, the path's domain, and the values that make it TRUE.
/// `None` for any other shape — it then constrains nothing.
pub(crate) fn literal_truth(
    expr: &Expr,
    positive: bool,
    ctx: &DecideCtx<'_>,
) -> Option<(String, PathDomain, Truth)> {
    match expr {
        Expr::Select(sel) if sel.test => {
            let path = crate::cel_paths::select_path(expr)?;
            let dom = path_domain(&path, ctx.schema);
            let truth = Truth {
                set: (!positive).then(|| SolutionSet::Values(Default::default())),
                unset: !positive,
            };
            return Some((path, dom, truth));
        }
        Expr::Call(c) if c.target.is_none() => match (c.func_name.as_str(), c.args.as_slice()) {
            (op::LOGICAL_NOT, [a]) => return literal_truth(&a.expr, !positive, ctx),
            (n @ (op::LOGICAL_AND | op::LOGICAL_OR), [_, _]) => {
                return nested_truth(expr, connective(n, positive), positive, ctx);
            }
            (n, [a, b]) if flip_comparison(n).is_some() => {
                return comparison_truth(n, &a.expr, &b.expr, positive, ctx);
            }
            (op::IN, [a, b]) => return in_truth(&a.expr, &b.expr, positive, ctx),
            (n, [a]) if n.eq_ignore_ascii_case("isSet") => {
                let (key, dom) = subject(&a.expr, ctx)?;
                let truth = Truth {
                    set: (!positive).then(|| SolutionSet::Values(Default::default())),
                    unset: !positive,
                };
                return Some((key, dom, truth));
            }
            _ => {}
        },
        Expr::Call(_)
        | Expr::Comprehension(_)
        | Expr::Ident(_)
        | Expr::List(_)
        | Expr::Literal(_)
        | Expr::Map(_)
        | Expr::Select(_)
        | Expr::Struct(_)
        | Expr::Unspecified => {}
    }
    // A bare read of a boolean (or undeclared) path.
    let (key, dom) = subject(expr, ctx)?;
    let boolean = match &dom.kind {
        Kind::Finite(members) => members.iter().all(|m| matches!(m, DomainValue::Bool(_))),
        Kind::Number | Kind::Ints(..) => false,
        Kind::Open => true,
    };
    boolean.then(|| {
        let truth = Truth {
            set: Some(SolutionSet::Values(
                std::iter::once(DomainValue::Bool(positive)).collect(),
            )),
            unset: false,
        };
        (key, dom, truth)
    })
}

/// `S ⋈ c` (either operand order) with `S` a [`subject`] and `c` decided
/// (or `null`, the DSL's `unset`). Under negative polarity the operator is
/// complemented (`!(x > 5)` is `x <= 5` — still false on a non-number).
fn comparison_truth(
    op_name: &str,
    lhs: &Expr,
    rhs: &Expr,
    positive: bool,
    ctx: &DecideCtx<'_>,
) -> Option<(String, PathDomain, Truth)> {
    let (key, dom, other, op_name) = match subject(lhs, ctx) {
        Some((key, dom)) => (key, dom, rhs, op_name),
        None => {
            let (key, dom) = subject(rhs, ctx)?;
            (key, dom, lhs, flip_comparison(op_name)?)
        }
    };
    let op_name = if positive {
        op_name
    } else {
        match op_name {
            op::EQUALS => op::NOT_EQUALS,
            op::NOT_EQUALS => op::EQUALS,
            op::LESS => op::GREATER_EQUALS,
            op::LESS_EQUALS => op::GREATER,
            op::GREATER => op::LESS_EQUALS,
            op::GREATER_EQUALS => op::LESS,
            _ => return None,
        }
    };
    let truth = match const_side(other, ctx)? {
        Constant::Unset => match op_name {
            op::EQUALS => Truth {
                set: Some(SolutionSet::Values(Default::default())),
                unset: true,
            },
            op::NOT_EQUALS => Truth {
                set: None,
                unset: false,
            },
            _ => return None,
        },
        Constant::Value(v) => {
            let set = match (&dom.kind, &v) {
                (Kind::Finite(all), _) => finite_set(all, &domain_value(&v)?, op_name)?,
                (Kind::Number | Kind::Ints(..) | Kind::Open, Decided::Num(n)) => {
                    number_set(op_name, *n)?
                }
                (Kind::Open, _) => match op_name {
                    op::EQUALS => SolutionSet::Values(std::iter::once(domain_value(&v)?).collect()),
                    op::NOT_EQUALS => SolutionSet::Except(v),
                    _ => return None,
                },
                (Kind::Number | Kind::Ints(..), _) => return None,
            };
            Truth {
                set: Some(set),
                unset: op_name == op::NOT_EQUALS,
            }
        }
    };
    Some((key, dom, truth))
}

/// `S in [c, …]` over a finite-domain subject, every element decided (or
/// `null`). `unset` is `in` the list exactly when `null` is listed.
fn in_truth(
    needle: &Expr,
    container: &Expr,
    positive: bool,
    ctx: &DecideCtx<'_>,
) -> Option<(String, PathDomain, Truth)> {
    let (key, dom) = subject(needle, ctx)?;
    let Kind::Finite(all) = &dom.kind else {
        return None;
    };
    let Expr::List(list) = container else {
        return None;
    };
    let mut listed = std::collections::BTreeSet::new();
    let mut null_listed = false;
    for el in &list.elements {
        match const_side(&el.expr, ctx)? {
            Constant::Unset => null_listed = true,
            Constant::Value(v) => {
                listed.extend(domain_value(&v));
            }
        }
    }
    let set = all
        .iter()
        .filter(|m| listed.contains(*m) == positive)
        .cloned()
        .collect();
    let truth = Truth {
        set: Some(SolutionSet::Values(set)),
        unset: null_listed == positive,
    };
    Some((key, dom, truth))
}

/// A nested chain of the OTHER connective (`(x == 'a' || x == 'b')` inside
/// an `&&` chain) whose literals all read ONE finite-domain or number path:
/// its TRUE set is the union (`||`) or intersection (`&&`) of theirs — over
/// a number path a union of intervals (`run.n > 3 || run.n < 3`).
fn nested_truth(
    expr: &Expr,
    chain: Chain,
    positive: bool,
    ctx: &DecideCtx<'_>,
) -> Option<(String, PathDomain, Truth)> {
    let mut literals = Vec::new();
    chain_literals(expr, positive, chain, &mut literals);
    let mut key_dom: Option<(String, PathDomain)> = None;
    let mut truths = Vec::with_capacity(literals.len());
    for (e, p) in literals {
        let (key, dom, truth) = literal_truth(e, p, ctx)?;
        match &key_dom {
            Some((k, _)) if *k != key => return None,
            Some(_) => {}
            None => key_dom = Some((key, dom)),
        }
        truths.push(truth);
    }
    let (key, dom) = key_dom?;
    let any = chain == Chain::Or;
    let set = match &dom.kind {
        Kind::Finite(all) => {
            let holds =
                |t: &Truth, m: &DomainValue| t.set.as_ref().is_none_or(|s| holds_member(s, m));
            SolutionSet::Values(
                all.iter()
                    .filter(|m| {
                        if any {
                            truths.iter().any(|t| holds(t, m))
                        } else {
                            truths.iter().all(|t| holds(t, m))
                        }
                    })
                    .cloned()
                    .collect(),
            )
        }
        Kind::Number | Kind::Ints(..) => SolutionSet::Union(if any {
            truths
                .iter()
                .flat_map(|t| number_spans(t.set.as_ref()))
                .collect()
        } else {
            truths.iter().fold(vec![REALS], |acc, t| {
                meet_spans(&acc, &number_spans(t.set.as_ref()))
            })
        }),
        // A value of any kind may turn up: an ordering errs on a non-number.
        Kind::Open => return None,
    };
    let unset = if any {
        truths.iter().any(|t| t.unset)
    } else {
        truths.iter().all(|t| t.unset)
    };
    let truth = Truth {
        set: Some(set),
        unset,
    };
    Some((key, dom, truth))
}

/// A §9 subject: the `$` bound to a domain, a bound component param, a
/// list-form relational call (`holds('rel', [args])` / `visited('id')` — a
/// never-unset `bool`; `count('rel', [args])` / `countDistinct(…)` — a
/// never-unset numeric value), or a dotted state path. The key is the
/// subject's text; one guard evaluation reads each at one instant, so equal
/// text is an equal value.
fn subject(expr: &Expr, ctx: &DecideCtx<'_>) -> Option<(String, PathDomain)> {
    match expr {
        Expr::Ident(name) if name == "_" => match &ctx.dollar {
            Some(DollarBinding::Domain(d)) => Some(("$".to_string(), PathDomain::of(d))),
            _ => None,
        },
        Expr::Ident(name) => {
            let param = name.strip_prefix(lute_cel::REF_MARKER)?;
            Some((name.clone(), PathDomain::of(ctx.params.get(param)?)))
        }
        Expr::Call(c) if c.target.is_none() => {
            let dom = match c.func_name.as_str() {
                "holds" if crate::cel_resolve::is_profile_fact_query(c) => PathDomain::boolean(),
                crate::cel_resolve::VISITED_FN if c.args.len() == 1 => PathDomain::boolean(),
                "count" | "countDistinct" if crate::cel_resolve::is_profile_fact_query(c) => {
                    PathDomain {
                        kind: Kind::Number,
                        maybe_unset: false,
                    }
                }
                _ => return None,
            };
            Some((ground_text(expr, ctx)?, dom))
        }
        _ => {
            let path = state_path(expr)?;
            let dom = path_domain(&path, ctx.schema);
            Some((path, dom))
        }
    }
}

/// A dotted `a.b.c` state path — never a bare identifier (a comprehension
/// variable, the §2.3 placeholder), a `has()` test, or a path rooted at `$`
/// or a param marker.
pub(crate) fn state_path(expr: &Expr) -> Option<String> {
    let Expr::Select(sel) = expr else {
        return None;
    };
    if sel.test {
        return None;
    }
    let base = match &sel.operand.expr {
        Expr::Ident(root) if root != "_" && !root.starts_with(lute_cel::REF_MARKER) => root.clone(),
        operand => state_path(operand)?,
    };
    Some(format!("{base}.{}", sel.field))
}

/// A state path's domain: [`infer_domain`]'s for a declared path, else the
/// declared type of a field under a declared record/map (which may be
/// absent — maybe unset), else open.
fn path_domain(path: &str, schema: &crate::StateView) -> PathDomain {
    let info = infer_domain(Some(path), schema);
    if info.resolved {
        return PathDomain::of(&info);
    }
    let kind = match crate::set_op::resolve_type(path, schema) {
        Some(Type::Bool) => Kind::Finite(vec![DomainValue::Bool(true), DomainValue::Bool(false)]),
        Some(Type::Enum(members)) => {
            Kind::Finite(members.iter().cloned().map(DomainValue::Str).collect())
        }
        Some(Type::Int | Type::Double) => Kind::Number,
        _ => Kind::Open,
    };
    PathDomain {
        kind,
        maybe_unset: true,
    }
}

/// The canonical text of a relational query in the list form: its function,
/// its pattern and, for `countDistinct`, its column — each is a value of its
/// own. The pattern is shared with the fact envelope, so equivalent
/// bare/quoted spellings use one key throughout decidability.
fn ground_text(expr: &Expr, ctx: &DecideCtx<'_>) -> Option<String> {
    if let Expr::Call(c) = expr
        && matches!(c.func_name.as_str(), "holds" | "count" | "countDistinct")
        && crate::cel_resolve::is_profile_fact_query(c)
    {
        if c.func_name == "holds" {
            return QueryPattern::from_call(c)
                .map(|q| format!("holds{}", crate::fact_env::subject_text(c, &q)));
        }
        return crate::fact_env::count_query(c).map(|(q, column)| {
            let text = crate::fact_env::subject_text(c, &q);
            match column {
                None => format!("count{text}"),
                Some(column) => format!("countDistinct{text}{column}"),
            }
        });
    }
    match expr {
        Expr::Ident(name) if name == "_" && ctx.dollar.is_some() => None,
        Expr::Ident(name) => Some(name.clone()),
        Expr::Literal(Val::String(s)) => Some(format!("'{s}'")),
        Expr::Literal(Val::Int(i)) => Some(i.to_string()),
        Expr::Literal(Val::UInt(u)) => Some(u.to_string()),
        Expr::Literal(Val::Boolean(b)) => Some(b.to_string()),
        Expr::Select(_) => state_path(expr),
        Expr::Call(c) if c.target.is_none() => {
            let args: Option<Vec<String>> =
                c.args.iter().map(|a| ground_text(&a.expr, ctx)).collect();
            Some(format!("{}({})", c.func_name, args?.join(",")))
        }
        _ => None,
    }
}

/// dsl 0.27.0 §4: `S ⋈ n` (either operand order) over a subject whose
/// whole-number range the schema knows (`clock.weekday`, a finite clock's
/// `clock.index` and day path): **false** when no whole number in range
/// satisfies it — its negation holds for every value, so `run.night == 2`
/// past a one-night clock's end — and **true** when every one does and the
/// subject is never unset.
pub(crate) fn decide_int_range_cmp(
    op_name: &str,
    lhs: &Expr,
    rhs: &Expr,
    ctx: &DecideCtx<'_>,
) -> Option<Decided> {
    let (_, dom, truth) = comparison_truth(op_name, lhs, rhs, true, ctx)?;
    if !matches!(dom.kind, Kind::Ints(..)) {
        return None;
    }
    if covers(&dom, std::slice::from_ref(&truth)) {
        return Some(Decided::Bool(true));
    }
    let (_, dom, negated) = comparison_truth(op_name, lhs, rhs, false, ctx)?;
    covers(&dom, std::slice::from_ref(&negated)).then_some(Decided::Bool(false))
}
