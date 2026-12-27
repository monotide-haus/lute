//! A guard slot decided without and with facts, and its relational queries.

use std::collections::BTreeMap;
use std::path::Path;

use super::reasons::{excluded_reason, guaranteed_reason, starved_reason};
use super::{Atom, Guards, HoldsOutcome, SlotVerdict};
use crate::cel_expand::{DefTable, expand_cel};
use crate::check::FoldedEnv;
use crate::decide::{
    DecideCtx, Decided, DollarBinding, analyze_literal_comparisons, and_chain_holds, decide,
    exclusive_pairs,
};
use crate::fact_env::{FactEnv, FactScope, HoldsVerdict, QueryPattern};
use crate::match_check::DomainInfo;
use cel_parser::ast::{Expr, operators as op};
use lute_core_span::Span;
use lute_syntax::ast::CelSlot;

impl<'a> Guards<'a> {
    pub(crate) fn new(
        path: &'a Path,
        folded: &'a FoldedEnv,
        env: &'a FactEnv,
        params: &'a BTreeMap<String, DomainInfo>,
    ) -> Self {
        Guards {
            path,
            defs: DefTable {
                bodies: &folded.def_bodies,
                params: &folded.env.def_params,
            },
            def_types: &folded.env.def_types,
            schema: &folded.env.state,
            vocab: &folded.env.rel_vocab,
            env,
            params,
            scopes: &folded.env.occasion_scopes,
        }
    }

    /// This environment over `schema` — a kind or `for=` beat's own
    /// ([`FoldedEnv::env_at`]).
    pub(crate) fn over(&self, schema: &'a crate::StateView) -> Guards<'a> {
        Guards {
            path: self.path,
            defs: DefTable {
                bodies: self.defs.bodies,
                params: self.defs.params,
            },
            def_types: self.def_types,
            schema,
            vocab: self.vocab,
            env: self.env,
            params: self.params,
            scopes: self.scopes,
        }
    }

    /// dsl 0.28.0: a beat's or entry's `when`: decided once per member of
    /// `members` (a kind or `for=` beat's), each with `occasion.target` bound
    /// to it, when it reads the member at all; else as one condition.
    pub(crate) fn eval_when(
        &self,
        when: &CelSlot,
        members: Option<&[String]>,
    ) -> Option<SlotVerdict> {
        let expanded = self.expand(when)?;
        match members.filter(|ms| {
            !ms.is_empty() && lute_manifest::semantics::occasion_bind::mentions_target(&expanded)
        }) {
            Some(members) => self.eval_members(&expanded, when.span, None, members),
            None => self.eval_bound(&expanded, when.span, None),
        }
    }

    fn eval_members(
        &self,
        expanded: &str,
        span: Span,
        dollar: Option<&DomainInfo>,
        members: &[String],
    ) -> Option<SlotVerdict> {
        members
            .iter()
            .map(|m| {
                let bound = crate::occasion_bind::instantiate(expanded, m);
                Some((m.clone(), self.eval_bound(&bound, span, dollar)?))
            })
            .collect::<Option<Vec<_>>>()
            .map(SlotVerdict::over)
    }

    fn ctx<'c>(&'c self, dollar: Option<&'c DomainInfo>, span: Span, facts: bool) -> DecideCtx<'c> {
        DecideCtx {
            schema: self.schema,
            dollar: dollar.map(DollarBinding::Domain),
            params: self.params,
            facts: facts.then_some(FactScope {
                env: self.env,
                vocab: self.vocab,
                path: self.path,
                span,
                wip: false,
            }),
        }
    }

    /// Decide `slot` without and with facts, `dollar` being the enclosing
    /// `<match>` subject's domain (arm tests only). `None` for an empty or
    /// unparseable guard (already reported elsewhere) — never a guess.
    pub(crate) fn eval(&self, slot: &CelSlot, dollar: Option<&DomainInfo>) -> Option<SlotVerdict> {
        let expanded = self.expand(slot)?;
        // A slot of a kind or `for=` beat that names facts of the member is
        // decided member by member, the whole condition each time.
        match self
            .scopes
            .members_at(slot.span.byte_start, slot.span.byte_end)
            .filter(|_| crate::occasion_bind::binds_target(&expanded))
        {
            Some(members) => self.eval_members(&expanded, slot.span, dollar, members),
            None => self.eval_bound(&expanded, slot.span, dollar),
        }
    }

    pub(crate) fn expand(&self, slot: &CelSlot) -> Option<String> {
        if slot.raw.trim().is_empty() {
            return None;
        }
        let mut stack = Vec::new();
        Some(
            expand_cel(&slot.raw, &self.defs, Some("$"), &mut stack)
                .unwrap_or_else(|_| slot.raw.clone()),
        )
    }

    pub(crate) fn eval_bound(
        &self,
        expanded: &str,
        span: Span,
        dollar: Option<&DomainInfo>,
    ) -> Option<SlotVerdict> {
        let mut arena = lute_cel::CelArena::default();
        let handle = lute_cel::parse_slot_marked_refs(&mut arena, expanded)?;
        let expr = &arena.get(handle)?.expr;
        // A bare root read here is a member named like a state root, already
        // refused where it is declared: the guard means nothing to judge.
        if crate::cel_paths::collect_path_uses(expr)
            .iter()
            .any(|u| !u.path.contains('.') && self.schema.is_faulty(&u.path))
        {
            return None;
        }
        let with_ctx = self.ctx(dollar, span, true);
        let mut atoms = Vec::new();
        collect_atoms(expr, &with_ctx, false, &mut atoms);
        let (required, absent) = and_chain_holds(expr);
        let exclusive = exclusive_pairs(&required, self.vocab)
            .into_iter()
            .map(|(a, b)| {
                format!(
                    "`{a}` and `{b}` can never hold together (`{}` excludes `{}`, dsl 0.25.0 §1)",
                    a.relation, b.relation
                )
            })
            .collect();
        let redundant = absent
            .iter()
            .map(|n| {
                let p = required.iter().find(|p| {
                    !exclusive_pairs(&[(*p).clone(), n.clone()], self.vocab).is_empty()
                })?;
                Some(format!(
                    "`!holds{n}` follows from this guard's `holds{p}`: `{}` excludes `{}` \
                     (dsl 0.25.0 §1)",
                    p.relation, n.relation
                ))
            })
            .collect();
        let with = decide(expr, &with_ctx);
        let wip = self.env.wip.is_some() && matches!(with, Some(Decided::Bool(_))) && {
            let mut wip_ctx = self.ctx(dollar, span, true);
            if let Some(scope) = &mut wip_ctx.facts {
                scope.wip = true;
            }
            decide(expr, &wip_ctx) != with
        };
        Some(SlotVerdict {
            base: decide(expr, &self.ctx(dollar, span, false)),
            with,
            atoms,
            wip,
            exclusive,
            redundant,
            members: Vec::new(),
        })
    }

    /// `true` iff `slot` decides `value` with the fact envelope in scope —
    /// and, under `--wip` (dsl 0.26.0 §2.6), not only for want of producers
    /// not written yet.
    pub(crate) fn decides_to(&self, slot: &CelSlot, value: bool) -> bool {
        self.eval(slot, None)
            .is_some_and(|v| v.with == Some(Decided::Bool(value)) && !v.wip)
    }

    /// dsl 0.5.2 §2.3 / 0.26.0: a load-bearing literal comparison — `S ==
    /// 'unset'` or a string outside `S`'s domain — already roots the dead
    /// guard per file (`E-UNSET-LITERAL` / `E-WHEN-LITERAL-DOMAIN`); the
    /// dead-arm derivative is owned by it here too.
    pub(crate) fn literal_owns(&self, slot: &CelSlot, dollar: Option<&DomainInfo>) -> bool {
        let a =
            analyze_literal_comparisons(&slot.raw, &self.defs, &self.ctx(dollar, slot.span, true));
        a.owns_dead_guard()
    }
}

/// Collect every relational query of a guard, in source order: each well-shaped
/// list-form `holds('rel', [args])` with its verdict, and each
/// `count('rel', [args]) ⋈ n` comparison the interval decides. Recurses like
/// `cel_resolve::check_fact_queries` (operator args, list elements, select
/// operands, `validAt`'s time argument).
fn collect_atoms(expr: &Expr, ctx: &DecideCtx<'_>, negated: bool, out: &mut Vec<Atom>) {
    match expr {
        Expr::Call(c) => {
            if crate::cel_resolve::is_profile_fact_query(c) {
                if c.func_name == "holds" {
                    if let Some(scope) = &ctx.facts
                        && let Some(pattern) = QueryPattern::from_call(c)
                    {
                        let verdict = match scope.holds(&pattern) {
                            HoldsVerdict::Impossible => HoldsOutcome::Impossible(
                                scope
                                    .defeat(&pattern)
                                    .map(|(head, denied)| {
                                        format!(
                                            "`{head}` can only come from a rule that needs \
                                                 `not {denied}`, and `{denied}` holds throughout \
                                                 every run (a seed nothing removes, or derived \
                                                 from such seeds)"
                                        )
                                    })
                                    .or_else(|| starved_reason(&pattern, &scope.starved(&pattern))),
                            ),
                            HoldsVerdict::Guaranteed(m) => {
                                HoldsOutcome::Guaranteed(guaranteed_reason(m))
                            }
                            HoldsVerdict::Excluded(m) => HoldsOutcome::Excluded(
                                excluded_reason(&pattern, m),
                                m.fact.relation.clone(),
                            ),
                            HoldsVerdict::Possible => HoldsOutcome::Possible,
                        };
                        out.push(Atom::Holds {
                            pattern,
                            verdict,
                            negated,
                        });
                    }
                } else if c.func_name == "validAt" {
                    if let Some(t) = c.args.get(2) {
                        collect_atoms(&t.expr, ctx, negated, out);
                    }
                } else if ctx.facts.is_some() {
                    out.push(Atom::Undecided);
                }
                return;
            }
            let is_cmp = [
                op::GREATER,
                op::GREATER_EQUALS,
                op::LESS,
                op::LESS_EQUALS,
                op::EQUALS,
                op::NOT_EQUALS,
            ]
            .contains(&c.func_name.as_str());
            if is_cmp
                && c.args.len() == 2
                && let Some((side, atom)) =
                    count_atom(expr, &c.args[0].expr, &c.args[1].expr, ctx, negated)
            {
                // One entry per count query, decided or not, so that the
                // queries of a condition line up across its members: walk
                // both sides, then fill in the decided one.
                let mut at = [out.len(); 2];
                collect_atoms(&c.args[0].expr, ctx, negated, out);
                at[1] = out.len();
                collect_atoms(&c.args[1].expr, ctx, negated, out);
                out[at[side]] = atom;
                return;
            }
            if let Some(t) = &c.target {
                collect_atoms(&t.expr, ctx, negated, out);
            }
            let flip = negated != (c.func_name == op::LOGICAL_NOT);
            for a in &c.args {
                collect_atoms(&a.expr, ctx, flip, out);
            }
        }
        Expr::List(list) => {
            for el in &list.elements {
                collect_atoms(&el.expr, ctx, negated, out);
            }
        }
        Expr::Select(sel) => collect_atoms(&sel.operand.expr, ctx, negated, out),
        Expr::Comprehension(_)
        | Expr::Map(_)
        | Expr::Struct(_)
        | Expr::Ident(_)
        | Expr::Literal(_)
        | Expr::Unspecified => {}
    }
}

/// A `count(P) ⋈ n` / `countDistinct(P, V) ⋈ n` comparison (either operand
/// order) the interval decides, with the side (`0` or `1`) its query is on.
fn count_atom(
    cmp: &Expr,
    a: &Expr,
    b: &Expr,
    ctx: &DecideCtx<'_>,
    negated: bool,
) -> Option<(usize, Atom)> {
    let scope = ctx.facts.as_ref()?;
    let (at, (pattern, column)) = [a, b].into_iter().enumerate().find_map(|(at, side)| {
        let Expr::Call(c) = side else { return None };
        Some((at, crate::fact_env::count_query(c)?))
    })?;
    let interval = scope.count_in(&pattern, column)?;
    let Some(Decided::Bool(value)) = decide(cmp, ctx) else {
        return None;
    };
    let atom = Atom::Count {
        pattern,
        column,
        interval,
        value,
        negated,
    };
    Some((at, atom))
}
