//! The body walk: each dead or redundant guard and objective.

use super::{Guards, SlotVerdict, W_FACT_GUARANTEED, diag};
use crate::match_check::{DomainInfo, infer_domain, subject_path};
use crate::reachability::{
    E_ARM_DEAD, E_OBJECTIVE_UNSATISFIABLE, E_QUEST_UNREACHABLE, REQUIRED_QUEST_NOTE,
    W_OBJECTIVE_HIDDEN, arm_has_foreign_literal,
};
use lute_core_span::{Diagnostic, Severity, Span};
use lute_syntax::ast::{Arm, CelSlot, Node, Objective, Quest};

impl<'a> Guards<'a> {
    /// A dead guard with its own dead-code verdict, else `W-FACT-GUARANTEED`.
    fn guard(
        &self,
        slot: &CelSlot,
        dollar: Option<&DomainInfo>,
        dead: impl FnOnce(&str) -> Diagnostic,
        warn_guaranteed: bool,
        out: &mut Vec<Diagnostic>,
    ) {
        let Some(v) = self.eval(slot, dollar) else {
            return;
        };
        if v.newly_false() {
            if !self.literal_owns(slot, dollar) {
                // dsl 0.23.0 §10: `--wip` grades a dead arm, choice, gated
                // line, or `::jump` like every other dead guard.
                out.push(v.grade(dead(&self.dead_reasons(&v))));
            }
        } else if warn_guaranteed {
            self.push_guaranteed(&v, "guard", slot, out);
        }
    }

    pub(crate) fn push_guaranteed(
        &self,
        v: &SlotVerdict,
        what: &str,
        slot: &CelSlot,
        out: &mut Vec<Diagnostic>,
    ) {
        let reasons = v.guaranteed_reasons();
        if reasons.is_empty() {
            return;
        }
        out.push(diag(
            W_FACT_GUARANTEED,
            Severity::Warning,
            format!(
                "{what} `{}` is redundant: {} (dsl 0.20.0 §5)",
                slot.raw.trim(),
                reasons.join("; ")
            ),
            slot.span,
        ));
    }

    pub(crate) fn quest(&self, quest: &Quest, out: &mut Vec<Diagnostic>) {
        let start = quest
            .start
            .as_ref()
            .and_then(|s| Some((s, self.eval(s, None)?)))
            .filter(|(_, v)| v.newly_false());
        let fail = quest
            .fail
            .as_ref()
            .and_then(|f| Some((f, self.eval(f, None)?)))
            .filter(|(_, v)| v.newly(true));
        let mut causes = Vec::new();
        if let Some((s, v)) = &start {
            causes.push(format!(
                "`start=\"{}\"` is provably false — {}, so the quest never activates",
                s.raw.trim(),
                self.dead_reasons(v)
            ));
        }
        if let Some((f, v)) = &fail {
            causes.push(format!(
                "`fail=\"{}\"` is provably true — {}, so the quest fails at its first evaluation",
                f.raw.trim(),
                self.dead_reasons(v)
            ));
        }
        if causes.is_empty() {
            return;
        }
        out.push(diag(
            E_QUEST_UNREACHABLE,
            Severity::Error,
            format!(
                "quest can never complete: {} (dsl 0.20.0 §5)",
                causes.join("; and ")
            ),
            // The QUEST's span, as `check_quest_reach` anchors it: the anchor
            // `connectivity::unreachable_quest_ids` matches on.
            quest.span,
        ));
    }

    fn objective(&self, o: &Objective, out: &mut Vec<Diagnostic>) {
        if let Some(v) = self.eval(&o.done, None)
            && v.newly_false()
        {
            let mut msg = format!(
                "`done` predicate `{}` is provably false — {}: the objective can never \
                     complete on any run",
                o.done.raw.trim(),
                self.dead_reasons(&v)
            );
            if o.optional {
                msg.push_str(" (dsl 0.20.0 §5)");
            } else {
                msg.push_str(REQUIRED_QUEST_NOTE);
            }
            out.push(v.grade(diag(
                E_OBJECTIVE_UNSATISFIABLE,
                Severity::Error,
                msg,
                o.span,
            )));
        }
        if o.optional {
            return;
        }
        if let Some(when) = &o.visible_when
            && let Some(v) = self.eval(when, None)
            && v.newly_false()
        {
            out.push(diag(
                W_OBJECTIVE_HIDDEN,
                Severity::Warning,
                format!(
                    "objective's `visibleWhen` `{}` is provably false — {}: it is never visible \
                             or tracked, yet still gates completion (dsl 0.20.0 §5) — mark it \
                             `optional` or fix the gate (0.2 §6.3)",
                    when.raw.trim(),
                    self.dead_reasons(&v)
                ),
                o.span,
            ));
        }
    }

    /// Mirrors `reachability.rs`'s `walk_reach` recursion.
    pub(crate) fn walk(&self, nodes: &[Node], out: &mut Vec<Diagnostic>) {
        for node in nodes {
            match node {
                Node::Match(m) => {
                    let subject = subject_path(m);
                    let dom = infer_domain(subject.as_deref(), self.schema);
                    for arm in &m.arms {
                        match arm {
                            Arm::When {
                                is,
                                test,
                                span,
                                body,
                                ..
                            } => {
                                // D4: an arm whose `is` carries a foreign
                                // literal is rooted by `E-WHEN-LITERAL-DOMAIN`.
                                if !is.as_ref().is_some_and(|p| {
                                    arm_has_foreign_literal(p, &dom, subject.as_deref())
                                }) {
                                    self.guard(
                                        test,
                                        Some(&dom),
                                        |why| dead_arm(*span, "arm", test, why),
                                        true,
                                        out,
                                    );
                                }
                                self.walk(body, out);
                            }
                            Arm::Otherwise { body, .. } => self.walk(body, out),
                        }
                    }
                }
                Node::Branch(b) => self.choices(&b.choices, out),
                Node::Hub(h) => {
                    self.choices(&h.choices, out);
                    if let Some(r) = &h.on_return {
                        self.walk(&r.body, out);
                    }
                }
                Node::On(o) => self.walk(&o.body, out),
                Node::Objective(o) => {
                    self.objective(o, out);
                    self.walk(&o.body, out);
                }
                Node::Line(l) => {
                    if let Some(when) = &l.when {
                        self.guard(
                            when,
                            None,
                            |why| {
                                diag(
                                    E_ARM_DEAD,
                                    Severity::Error,
                                    format!(
                                        "this gated line can never be shown: its `when` guard \
                                         `{}` is provably false — {} (dsl 0.20.0 §5)",
                                        when.raw.trim(),
                                        why
                                    ),
                                    when.span,
                                )
                            },
                            true,
                            out,
                        );
                    }
                }
                Node::Directive(d) => {
                    if let Some(when) = &d.when {
                        self.guard(
                            when,
                            None,
                            |why| {
                                diag(
                                    E_ARM_DEAD,
                                    Severity::Error,
                                    format!(
                                        "this `::jump` never fires: its `when` guard `{}` is \
                                         provably false — {} (dsl 0.20.0 §5)",
                                        when.raw.trim(),
                                        why
                                    ),
                                    when.span,
                                )
                            },
                            false,
                            out,
                        );
                    }
                    self.exclusive_call(d, out);
                }
                Node::Assert(a) => self.exclusive_assert(a, out),
                Node::Set(_) | Node::Timeline(_) | Node::Retract(_) => {}
            }
        }
    }

    fn choices(&self, choices: &[lute_syntax::ast::Choice], out: &mut Vec<Diagnostic>) {
        for c in choices {
            if let Some(when) = &c.when {
                self.guard(
                    when,
                    None,
                    |why| dead_arm(c.span, "choice", when, why),
                    true,
                    out,
                );
            }
            self.walk(&c.body, out);
        }
    }
}

fn dead_arm(span: Span, kind: &str, slot: &CelSlot, why: &str) -> Diagnostic {
    diag(
        E_ARM_DEAD,
        Severity::Error,
        format!(
            "{kind} can never fire: guard `{}` is provably false — {} (dsl 0.20.0 §5)",
            slot.raw.trim(),
            why
        ),
        span,
    )
}
