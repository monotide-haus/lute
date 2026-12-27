//! `<branch>` and `<hub>` menus: their prompts, options and records.

use super::writes::apply_choice_record;
use super::{Assigned, Flow, Walk, apply_condition, check_label_reads, join_flows};
use lute_syntax::ast::{AttrValue, Branch, Choice, Hub};

impl Walk<'_, '_> {
    /// `walk`'s flows alone: what it reports and the jumps it takes are
    /// dropped.
    fn silently<T>(&mut self, walk: impl FnOnce(&mut Self) -> T) -> T {
        let pending = std::mem::take(&mut self.pending);
        let diags = std::mem::take(&mut self.diags);
        let reads = std::mem::take(&mut self.reads);
        let silent = std::mem::replace(&mut self.silent, true);
        let out = walk(self);
        (self.pending, self.diags, self.reads) = (pending, diags, reads);
        self.silent = silent;
        out
    }
}

/// `flow` with `stale` added to its may-set.
fn also_stale(flow: Option<&Flow>, stale: Assigned) -> Option<Flow> {
    flow.cloned().map(|mut f| {
        f.stale.extend(stale);
        f
    })
}

/// Whether `choice` carries the bare flag `key` (`once`, `exit`).
fn flagged(choice: &Choice, key: &str) -> bool {
    choice
        .attrs
        .iter()
        .any(|a| a.key == key && a.value.flag() == Some(true))
}

impl Walk<'_, '_> {
    /// A `<branch>`: each `<choice>` forks the incoming set; join =
    /// intersection when some choice is unconditional (one arm always runs),
    /// else the intersection with the pre-block set too (an arm reached only
    /// through a label inside it may hold less than the pre-block set;
    /// otherwise the pre-block set is the result). dsl 0.28.0 (T3-61): the
    /// pick record `scene.choices.<id>` is written when a choice is picked,
    /// before its arm runs — set in every arm, so after a branch that always
    /// picks it is set. A `timeout` can end the branch without a pick (its
    /// expiry is the engine's), so the record stays unproven after one.
    pub(crate) fn branch(&mut self, branch: &Branch, flow: &mut Option<Flow>) {
        let cx = self.cx;
        let record = format!("scene.choices.{}", branch.id);
        let had_record = flow.as_ref().is_some_and(|f| f.available.contains(&record));
        self.prompt_reads(&branch.attrs, flow.as_ref());
        let mut arm_finals: Vec<Option<Flow>> = Vec::new();
        let mut has_unconditional = false;
        for choice in &branch.choices {
            let mut arm = flow.clone();
            if choice.when.is_none() {
                has_unconditional = true;
            }
            if let Some(a) = arm.as_mut() {
                if let Some(cond) = &choice.when {
                    apply_condition(
                        cond,
                        cx,
                        &mut a.available,
                        &a.stale,
                        &mut self.diags,
                        &mut self.reads,
                    );
                }
                // §7.6: a `{{path}}` in the choice LABEL is a READ at the point the
                // choice is OFFERED — after its own `when` guard proves (a guarded
                // choice's label shows only when the guard holds), so check
                // against the post-guard arm.
                check_label_reads(
                    &choice.text,
                    cx,
                    &a.available,
                    &a.stale,
                    choice.span,
                    &mut self.diags,
                    &mut self.reads,
                );
                if !branch.id.is_empty() {
                    a.available.insert(record.clone());
                }
                apply_choice_record(choice, a);
            }
            self.nodes(&choice.body, &mut arm);
            arm_finals.push(arm);
        }
        if has_unconditional && !arm_finals.is_empty() {
            *flow = join_flows(arm_finals);
            if let (Some(f), false) = (flow.as_mut(), had_record)
                && branch.attrs.iter().any(|a| a.key == "timeout")
            {
                f.available.remove(&record);
            }
        } else {
            // A guarded-only branch may fall through.
            arm_finals.push(flow.take());
            *flow = join_flows(arm_finals);
        }
    }

    /// 0.52.0 §6.1: a `<branch>`/`<hub>` prompt's `{{path}}` is read when the
    /// menu shows — before any option's guard, against the flow into it.
    fn prompt_reads(&mut self, attrs: &[lute_syntax::ast::Attr], flow: Option<&Flow>) {
        if let (Some(f), Some((text, span))) = (flow, crate::logic_attrs::prompt_text(attrs)) {
            check_label_reads(
                text,
                self.cx,
                &f.available,
                &f.stale,
                span,
                &mut self.diags,
                &mut self.reads,
            );
        }
    }

    /// One option of `hub`, walked on `arm`, its own fork of the flow into
    /// the menu: the flow it ends with.
    fn hub_arm(&mut self, hub: &Hub, choice: &Choice, mut arm: Option<Flow>) -> Option<Flow> {
        let cx = self.cx;
        if let Some(a) = arm.as_mut() {
            // Same guard-read check as a branch — a maybe-unset read inside
            // a choice `when` must not escape defassign. The arm is
            // discarded, so a guard-proven path never survives past the
            // block (conservative).
            if let Some(cond) = &choice.when {
                apply_condition(
                    cond,
                    cx,
                    &mut a.available,
                    &a.stale,
                    &mut self.diags,
                    &mut self.reads,
                );
            }
            // Label reads (§7.6): checked against the post-guard arm, then
            // discarded with the rest of the fork.
            check_label_reads(
                &choice.text,
                cx,
                &a.available,
                &a.stale,
                choice.span,
                &mut self.diags,
                &mut self.reads,
            );
            // dsl 0.28.0 (T1-23, T3-61): the option's pick is recorded
            // before its arm.
            if let Some(id) = hub_id(hub) {
                a.available.insert(format!("scene.choices.{id}"));
                a.available
                    .insert(format!("scene.visited.{id}.{}", choice.id));
            }
            apply_choice_record(choice, a);
        }
        self.nodes(&choice.body, &mut arm);
        arm
    }

    /// What each option of `hub`, then its `<return>`, may leave pending for
    /// the next time the menu shows (plugin §9): an `exit` option leaves
    /// nothing, as the menu does not come back after it.
    fn hub_asks(&mut self, hub: &Hub, flow: &Flow) -> Vec<Assigned> {
        self.silently(|walk| {
            let mut asks = Vec::with_capacity(hub.choices.len() + 1);
            for choice in &hub.choices {
                let arm = if flagged(choice, "exit") {
                    None
                } else {
                    walk.hub_arm(hub, choice, Some(flow.clone()))
                };
                asks.push(arm.map_or_default(|a| a.stale));
            }
            if let Some(r) = &hub.on_return {
                let mut back = Some(flow.clone());
                walk.nodes(&r.body, &mut back);
                asks.push(back.map_or_default(|b| b.stale));
            }
            asks
        })
    }

    /// A `<hub>` (dsl §7.3.2, §11.1.3): hub arms have NO dominance relation
    /// among one another (same join rule as `<match>` arms), so a write inside
    /// one arm is a **may-write** at hub exit, never a definite assignment.
    /// Definite-assignment therefore stays conservative — each choice's `when`
    /// guard and body are walked on its own discarded fork (mirroring
    /// [`Self::branch`]: the guard's value reads are still flagged), but
    /// nothing is folded back into the surviving set (a hub never proves a
    /// path assigned past the block) — for EITHER must-lattice. The menu
    /// comes back, though, so what another option asked a `wait="false"` call
    /// for may be pending in an arm, and is returned as it may be pending
    /// after the hub. A jump out of an arm still carries the arm's flow to
    /// its label.
    pub(crate) fn hub(&mut self, hub: &Hub, flow: Option<&Flow>) -> Assigned {
        let asks = match flow {
            Some(f) if self.bridges && !self.silent => self.hub_asks(hub, f),
            _ => Vec::new(),
        };
        // What may be pending when the menu shows; `skip` leaves out the
        // asks of a `once` option, which is not offered after its own arm.
        let pending = |skip: Option<usize>| -> Assigned {
            asks.iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != skip)
                .flat_map(|(_, asked)| asked.iter().cloned())
                .collect()
        };
        let revisit = pending(None);
        let menu = (!revisit.is_empty())
            .then(|| also_stale(flow, revisit))
            .flatten();
        self.prompt_reads(&hub.attrs, menu.as_ref().or(flow));
        let mut asked = Assigned::new();
        for (i, choice) in hub.choices.iter().enumerate() {
            let skip = flagged(choice, "once").then_some(i);
            let arm = self.hub_arm(hub, choice, also_stale(flow, pending(skip)));
            // arm (and any record write) discarded — a hub never folds back.
            asked.extend(arm.into_iter().flat_map(|a| a.stale));
        }
        // dsl 0.28.0 §5: the `<return>` block runs after some non-`exit` arm,
        // so what held at hub entry still holds there (the arms' own writes
        // are may-writes); walked on its own discarded fork, like an arm.
        if let Some(r) = &hub.on_return {
            let mut back = also_stale(flow, pending(None));
            self.nodes(&r.body, &mut back);
            asked.extend(back.into_iter().flat_map(|b| b.stale));
        }
        asked
    }
}

/// A hub's `id`, when written.
pub(crate) fn hub_id(hub: &Hub) -> Option<&str> {
    hub.attrs
        .iter()
        .find(|a| a.key == "id")
        .and_then(|a| match &a.value {
            AttrValue::Str(s) if !s.is_empty() => Some(s.as_str()),
            _ => None,
        })
}
