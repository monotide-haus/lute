//! `<match>` blocks: arm forks, subject narrowing and exhaustive subjects.

use super::presence::{is_choicelog, is_declared, proven};
use super::reads::check_reads;
use super::{Flow, Scope, Walk, apply_condition, join_flows};
use lute_core_span::Span;
use lute_syntax::ast::{Arm, Match, Node};

/// Recursively collect the subject `Span` of every domain-exhaustive
/// `<match>` reachable from `nodes` (arms recursed through exactly like
/// [`walk_nodes`]/[`walk_match`] above — `Branch`/`Hub` choice bodies,
/// `On`/`Objective` bodies, nested `Match` arm bodies; a `Timeline` clip can
/// only be a `Set`/`Directive`, never a nested `Match`, matching
/// `walk_timeline`'s own shape).
///
/// Mirrors `check.rs`'s own `Walker::walk` traversal, which collects this
/// SAME span set (`exhaustive_subject_spans`) to drive
/// `suppress_exhaustive_subject_reads` (T4.4/T4.6 carry-forward): a `<match
/// on>` subject that reads maybe-unset is nonetheless SAFE when the match is
/// exhaustive (every case, including "unset", is handled by an arm) — the
/// read can never escape unhandled, so standalone `check()` never reports
/// `E-MAYBE-UNSET` for it.
///
/// Exposed so any OTHER consumer that independently re-derives
/// `check_definite_assignment`'s raw `reads`/diagnostics (connectivity T11's
/// project-envelope reconciliation, `lute-cli::run_check_project`) can apply
/// the IDENTICAL exemption before treating a read as "entry-dependent" —
/// otherwise a subject read `check()` proves safe would wrongly re-enter the
/// project-wide read set and risk a false `E-STATE-MAYBE-UNAVAILABLE`,
/// violating the dsl §7 soundness invariant (a project run must never newly
/// error a file single-file `check` reports clean).
pub fn exhaustive_match_subject_spans(nodes: &[Node], cx: &Scope<'_>) -> Vec<Span> {
    let mut spans = Vec::new();
    collect_exhaustive_spans(nodes, cx, &mut spans);
    spans
}

fn collect_exhaustive_spans(nodes: &[Node], cx: &Scope<'_>, spans: &mut Vec<Span>) {
    for node in nodes {
        match node {
            Node::Branch(b) => {
                for choice in &b.choices {
                    collect_exhaustive_spans(&choice.body, cx, spans);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies() {
                    collect_exhaustive_spans(b, cx, spans);
                }
            }
            Node::On(o) => collect_exhaustive_spans(&o.body, cx, spans),
            Node::Objective(o) => collect_exhaustive_spans(&o.body, cx, spans),
            Node::Match(m) => {
                let (subject, info) = resolve_subject(m, cx);
                if crate::match_check::is_exhaustive_resolved(
                    m,
                    subject.as_deref(),
                    &info,
                    cx.schema,
                ) || crate::match_check::handles_unset_resolved(m, subject.as_deref(), cx.schema)
                {
                    spans.push(m.subject.span);
                }
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            collect_exhaustive_spans(body, cx, spans);
                        }
                    }
                }
            }
            Node::Line(_)
            | Node::Set(_)
            | Node::Directive(_)
            | Node::Timeline(_)
            | Node::Assert(_)
            | Node::Retract(_) => {}
        }
    }
}

/// `m`'s subject resolved for domain inference in `cx`
/// ([`crate::match_check::resolve_subject`]).
fn resolve_subject(m: &Match, cx: &Scope<'_>) -> (Option<String>, crate::match_check::DomainInfo) {
    crate::match_check::resolve_subject(m, &cx.defs, cx.def_types, cx.schema)
}

impl Walk<'_, '_> {
    /// A `<match>`: the `on=` subject is checked for value-reads (it dominates
    /// every arm) but its position is NOT treated as a proving guard — a
    /// subject `has(p)`/`isSet(p)` must never add `p` to the block-surviving
    /// set or the arm bases (that would leak an unproven path past a
    /// non-exhaustive fall-through and survive `intersect_all` on exhaustive
    /// matches). Each `<when>`/`<otherwise>` still forks; join = intersection
    /// of the arms only when an `<otherwise>` makes the match exhaustive, else
    /// with the pre-block set too.
    ///
    /// dsl 0.23.1 (ashen N3): an arm NARROWS a plain state-path subject.
    /// Inside `<when is="x">` (no `unset` alternative) the subject equals a
    /// named value, so it is set; once an arm has taken every unset value
    /// (`is="unset"` with no narrowing `test`), every later arm and the
    /// `<otherwise>` see it set. The proof is arm-local (`available` only,
    /// never `writes`). dsl 0.24.0: a `@def` subject whose body is one state
    /// path narrows that path.
    pub(crate) fn match_arms(&mut self, m: &Match, flow: &mut Option<Flow>) {
        let cx = self.cx;
        // Subject is a value-read check only; subject-position guards do NOT
        // prove.
        if let Some(f) = flow.as_ref() {
            check_reads(
                &m.subject,
                cx,
                &f.available,
                &f.stale,
                &mut self.diags,
                &mut self.reads,
            );
        }

        let (resolved, mut info) = resolve_subject(m, cx);
        // dsl 0.28.0 (T3-61): a subject set on this path (a branch's pick
        // record after it) needs no `unset` arm to make the match exhaustive.
        if let (Some(p), Some(f)) = (resolved.as_deref(), flow.as_ref())
            && proven(p, &f.available, &[], cx.schema)
        {
            info.maybe_unset = false;
        }
        let exhaustive =
            crate::match_check::is_exhaustive_resolved(m, resolved.as_deref(), &info, cx.schema);
        let subject = resolved.filter(|p| is_declared(p, cx.schema) && !is_choicelog(p));
        let mut unset_taken = false;
        let mut arm_finals: Vec<Option<Flow>> = Vec::new();
        for arm in &m.arms {
            let mut branch = flow.clone();
            match arm {
                Arm::When { is, test, body, .. } => {
                    if let Some(b) = branch.as_mut() {
                        if let Some(p) = &subject
                            && (unset_taken
                                || crate::match_check::is_pattern_proves_set(is.as_ref(), Some(p)))
                        {
                            b.available.insert(p.clone());
                        }
                        apply_condition(
                            test,
                            cx,
                            &mut b.available,
                            &b.stale,
                            &mut self.diags,
                            &mut self.reads,
                        );
                    }
                    self.nodes(body, &mut branch);
                    unset_taken |= subject.as_deref().is_some_and(|p| {
                        crate::match_check::arm_takes_unset(
                            is.as_ref(),
                            &test.raw,
                            Some(p),
                            cx.schema,
                        )
                    });
                }
                Arm::Otherwise { body, .. } => {
                    if let (Some(b), Some(p), true) = (branch.as_mut(), &subject, unset_taken) {
                        b.available.insert(p.clone());
                    }
                    self.nodes(body, &mut branch);
                }
            }
            arm_finals.push(branch);
        }
        // Fold the arms' assignments into the surviving set iff the match is
        // exhaustive (a covered finite/nullable domain, or an `<otherwise>`):
        // every path then flows through exactly one arm, so the intersection
        // of arm-final sets is provably assigned afterward. A non-exhaustive
        // match may match nothing, so its pre-block set is met too (dsl
        // §9.4/§11.2).
        if !exhaustive || arm_finals.is_empty() {
            arm_finals.push(flow.take());
        }
        *flow = join_flows(arm_finals);
    }
}
