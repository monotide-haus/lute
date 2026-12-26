//! One walk through the [`Machine`], its folded carry and the runtime halt
//! kinds.  A caller-owned [`WalkDriver`] supplies the walk driver and builds
//! any play/report messages.

use std::collections::{BTreeMap, VecDeque};

use serde_json::Value as Json;

use super::project::ExecProject;
use super::world::World;
use crate::UnresolvedAtom;
use crate::datalog::Fact;
use crate::{BridgeQueues, Carry, Machine, Seed};

/// A finished walk: its carry and host-collected transcript.
#[derive(Debug)]
pub struct Walked {
    pub carry: Carry,
    pub transcript: Vec<Json>,
    /// Bridge answers consumed by this walk, grouped by plugin tag.
    pub bridges: BTreeMap<String, Vec<crate::BridgeAnswer>>,
}

/// Fold a finished walk back into the world: persistent tiers only
/// (`scene.*` never carries, nor a `tier: scene` fact), facts, quest statuses
/// and claims, the accepts it made (dsl 0.21.0 §7a.3) for the next quest
/// advance, and how far it consumed the script's multi-decision `choose:`
/// lists and the bridge answers.
pub fn absorb(p: &ExecProject, w: &mut World, outcome: &Walked) {
    let carry = &outcome.carry;
    for (k, v) in &carry.state {
        // dsl 0.26.0 §5: `occasion.target` lives only while its beat runs.
        if !k.starts_with("scene.") && k != lute_manifest::semantics::beats::OCCASION_TARGET {
            w.state.insert(k.clone(), v.clone());
        }
    }
    w.facts = carry.base_facts.clone();
    // 0.55.0 §2: scene facts end with the walk, and the seeds are restored.
    if !p.scene_relations.is_empty() {
        let scene = |f: &&Fact| p.scene_relations.contains(&f.0);
        // Only when the two differ: a write copies the whole set.
        if !w
            .facts
            .iter()
            .filter(scene)
            .eq(p.seed_facts.iter().filter(scene))
        {
            w.facts.retain(|(rel, _)| !p.scene_relations.contains(rel));
            w.facts.extend(p.seed_facts.iter().filter(scene).cloned());
        }
    }
    w.quest_facts = carry.quest_facts.clone();
    w.quests = carry.quest_status.clone();
    w.quest_instances = carry.quest_instances.clone();
    for id in &carry.accepted {
        if !w.accepts.contains(id) {
            w.accepts.push(id.clone());
        }
    }
    for id in &carry.accepted_next_run {
        if !w.next_run_accepts.contains(id) {
            w.next_run_accepts.push(id.clone());
        }
    }
    w.failed_objectives
        .extend(carry.failed_objectives.iter().cloned());
    w.stage = carry.stage.clone();
}

/// Why the playthrough stopped short of its last step.
#[derive(Debug)]
pub enum PlayHalt {
    /// A `pick` that is not eligible, or a scripted `choose:`
    /// decision the runner refused (`E-TRACE-CHOICE`: guard false, or a
    /// spent `once` option) at its presentation point.
    Error(String),
    /// dsl 0.41.0 §5.2: a raise the engine would not make (its
    /// `raisedWhen` is false, or the game is over and the occasion is not
    /// `outsideRun`). `lute play` prints it as an error; the runtime rejects
    /// the input (`E-OCCASION-GATE`) with the state unchanged.
    Refused(String),
    /// 0.55.0 §5.1: a bridge answer that writes what its call cannot hold.
    /// Only the runtime reports it, rejecting the input (`E-RUNTIME-INPUT`)
    /// with the state unchanged; `lute play` reads it as an [`Self::Error`].
    Rejected(String),
    /// The runner refused a malformed artifact / unknown command.
    Fatal(String),
    /// Something the reference runner cannot decide.
    Incomplete(String),
}

impl PlayHalt {
    /// The halt as every surface prints it: plain text, no spec citations
    /// ([`lute_core_span::plain_message`]).
    pub fn message(&self) -> std::borrow::Cow<'_, str> {
        match self {
            PlayHalt::Error(m)
            | PlayHalt::Refused(m)
            | PlayHalt::Rejected(m)
            | PlayHalt::Fatal(m)
            | PlayHalt::Incomplete(m) => lute_core_span::plain_message(m),
        }
    }

    pub fn exit_label(&self) -> &'static str {
        match self {
            PlayHalt::Incomplete(_) => "incomplete",
            PlayHalt::Error(_)
            | PlayHalt::Refused(_)
            | PlayHalt::Rejected(_)
            | PlayHalt::Fatal(_) => "error",
        }
    }
}

/// Why one value went unknown, as a sentence fragment.
pub fn describe_atom(atom: &UnresolvedAtom) -> String {
    match atom {
        UnresolvedAtom::Path(p) => format!("state path `{p}` has no value"),
        UnresolvedAtom::Fact(f) | UnresolvedAtom::DerivedFact(f) => {
            format!("fact `{f}` is undetermined")
        }
        UnresolvedAtom::Time => {
            "now()/validAt(...) has no reference-runtime resolution".to_string()
        }
    }
}

pub fn describe_atoms(atoms: &[UnresolvedAtom]) -> String {
    let mut parts: Vec<String> = atoms.iter().map(describe_atom).collect();
    parts.dedup();
    if parts.is_empty() {
        "it does not evaluate to a bool".to_string()
    } else {
        parts.join("; ")
    }
}

/// How a finished runner walk halts the playthrough, if it does.
pub fn walk_stop<F: super::WalkDriver>(
    factory: &F,
    result: Result<(), crate::WalkError>,
    outcome: &Walked,
    what: &str,
    doc_json: &Json,
) -> Option<PlayHalt> {
    match result {
        Err(msg) => factory.halt(Err(msg), outcome, what, doc_json),
        Ok(()) => factory.halt(Ok(()), outcome, what, doc_json),
    }
}

/// Build one walk from a caller-owned driver factory.
pub fn play_machine<F: super::WalkDriver>(
    p: &ExecProject,
    w: &World,
    doc: &str,
    seed: Seed,
    carry: Carry,
    choose: &BTreeMap<String, Vec<String>>,
    factory: &mut F,
) -> Machine<F::Driver> {
    let machine = Machine::resume_with_project_schema(
        &p.artifacts[doc],
        std::sync::Arc::clone(&p.codes[doc]),
        seed.clone(),
        carry,
        factory.new_driver(doc, choose, w),
        std::sync::Arc::clone(&p.store_schemas[usize::from(seed.derive)]),
    )
    .with_visited(&w.visited)
    .with_bridge_reads(std::sync::Arc::clone(&p.bridge_reads))
    .with_quest_relations(std::sync::Arc::clone(&p.quest_relations));
    let Some(observer) = factory.observer() else {
        return machine;
    };
    machine.with_eval_observer(move |raw, value, atoms, snapshot| {
        observer(raw, value, atoms, snapshot);
    })
}

/// The bridge answers a walk consumed: per tag, the head of `before`'s step
/// queue then of its top queue, as many as `after` no longer holds.
pub fn consumed_bridges(
    before: &BridgeQueues,
    after: &BridgeQueues,
) -> BTreeMap<String, Vec<crate::BridgeAnswer>> {
    let mut out: BTreeMap<String, Vec<crate::BridgeAnswer>> = BTreeMap::new();
    for (was, now) in [(&before.step, &after.step), (&before.top, &after.top)] {
        for (tag, queue) in was {
            let left = now.get(tag).map_or(0, VecDeque::len);
            let taken = queue.len().saturating_sub(left);
            if taken > 0 {
                out.entry(tag.clone())
                    .or_default()
                    .extend(queue.iter().take(taken).cloned());
            }
        }
    }
    out
}
