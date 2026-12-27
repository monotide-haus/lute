//! The must set on one route (`Facts`), and how routes meet at joins and loop heads.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::fact_env::{GroundFact, MustFact, Provenance};

/// Guaranteed facts, each with where it is established.
pub(crate) type FactMap = BTreeMap<GroundFact, Provenance>;

/// The must set on one route: the root's seeds — every route holds them (a
/// seed is monotone: no retract matches it, no produced fact displaces it,
/// its relation is not derived — so no transfer below removes it) — plus
/// `own`: every other fact, and a seed whose provenance on this route is
/// not `Seed` (an `::assert` of it). The seeds are shared, so copying a set
/// costs what the route added, not the seed count (T2-1).
#[derive(Clone, Debug)]
pub(crate) struct Facts {
    pub(crate) seeds: Arc<FactMap>,
    pub(crate) own: FactMap,
}

impl Facts {
    pub(crate) fn contains_key(&self, f: &GroundFact) -> bool {
        self.own.contains_key(f) || self.seeds.contains_key(f)
    }

    /// Add `fact` unless it already holds here (a map's `or_insert`).
    pub(crate) fn add(&mut self, fact: GroundFact, provenance: Provenance) {
        if !self.seeds.contains_key(&fact) {
            self.own.entry(fact).or_insert(provenance);
        }
    }

    /// Hold `fact`, established at `provenance` (never `Seed`).
    pub(crate) fn insert(&mut self, fact: GroundFact, provenance: Provenance) {
        self.own.insert(fact, provenance);
    }

    /// Keep the facts `keep` accepts; every seed is kept — each caller's
    /// predicate accepts it (see the type doc).
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&GroundFact) -> bool) {
        debug_assert!(
            self.seeds.keys().all(&mut keep),
            "a transfer removed a seed"
        );
        self.own.retain(|f, _| keep(f));
    }

    /// The facts that are not seeds, with their provenance.
    pub(crate) fn beyond_seeds(self) -> FactMap {
        let seeds = self.seeds;
        let mut own = self.own;
        own.retain(|f, _| !seeds.contains_key(f));
        own
    }

    /// Same facts (provenance ignored): the seeds are shared, so the
    /// non-seed facts decide.
    fn same_facts(&self, other: &Facts) -> bool {
        fn extra(s: &Facts) -> impl Iterator<Item = &GroundFact> {
            s.own.keys().filter(|f| !s.seeds.contains_key(*f))
        }
        extra(self).eq(extra(other))
    }

    /// `own` as must facts (a seed here overrides the shared one).
    pub(crate) fn own_facts(self) -> Vec<MustFact> {
        self.own
            .into_iter()
            .map(|(fact, provenance)| MustFact { fact, provenance })
            .collect()
    }
}

/// The must set on the current route; `None` = no route reaches here (the
/// identity of [`meet`]).
pub(crate) type Flow = Option<Facts>;

/// `acc ∩= other`, `None` being the identity (an unreached route).
pub(crate) fn meet(acc: &mut Flow, other: Flow) {
    match (acc.as_mut(), other) {
        (_, None) => {}
        (None, other) => *acc = other,
        (Some(a), Some(o)) => a.retain(|f| o.contains_key(f)),
    }
}

/// Same facts (provenance ignored) — the hub fixpoint's convergence test.
pub(crate) fn same(a: &Flow, b: &Flow) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.same_facts(b),
        _ => false,
    }
}

/// The must set's operations at a loop head (dsl 0.51.0 §3.4): the next
/// head is the entry less what a back edge lacks; same facts, provenance
/// ignored; top: no fact beyond the seeds (they hold on every route).
pub(crate) struct MustHead;

impl crate::loop_walk::HeadLattice<Facts> for MustHead {
    fn meet(&self, entry: &Facts, _head: &Facts, back: Option<Facts>) -> Facts {
        let mut head = entry.clone();
        if let Some(back) = back {
            head.retain(|f| back.contains_key(f));
        }
        head
    }

    fn same(&self, a: &Facts, b: &Facts) -> bool {
        a.same_facts(b)
    }

    fn top(&self, last: &Facts) -> Facts {
        Facts {
            seeds: Arc::clone(&last.seeds),
            own: FactMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loop_walk::{WalkKind, head_fixpoint, loop_walk_stats, reset_loop_walk_stats};

    fn fact(i: usize) -> GroundFact {
        GroundFact {
            relation: "met".into(),
            args: vec![format!("p{i}")],
        }
    }

    /// dsl 0.51.0 §3.8 widening: a generated chain of facts whose head never
    /// stabilizes within `|entry| + 1` passes takes the top — the seeds
    /// alone.
    #[test]
    fn a_fact_head_that_never_stabilizes_takes_the_seeds() {
        reset_loop_walk_stats();
        let seed = GroundFact {
            relation: "met".into(),
            args: vec!["seed".into()],
        };
        let entry = Facts {
            seeds: Arc::new(BTreeMap::from([(seed.clone(), Provenance::Seed)])),
            own: (0..4).map(|i| (fact(i), Provenance::Seed)).collect(),
        };
        let bound = entry.own.len() + 1;
        // Each back edge drops the head's first fact while it holds and
        // restores the chain otherwise: a head that never stabilizes.
        let full = entry.clone();
        let head = head_fixpoint(
            WalkKind::Facts,
            entry,
            bound,
            |h| {
                let mut back = full.clone();
                if h.contains_key(&fact(0)) {
                    back.retain(|f| *f != fact(0));
                }
                Some(back)
            },
            &MustHead,
        );
        assert!(head.own.is_empty());
        assert!(head.contains_key(&seed));
        let stats = loop_walk_stats(WalkKind::Facts);
        assert_eq!((stats.probe_passes, stats.widened), (5, 1));
    }
}
