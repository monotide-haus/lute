//! Whether one condition implies another, conjunct by conjunct.

use super::chain::{chain_literals, same_expr};
use super::truth::{literal_truth, state_path};
use super::{Chain, DecideCtx, Decided, decide, parse_expanded};
use crate::cel_expand::DefTable;
use cel_parser::ast::{CallExpr, Expr, IdedExpr, operators as op};

/// Whether `cond` (its parts, joined by `&&`; none is `true`) implies
/// `goal`, judged one `&&` conjunct of `goal` at a time after `@def`
/// expansion. A conjunct is implied when `cond` has it as a conjunct of its
/// own (the same expression, the same polarity — whatever operators it
/// uses) or `cond && !conjunct` decides false. It is shown NOT implied when
/// `cond && !conjunct` decides true, or stays undecided although a state
/// satisfying it can be named: every literal of it is one [`decide`]
/// models per path (so the per-path chain rule would have refuted it), or
/// the conjunct reads nothing `cond` reads (so a state satisfying `cond`
/// can still falsify it).
///
/// `Some(false)` when some conjunct is shown not implied, `Some(true)` when
/// every one is implied, `None` otherwise — a conjunct over an operator the
/// decider cannot model (`user.runs % 6 >= 4`) that `cond` also reads.
pub(crate) fn implies_slot(
    cond: &[&str],
    goal: &str,
    defs: &DefTable<'_>,
    ctx: &DecideCtx<'_>,
) -> Option<bool> {
    let joined = if cond.is_empty() {
        "true".to_string()
    } else {
        cond.iter()
            .map(|p| format!("({p})"))
            .collect::<Vec<_>>()
            .join(" && ")
    };
    let mut arena = lute_cel::CelArena::default();
    let cond_handle = parse_expanded(&joined, defs, &mut arena)?;
    let goal_handle = parse_expanded(goal, defs, &mut arena)?;
    let cond = &arena.get(cond_handle)?.expr;
    let goal = &arena.get(goal_handle)?.expr;
    let mut own = Vec::new();
    chain_literals(cond, true, Chain::And, &mut own);
    let mut conjuncts = Vec::new();
    chain_literals(goal, true, Chain::And, &mut conjuncts);
    let mut cond_reads = Reads::default();
    cond_reads.collect(cond);
    let mut verdict = Some(true);
    for (conjunct, positive) in conjuncts {
        if own
            .iter()
            .any(|(e, p)| *p == positive && same_expr(e, conjunct))
        {
            continue;
        }
        let falsified = if positive {
            ided_call(op::LOGICAL_NOT, vec![conjunct.clone()])
        } else {
            conjunct.clone()
        };
        let probe = ided_call(op::LOGICAL_AND, vec![cond.clone(), falsified]);
        match decide(&probe, ctx) {
            Some(Decided::Bool(false)) => continue,
            Some(Decided::Bool(true)) => return Some(false),
            Some(_) => verdict = None,
            None => {
                let mut literals = Vec::new();
                chain_literals(&probe, true, Chain::And, &mut literals);
                let modelled = literals
                    .iter()
                    .all(|(e, p)| literal_truth(e, *p, ctx).is_some() || decide(e, ctx).is_some());
                let mut reads = Reads::default();
                reads.collect(conjunct);
                if modelled || reads.disjoint(&cond_reads) {
                    return Some(false);
                }
                verdict = None;
            }
        }
    }
    verdict
}

/// A call node with placeholder ids — [`decide`] never reads ids.
fn ided_call(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call(CallExpr {
        func_name: name.to_string(),
        target: None,
        args: args
            .into_iter()
            .map(|expr| IdedExpr { id: 0, expr })
            .collect(),
    })
}

/// What an expression reads, for [`implies_slot`]'s independence test:
/// its state paths and bare identifiers; any relational query reads the one
/// fact store (rules may tie two facts), `visited` the one history, and a
/// shape it cannot see into reads everything.
#[derive(Default)]
struct Reads {
    keys: std::collections::BTreeSet<String>,
    everything: bool,
}

impl Reads {
    fn collect(&mut self, expr: &Expr) {
        lute_cel::walk(expr, &mut |node| {
            let lute_cel::Node::Expr(expr) = node else {
                return lute_cel::Flow::Continue;
            };
            match expr {
                Expr::Literal(_) => lute_cel::Flow::Skip,
                Expr::Ident(name) => {
                    self.keys.insert(name.clone());
                    lute_cel::Flow::Skip
                }
                Expr::Select(_) => {
                    if let Some(path) = state_path(expr) {
                        self.keys.insert(path);
                        lute_cel::Flow::Skip
                    } else {
                        lute_cel::Flow::Continue
                    }
                }
                Expr::Call(c) if c.func_name.starts_with(lute_cel::REF_MARKER) => {
                    self.everything = true;
                    lute_cel::Flow::Skip
                }
                Expr::Call(c) if crate::cel_resolve::is_profile_fact_query(c) => {
                    self.keys.insert("holds()".to_string());
                    lute_cel::Flow::Skip
                }
                Expr::Call(c) if c.func_name == crate::cel_resolve::VISITED_FN => {
                    self.keys.insert("visited()".to_string());
                    lute_cel::Flow::Skip
                }
                Expr::Call(_) | Expr::List(_) => lute_cel::Flow::Continue,
                Expr::Map(_) | Expr::Struct(_) | Expr::Comprehension(_) | Expr::Unspecified => {
                    self.everything = true;
                    lute_cel::Flow::Skip
                }
            }
        });
    }

    fn disjoint(&self, other: &Reads) -> bool {
        !self.everything && !other.everything && self.keys.is_disjoint(&other.keys)
    }
}
