//! The path-sensitive must set (dsl 0.20.0 §4): for every guard slot of one
//! project root, the ground facts live on **every** route reaching it, each
//! with the site that establishes it ([`Provenance`]). The result fills the
//! [`MustMap`] half of [`crate::fact_env::FactEnv`].
//!
//! **Stability.** A fact crosses time the author does not control — a
//! document boundary, an engine-chosen quest/entry moment — only when it is
//! *monotone*: no `::retract` pattern anywhere in the root matches it, no
//! other assert (or seed) shares its `key:` tuple with a different value, and
//! its relation is neither reserved, unbounded, nor derived. `tier: scene`
//! facts never cross a document boundary at all, nor do `tier: quest` facts
//! (the engine clears them with their quest, at a time no document controls).
//!
//! **Resets (0.50.0 §5.4).** A crossing fact is carried across a document
//! boundary only if every reset that clears it also undoes what established
//! it ([`Root::carried`]). `tier: user` / `app` facts are never reset. A
//! `tier: run` or `tier: season:<name>` fact is carried only where the same
//! reset makes the condition that carried it false again: `entry.X.read` (a
//! new run clears the flag) carries run facts, and a quest's `start=` carries
//! the facts of the quest's own tier into its body (#205). `visited()` and
//! `entry.X.everRead` survive every reset, so they carry neither.
//!
//! **Within a document** the walk is a forward must-dataflow over the node
//! stream with the fork/join shape of definite assignment
//! ([`crate::defassign`]), except that a join here always INTERSECTS the
//! incoming set too whenever a construct may be skipped (defassign's
//! write-only lattice can keep the pre-block set, but a retract inside an arm
//! can shrink a must set, so the fall-through route must be met, not kept):
//!
//! - `::assert{F}` adds `F` and removes every fact `F` displaces through
//!   `key:`; `::retract{P}` removes every fact matching `P`. Either drops the
//!   derived facts a guard assumed (their support may have changed).
//! - `<branch>` / `<match>` arms fork and meet; a branch without an
//!   unconditional choice, or a non-exhaustive match, also meets the
//!   pre-block set. A `<hub>` body runs zero or more times: its entry set is
//!   the greatest fixpoint `X = pre ∩ ⋂ arm_out(X)`, which is also its exit.
//! - `::end` sends the current set to the document's exit; `::jump{to}` sends
//!   it (with its own guard assumed, when guarded) to its label, where it is
//!   met with the fall-through route; an unguarded `::jump` ends the
//!   fall-through route.
//! - A guard is an assumption inside its region (D-D): every positive
//!   top-level conjunct `holds(F)` of a `<when test>`, `<choice when>`,
//!   guarded `::jump`, `<on when>`, `<objective done>`, entry `when`, or scene
//!   beat `when` (dsl 0.21.0 §3.1) with a ground `F` is in the set inside it.
//!   A content line's `when=` guards nothing after it.
//!
//! At every guard slot the set BEFORE the slot's own assumption is recorded
//! (a slot visited more than once — a hub body — keeps the intersection of
//! its visits), and the derived facts its rules produce over it are added
//! ([`derive_guaranteed`]) when the map is filled.
//!
//! **Entry points.** A scene starts from its `Must_in`: the monotone seeds
//! plus the never-reset (`user` / `app`) monotone facts its `after:` formula
//! guarantees (`visited(A)` → `Must_out(A)`, `&&` unions, `||` intersects,
//! `completed`/`active` nothing), memoized over the connectivity graph's
//! topological order like the scalar envelope (`crate::envelope::propagate`);
//! a scene on or past a cycle, or one the graph does not host, starts from
//! the seeds alone. A
//! beat scene's `when` slot sees `Must_in` (a beat is eligible only once its
//! `after:` holds) and its assumptions hold throughout the scene, which runs
//! as soon as the beat is chosen (dsl 0.21.0 §4).
//! `Must_out` is the meet of every route to the document's end (`::end`
//! included), restricted to the facts `visited()` carries. Quest bodies start
//! from the seeds plus the facts `start` assumes and carries (plus `<on when>`
//! / `<objective done>` inside their own bodies); a lore entry body starts
//! from the seeds plus its `when`'s assumptions. Quest `start`/`fail` and
//! entry `when` slots see the seeds.
//!
//! **Entry reads (dsl 0.24.0 §6).** A guard conjunct `entry.X.read` (or
//! `== true`) assumes the facts entry X's body guarantees on every route
//! through it that `entry.X.read` carries — its effects run on the first read
//! of each run, and a crossing fact nothing removes still holds afterwards.
//! `entry.X.everRead` assumes only the never-reset ones: a later run's
//! `everRead` does not re-run the effects, and the run tier has been reset.

mod flow;
mod root;
mod walk;

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::ProjectDoc;
use crate::check::FoldedEnv;
use crate::connectivity::{ConnGraph, NodeId, PrereqState};
use crate::fact_env::{MaySet, MustClosure, MustFact, MustMap, RootVocab};
#[cfg(doc)]
use crate::fact_env::{Provenance, derive_guaranteed};
use flow::{FactMap, Facts};
use lute_manifest::semantics::prereq::PrereqFormula;
use root::Root;
pub(crate) use root::{content_written, outlasts_reset};
pub use root::{stable_seeds, unproduced_relations};
use walk::{entry_outcomes, walk_doc};

/// The must analysis of one project root.
#[derive(Clone, Debug, Default)]
pub struct FactMust {
    /// Every guard slot's guaranteed facts, derived closure included.
    pub slots: MustMap,
    /// Per scene key (`NodeId::Scene`) and bundle beat key (`NodeId::Beat`,
    /// an `after`-less entry: the seeds): the facts guaranteed on arrival
    /// (`Must_in`), derived closure included — `lute scenario`'s fact
    /// envelope.
    pub scene_entry: BTreeMap<String, Vec<MustFact>>,
}

/// Compute the root's must sets. `docs` and `foldeds` are parallel (one
/// resolved root); `graph` is its connectivity graph; `vocab`/`may` its root
/// vocabulary and may set (negated rule atoms are decided against `may`, so
/// any sound — i.e. not smaller than the true — may set keeps this sound).
pub fn compute_must(
    docs: &[ProjectDoc<'_>],
    foldeds: &[&FoldedEnv],
    graph: &ConnGraph,
    vocab: &RootVocab,
    may: &MaySet,
) -> FactMust {
    let mut root = Root::new(docs, vocab, may);
    root.entry_reads = entry_outcomes(&root, docs, foldeds);
    // T2-1: the derived closure, prepared once for the root (its seed
    // closure included) and applied to a slot only when the slot is read.
    let closure = Arc::new(MustClosure::new(vocab, may, root.seeds.keys().cloned()));
    let mut out = FactMust::default();
    // HW27-11: a slot the walks record nothing for (a beat without a
    // `when`, a gate judged at a raise) still has the stable seeds.
    out.slots.set_baseline(&root.seed_facts(), &closure);
    let mut must_out: BTreeMap<String, FactMap> = BTreeMap::new();
    let mut walked = vec![false; docs.len()];
    // First index per path — `position`'s answer, without a scan per node.
    let mut doc_ix: std::collections::HashMap<&std::path::Path, usize> =
        std::collections::HashMap::with_capacity(docs.len());
    for (idx, item) in docs.iter().enumerate() {
        doc_ix.entry(item.path).or_insert(idx);
    }
    for id in &graph.topo_order {
        let NodeId::Scene(key) = id else {
            continue;
        };
        let Some(info) = graph.nodes.get(id) else {
            continue;
        };
        let Some(&idx) = doc_ix.get(info.path.as_path()) else {
            continue;
        };
        if walked[idx] {
            continue;
        }
        walked[idx] = true;
        let mut entry = root.start();
        if let PrereqState::Valid(f) = &info.prereq {
            for (fact, provenance) in after_facts(f, &must_out) {
                entry.add(fact, provenance);
            }
        }
        out.scene_entry
            .insert(key.clone(), with_derived(&closure, entry.clone()));
        let end = walk_doc(
            &root,
            &closure,
            &docs[idx],
            foldeds[idx],
            entry,
            &mut out.slots,
        );
        // Only what the route adds to the seeds matters downstream: an
        // `after:` set only ever adds to a walk's seeds. Every reader of
        // `must_out` is a `visited()`, which no reset makes false.
        let mut end = end.map_or_default(Facts::beyond_seeds);
        end.retain(|f, _| root.carried(f, None));
        must_out.insert(key.clone(), end);
    }
    // Scenes on or past a cycle (absent from `topo_order`), duplicates and
    // unidentifiable scenes, bundle beats, quest and lore documents: seeds
    // only.
    for (idx, item) in docs.iter().enumerate() {
        if !walked[idx] {
            walk_doc(
                &root,
                &closure,
                item,
                foldeds[idx],
                root.start(),
                &mut out.slots,
            );
        }
    }
    for (key, info) in &graph.nodes {
        if let NodeId::Scene(k) | NodeId::Beat(k) = key
            && !out.scene_entry.contains_key(k)
            && doc_ix.contains_key(info.path.as_path())
        {
            out.scene_entry
                .insert(k.clone(), with_derived(&closure, root.start()));
        }
    }
    out
}

/// The non-seed facts an `after:` formula guarantees on arrival (§4 entry
/// points; `must_out` holds each scene's non-seed facts `visited()` carries). A
/// `completed(q)` / `active(q)` guarantees nothing: a quest's reward
/// asserts are possible there, never Must (0.50.0 §5.4) — a run or season
/// reset clears its facts but not a `user`-tier quest's status, and a host
/// may seed a quest complete without its grants.
fn after_facts(f: &PrereqFormula, must_out: &BTreeMap<String, FactMap>) -> FactMap {
    match f {
        PrereqFormula::Visited(key) => must_out.get(key).cloned().unwrap_or_default(),
        PrereqFormula::Completed(_) | PrereqFormula::Active(_) => FactMap::new(),
        PrereqFormula::And(l, r) => {
            let mut out = after_facts(l, must_out);
            for (fact, provenance) in after_facts(r, must_out) {
                out.entry(fact).or_insert(provenance);
            }
            out
        }
        PrereqFormula::Or(l, r) => {
            let mut out = after_facts(l, must_out);
            let right = after_facts(r, must_out);
            out.retain(|fact, _| right.contains_key(fact));
            out
        }
    }
}

/// `facts` materialized, then their derived facts (the scene entry sets).
fn with_derived(closure: &MustClosure, facts: Facts) -> Vec<MustFact> {
    let mut base: Vec<MustFact> = facts
        .seeds
        .iter()
        .filter(|(f, _)| !facts.own.contains_key(*f))
        .chain(facts.own.iter())
        .map(|(fact, provenance)| MustFact {
            fact: fact.clone(),
            provenance: provenance.clone(),
        })
        .collect();
    base.sort_by(|a, b| a.fact.cmp(&b.fact));
    let derived = closure.derived(&base);
    base.extend(derived.iter().cloned());
    base
}
