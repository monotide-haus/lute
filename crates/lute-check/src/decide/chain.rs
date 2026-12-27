//! `&&` / `||` chains: flattening, the per-path rule and shared conjuncts.

use std::collections::BTreeMap;

use super::truth::literal_truth;
use super::{Chain, DecideCtx};
use crate::fact_env::{GroundFact, QueryPattern};
use crate::match_check::DomainValue;
use crate::rel_schema::RelVocab;
use crate::solution::{Kind, PathDomain, SolutionSet, Truth, covers, holds_member, number_spans};
use cel_parser::ast::{Expr, IdedExpr, operators as op};

/// dsl 0.23.0 §9: an `&&` / `||` chain decided per path. Its operands are
/// flattened ([`chain_literals`]) and read as solution sets over one path
/// each ([`literal_truth`]); for some path with at least two of them —
///
/// - an `||` chain holds in every state when their TRUE sets cover every
///   value the path can take (`run.n < 5 || run.n >= 5`);
/// - an `&&` chain fails in every state when their FALSE sets do — the TRUE
///   sets of their negations (`run.n > 5 && run.n < 3`, `x && !x`,
///   `run.slot == 'a' && run.slot == 'b'`).
///
/// "Every value" includes `unset` for a maybe-unset path and every kind of
/// value for an undeclared one, and an operand that ERRS on a value (an
/// ordering on `unset`) is neither true nor false there — so a verdict is
/// the chain's actual value, never merely "not true" (`solution::covers`).
/// A single operand per path is left to R1–R5.
pub(crate) fn decide_chain(args: &[IdedExpr], chain: Chain, ctx: &DecideCtx<'_>) -> bool {
    let mut literals = Vec::new();
    for a in args {
        chain_literals(&a.expr, true, chain, &mut literals);
    }
    let negate = chain == Chain::And;
    let mut by_path: BTreeMap<String, (PathDomain, Vec<Truth>)> = BTreeMap::new();
    for (expr, positive) in literals {
        if let Some((key, dom, truth)) = literal_truth(expr, positive != negate, ctx) {
            if let Some(any) = crate::fact_env::some_member_text(&key)
                && let Some(low) = from_the_bottom(&dom, &truth)
            {
                by_path
                    .entry(any)
                    .or_insert_with(|| (dom.clone(), Vec::new()))
                    .1
                    .push(low);
            }
            by_path
                .entry(key)
                .or_insert_with(|| (dom, Vec::new()))
                .1
                .push(truth);
        }
    }
    by_path
        .values()
        .any(|(dom, truths)| truths.len() > 1 && covers(dom, truths))
        || ctx.facts.is_some_and(|scope| {
            !exclusive_pairs(&literals_needed(args, chain), scope.vocab).is_empty()
        })
}

/// What `truth`, of a fact query about the bound member, also says of the
/// same query about "some member". The member's own is never above that one
/// (no fact for any member is none for this one; a count is at least this
/// one's), so only the part of the truth that reaches down to the bottom
/// carries over.
fn from_the_bottom(dom: &PathDomain, truth: &Truth) -> Option<Truth> {
    let set = match &dom.kind {
        Kind::Finite(_) => {
            let set = truth.set.as_ref()?;
            let (no, yes) = (DomainValue::Bool(false), DomainValue::Bool(true));
            (holds_member(set, &no) && !holds_member(set, &yes))
                .then(|| SolutionSet::Values(std::iter::once(no).collect()))?
        }
        Kind::Number | Kind::Ints(..) => {
            let spans: Vec<_> = number_spans(truth.set.as_ref())
                .into_iter()
                .filter(|&(lo, lo_inc, ..)| lo < 0.0 || (lo == 0.0 && lo_inc))
                .collect();
            (!spans.is_empty()).then_some(SolutionSet::Union(spans))?
        }
        Kind::Open => return None,
    };
    Some(Truth {
        set: Some(set),
        unset: false,
    })
}

/// dsl 0.25.0 §1: the ground `holds(F)` literals a chain needs TRUE — as
/// written in an `&&` chain, negated in an `||` chain (`!holds(A) ||
/// !holds(B)` needs `A` and `B` for its false outcome).
fn literals_needed(args: &[IdedExpr], chain: Chain) -> Vec<GroundFact> {
    let mut literals = Vec::new();
    for a in args {
        chain_literals(&a.expr, true, chain, &mut literals);
    }
    literals
        .into_iter()
        .filter(|(_, positive)| *positive == (chain == Chain::And))
        .filter_map(|(e, _)| held_ground(e))
        .collect()
}

/// The ground fact of a `holds(F)` call, `None` for anything else (a
/// pattern with `_`, including the `$` of a `<match>` arm).
pub(crate) fn held_ground(e: &Expr) -> Option<GroundFact> {
    let Expr::Call(c) = e else {
        return None;
    };
    if c.func_name != "holds" || !crate::cel_resolve::is_profile_fact_query(c) {
        return None;
    }
    QueryPattern::from_call(c)?.ground()
}

/// dsl 0.25.0 §1: every pair of `facts` that can never hold together — the
/// same arguments over relations one of which `excludes:` the other.
pub(crate) fn exclusive_pairs(
    facts: &[GroundFact],
    vocab: &RelVocab,
) -> Vec<(GroundFact, GroundFact)> {
    let mut out = Vec::new();
    for (i, a) in facts.iter().enumerate() {
        for b in &facts[i + 1..] {
            if a.args == b.args
                && vocab
                    .relations
                    .get(&a.relation)
                    .is_some_and(|d| d.args.len() == a.args.len())
                && vocab.excludes(&a.relation, &b.relation)
            {
                out.push((a.clone(), b.clone()));
            }
        }
    }
    out
}

/// dsl 0.25.0 §1: the ground `holds(F)` conjuncts of a guard's top-level
/// `&&` chain, as `(required, negated)` — the facts it needs and those it
/// needs absent (`!holds(F)`).
pub(crate) fn and_chain_holds(expr: &Expr) -> (Vec<GroundFact>, Vec<GroundFact>) {
    let mut literals = Vec::new();
    chain_literals(expr, true, Chain::And, &mut literals);
    let (mut pos, mut neg) = (Vec::new(), Vec::new());
    for (e, positive) in literals {
        if let Some(f) = held_ground(e) {
            if positive {
                pos.push(f);
            } else {
                neg.push(f);
            }
        }
    }
    (pos, neg)
}

/// How `goal` is written among `guards`' own `&&` conjuncts: `Some(true)`
/// when each of its conjuncts is one of theirs — the same expression with the
/// same polarity, whatever operators it uses — `Some(false)` when one of
/// theirs negates one of its, `None` otherwise.
pub(crate) fn stated(guards: &[Expr], goal: &Expr) -> Option<bool> {
    let mut own = Vec::new();
    for guard in guards {
        chain_literals(guard, true, Chain::And, &mut own);
    }
    let mut wanted = Vec::new();
    chain_literals(goal, true, Chain::And, &mut wanted);
    let has = |goal: &Expr, positive: bool| {
        own.iter()
            .any(|(e, p)| *p == positive && same_expr(e, goal))
    };
    if wanted.iter().all(|(e, p)| has(e, *p)) {
        Some(true)
    } else if wanted.iter().any(|(e, p)| has(e, !*p)) {
        Some(false)
    } else {
        None
    }
}

/// Flatten one operand of a `chain` into its literals with their polarity
/// (`true` = as written), pushing `!` inward by De Morgan — which CEL's
/// commutative, error-absorbing `&&`/`||` preserve: inside an `&&` chain,
/// `!(a || b)` contributes `!a` and `!b`.
pub(crate) fn chain_literals<'e>(
    expr: &'e Expr,
    positive: bool,
    chain: Chain,
    out: &mut Vec<(&'e Expr, bool)>,
) {
    match expr {
        Expr::Call(c) if c.target.is_none() => match (c.func_name.as_str(), c.args.as_slice()) {
            (op::LOGICAL_NOT, [a]) => return chain_literals(&a.expr, !positive, chain, out),
            (n @ (op::LOGICAL_AND | op::LOGICAL_OR), [a, b])
                if connective(n, positive) == chain =>
            {
                chain_literals(&a.expr, positive, chain, out);
                chain_literals(&b.expr, positive, chain, out);
                return;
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
    out.push((expr, positive));
}

/// The connective `&&`/`||` (`name`) acts as under `positive` polarity.
pub(crate) fn connective(name: &str, positive: bool) -> Chain {
    if (name == op::LOGICAL_AND) == positive {
        Chain::And
    } else {
        Chain::Or
    }
}

/// The same expression, node ids aside. A map, struct or comprehension is
/// never judged the same (it only makes a conjunct look unshared).
pub(crate) fn same_expr(a: &Expr, b: &Expr) -> bool {
    let all = |xs: &[IdedExpr], ys: &[IdedExpr]| {
        xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| same_expr(&x.expr, &y.expr))
    };
    match (a, b) {
        (Expr::Literal(x), Expr::Literal(y)) => x == y,
        (Expr::Ident(x), Expr::Ident(y)) => x == y,
        (Expr::Select(x), Expr::Select(y)) => {
            x.field == y.field && x.test == y.test && same_expr(&x.operand.expr, &y.operand.expr)
        }
        (Expr::Call(x), Expr::Call(y)) => {
            x.func_name == y.func_name
                && match (&x.target, &y.target) {
                    (None, None) => true,
                    (Some(s), Some(t)) => same_expr(&s.expr, &t.expr),
                    _ => false,
                }
                && all(&x.args, &y.args)
        }
        (Expr::List(x), Expr::List(y)) => all(&x.elements, &y.elements),
        _ => false,
    }
}
