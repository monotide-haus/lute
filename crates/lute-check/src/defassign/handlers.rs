//! `<on>` handlers and `<objective>` bodies: forks that prove nothing after.

use super::{Flow, Walk, apply_condition};
use lute_syntax::ast::{Objective, On};

impl Walk<'_, '_> {
    /// An `<on>` arm (dsl 0.2.0 §4.4): `<on>` arms have NO dominance relation
    /// among one another (the same join rule as `<match>`/`<hub>` arms) — a
    /// write inside one arm is a **may-write**, never a definite assignment.
    /// Mirrors [`Self::hub`]: the `when` guard proves paths for THIS arm
    /// only, the body walks on a forked, DISCARDED set — nothing folds back
    /// into the surviving set (a path first written only inside `<on>` arms
    /// stays maybe-unset unless every arm writes it or it carries a schema
    /// `default`). The engine runs the handler on its own, so at a point no
    /// route of the body reaches it starts from the walk's entry flow.
    pub(crate) fn on(&mut self, on: &On, flow: Option<&Flow>) {
        let mut arm = Some(flow.unwrap_or(&self.entry).clone());
        if let (Some(a), Some(cond)) = (arm.as_mut(), &on.when) {
            apply_condition(
                cond,
                self.cx,
                &mut a.available,
                &a.stale,
                &mut self.diags,
                &mut self.reads,
            );
        }
        self.nodes(&on.body, &mut arm);
    }

    /// An `<objective>` (dsl 0.2.0 §6.4): the body emits ONCE, when `done`
    /// first holds — a discrete, non-dominating transition exactly like an
    /// `<on>` arm (§4.4), so it gets the SAME may-write join as [`Self::on`].
    /// `done` is a value READ (like a `<match>` subject,
    /// [`Self::match_arms`]) — it does not gate the body, so it is checked
    /// via [`check_reads`](super::reads::check_reads), not [`apply_condition`]. `when` DOES gate
    /// visibility (mirrors a hub/branch choice guard) and proves paths for
    /// this arm only. Like a handler, it starts from the walk's entry flow
    /// at a point no route of the body reaches.
    pub(crate) fn objective(&mut self, o: &Objective, flow: Option<&Flow>) {
        let cx = self.cx;
        let entry = flow.is_none().then(|| self.entry.clone());
        let flow = flow.or(entry.as_ref());
        let mut arm = flow.cloned();
        if let Some(a) = arm.as_mut() {
            let (diags, reads) = (&mut self.diags, &mut self.reads);
            // dsl 0.10.0 §12.2: `done=` is a quest-entry-shaped predicate like
            // `<quest start|fail>` — no body to prove into, but `isSet(p) && …`
            // short-circuits inside the expression, so the same
            // intra-expression narrowing applies. The narrowing is
            // slot-LOCAL: `apply_condition` runs against a CLONE of the
            // inherited set, which is dropped here and never reaches
            // `a.available` below.
            //
            // The clone starts from `a.available` rather than from empty,
            // which is what keeps this a relaxation: a `::set` dominating the
            // objective still proves the read, exactly as
            // `check_reads(&o.done, …, &a.available, …)` did before.
            let mut done_assigned = a.available.clone();
            apply_condition(&o.done, cx, &mut done_assigned, &a.stale, diags, reads);
            // dsl 0.23.0 §2 / 0.24.0 §2.1: `by=` / `until=` are read like
            // `done=` — slot-local narrowing only.
            for deadline in o.by.iter().chain(&o.until) {
                let mut deadline_assigned = a.available.clone();
                apply_condition(deadline, cx, &mut deadline_assigned, &a.stale, diags, reads);
            }
            if let Some(cond) = &o.visible_when {
                apply_condition(cond, cx, &mut a.available, &a.stale, diags, reads);
            }
        }
        self.nodes(&o.body, &mut arm);
        // dsl 0.16.0 §2: an objective `reward.when` is a slot-LOCAL guard —
        // same intra-expression narrowing `done=`/`when=` get, discarded so
        // it can never leak into the surviving set (a reward may or may not
        // fire, like an `<on>` arm). Runs after the body to keep the walk
        // order byte-identical to `lute_syntax::walk::objective`; a body no
        // route leaves is read from the objective's entry.
        let Some(after) = arm.as_ref().or(flow) else {
            return;
        };
        for r in &o.rewards {
            if let Some(cond) = &r.when {
                let mut fork = after.available.clone();
                apply_condition(
                    cond,
                    cx,
                    &mut fork,
                    &after.stale,
                    &mut self.diags,
                    &mut self.reads,
                );
            }
        }
    }
}
