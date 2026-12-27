//! The quests the fact envelope proves dead, as data for connectivity.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::Guards;
use crate::check::FoldedEnv;
use crate::fact_env::FactEnv;
use lute_syntax::ast::{Arm, Document, Node};

/// Every `<quest id>` in `doc` with a REQUIRED (`!optional`) `<objective>`
/// whose `done` decides false under the fact envelope — the structured twin
/// of `E-OBJECTIVE-UNSATISFIABLE` (scalar and relational causes alike) that
/// connectivity's `completed(Q)` consumes as data (dsl 0.4.0 §8.2 C4 rides
/// the quest consequence as a note, never a standalone diagnostic). An
/// optional objective never marks its quest; an ambiguous or empty id is
/// skipped (provable-only: another declaration of the id may be alive).
pub fn dead_required_objective_quests(
    path: &Path,
    doc: &Document,
    folded: &FoldedEnv,
    env: &FactEnv,
    ambiguous_quest_ids: &BTreeSet<String>,
) -> BTreeSet<String> {
    let params = BTreeMap::new();
    let g = Guards::new(path, folded, env, &params);
    doc.quests
        .iter()
        .filter(|q| !q.id.is_empty() && !ambiguous_quest_ids.contains(&q.id))
        .filter(|q| g.has_dead_required_objective(&q.body))
        .map(|q| q.id.clone())
        .collect()
}

/// Every `<quest id>` in `doc` whose lifecycle is dead under the fact
/// envelope: `start` decides false (never activates) or `fail` decides true
/// (fails at its first evaluation) — the structured twin of this pass's
/// `E-QUEST-UNREACHABLE`, which lands in the project diagnostics that
/// `crate::connectivity::unreachable_quest_ids` (a per-file scan) cannot
/// see. Scalar-only causes are included too; they are already in the
/// per-file lifecycle set, so the union is unchanged. Same id skipping as
/// [`dead_required_objective_quests`].
pub fn dead_lifecycle_quests(
    path: &Path,
    doc: &Document,
    folded: &FoldedEnv,
    env: &FactEnv,
    ambiguous_quest_ids: &BTreeSet<String>,
) -> BTreeSet<String> {
    let params = BTreeMap::new();
    let g = Guards::new(path, folded, env, &params);
    doc.quests
        .iter()
        .filter(|q| !q.id.is_empty() && !ambiguous_quest_ids.contains(&q.id))
        .filter(|q| {
            q.start.as_ref().is_some_and(|s| g.decides_to(s, false))
                || q.fail.as_ref().is_some_and(|f| g.decides_to(f, true))
        })
        .map(|q| q.id.clone())
        .collect()
}

impl<'a> Guards<'a> {
    /// Mirrors `walk`'s traversal exactly, so the structured signal and the
    /// diagnostics can never disagree about which objectives exist.
    fn has_dead_required_objective(&self, nodes: &[Node]) -> bool {
        nodes.iter().any(|node| match node {
            Node::Objective(o) => {
                (!o.optional && self.decides_to(&o.done, false))
                    || self.has_dead_required_objective(&o.body)
            }
            Node::Match(m) => m.arms.iter().any(|arm| {
                let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                self.has_dead_required_objective(body)
            }),
            Node::Branch(b) => b
                .choices
                .iter()
                .any(|c| self.has_dead_required_objective(&c.body)),
            Node::Hub(h) => h.bodies().any(|b| self.has_dead_required_objective(b)),
            Node::On(o) => self.has_dead_required_objective(&o.body),
            Node::Line(_)
            | Node::Directive(_)
            | Node::Set(_)
            | Node::Timeline(_)
            | Node::Assert(_)
            | Node::Retract(_) => false,
        })
    }
}
