//! Root-wide stability: what the content of a root writes, and which facts survive it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use lute_manifest::fact::{FactPattern, FactTerm};
use lute_syntax::ast::{Arm, Node};

use super::flow::{FactMap, Facts};
#[cfg(doc)]
use super::walk::entry_outcomes;
use crate::ProjectDoc;
use crate::fact_env::{GroundFact, MaySet, MustFact, Provenance, QueryPattern, RootVocab};

/// Root-wide stability facts (see the module doc).
pub(crate) struct Root<'a> {
    pub(crate) vocab: &'a RootVocab,
    pub(crate) may: &'a MaySet,
    /// Every `::retract` pattern anywhere in the root.
    retracts: Vec<QueryPattern>,
    /// Per `key:`-declaring relation: each `key:` tuple of an asserted or
    /// seeded ground fact → the distinct argument tuples carrying it (at most
    /// two kept: a fact is displaced iff one of them is not its own). Built
    /// once, so [`Root::monotone`] costs a lookup instead of a scan of every
    /// produced tuple — which made the must walk quadratic in the seed count
    /// (T2-1).
    key_groups: BTreeMap<String, HashMap<Vec<String>, Vec<Vec<String>>>>,
    /// Every relation some `::assert` writes, ground or not.
    asserted: BTreeSet<String>,
    /// dsl 0.26.0 §2.6: every relation some component `::assert` writes with
    /// an unbound `@param` argument (`hasBadge(@badge)` in the component's
    /// own body) — a producer of whatever its future `::use` sites pass.
    param_asserted: BTreeSet<String>,
    /// The monotone, crossing seeds (all `Seed`), shared by every must set.
    pub(crate) seeds: Arc<FactMap>,
    /// Entry id → the non-seed crossing facts its body guarantees on every
    /// route (§6); empty until [`entry_outcomes`] fills it.
    pub(crate) entry_reads: BTreeMap<String, FactMap>,
}

/// dsl 0.23.0 §9: the seeds that hold at every point of every run of the
/// root — monotone and crossing, the set every must walk starts from.
/// [`MaySet::build`] reads a negated rule atom over one of them as false.
/// Stability reads the vocabulary and the root's writes, never a may set.
pub fn stable_seeds(docs: &[ProjectDoc<'_>], vocab: &RootVocab) -> BTreeSet<GroundFact> {
    Root::new(docs, vocab, &MaySet::default())
        .seeds
        .keys()
        .cloned()
        .collect()
}

/// dsl 0.23.0 §10 / 0.26.0 §2.6 (whole-project `check --wip`): the relations of
/// the root whose facts content not yet written may still produce — those
/// nothing produces at all (no seed, no `::assert` anywhere, no rule, not
/// reserved — [`RootVocab::unproduced`]), plus those a component `::assert`
/// writes with an unbound `@param` (`hasBadge(@badge)`): a specific atom
/// (`hasBadge(stone)`) no `::use` produces yet has only that producer, so
/// it counts as unproduced for its arguments.
pub fn unproduced_relations(docs: &[ProjectDoc<'_>], vocab: &RootVocab) -> BTreeSet<String> {
    let may = MaySet::default();
    let root = Root::new(docs, vocab, &may);
    let mut open = vocab.unproduced(&root.asserted);
    open.extend(
        root.param_asserted
            .into_iter()
            .filter(|r| vocab.relations.get(r).is_some_and(|d| !d.reserved)),
    );
    open
}

/// The relations content writes itself, reachable or not: every `::assert` /
/// `::retract` pattern and every reward's declared effect. `reserved: true`
/// would refuse that write. (A directive's declared effects are the engine's
/// own write, allowed on a `reserved:` relation.)
pub(crate) fn content_written(docs: &[ProjectDoc<'_>]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in docs {
        let doc = item.doc;
        let bodies = doc
            .sections
            .iter()
            .map(|s| &s.body)
            .chain(doc.quests.iter().map(|q| &q.body))
            .chain(doc.entries.iter().map(|e| &e.body))
            .chain(doc.beats.iter().map(|b| &b.body));
        for body in bodies {
            scan(body, &mut |node| match node {
                Node::Assert(a) => {
                    out.insert(a.pattern.relation.clone());
                }
                Node::Retract(r) => {
                    out.insert(r.pattern.relation.clone());
                }
                _ => {}
            });
        }
        for quest in &doc.quests {
            for grant in crate::reward_effects::quest_grants(quest, &item.snapshot.reward_kinds) {
                if let Some((pattern, _)) = grant.fact() {
                    out.insert(pattern.relation.clone());
                }
            }
        }
    }
    out
}

impl<'a> Root<'a> {
    pub(crate) fn new(docs: &[ProjectDoc<'_>], vocab: &'a RootVocab, may: &'a MaySet) -> Self {
        let mut retracts = Vec::new();
        let mut produced: BTreeMap<String, BTreeSet<Vec<String>>> = BTreeMap::new();
        let mut asserted = BTreeSet::new();
        let mut param_asserted = BTreeSet::new();
        for seed in &vocab.seeds {
            produced
                .entry(seed.relation.clone())
                .or_default()
                .insert(seed.args.clone());
        }
        for item in docs {
            let doc = item.doc;
            let bodies = doc
                .sections
                .iter()
                .map(|s| &s.body)
                .chain(doc.quests.iter().map(|q| &q.body))
                .chain(doc.entries.iter().map(|e| &e.body))
                .chain(doc.beats.iter().map(|b| &b.body));
            for body in bodies {
                scan(body, &mut |node| {
                    let mut asserts = |p: &FactPattern| {
                        asserted.insert(p.relation.clone());
                        if p.args.iter().any(|x| matches!(x.term, FactTerm::Param(_))) {
                            param_asserted.insert(p.relation.clone());
                        }
                        for f in vocab.asserted_facts(p) {
                            produced.entry(f.relation).or_default().insert(f.args);
                        }
                    };
                    match node {
                        Node::Assert(a) => asserts(&a.pattern),
                        Node::Retract(r) => {
                            if let Some(q) = QueryPattern::from_fact_pattern(&r.pattern) {
                                retracts.push(q);
                            }
                        }
                        Node::Directive(d) => {
                            let Some(facts) =
                                crate::directive_facts::lookup(vocab.effect_directives(), d)
                            else {
                                return;
                            };
                            for p in &facts.asserts {
                                asserts(p);
                            }
                            retracts.extend(
                                facts
                                    .retracts
                                    .iter()
                                    .filter_map(QueryPattern::from_fact_pattern),
                            );
                        }
                        _ => {}
                    }
                });
            }
            // 0.50.0 §5.4: a reward's effects write like an `::assert` /
            // `::retract` in its grant point.
            for quest in &doc.quests {
                for grant in crate::reward_effects::quest_grants(quest, &item.snapshot.reward_kinds)
                {
                    match grant.fact() {
                        Some((p, true)) => {
                            asserted.insert(p.relation.clone());
                            for f in vocab.asserted_facts(p) {
                                produced.entry(f.relation).or_default().insert(f.args);
                            }
                        }
                        Some((p, false)) => retracts.extend(QueryPattern::from_fact_pattern(p)),
                        None => {}
                    }
                }
            }
        }
        let mut key_groups: BTreeMap<String, HashMap<Vec<String>, Vec<Vec<String>>>> =
            BTreeMap::new();
        for (relation, tuples) in &produced {
            let Some(decl) = vocab.relations.get(relation) else {
                continue;
            };
            if decl.key.is_empty() {
                continue;
            }
            let groups = key_groups.entry(relation.clone()).or_default();
            for args in tuples {
                let key = key_of(&decl.key, args)
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                let group = groups.entry(key).or_default();
                if group.len() < 2 {
                    group.push(args.clone());
                }
            }
        }
        let mut root = Root {
            vocab,
            may,
            retracts,
            key_groups,
            asserted,
            param_asserted,
            seeds: Arc::default(),
            entry_reads: BTreeMap::new(),
        };
        root.seeds = Arc::new(
            vocab
                .seeds
                .iter()
                .filter(|f| root.crosses(f))
                .map(|f| (f.clone(), Provenance::Seed))
                .collect(),
        );
        root
    }

    /// The must set every walk starts from: the seeds alone.
    pub(crate) fn start(&self) -> Facts {
        Facts {
            seeds: Arc::clone(&self.seeds),
            own: FactMap::new(),
        }
    }

    /// The seeds as must facts, fact-sorted — the part every slot shares.
    pub(crate) fn seed_facts(&self) -> Arc<Vec<MustFact>> {
        Arc::new(
            self.seeds
                .iter()
                .map(|(fact, provenance)| MustFact {
                    fact: fact.clone(),
                    provenance: provenance.clone(),
                })
                .collect(),
        )
    }

    pub(crate) fn is_derived(&self, relation: &str) -> bool {
        self.vocab.relations.get(relation).is_some_and(|d| d.derive)
    }

    /// The `key:` tuple of `f`: `None` when its relation declares no key (see
    /// [`key_of`]).
    fn key_tuple<'f>(&self, f: &'f GroundFact) -> Option<Vec<&'f str>> {
        let decl = self.vocab.relations.get(&f.relation)?;
        if decl.key.is_empty() {
            return None;
        }
        Some(key_of(&decl.key, &f.args))
    }

    /// `true` iff asserting `new` removes `old` through `key:`.
    pub(crate) fn displaces(&self, new: &GroundFact, old: &GroundFact) -> bool {
        new.relation == old.relation
            && new.args != old.args
            && matches!((self.key_tuple(new), self.key_tuple(old)), (Some(a), Some(b)) if a == b)
    }

    /// §4 stability: nothing anywhere can remove `f` once it holds.
    fn monotone(&self, f: &GroundFact) -> bool {
        let Some(decl) = self.vocab.relations.get(&f.relation) else {
            return false;
        };
        if decl.derive || decl.reserved || self.vocab.is_unbounded(&f.relation, decl) {
            return false;
        }
        if self.retracts.iter().any(|q| q.matches(f)) {
            return false;
        }
        // Displaced iff some produced tuple of `f`'s relation shares its
        // `key:` tuple with other arguments (`Self::displaces`).
        !self.key_groups.get(&f.relation).is_some_and(|groups| {
            let key: Vec<String> = key_of(&decl.key, &f.args)
                .into_iter()
                .map(str::to_string)
                .collect();
            groups
                .get(&key)
                .is_some_and(|group| group.iter().any(|args| *args != f.args))
        })
    }

    /// Monotone and neither `tier: scene` nor `tier: quest` — may cross a
    /// document boundary.
    pub(crate) fn crosses(&self, f: &GroundFact) -> bool {
        self.monotone(f)
            && self
                .vocab
                .relations
                .get(&f.relation)
                .is_some_and(|d| !matches!(d.tier.as_deref(), Some("scene" | "quest")))
    }

    /// Crossing and not `tier: season:<name>` (a season's opening resets
    /// those to the seeds; a presentation's end and a quest's reset clear
    /// the scene and quest ones, 0.55.0 §6) — still holds after anything the
    /// engine may run between judging a deferred lifecycle handler's guard
    /// and running its body (#203, 0.50.0 §5.4).
    pub(crate) fn outlasts_deferral(&self, f: &GroundFact) -> bool {
        self.crosses(f)
            && self.vocab.relations.get(&f.relation).is_some_and(|d| {
                d.tier
                    .as_deref()
                    .and_then(lute_manifest::season::season_ref)
                    .is_none()
            })
    }

    /// Crossing, and every reset that clears `f` also undoes what
    /// established it, so `f` still holds wherever that condition is still
    /// true (0.50.0 §5.4). `undone_by` is the tier whose reset makes the
    /// condition false again: `None` when no reset does (`visited()`,
    /// `entry.X.everRead`), `run` for `entry.X.read`, a quest's own `tier=`
    /// for its `start=` (the reset returns the quest to `unset`). `tier:
    /// user` / `app` facts are never reset; an absent relation `tier:` is
    /// `run`.
    pub(crate) fn carried(&self, f: &GroundFact, undone_by: Option<&str>) -> bool {
        self.crosses(f)
            && self
                .vocab
                .relations
                .get(&f.relation)
                .is_some_and(|d| outlasts_reset(d.tier.as_deref().unwrap_or("run"), undone_by))
    }
}

/// 0.50.0 §5.4, one rule for facts and state: a value of `tier` still holds
/// wherever the condition that carried it does iff no reset clears the tier
/// (`user`, `app`) or the reset that does also makes that condition false
/// again (`undone_by`, as [`Root::carried`] names it).
pub(crate) fn outlasts_reset(tier: &str, undone_by: Option<&str>) -> bool {
    matches!(tier, "user" | "app") || undone_by == Some(tier)
}

/// The `key:` tuple (`key`, non-empty) of a fact with `args`; an
/// out-of-range index yields the empty tuple, which every fact of the
/// relation shares (the malformed key is `E-RELATION-DOMAIN`'s; treating it
/// as maximally displacing keeps the must set sound).
fn key_of<'f>(key: &[i64], args: &'f [String]) -> Vec<&'f str> {
    let mut out = Vec::with_capacity(key.len());
    for &i in key {
        match usize::try_from(i).ok().and_then(|i| args.get(i)) {
            Some(a) => out.push(a.as_str()),
            None => return Vec::new(),
        }
    }
    out
}

/// Visit every node of `nodes`, nested bodies included.
pub(crate) fn scan<'n>(nodes: &'n [Node], f: &mut impl FnMut(&'n Node)) {
    for node in nodes {
        f(node);
        match node {
            Node::Branch(b) => {
                for c in &b.choices {
                    scan(&c.body, f);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies() {
                    scan(b, f);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    scan(body, f);
                }
            }
            Node::On(o) => scan(&o.body, f),
            Node::Objective(o) => scan(&o.body, f),
            Node::Line(_)
            | Node::Directive(_)
            | Node::Set(_)
            | Node::Timeline(_)
            | Node::Assert(_)
            | Node::Retract(_) => {}
        }
    }
}
