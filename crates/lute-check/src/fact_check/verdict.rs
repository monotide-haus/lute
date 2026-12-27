//! Combining and grading a guard's verdict, over members too.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};

use super::reasons::{count_reason, impossible_reason};
use super::{Atom, HoldsOutcome, SlotVerdict, wip_warning};
use crate::decide::Decided;
use lute_core_span::Diagnostic;

impl Atom {
    /// Why this query is guaranteed (must-backed), if it is.
    fn guaranteed(&self) -> Option<String> {
        match self {
            Atom::Holds {
                verdict: HoldsOutcome::Guaranteed(reason),
                ..
            } => Some(reason.clone()),
            // dsl 0.25.0 §1: `!holds(B)` where an excluding fact holds.
            Atom::Holds {
                verdict: HoldsOutcome::Excluded(reason, _),
                negated: true,
                ..
            } => Some(reason.clone()),
            Atom::Count {
                pattern,
                column,
                interval,
                value: true,
                ..
            } if interval.lo > 0 => Some(match column {
                None => format!(
                    "at least {} fact(s) matching `holds{pattern}` hold on every route to here",
                    interval.lo,
                ),
                Some(i) => format!(
                    "at least {} distinct value(s) at argument {} of `holds{pattern}` hold on \
                     every route to here",
                    interval.lo,
                    i + 1
                ),
            }),
            _ => None,
        }
    }
}

impl SlotVerdict {
    /// The verdict of a condition over its members: decided only where every
    /// member decides the same way.
    pub(crate) fn over(members: Vec<(String, SlotVerdict)>) -> Self {
        let same = |of: fn(&SlotVerdict) -> &Option<Decided>| {
            let (_, first) = members.first()?;
            members
                .iter()
                .all(|(_, v)| of(v) == of(first))
                .then(|| of(first).clone())
                .flatten()
        };
        SlotVerdict {
            base: same(|v| &v.base),
            with: same(|v| &v.with),
            wip: members.iter().any(|(_, v)| v.wip),
            atoms: Vec::new(),
            exclusive: Vec::new(),
            redundant: Vec::new(),
            members,
        }
    }

    /// Decides `value` only because of the facts (the per-file pass has not).
    pub(crate) fn newly(&self, value: bool) -> bool {
        self.with == Some(Decided::Bool(value)) && self.base != Some(Decided::Bool(value))
    }

    pub(crate) fn newly_false(&self) -> bool {
        self.newly(false)
    }

    /// dsl 0.23.0 §10: a dead-guard error reported as [`W_WIP`](super::W_WIP) when the
    /// guard is dead only for want of content not written yet.
    pub(crate) fn grade(&self, d: Diagnostic) -> Diagnostic {
        if !self.wip {
            return d;
        }
        wip_warning(
            d,
            "it is dead only for want of producers not written yet (relations with no seed, \
             assert, rule, or reserved declaration, or written only by a component `::assert` \
             with an unbound `@param`) (dsl 0.23.0 §10, 0.26.0 §2.6)",
        )
    }

    /// Every decided relational query, in order; over members, each member's
    /// own, members sharing a reason named together.
    pub(crate) fn atom_reasons(&self) -> String {
        if !self.members.is_empty() {
            return self.member_reasons();
        }
        let reasons: Vec<String> = self
            .atoms
            .iter()
            .filter_map(|a| match a {
                Atom::Holds {
                    pattern,
                    verdict: HoldsOutcome::Impossible(defeat),
                    ..
                } => Some(defeat.clone().unwrap_or_else(|| impossible_reason(pattern))),
                Atom::Holds {
                    verdict: HoldsOutcome::Guaranteed(reason) | HoldsOutcome::Excluded(reason, _),
                    ..
                } => Some(reason.clone()),
                Atom::Count {
                    pattern,
                    column,
                    interval,
                    ..
                } => Some(count_reason(pattern, *column, interval)),
                Atom::Holds {
                    verdict: HoldsOutcome::Possible,
                    ..
                }
                | Atom::Undecided => None,
            })
            .chain(self.exclusive.iter().cloned())
            .collect();
        reasons.join("; ")
    }

    fn member_reasons(&self) -> String {
        let mut reasons: Vec<(Vec<&str>, String)> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for (m, v) in &self.members {
            // A member the guard is false for as written needs no fact.
            let r = match v.atom_reasons() {
                r if !r.is_empty() => r,
                _ if v.base == Some(Decided::Bool(false)) => {
                    "false as written, whatever the facts".to_string()
                }
                _ => "the facts make it false".to_string(),
            };
            match at.entry(r) {
                Entry::Occupied(e) => reasons[*e.get()].0.push(m),
                Entry::Vacant(e) => {
                    reasons.push((vec![m], e.key().clone()));
                    e.insert(reasons.len() - 1);
                }
            }
        }
        let names: Vec<String> = self.members.iter().map(|(m, _)| m.clone()).collect();
        let head = crate::reachability::for_every_member(&names);
        let each: Vec<String> = reasons
            .iter()
            .map(|(ms, r)| {
                let ms: Vec<String> = ms.iter().map(|m| format!("`{m}`")).collect();
                format!("{} — {r}", ms.join(", "))
            })
            .collect();
        format!("{head}: {}", each.join("; "))
    }

    /// The guaranteed relational queries (must-backed) — `W-FACT-GUARANTEED`.
    /// Over members, those guaranteed for every one of them.
    pub(crate) fn guaranteed_reasons(&self) -> Vec<String> {
        let Some((_, first)) = self.members.first() else {
            return self
                .atoms
                .iter()
                .filter_map(Atom::guaranteed)
                .chain(self.redundant.iter().flatten().cloned())
                .collect();
        };
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        // `None` when some member lacks it; else each member's own wording.
        let mut keep = |every: Option<Vec<String>>| {
            for reason in every.into_iter().flatten() {
                if seen.insert(reason.clone()) {
                    out.push(reason);
                }
            }
        };
        for i in 0..first.atoms.len() {
            keep(
                self.members
                    .iter()
                    .map(|(_, v)| v.atoms.get(i).and_then(Atom::guaranteed))
                    .collect(),
            );
        }
        for i in 0..first.redundant.len() {
            keep(
                self.members
                    .iter()
                    .map(|(_, v)| v.redundant.get(i).cloned().flatten())
                    .collect(),
            );
        }
        out
    }
}
