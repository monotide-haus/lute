//! `FactEnv`, the two sets of one root, and the verdicts it gives at one guard slot.

use std::collections::BTreeSet;
use std::path::Path;

use lute_core_span::Span;

use super::query::tally;
use crate::fact_env::{GroundFact, MaySet, MustFact, MustMap, QueryPattern, RootVocab};
use crate::rel_schema::RelVocab;

/// The two sets of one project root (§3, §4).
#[derive(Clone, Debug, Default)]
pub struct FactEnv {
    pub may: MaySet,
    pub must: MustMap,
    /// dsl 0.23.0 §10 (whole-project `check --wip` only): `may` widened so every
    /// relation nothing produces yet may hold anything
    /// ([`MaySet::widened`]). A guard that is dead under `may` but not under
    /// this set is dead only because content is not written yet.
    pub wip: Option<MaySet>,
}

/// The §5 verdict for `holds(P)` at one slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldsVerdict<'e> {
    /// No fact in `May` matches `P`.
    Impossible,
    /// A fact in `Must(slot)` matches `P` — the first such fact.
    Guaranteed(&'e MustFact),
    /// dsl 0.25.0 §1: a fact in `Must(slot)` of a relation that excludes
    /// `P`'s, on `P`'s arguments — the first such fact. `holds(P)` is false.
    Excluded(&'e MustFact),
    /// Both outcomes are reachable, or the analysis cannot separate them
    /// (also: an undeclared relation or a wrong arity, owned elsewhere).
    Possible,
}

/// `count(P)` at one slot lies in `[lo, hi]`; `hi == None` is ∞.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountInterval {
    pub lo: usize,
    pub hi: Option<usize>,
}

impl CountInterval {
    /// Decide `count(P) <op> n` over the interval, `op` being a CEL
    /// comparison operator name; `None` when the interval straddles the
    /// threshold (or `op` is not a comparison).
    pub fn compare(&self, op: &str, n: f64) -> Option<bool> {
        use cel_parser::ast::operators as o;
        let lo = self.lo as f64;
        let hi = self.hi.map_or(f64::INFINITY, |h| h as f64);
        let decided = |always: bool, never: bool| {
            if always {
                Some(true)
            } else if never {
                Some(false)
            } else {
                None
            }
        };
        match op {
            o::GREATER => decided(lo > n, hi <= n),
            o::GREATER_EQUALS => decided(lo >= n, hi < n),
            o::LESS => decided(hi < n, lo >= n),
            o::LESS_EQUALS => decided(hi <= n, lo > n),
            o::EQUALS => decided(lo == hi && lo == n, n < lo || n > hi || n.fract() != 0.0),
            o::NOT_EQUALS => self.compare(o::EQUALS, n).map(|eq| !eq),
            _ => None,
        }
    }
}

impl FactEnv {
    pub fn new(may: MaySet, must: MustMap) -> Self {
        FactEnv {
            may,
            must,
            wip: None,
        }
    }

    /// dsl 0.23.0 §10: this envelope plus its work-in-progress twin, where
    /// every relation in `unproduced` (no seed, assert, rule, or reserved
    /// declaration — [`RootVocab::unproduced`]) is unbounded.
    pub fn with_wip(mut self, vocab: &RootVocab, unproduced: &BTreeSet<String>) -> Self {
        self.wip = Some(self.may.widened(vocab, unproduced));
        self
    }

    /// The may set a scope reads: the work-in-progress twin when asked for
    /// and present.
    fn may_set(&self, wip: bool) -> &MaySet {
        match &self.wip {
            Some(widened) if wip => widened,
            _ => &self.may,
        }
    }

    /// §5's `holds(P)` verdict at the slot `span` of document `path`.
    fn holds(&self, path: &Path, span: Span, q: &QueryPattern, wip: bool) -> HoldsVerdict<'_> {
        let may = self.may_set(wip);
        if !may.decides(q) {
            return HoldsVerdict::Possible;
        }
        if let Some(m) = self.must.at(path, span).iter().find(|m| q.matches(&m.fact)) {
            return HoldsVerdict::Guaranteed(m);
        }
        if may.any_match(q) {
            HoldsVerdict::Possible
        } else {
            HoldsVerdict::Impossible
        }
    }

    /// §5's `count(P)` interval at the slot — with `column`, the interval of
    /// `countDistinct(P, V)` (distinct values at that position, dsl 0.24
    /// T3-9); `None` for a query this set does not decide.
    fn count(
        &self,
        path: &Path,
        span: Span,
        q: &QueryPattern,
        column: Option<usize>,
        wip: bool,
    ) -> Option<CountInterval> {
        let may = self.may_set(wip);
        if !may.decides(q) {
            return None;
        }
        let mut guaranteed: Vec<&GroundFact> = self
            .must
            .at(path, span)
            .iter()
            .map(|m| &m.fact)
            .filter(|f| q.matches(f))
            .collect();
        guaranteed.sort();
        guaranteed.dedup();
        Some(CountInterval {
            lo: tally(guaranteed.iter().map(|f| f.args.as_slice()), column),
            hi: may.count_matching_in(q, column),
        })
    }
}

/// A [`FactEnv`] bound to one guard slot of one document — what
/// `DecideCtx::facts` carries so `decide()` can resolve the relational calls
/// of that slot. `vocab` is the document's own merged vocabulary: a query
/// over a relation it does not declare (or with the wrong arity) is that
/// document's `E-RELATION-UNKNOWN`/`E-RELATION-ARITY` and is never decided,
/// even when a sibling document declares the relation.
#[derive(Clone, Copy, Debug)]
pub struct FactScope<'a> {
    pub env: &'a FactEnv,
    pub vocab: &'a RelVocab,
    pub path: &'a Path,
    pub span: Span,
    /// Read the envelope's work-in-progress twin ([`FactEnv::wip`]).
    pub wip: bool,
}

impl<'a> FactScope<'a> {
    fn in_vocab(&self, q: &QueryPattern) -> bool {
        self.vocab
            .relations
            .get(&q.relation)
            .is_some_and(|d| d.args.len() == q.args.len())
    }

    /// [`MaySet::defeat`] over the may set this scope reads.
    pub fn defeat(&self, q: &QueryPattern) -> Option<(&'a GroundFact, &'a GroundFact)> {
        self.env.may_set(self.wip).defeat(q)
    }

    /// [`MaySet::starved`] for every rule of this document concluding `q`'s
    /// relation: `(rule as written, the premise nothing produces)`.
    pub fn starved(&self, q: &QueryPattern) -> Vec<(&'a str, String)> {
        let may = self.env.may_set(self.wip);
        self.vocab
            .rules
            .iter()
            .filter_map(|r| Some((r.raw.as_str(), may.starved(&r.rule, q)?)))
            .collect()
    }

    pub fn holds(&self, q: &QueryPattern) -> HoldsVerdict<'a> {
        if !self.in_vocab(q) {
            return HoldsVerdict::Possible;
        }
        match self.env.holds(self.path, self.span, q, self.wip) {
            HoldsVerdict::Possible => self
                .excluding(q)
                .map_or(HoldsVerdict::Possible, HoldsVerdict::Excluded),
            v => v,
        }
    }

    /// dsl 0.25.0 §1: a guaranteed fact that rules out every instance of `q`
    /// — for a ground `q`, a must fact of an excluding relation on the same
    /// arguments; for a pattern with `_`, every `May` instance is so ruled
    /// out (a pattern over an unbounded relation never is).
    fn excluding(&self, q: &QueryPattern) -> Option<&'a MustFact> {
        let must = self.env.must.at(self.path, self.span);
        let rules_out = |args: &[String]| {
            must.iter()
                .find(|m| m.fact.args == args && self.vocab.excludes(&m.fact.relation, &q.relation))
        };
        if let Some(g) = q.ground() {
            return rules_out(&g.args);
        }
        let may = self.env.may_set(self.wip);
        if !may.decides(q) || may.is_unbounded(&q.relation) {
            return None;
        }
        let mut first = None;
        for args in may.instances(&q.relation)? {
            if q.matches_args(args) {
                let m = rules_out(args)?;
                first.get_or_insert(m);
            }
        }
        first
    }

    pub fn count(&self, q: &QueryPattern) -> Option<CountInterval> {
        self.count_in(q, None)
    }

    /// [`FactScope::count`]; with `column`, `countDistinct`'s interval.
    pub fn count_in(&self, q: &QueryPattern, column: Option<usize>) -> Option<CountInterval> {
        if !self.in_vocab(q) {
            return None;
        }
        self.env.count(self.path, self.span, q, column, self.wip)
    }
}
