//! `::jump` routes, labels and the loop-head fixpoint of the walk.

use super::{Assigned, Flow, Walk, intersect_flows, join_flows};
use lute_syntax::ast::Node;

impl Walk<'_, '_> {
    /// A `::jump` (dsl 0.51.0 §3.4): the complete flow — `available`, with
    /// the jump's own guard proofs (`guarded`), and `writes` — goes to its
    /// label; an unguarded jump without `max` leaves no fall-through. A
    /// bounded jump's flow reaches its head only in a probe pass of it.
    pub(crate) fn jump(
        &mut self,
        d: &lute_syntax::ast::Directive,
        guarded: Option<Assigned>,
        flow: &mut Option<Flow>,
    ) {
        use crate::loop_walk::JumpRoute;
        let Some(to) = crate::loop_walk::jump_target(d) else {
            return;
        };
        let sent = match JumpRoute::of(d) {
            JumpRoute::Away => flow.take(),
            JumpRoute::Guarded(_) => flow.clone(),
            JumpRoute::Bounded(_) if self.probing.as_deref() == Some(to) => flow.clone(),
            JumpRoute::Bounded(_) => None,
        };
        let Some(mut sent) = sent else {
            return;
        };
        if let Some(available) = guarded {
            sent.available = available;
        }
        let joined = match self.pending.remove(to) {
            Some(earlier) => intersect_flows(vec![earlier, sent]),
            None => sent,
        };
        self.pending.insert(to.to_string(), joined);
    }

    /// A label: join the flows jumping to it into the fall-through flow
    /// (consumed: what is left pending at the end jumped out of the walked
    /// nodes); at a loop head, iterate the region `rest` starts. A scene is
    /// walked as its sections' concatenated stream, so the region already
    /// runs on across sections (dsl 0.53.0 §9.3).
    pub(crate) fn label(&mut self, id: &str, rest: &[Node], flow: &mut Option<Flow>) {
        if let Some(jumped) = self.pending.remove(id) {
            *flow = join_flows(vec![flow.take(), Some(jumped)]);
        }
        if !self.cx.loops.is_some_and(|loops| loops.is_head(id)) {
            return;
        }
        if let Some(entry) = flow.take() {
            let region = crate::loop_walk::region(rest, &[], id);
            *flow = Some(self.head(id, entry, region));
        }
    }

    /// The flow at loop head `id`: `intersect_flows(entry, back edges)`,
    /// iterated. The must-lattices only grow along a path, so a back edge's
    /// flow contains the head's and the head is stable after one probe pass
    /// (the one-pass stability tests assert it); a `wait="false"` call in the
    /// region adds to the may-set `stale`, which takes a second. Top: all
    /// sets empty.
    fn head(&mut self, id: &str, entry: Flow, region: crate::loop_walk::Region<'_>) -> Flow {
        use crate::loop_walk::{WalkKind, head_fixpoint};
        let bound = entry.available.len() + entry.writes.len() + 2;
        head_fixpoint(
            WalkKind::Assign,
            entry,
            bound,
            |h| {
                let pending = std::mem::take(&mut self.pending);
                let probing = self.probing.replace(id.to_string());
                let diags = std::mem::take(&mut self.diags);
                let reads = std::mem::take(&mut self.reads);
                let mut flow = Some(h.clone());
                for part in region.parts() {
                    self.nodes(part, &mut flow);
                }
                let back = self.pending.remove(id);
                self.pending = pending;
                self.probing = probing;
                self.diags = diags;
                self.reads = reads;
                back
            },
            &AssignHead,
        )
    }
}

/// Both lattices' operations at a loop head (dsl 0.51.0 §3.4): the join
/// branches use, the same sets, and top: all sets empty.
struct AssignHead;

impl crate::loop_walk::HeadLattice<Flow> for AssignHead {
    fn meet(&self, entry: &Flow, _head: &Flow, back: Option<Flow>) -> Flow {
        match back {
            Some(back) => intersect_flows(vec![entry.clone(), back]),
            None => entry.clone(),
        }
    }

    fn same(&self, a: &Flow, b: &Flow) -> bool {
        a.available == b.available && a.writes == b.writes && a.stale == b.stale
    }

    fn top(&self, _: &Flow) -> Flow {
        Flow::default()
    }
}
