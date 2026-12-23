//! Per-document guaranteed (`G`) / possible (`P`) write sets (connectivity
//! layer T8, dsl §4.3 "§C effect summary"). `G` is [`defassign`]'s own
//! end-of-document `Assigned` set — the must-write join (`intersect_all`) it
//! already computes to drive `E-MAYBE-UNSET` — filtered to the two monotonic
//! tiers the envelope lattice tracks. `P` is an INDEPENDENT flat,
//! path-insensitive scan of every `::set`/record-sugar target reachable
//! ANYWHERE in the node stream: every `<branch>`/`<match>`/`<hub>`/`<on>`/
//! `<objective>` arm counts, including the non-dominating (may-only) writes
//! `defassign`'s `intersect_all` deliberately drops from `G` — so `P` is a
//! strict superset-shaped view of `G` (`P ⊇ G`), never derived from it.
//!
//! ## Tier scope (dsl §9.1, §4.3)
//! Both `G` and `P` are filtered to `run.*`/`user.*` only. `quest.<id>.*` is
//! engine-reserved scratch that MAY be cleared mid-run (dsl 0.2.0 §5), so it
//! is deliberately excluded, along with `scene.*`/`app.*` (out of scope for
//! this analysis).
//!
//! ## Resets (0.50.0 §5.4)
//! A new run clears `run.*` and no reset makes `visited()` false, so a
//! guaranteed write is carried across a route atom only if every reset that
//! clears it also undoes the atom ([`survives`], the rule the fact envelope
//! applies): `visited()` carries `user.*` alone, `completed(Q)` also `run.*`
//! when `Q` is `tier="run"`. `P` keeps every write.
//!
//! ## `::assert`/`::retract` are out of scope
//! A `::assert{…}`/`::retract{…}` target is a relational FACT (dsl 0.3.0 §5),
//! not a scalar `state:` path — `Node::Assert`/`Node::Retract` carry no
//! `state:` path at all, so they never contribute to either set here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_syntax::ast::{
    Arm, AttrValue, Branch, Choice, ClipNode, Hub, Match, Node, Objective, On, Quest, Timeline,
};

use crate::connectivity::{ConnGraph, NodeId, PrereqState};
use crate::defassign::{check_definite_assignment, Assigned};
use crate::meta::Namespace;
use lute_manifest::semantics::prereq::PrereqFormula;

/// `true` when `path` resolves to the `run.*`/`user.*` tier — the two
/// monotonic namespaces the envelope lattice tracks (dsl §4.3). Every other
/// tier (`scene.*`/`app.*`/`quest.*`) and any non-state-path string returns
/// `false`. `pub`: connectivity T11's `lute-cli` reconciliation pass reuses
/// this exact filter (never a re-derived tier check) when deciding which
/// per-file `E-MAYBE-UNSET` diagnostics are even eligible for envelope
/// reclassification — an out-of-scope read must never be touched.
pub fn in_envelope_scope(path: &str) -> bool {
    matches!(
        crate::meta::namespace_of(path),
        Some(Namespace::Run | Namespace::User)
    )
}

/// `true` when the value of the state path `path` survives every reset that
/// leaves true what carried it — `undone_by` is the tier whose reset makes
/// that condition false again ([`crate::fact_must::outlasts_reset`]).
pub(crate) fn survives(path: &str, undone_by: Option<&str>) -> bool {
    let tier = path.split_once('.').map_or(path, |(tier, _)| tier);
    crate::fact_must::outlasts_reset(tier, undone_by)
}

fn insert_in_scope(out: &mut BTreeSet<String>, path: &str) {
    if in_envelope_scope(path) {
        out.insert(path.to_string());
    }
}

/// The guaranteed-write set `G` for a document (dsl §4.3): every path
/// [`crate::defassign::check_definite_assignment`] proved assigned on EVERY
/// execution path through the whole-document node stream, filtered to
/// `run.*`/`user.*`. Reuses `defassign`'s own computed set verbatim — no new
/// lattice, this is purely the tier filter.
pub fn guaranteed(assigned: &Assigned) -> BTreeSet<String> {
    assigned
        .iter()
        .filter(|p| in_envelope_scope(p))
        .cloned()
        .collect()
}

/// The possible-write set `P` for a document (dsl §4.3): every `::set` /
/// `<choice into>` record target reachable ANYWHERE in `nodes`, path-insensitively
/// (every branch/match/hub/on/objective arm counts, regardless of whether it
/// dominates), filtered to `run.*`/`user.*`. Independent of
/// `check_definite_assignment` — a write that occurs in only ONE arm of a
/// `<branch>`/`<match>`/`<hub>` (never proven by `intersect_all`, so absent
/// from `G`) still appears here.
pub fn possible_writes(nodes: &[Node]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    scan_nodes(nodes, &mut out);
    out
}

/// A scene document's `(G, P)` pair for [`PerDocEffects::scene`]: `G` is
/// [`guaranteed`] of its definite-assignment `writes`, and `P` is
/// [`possible_writes`] ∪ `G`. `G` may hold a write `possible_writes` never
/// scans — a blocking bridge call's result (0.49.0 §5.2) — and a guaranteed
/// write is a possible one, so every consumer (propagation, writer
/// attribution) sees `G ⊆ P`.
pub fn scene_effects(assigned: &Assigned, nodes: &[Node]) -> (BTreeSet<String>, BTreeSet<String>) {
    let g = guaranteed(assigned);
    let mut p = possible_writes(nodes);
    p.extend(g.iter().cloned());
    (g, p)
}

fn scan_nodes(nodes: &[Node], out: &mut BTreeSet<String>) {
    for node in nodes {
        match node {
            Node::Set(set) => insert_in_scope(out, &set.path),
            Node::Branch(branch) => scan_branch(branch, out),
            Node::Hub(hub) => scan_hub(hub, out),
            Node::Match(m) => scan_match(m, out),
            Node::On(on) => scan_on(on, out),
            Node::Objective(o) => scan_objective(o, out),
            Node::Timeline(tl) => scan_timeline(tl, out),
            // Content lines carry only `{{…}}` reads; directives carry no
            // state write; `::assert`/`::retract` target relational facts,
            // not `state:` paths (dsl 0.3.0 §5) — none contribute to `P`.
            Node::Line(_) | Node::Directive(_) | Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

fn scan_branch(branch: &Branch, out: &mut BTreeSet<String>) {
    for choice in &branch.choices {
        scan_choice(choice, out);
    }
}

fn scan_hub(hub: &Hub, out: &mut BTreeSet<String>) {
    for choice in &hub.choices {
        scan_choice(choice, out);
    }
    if let Some(r) = &hub.on_return {
        scan_nodes(&r.body, out);
    }
}

fn scan_choice(choice: &Choice, out: &mut BTreeSet<String>) {
    scan_choice_record(choice, out);
    scan_nodes(&choice.body, out);
}

fn scan_match(m: &Match, out: &mut BTreeSet<String>) {
    for arm in &m.arms {
        match arm {
            Arm::When { body, .. } | Arm::Otherwise { body, .. } => scan_nodes(body, out),
        }
    }
}

fn scan_on(on: &On, out: &mut BTreeSet<String>) {
    scan_nodes(&on.body, out);
}

fn scan_objective(o: &Objective, out: &mut BTreeSet<String>) {
    scan_nodes(&o.body, out);
}

fn scan_timeline(tl: &Timeline, out: &mut BTreeSet<String>) {
    for track in &tl.tracks {
        for clip in &track.clips {
            if let ClipNode::Set(set) = &clip.node {
                insert_in_scope(out, &set.path);
            }
        }
    }
}

/// A `<choice into="run.<path>" [value=…]>` (dsl 0.6.0 §2) is EXACTLY a
/// `::set{run.<path> = value}` appended to the arm when the choice is selected
/// — the engine materializes the write (`check_choice_record`, check.rs owns
/// validating the sugar's well-formedness; this only extracts the target for
/// `P`). `into=` ALONE drives the record now (the `persist=` attr was removed
/// in 0.6.0); the tier filter is applied anyway for a malformed/unvalidated
/// document.
fn scan_choice_record(choice: &Choice, out: &mut BTreeSet<String>) {
    if let Some(into) = choice.attrs.iter().find(|a| a.key == "into") {
        if let AttrValue::Str(path) = &into.value {
            insert_in_scope(out, path);
        }
    }
}

/// The guaranteed-write must-set for ONE body's node stream taken ALONE (dsl
/// §4.3): reruns T8's write-only definite-assignment pass
/// (`check_definite_assignment`) as if `nodes` were a whole document on its
/// own — so a `<branch>`/`<match>` nested in the body still intersects its
/// own arms exactly as `guaranteed`/`G` does for a whole document — then
/// applies the same `run.*`/`user.*` tier filter. Diagnostics (and the
/// fall-back-to-entry-state read set, connectivity T11) are discarded: the
/// body was already validated by the real `check_definite_assignment` pass
/// over the whole quest document; this is a read-only re-derivation of its
/// guaranteed-write set, not a second source of diagnostics.
fn body_guaranteed(nodes: &[Node], schema: &crate::StateView) -> BTreeSet<String> {
    let (_diags, writes, _reads) =
        check_definite_assignment(nodes, &crate::defassign::Scope::bare(schema), None);
    guaranteed(&writes)
}

/// `writesOnComplete(Q)` (dsl §4.3, spec lines 416/422-430):
/// `Atom completed(Q): G = P = writesOnComplete(Q)` — a SINGLE set doubles
/// as both the guaranteed AND possible side of the `completed(Q)` atom;
/// there is no separate possible-only variant. Union, across each REQUIRED
/// objective's body plus the `questComplete` `<on>` handler's body, of each
/// body's own guaranteed-write must-set (`body_guaranteed` — INTERSECT
/// within a body, since a body may itself contain a `<branch>`/`<match>`,
/// dsl §6.7). OPTIONAL objectives (`Objective::optional`) are skipped
/// before their body is ever walked — they need not fire for completion
/// (dsl 0.2.0 §6.4), so crediting their writes would be unsound. The
/// `questComplete` handler ALWAYS contributes, regardless of its own
/// `when` guard: spec line 428 treats it, exactly like every required
/// objective, as firing "independently and unconditionally-once on
/// completion" — that is the analysis's dominance assumption for this
/// atom, not the wider ECA dispatch grammar's `when` semantics elsewhere.
/// The bodies that qualify each fire unconditionally, so nothing narrows
/// between them — UNION across them. Filtered to `run.*`/`user.*` (same
/// tier scope as `guaranteed`/`possible_writes`; `body_guaranteed` already
/// applies it per body, so the union stays in scope for free). `Objective`/
/// `On` nodes only ever appear directly in a quest's own body, never nested
/// (grammar admission, dsl 0.2.0 §6.7 — mirrors `match_check::check_quest`'s
/// and `project_check`'s own top-level-only objective scans), so a single
/// top-level pass over `q.body` is exhaustive.
pub fn writes_on_complete(q: &Quest, schema: &crate::StateView) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for node in &q.body {
        match node {
            Node::Objective(o) if !o.optional => out.extend(body_guaranteed(&o.body, schema)),
            Node::On(on) if on.event == "questComplete" => {
                out.extend(body_guaranteed(&on.body, schema));
            }
            _ => {}
        }
    }
    out
}

/// One graph node's computed envelope (dsl §4.3 propagation table, spec
/// lines 415-419): `guaranteed` — every `run.*`/`user.*` path proven set on
/// EVERY route reaching this node under its declared `after` graph and kept
/// by every reset that leaves the route satisfied;
/// `possible` — every path set on AT LEAST ONE such route. `guaranteed ⊆
/// possible` always holds by construction (§4.3 lines 458-463:
/// `guaranteed` licenses "no diagnostic", `possible` gates
/// `E-STATE-MAYBE-UNAVAILABLE`).
///
/// `D` (the project's schema-default `run.*`/`user.*` set, spec lines
/// 442-447) belongs to BOTH sides of every node's envelope — including a
/// `completed(Q)`-only formula, whose own table entry (`G = P =
/// writesOnComplete(Q)`, spec line 416) does not mention `D` on its face —
/// because a schema-defaulted path is seeded at scene entry regardless of
/// which route reached this node (spec lines 445-447): `D ⊆ guaranteed(n)`
/// holds at EVERY node. [`propagate`] returns each node's ROUTE part only
/// and holds `D` once for the project (spec 0.49.0 §9.2 R5: `D` is
/// project-wide data, never copied per node); [`Env::with_floor`] is the
/// whole envelope. The table is unchanged by this: `∪` and `∩` with `D`
/// unioned afterwards give what they gave with `D` in every operand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Env {
    pub guaranteed: BTreeSet<String>,
    pub possible: BTreeSet<String>,
}

impl Env {
    /// This route part with the entry floor `d` on both sides: the node's
    /// whole envelope.
    pub fn with_floor(mut self, d: &BTreeSet<String>) -> Self {
        self.guaranteed.extend(d.iter().cloned());
        self.possible.extend(d.iter().cloned());
        self
    }

    /// 0.50.0 §5.4: a route here writes `path`, but a new run clears it while
    /// the route stays satisfied, and no route keeps it — so the envelope
    /// settles nothing and a read of it stays the document's own
    /// `E-MAYBE-UNSET`.
    pub fn cleared_by_reset(&self, path: &str) -> bool {
        !survives(path, None) && self.possible.contains(path) && !self.guaranteed.contains(path)
    }
}

/// Per-document effect data [`propagate`] needs to resolve `visited(Y)`/
/// `completed(Q)` atoms — pure data the caller (T11/T14 project wiring)
/// threads in from T8/T9's own passes; never recomputed here.
///
/// ## Contract: map KEY presence IS the resolvability signal
/// [`propagate`]'s taint check (see its doc comment) treats a MISSING key
/// as "this atom's effect source could not be resolved" — NOT as "resolved
/// to the empty set". The caller MUST insert an entry (even an empty pair/
/// empty set) for every scene/quest it successfully resolved, and MUST
/// OMIT the entry entirely for anything it could not resolve — an unknown
/// `visited`/`completed` target ([`crate::connectivity`]'s own
/// `E_CONN_UNKNOWN_NODE` concern) or an AMBIGUOUS quest id (2+
/// declarations, T6's `ambiguous_quest_ids`). Populating a key with a
/// guessed/partial write set for something unresolved would silently
/// under-approximate `possible` downstream.
#[derive(Clone, Debug, Default)]
pub struct PerDocEffects {
    /// T8's `(guaranteed, possible_writes)` pair for a SCENE's own
    /// document, keyed by the same canonical key its
    /// [`crate::connectivity::NodeId::Scene`] carries. A `visited(Y)` atom
    /// is tainted (see [`propagate`]) when `Y` has no entry here —
    /// INDEPENDENT of `g.nodes`/`g.edges`, since a resolved scene is
    /// always a graph node anyway (`assemble_graph` makes every scene a
    /// node unconditionally).
    pub scene: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    /// T9's [`writes_on_complete`], keyed by quest id — the same id a
    /// `PrereqFormula::Completed`/[`crate::connectivity::NodeId::Quest`]
    /// carries. Present for every quest the caller resolved UNAMBIGUOUSLY,
    /// whether or not it declares `after` (`writesOnComplete` needs no
    /// `after` — deliberately NOT gated on `g.nodes`, since a plain quest
    /// with no `after` is a valid leaf dependency that is intentionally
    /// never a graph node, dsl §4.1/connectivity.rs `assemble_graph`'s own
    /// edge model). A `completed(Q)` atom is tainted when `Q` has no entry
    /// here — including an AMBIGUOUS quest id, which the caller MUST omit
    /// rather than pick one of its declarations' write sets arbitrarily.
    pub quest_writes_on_complete: BTreeMap<String, BTreeSet<String>>,
    /// The `tier=` of every quest above that declares one, by quest id: the
    /// reset that makes `completed(Q)` false again. A quest absent here is
    /// `tier="user"`, which none does.
    pub quest_tiers: BTreeMap<String, String>,
}

/// Compute every graph node's [`Env`] by memoized structural recursion over
/// its `after` formula, one linear pass over `g.topo_order` (dsl §4.3 spec
/// lines 411-419): `visited(Y)`/`completed(Q)` atoms, `&&`/`||`
/// composition, and the `Absent` entry base case `G = P = D`. Returns the
/// per-node ROUTE envelope map — each node's whole envelope is its entry
/// [`Env::with_floor`] the project's `D` ([`Env`]) — alongside a TAINTED
/// node set (envelope-specific — see below, deliberately NOT
/// [`crate::connectivity::check_reachability`]'s `Unknown`
/// classification).
///
/// ## Tainted nodes (soundness for `PrereqState::Invalid` + unresolvable atoms)
/// A node with a malformed `after` ([`PrereqState::Invalid`], already
/// reported once as `E-CONN-PROFILE`) has no well-defined envelope — its
/// `possible` set cannot be trusted to be complete. Rather than invent an
/// unbounded/"all paths possible" sentinel, this marks the node TAINTED and
/// gives it a placeholder `D`/`D` envelope (an empty route part; never
/// trusted downstream). A
/// node is ALSO tainted when its formula contains an atom whose effect
/// source `per_doc` cannot resolve at all — `visited(Y)` with `Y` absent
/// from `per_doc.scene`, or `completed(Q)` with `Q` absent from
/// `per_doc.quest_writes_on_complete` (an unknown target, or a quest id
/// the caller deliberately omitted as ambiguous — see [`PerDocEffects`]'s
/// contract) — silently contributing nothing for such an atom would
/// UNDER-APPROXIMATE `possible`. And a node whose formula references an
/// ALREADY-tainted node — via ANY `visited`/`completed` atom, on EITHER
/// side of `&&` OR `||` — is tainted too. Every tainted node gets a
/// placeholder envelope rather than running the table math on an
/// unreliable/incomplete input. Callers (T11) MUST skip emitting
/// `E-STATE-MAYBE-UNAVAILABLE` for any node in the returned tainted set.
///
/// This is DELIBERATELY stricter than reachability's tri-state lattice:
/// `check_reachability`'s `Or` recovers a clean `Reachable` arm even when
/// the other is `Unknown` (dominance — ANY reachable route makes the node
/// reachable). The envelope's `||` UNIONS `possible` across BOTH arms
/// (spec line 418) — `visited(InvalidY) || visited(LiveZ)`'s `possible`
/// necessarily folds in `InvalidY`'s unreliable contribution, so the WHOLE
/// node must be tainted even though `check_reachability` would call it
/// `Reachable`. Taint propagation here must NOT reuse `check_reachability`'s
/// `Unknown` set.
///
/// Memoized: each node's `Env` is computed once, reusing already-computed
/// predecessor envelopes from `envs` — sound because every `visited`/
/// `completed` target that is itself a graph node precedes `n` in
/// `topo_order` ([`crate::connectivity::assemble_graph`]'s own edge
/// invariant). Linear in total formula size across the graph.
pub fn propagate(
    g: &ConnGraph,
    per_doc: &PerDocEffects,
) -> (BTreeMap<NodeId, Env>, BTreeSet<NodeId>) {
    let mut envs: BTreeMap<NodeId, Env> = BTreeMap::new();
    let mut tainted: BTreeSet<NodeId> = BTreeSet::new();

    for id in &g.topo_order {
        let Some(info) = g.nodes.get(id) else {
            continue;
        };
        let (env, is_tainted) = match &info.prereq {
            // dsl 0.24.0 §2, 0.25.0 §4: an anchor is no `after` route — an
            // accepted quest activates mid-body of its anchor, a started one
            // whenever its `start` holds, so the anchor's writes are not
            // guaranteed there. [`quest_envelope`] answers an `after`-less
            // quest from the entry floor; so does its node. 0.51.0 §4.5: a
            // raise-anchored scene or beat too — one raiser of several ran.
            PrereqState::Absent | PrereqState::Anchored(_) => (Env::default(), false),
            PrereqState::Invalid => (Env::default(), true),
            PrereqState::Valid(f) => {
                if formula_tainted(f, per_doc, &tainted) {
                    (Env::default(), true)
                } else {
                    (eval_formula(f, per_doc, &envs), false)
                }
            }
        };
        if is_tainted {
            tainted.insert(id.clone());
        }
        envs.insert(id.clone(), env);
    }

    (envs, tainted)
}

/// `true` iff `f` contains an atom that is itself unresolvable — a
/// `visited(Y)` with `Y` absent from `per_doc.scene`, or a
/// `completed(Q)`/`active(Q)` with `Q` absent from
/// `per_doc.quest_writes_on_complete` (see
/// [`PerDocEffects`]'s contract: key ABSENCE is the resolvability signal,
/// deliberately never gated on `g.nodes` — a plain no-`after` quest is a
/// valid resolvable leaf that is intentionally never a graph node) — OR
/// references (via any `visited`/`completed`/`active` atom, through ANY
/// `&&`/`||` nesting) a node already in `tainted`. See [`propagate`]'s doc
/// comment for why this must NOT reuse `check_reachability`'s
/// `Or`-recovers-a-clean-arm logic — taint propagates through both
/// operators identically here.
///
/// `active(Q)` taints on exactly the same condition as `completed(Q)`: it
/// contributes `Q`'s completion writes to `possible` (see [`eval_formula`]),
/// so an unresolvable `Q` would UNDER-APPROXIMATE `possible` just as badly.
fn formula_tainted(f: &PrereqFormula, per_doc: &PerDocEffects, tainted: &BTreeSet<NodeId>) -> bool {
    match f {
        PrereqFormula::Visited(key) => {
            !per_doc.scene.contains_key(key) || tainted.contains(&NodeId::Scene(key.clone()))
        }
        PrereqFormula::Completed(id) | PrereqFormula::Active(id) => {
            !per_doc.quest_writes_on_complete.contains_key(id)
                || tainted.contains(&NodeId::Quest(id.clone()))
        }
        PrereqFormula::And(l, r) | PrereqFormula::Or(l, r) => {
            formula_tainted(l, per_doc, tainted) || formula_tainted(r, per_doc, tainted)
        }
    }
}

/// The table computation itself (dsl §4.3 spec lines 415-418, with 0.50.0
/// §5.4's resets), assuming `f`
/// references no tainted node ([`propagate`] checks that first):
/// `visited(Y)` unions `Y`'s own memoized envelope with its document's T8
/// write sets; `completed(Q)` is `writesOnComplete(Q)` (T9) on both sides;
/// `&&` unions both sides; `||` intersects `guaranteed` but UNIONS
/// `possible` (a route through either arm still makes a write possible).
///
/// ## `active(Q)` is the STRICTLY WEAKER lifecycle atom (lang 0.8.0)
/// `completed(Q)` licenses the assumption `quest.Q.state == complete`, so
/// `writesOnComplete(Q)` lands on BOTH sides of the table. `active(Q)`
/// licenses only "`Q` reached `active`" — its completion writes have NOT
/// necessarily run, so they contribute to `possible` (the quest may go on to
/// complete on some route through this node) and to `guaranteed` NOT AT ALL.
/// That is exactly `Env { guaranteed: {}, possible: writesOnComplete(Q) }`:
/// sound as an under-approximation of `guaranteed` and as an
/// over-approximation of `possible`, and never stronger than the
/// `completed(Q)` row it weakens.
fn eval_formula(f: &PrereqFormula, per_doc: &PerDocEffects, envs: &BTreeMap<NodeId, Env>) -> Env {
    match f {
        PrereqFormula::Visited(key) => {
            let target = NodeId::Scene(key.clone());
            let mut env = envs.get(&target).cloned().unwrap_or_default();
            if let Some((doc_g, doc_p)) = per_doc.scene.get(key) {
                env.guaranteed.extend(doc_g.iter().cloned());
                env.possible.extend(doc_p.iter().cloned());
            }
            // No reset makes `visited()` false.
            env.guaranteed.retain(|path| survives(path, None));
            env
        }
        PrereqFormula::Completed(id) => {
            let writes = per_doc
                .quest_writes_on_complete
                .get(id)
                .cloned()
                .unwrap_or_default();
            let tier = per_doc.quest_tiers.get(id).map(String::as_str);
            Env {
                guaranteed: writes
                    .iter()
                    .filter(|path| survives(path, tier))
                    .cloned()
                    .collect(),
                possible: writes,
            }
        }
        PrereqFormula::Active(id) => {
            let writes = per_doc
                .quest_writes_on_complete
                .get(id)
                .cloned()
                .unwrap_or_default();
            Env {
                guaranteed: BTreeSet::new(),
                possible: writes,
            }
        }
        PrereqFormula::And(l, r) => {
            let el = eval_formula(l, per_doc, envs);
            let er = eval_formula(r, per_doc, envs);
            Env {
                guaranteed: el.guaranteed.union(&er.guaranteed).cloned().collect(),
                possible: el.possible.union(&er.possible).cloned().collect(),
            }
        }
        PrereqFormula::Or(l, r) => {
            let el = eval_formula(l, per_doc, envs);
            let er = eval_formula(r, per_doc, envs);
            Env {
                guaranteed: el
                    .guaranteed
                    .intersection(&er.guaranteed)
                    .cloned()
                    .collect(),
                possible: el.possible.union(&er.possible).cloned().collect(),
            }
        }
    }
}

/// The entry base case `D` (dsl §4.3 spec lines 442-448): every `run.*`/
/// `user.*` path in `schema` carrying a schema `default`. Reused verbatim
/// from the schema import/merge layer's own resolved [`StateSchema`] — a
/// caller (T11's `lute-cli` whole-project `check` wiring) unions this across
/// every document's own resolved schema in one resolved project root to
/// get the PROJECT-RESOLVED `D` [`propagate`] expects: "a `run.*`/`user.*`
/// path with a schema default is already seeded/assigned at scene entry by
/// `defassign`'s own existing rule (`has_default` in `defassign.rs`)" —
/// cross-schema default conflicts are already that layer's own job, so
/// this never re-derives or re-resolves anything, only filters+extracts.
pub fn schema_defaults(schema: &crate::StateView) -> BTreeSet<String> {
    schema
        .iter()
        .filter(|(path, decl)| decl.default.is_some() && in_envelope_scope(path))
        .map(|(path, _)| path.into_owned())
        .collect()
}

/// A quest's [`Env`] plus whether it is a defaults-only placeholder (dsl
/// §4.4 "§D", spec lines 508-521): the return type of [`quest_envelope`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuestEnv {
    pub env: Env,
    /// `true` when `env` is the conservative `guaranteed = possible = D`
    /// defaults-only answer (no `after` declared, or an `after`-declaring
    /// quest whose node [`propagate`] never populated — see below) — the
    /// caller (T14 `lute scenario envelope --node quest:<id>`) prints the
    /// one-line "declaring `after` would enrich this table" note exactly
    /// when this is `true`.
    pub enrichment_note: bool,
}

/// The quest-time availability INVENTORY (dsl §4.4 "§D", spec lines
/// 508-521): "what can I rely on here, before I write anything?" — a
/// read-only lookup for T14's `lute scenario envelope --node quest:<id>`, NEVER a
/// diagnostic (that is [`crate::defassign::check_quest_guard_defassign`]'s
/// unchanged, separate, reactive job — see spec lines 494-506).
///
/// - `q.after.is_some()` (the quest declares an `after` attribute, even an
///   empty one — mirrors [`crate::connectivity::assemble_graph`]'s own
///   `Some(_)` node-admission test, so this lookup and that registration
///   never disagree) → reuse the FULL scene-style table: `envs` already
///   holds this quest's memoized [`Env`] under its
///   [`NodeId::Quest`]`(q.id)` key, computed by [`propagate`] exactly like
///   any scene node (T5 registers every `after`-declaring quest as a graph
///   node unconditionally, so no recomputation happens here).
///   `enrichment_note = false`.
/// - No `after` (`q.after.is_none()`) → the conservative entry-base answer,
///   `Env { guaranteed: d.clone(), possible: d.clone() }` (dsl §4.3's `D`
///   case) — never empty, never an error, exactly like every other node's
///   schema-defaulted floor. `enrichment_note = true`.
///
/// ## Tainted after-quests are NOT specially handled here
/// A quest whose graph node [`propagate`] marked TAINTED already has a
/// `D`/`D` placeholder [`Env`] sitting in `envs` (see [`propagate`]'s own
/// doc comment: `D` is unioned into a tainted node's envelope exactly like
/// any other node's). Since this is an INVENTORY, not a diagnostic, that
/// placeholder is exactly the sound, non-empty, non-error answer this
/// function must return for it anyway — reusing it here needs no separate
/// tainted-set parameter or special case. `enrichment_note` stays `false`
/// in this case (the quest DID declare `after`; the "declaring after would
/// enrich" note would be misleading when it already has), even though the
/// table it prints is defaults-only in practice.
///
/// ## `envs` missing the node entirely
/// [`propagate`] only populates `envs` over `g.topo_order`, which (spec §4.1
/// per-node cycle recovery) excludes exactly the nodes ON or DOWNSTREAM of a
/// prerequisite cycle ([`crate::connectivity::E_CONN_CYCLE`]) — a
/// cycle-independent quest keeps a real `envs` entry, but an `after`-declaring
/// quest that is itself a cycle member (or transitively downstream of one)
/// has no `envs` entry despite being a registered node. The exclusion is
/// PER-NODE, not per-root. Rather than panic or fabricate a route-derived
/// set, this falls back to the same conservative `D`/`D` answer as the
/// no-`after` case (still never empty, never an error) with
/// `enrichment_note = false` (the quest DID declare `after`; the caller's
/// separate `E-CONN-CYCLE` diagnostic already explains why no richer table
/// is available).
pub fn quest_envelope(
    q: &Quest,
    _g: &ConnGraph,
    envs: &BTreeMap<NodeId, Env>,
    d: &BTreeSet<String>,
) -> QuestEnv {
    let defaults_only = || Env {
        guaranteed: d.clone(),
        possible: d.clone(),
    };
    match &q.follows {
        None => QuestEnv {
            env: defaults_only(),
            enrichment_note: true,
        },
        Some(_) => match envs.get(&NodeId::Quest(q.id.clone())) {
            Some(env) => QuestEnv {
                env: env.clone().with_floor(d),
                enrichment_note: false,
            },
            None => QuestEnv {
                env: defaults_only(),
                enrichment_note: false,
            },
        },
    }
}

/// dsl §2.3/§4.3: the `E-STATE-MAYBE-UNAVAILABLE` envelope diagnostic
/// (error grade, `check_envelope`'s error branch, ships in whole-project `check`
/// BY DEFAULT). See [`check_envelope`].
pub const E_STATE_MAYBE_UNAVAILABLE: &str = "E-STATE-MAYBE-UNAVAILABLE";

/// `guard` is the read's presence test ([`crate::cel_paths::presence_test`]),
/// `None` when no guard can be written for the path.
fn maybe_unavailable_error(
    path: &str,
    span: Span,
    engine_owned: bool,
    guard: Option<&str>,
) -> Diagnostic {
    // An `owner: engine` path is written by the engine, never by a scene:
    // no `after:` route can set it (ledger LG28-8).
    let message = match (engine_owned, guard) {
        (true, Some(guard)) => format!(
            "state path `{path}` may be unavailable under your declared routes — it is \
             `owner: engine`, so no scene sets it and the engine may not have written it \
             before this read; guard the read with `{guard}`, or give it a `default:` \
             in the schema (dsl §4.3)"
        ),
        (true, None) => format!(
            "state path `{path}` may be unavailable under your declared routes — it is \
             `owner: engine`, so no scene sets it and the engine may not have written it \
             before this read; give it a `default:` in the schema (dsl §4.3)"
        ),
        // No route sets it, so no `after: visited()` can help a `run.*` path,
        // which a new run clears behind it (0.50.0 §5.4).
        (false, Some(guard)) if !survives(path, None) => format!(
            "state path `{path}` may be unavailable under your declared routes — no \
             declared `after` route sets it before this read; guard the read with \
             `{guard}`, give it a `default:` in the schema, or order this scene \
             `after: completed('<quest>')` of a `tier=\"run\"` quest that sets it \
             (dsl §4.3)"
        ),
        (false, None) if !survives(path, None) => format!(
            "state path `{path}` may be unavailable under your declared routes — no \
             declared `after` route sets it before this read; give it a `default:` in \
             the schema, or order this scene `after: completed('<quest>')` of a \
             `tier=\"run\"` quest that sets it (dsl §4.3)"
        ),
        (false, Some(guard)) => format!(
            "state path `{path}` may be unavailable under your declared routes — no \
             declared `after` route sets it before this read; add an `after:` naming a \
             scene that sets it (e.g. `after: visited('<scene>')`), or guard the read \
             with `{guard}` (dsl §4.3)"
        ),
        (false, None) => format!(
            "state path `{path}` may be unavailable under your declared routes — no \
             declared `after` route sets it before this read; add an `after:` naming a \
             scene that sets it (e.g. `after: visited('<scene>')`) (dsl §4.3)"
        ),
    };
    Diagnostic {
        code: E_STATE_MAYBE_UNAVAILABLE.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// `guard` as for [`maybe_unavailable_error`].
fn maybe_unavailable_warning(path: &str, span: Span, guard: Option<&str>) -> Diagnostic {
    let guard = guard
        .map(|guard| format!(", or guard the read with `{guard}`"))
        .unwrap_or_default();
    Diagnostic {
        code: E_STATE_MAYBE_UNAVAILABLE.to_string(),
        severity: Severity::Warning,
        message: format!(
            "state path `{path}` is set under your declared routes on SOME routes \
             reaching this node, but not every one — not yet guaranteed; order this scene \
             `after:` a scene every route passes that sets it{guard} (dsl §4.3)"
        ),
        evidence: None,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// dsl §4.3:458-467 — the envelope diagnostic. Classifies every SCENE-node
/// read [`check_definite_assignment`] could not prove LOCALLY (its third
/// return value — a read that fell back to entry state, see that
/// function's own doc comment) against that node's project-wide [`Env`]
/// (from [`propagate`]):
///
/// - `P ∈ Guaranteed(X)` → no diagnostic — safe under EVERY declared route.
/// - [`Env::cleared_by_reset`] → no diagnostic here — the read keeps its
///   per-file `E-MAYBE-UNSET`.
/// - `P ∉ Possible(X)` → [`E_STATE_MAYBE_UNAVAILABLE`], ERROR grade, ships
///   in whole-project `check` BY DEFAULT — no declared route ever sets `P`
///   before `X`.
/// - `P ∈ Possible(X) \ Guaranteed(X)` → [`E_STATE_MAYBE_UNAVAILABLE`],
///   WARNING grade, default-suppressed — set on SOME but not every
///   declared route reaching `X`. Callers (T11's whole-project `check` wiring)
///   MUST filter this out of the default project diagnostics themselves
///   (`Severity::Warning` vs `Severity::Error`) and route it to `lute
///   scenario envelope` (T14) instead — this function does not suppress
///   it, both grades are returned together so a caller never has to
///   re-derive the classification to recover the warning set.
///
/// ## Soundness invariant (dsl §7): why `reads_per_scene` must be T3's
/// "falls back to entry state" set, never every read
/// A path locally `::set`/guard-proven BEFORE the read within the SAME
/// document is [`check_definite_assignment`]'s own concern (`E-MAYBE-UNSET`
/// standalone), never this pass's — a scene `check()` reports clean
/// standalone for it regardless of the project's envelope, so classifying
/// it here too could newly error a file `check()` proved clean. A
/// schema-defaulted read is `∈ D ⊆ Guaranteed(X)` at every node (`D` is
/// on both sides of every node's envelope, [`Env`]) — clean
/// either way, so it is harmless whether or not a caller includes it (T3's
/// own `check_read` excludes it as a matter of course). A read that DOES
/// fall back to entry state and ISN'T defaulted is EXACTLY what
/// `check_definite_assignment` flags `E-MAYBE-UNSET` standalone — so
/// erroring it here does NOT violate the invariant (single-file `check`
/// was never clean for it); reclassifying it as `∈ Guaranteed(X)` (via an
/// upstream project-proven route) only ever SUPPRESSES relative to
/// standalone, the same suppress-only direction the design spec's
/// `E-QUEST-ID-DUP` precedent already establishes (§5).
///
/// ## Tainted nodes skipped entirely
/// A node in `tainted` ([`propagate`]'s own taint set) has an unreliable
/// `D`/`D` placeholder [`Env`], never a real bound (see [`propagate`]'s doc
/// comment) — this function emits NO diagnostic for a tainted node's
/// reads, provable-only, exactly mirroring [`propagate`]'s own doc comment
/// instruction to callers.
///
/// ## Scene-only (Main clarification, connectivity T11)
/// `reads_per_scene` is keyed by [`NodeId::Scene`] canonical key ONLY —
/// quest reads stay [`crate::defassign::check_quest_guard_defassign`]'s
/// existing territory, unchanged; a quest's own `Env` (even an
/// `after`-opted-in one, dsl §4.4) is `lute scenario envelope`'s (T14)
/// INVENTORY surface, never a whole-project `check` diagnostic here (design spec
/// lines 37-45, 540-546). This function never looks at [`NodeId::Quest`]
/// at all.
///
/// `engine_owned` names the `owner: engine` paths: no scene route can set
/// one, so its error advises a guard or a schema `default:` instead of an
/// `after:`. `envs` are [`propagate`]'s route parts and `d` the entry floor
/// every node's envelope also holds. `families` are the project's `per:`
/// family paths: the guard a message names is
/// [`crate::cel_paths::presence_test`]'s (0.49.0 §5.3).
pub fn check_envelope(
    g: &ConnGraph,
    envs: &BTreeMap<NodeId, Env>,
    d: &BTreeSet<String>,
    tainted: &BTreeSet<NodeId>,
    reads_per_scene: &BTreeMap<String, Vec<(String, Span)>>,
    engine_owned: &BTreeSet<String>,
    families: &BTreeSet<String>,
) -> Vec<(PathBuf, Diagnostic)> {
    let is_family = |p: &str| families.contains(p);
    let mut out = Vec::new();
    for (key, reads) in reads_per_scene {
        let id = NodeId::Scene(key.clone());
        if tainted.contains(&id) {
            continue;
        }
        let (Some(env), Some(info)) = (envs.get(&id), g.nodes.get(&id)) else {
            continue;
        };
        for (path, span) in reads {
            if !in_envelope_scope(path)
                || env.guaranteed.contains(path)
                || d.contains(path)
                || env.cleared_by_reset(path)
            {
                continue;
            }
            let guard = crate::cel_paths::presence_test(path, false, &is_family);
            let diag = if env.possible.contains(path) {
                maybe_unavailable_warning(path, *span, guard.as_deref())
            } else {
                maybe_unavailable_error(path, *span, engine_owned.contains(path), guard.as_deref())
            };
            out.push((info.path.clone(), diag));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectivity::NodeInfo;
    use lute_cel::{fill_document, CelArena};
    use lute_syntax::parse;

    fn shot_nodes(src: &str) -> Vec<Node> {
        let (mut doc, _pd) = parse(src);
        let mut arena = CelArena::default();
        let _ = fill_document(&mut arena, &mut doc);
        doc.sections
            .into_iter()
            .next()
            .map(|s| s.body)
            .unwrap_or_default()
    }

    fn quest_nodes(src: &str) -> Vec<Node> {
        let (mut doc, _pd) = parse(src);
        let mut arena = CelArena::default();
        let _ = fill_document(&mut arena, &mut doc);
        doc.quests
            .into_iter()
            .next()
            .map(|q| q.body)
            .unwrap_or_default()
    }

    /// Mirrors `defassign::tests::fixture` — parses + fills CEL + lifts the
    /// inline `state:` schema, needed only by the `guaranteed()`/divergence
    /// tests below (`possible_writes` needs no schema).
    fn fixture(src: &str) -> (Vec<Node>, crate::StateView) {
        let (mut doc, _pd) = parse(src);
        let mut arena = CelArena::default();
        let _ = fill_document(&mut arena, &mut doc);
        let (meta, _md) = crate::parse_meta(
            &doc.meta,
            &lute_manifest::snapshot::CapabilitySnapshot::default(),
        );
        let nodes = doc
            .sections
            .into_iter()
            .next()
            .map(|s| s.body)
            .unwrap_or_default();
        (nodes, meta.state.into())
    }

    /// Like `fixture`, but returns the first `<quest>` declaration itself
    /// (not just its flattened node stream) plus the doc's `state:` schema —
    /// `writes_on_complete` needs the `Quest` struct to read
    /// `Objective::optional`/`On::event`/`On::when`, which the flat node
    /// list `quest_nodes` returns loses.
    fn quest_fixture(src: &str) -> (Quest, crate::StateView) {
        let (mut doc, _pd) = parse(src);
        let mut arena = CelArena::default();
        let _ = fill_document(&mut arena, &mut doc);
        let (meta, _md) = crate::parse_meta(
            &doc.meta,
            &lute_manifest::snapshot::CapabilitySnapshot::default(),
        );
        let quest = doc
            .quests
            .into_iter()
            .next()
            .expect("quest_fixture src must declare a <quest>");
        (quest, meta.state.into())
    }

    #[test]
    fn possible_writes_collects_across_branch_hub_match_run_user_only() {
        // `run.a` (branch choice), `user.b` (nested match `<when>`) collected;
        // `scene.skip` (match `<otherwise>`), `quest.q1.d` (top-level `::set`)
        // excluded by the run/user tier filter.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n<branch id=\"b\">\n<choice id=\"c1\" text=\"L1\">\n::set{run.a = 1}\n<match subject=\"run.a\">\n<when test=\"run.a > 0\">\n::set{user.b = 2}\n</when>\n<otherwise>\n::set{scene.skip = 1}\n</otherwise>\n</match>\n</choice>\n<choice id=\"c2\" text=\"L2\">\n@narrator: skip\n</choice>\n</branch>\n<hub id=\"h\">\n<choice id=\"hc\" text=\"HL\">\n::set{run.c = 3}\n</choice>\n</hub>\n::set{quest.q1.d = 4}\n";
        let nodes = shot_nodes(src);
        let p = possible_writes(&nodes);
        assert_eq!(
            p,
            BTreeSet::from([
                "run.a".to_string(),
                "run.c".to_string(),
                "user.b".to_string()
            ])
        );
    }

    #[test]
    fn possible_writes_excludes_assert_and_includes_record_sugar() {
        // `<choice into="run.p">` is sugar for a `::set` — counts.
        // `::assert{…}` targets a relational fact, not a state path — excluded.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n<branch id=\"b\">\n<choice id=\"c1\" text=\"L1\" into=\"run.p\">\n::assert{ seen(x) }\n</choice>\n</branch>\n";
        let nodes = shot_nodes(src);
        let p = possible_writes(&nodes);
        assert_eq!(p, BTreeSet::from(["run.p".to_string()]));
    }

    #[test]
    fn possible_writes_collects_across_on_and_objective_arms() {
        let src = "---\nkind: quest\n---\n<quest id=\"q\">\n<on event=\"questComplete\">\n::set{run.done = 1}\n</on>\n<objective id=\"o\" done=\"run.done\">\n::set{user.progress = 1}\n</objective>\n</quest>\n";
        let nodes = quest_nodes(src);
        let p = possible_writes(&nodes);
        assert_eq!(
            p,
            BTreeSet::from(["run.done".to_string(), "user.progress".to_string()])
        );
    }

    #[test]
    fn guaranteed_filters_assigned_to_run_user_tier() {
        let mut assigned: Assigned = Assigned::new();
        assigned.insert("scene.s".to_string());
        assigned.insert("run.r".to_string());
        assigned.insert("user.u".to_string());
        assigned.insert("app.a".to_string());
        assigned.insert("quest.q1.state".to_string());
        assert_eq!(
            guaranteed(&assigned),
            BTreeSet::from(["run.r".to_string(), "user.u".to_string()])
        );
    }

    #[test]
    fn possible_writes_diverges_from_guaranteed_for_guarded_only_write() {
        // `run.a` is written in exactly ONE `<branch>` arm (guarded by
        // `run.flag`), never on the sibling `c2` arm — `intersect_all` drops
        // it from `check_definite_assignment`'s final `Assigned` set, so it
        // must be ABSENT from `guaranteed(G)`. `possible_writes` walks every
        // arm regardless of dominance, so `run.a` MUST still be present —
        // proving `P` captures may-only writes `G` deliberately discards.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.flag: { type: bool, default: false }\n  run.a: { type: int }\n---\n## Shot 1.\n<branch id=\"b\">\n<choice id=\"c1\" text=\"L1\" when=\"run.flag\">\n::set{run.a = 1}\n</choice>\n<choice id=\"c2\" text=\"L2\">\n@narrator: skip\n</choice>\n</branch>\n";
        let (nodes, schema) = fixture(src);
        let (errs, assigned, _reads) =
            check_definite_assignment(&nodes, &crate::defassign::Scope::bare(&schema), None);
        assert!(errs.is_empty(), "unexpected diagnostics: {errs:?}");

        let g = guaranteed(&assigned);
        let p = possible_writes(&nodes);
        assert!(
            !g.contains("run.a"),
            "guarded-only write must NOT survive intersect_all into G, got {g:?}"
        );
        assert!(
            p.contains("run.a"),
            "guarded-only write must still be a possible write in P, got {p:?}"
        );
        assert!(
            p.is_superset(&g),
            "P must be a superset of G, P={p:?} G={g:?}"
        );
    }

    #[test]
    fn guaranteed_excludes_arm_guard_proof_with_no_matching_write() {
        // RevT8 P1: two arms of an exhaustive match guard-prove `run.x`
        // (`test="isSet(run.x)"`, arm-level, dominating) and NEITHER writes
        // it; the `<otherwise>` (which makes the match exhaustive — a guarded
        // `is=` arm covers nothing it cannot decide, 0.21.1 T1-12) does.
        // Before the fix `defassign`'s mixed `Assigned` exported the
        // guard-proofs into `G`, while `possible_writes` (writes only) never
        // saw them -> `G ⊄ P`. `run.x` must now be ABSENT from `G` (two of
        // three arms never wrote it), and `P` must remain a superset.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.flag: { type: bool, default: false }\n  run.x: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n<match subject=\"run.flag\">\n<when is=\"true\" test=\"isSet(run.x)\">\n@narrator: a\n</when>\n<when is=\"false\" test=\"isSet(run.x)\">\n@narrator: b\n</when>\n<otherwise>\n::set{run.x = 1}\n</otherwise>\n</match>\n::set{run.out = run.x}\n";
        let (nodes, schema) = fixture(src);
        let (errs, assigned, _reads) =
            check_definite_assignment(&nodes, &crate::defassign::Scope::bare(&schema), None);
        assert!(
            errs.is_empty(),
            "guard-proven read should not flag E-MAYBE-UNSET, got {errs:?}"
        );

        let g = guaranteed(&assigned);
        let p = possible_writes(&nodes);
        assert!(
            !g.contains("run.x"),
            "a guard-proof with no write must NOT enter G, got {g:?}"
        );
        assert!(
            p.is_superset(&g),
            "P must be a superset of G, P={p:?} G={g:?}"
        );
    }

    #[test]
    fn guaranteed_includes_record_target_written_on_every_arm() {
        // RevT8 P1 Fix 2: `<choice into>` is an arm-flow WRITE — an exhaustive
        // per-arm record of `run.x` must join `G`, exactly like an exhaustive
        // `::set`, and `P` (which already counted record sugar) must stay a
        // superset. `into=` alone drives the record now.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.flag: { type: bool, default: false }\n  run.x: { type: int }\n---\n## Shot 1.\n<branch id=\"b\">\n<choice id=\"c1\" text=\"L1\" when=\"run.flag\" into=\"run.x\" value=\"1\">\n@narrator: a\n</choice>\n<choice id=\"c2\" text=\"L2\" into=\"run.x\" value=\"2\">\n@narrator: b\n</choice>\n</branch>\n";
        let (nodes, schema) = fixture(src);
        let (errs, assigned, _reads) =
            check_definite_assignment(&nodes, &crate::defassign::Scope::bare(&schema), None);
        assert!(errs.is_empty(), "unexpected diagnostics: {errs:?}");

        let g = guaranteed(&assigned);
        let p = possible_writes(&nodes);
        assert!(
            g.contains("run.x"),
            "an exhaustive per-arm record should join G, got {g:?}"
        );
        assert!(
            p.is_superset(&g),
            "P must be a superset of G, P={p:?} G={g:?}"
        );
    }

    #[test]
    fn writes_on_complete_intersects_within_body_and_unions_across_bodies() {
        // `run.done` is written on BOTH `<branch>` arms of the required
        // objective's body — `body_guaranteed`'s own `intersect_all` walk
        // must keep it. `run.b` is written on only ONE arm (`c1`) — it must
        // NOT survive that same intersect. The unconditional `questComplete`
        // `<on>` body's `run.flag` write is a SEPARATE body — union, not
        // intersect, brings it into the result alongside `run.done`.
        let src = "---\nkind: quest\nstate:\n  run.done: { type: int }\n  run.b: { type: int }\n  run.flag: { type: int }\n---\n<quest id=\"q\">\n<objective id=\"o1\" done=\"run.done\">\n<branch id=\"br\">\n<choice id=\"c1\" text=\"L1\">\n::set{run.done = 1}\n::set{run.b = 1}\n</choice>\n<choice id=\"c2\" text=\"L2\">\n::set{run.done = 1}\n</choice>\n</branch>\n</objective>\n<on event=\"questComplete\">\n::set{run.flag = 1}\n</on>\n</quest>\n";
        let (q, schema) = quest_fixture(src);
        let w = writes_on_complete(&q, &schema);
        assert!(
            w.contains("run.done"),
            "both-arm write must be guaranteed, got {w:?}"
        );
        assert!(
            w.contains("run.flag"),
            "unconditional questComplete body must union in, got {w:?}"
        );
        assert!(
            !w.contains("run.b"),
            "one-arm-only write must NOT survive intersect, got {w:?}"
        );
    }

    #[test]
    fn writes_on_complete_excludes_optional_objective() {
        // `o2` is OPTIONAL — its unconditional `run.opt` write must be
        // excluded from the union entirely; `o1` is required and still
        // contributes `run.req`.
        let src = "---\nkind: quest\nstate:\n  run.req: { type: int }\n  run.opt: { type: int }\n---\n<quest id=\"q\">\n<objective id=\"o1\" done=\"run.req\">\n::set{run.req = 1}\n</objective>\n<objective id=\"o2\" done=\"run.opt\" optional>\n::set{run.opt = 1}\n</objective>\n</quest>\n";
        let (q, schema) = quest_fixture(src);
        let w = writes_on_complete(&q, &schema);
        assert!(
            w.contains("run.req"),
            "required objective write must be present, got {w:?}"
        );
        assert!(
            !w.contains("run.opt"),
            "optional objective write must be excluded, got {w:?}"
        );
    }

    #[test]
    fn writes_on_complete_filters_to_run_user_tier() {
        // `quest.q.scratch` (required objective body) and `scene.bar`
        // (questComplete body) are both unconditional writes, but neither
        // tier is in envelope scope (dsl §4.3) — only `run.keep` may survive.
        let src = "---\nkind: quest\nstate:\n  run.keep: { type: int }\n---\n<quest id=\"q\">\n<objective id=\"o1\" done=\"run.keep\">\n::set{run.keep = 1}\n::set{quest.q.scratch = 1}\n</objective>\n<on event=\"questComplete\">\n::set{scene.bar = 1}\n</on>\n</quest>\n";
        let (q, schema) = quest_fixture(src);
        let w = writes_on_complete(&q, &schema);
        assert_eq!(w, BTreeSet::from(["run.keep".to_string()]));
    }

    #[test]
    fn writes_on_complete_includes_guarded_quest_complete_handler() {
        // `<on event="questComplete" when="run.flag">` still counts as
        // firing unconditionally-once on completion (dsl §4.3 spec line
        // 428) — the `when` gates the wider ECA dispatch grammar, not this
        // analysis's dominance assumption, so `run.g` IS guaranteed.
        let src = "---\nkind: quest\nstate:\n  run.flag: { type: int }\n  run.g: { type: int }\n---\n<quest id=\"q\">\n<on event=\"questComplete\" when=\"run.flag\">\n::set{run.g = 1}\n</on>\n</quest>\n";
        let (q, schema) = quest_fixture(src);
        let w = writes_on_complete(&q, &schema);
        assert!(
            w.contains("run.g"),
            "guarded questComplete write must still be guaranteed, got {w:?}"
        );
    }

    #[test]
    fn writes_on_complete_includes_unconditional_quest_complete_handler() {
        // No `when` at all — the handler always fires on `questComplete`, so
        // its write IS guaranteed.
        let src = "---\nkind: quest\nstate:\n  run.g: { type: int }\n---\n<quest id=\"q\">\n<on event=\"questComplete\">\n::set{run.g = 1}\n</on>\n</quest>\n";
        let (q, schema) = quest_fixture(src);
        let w = writes_on_complete(&q, &schema);
        assert!(
            w.contains("run.g"),
            "unconditional questComplete write must be guaranteed, got {w:?}"
        );
    }

    // ---- T10: propagate (Env{guaranteed, possible}) ------------------

    fn dummy_span() -> lute_core_span::Span {
        lute_core_span::Span {
            byte_start: 0,
            byte_end: 1,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        }
    }

    fn node(id: NodeId, prereq: PrereqState) -> NodeInfo {
        let follows = match &prereq {
            PrereqState::Valid(f) => crate::connectivity::FollowsDecl::Valid(f.clone()),
            PrereqState::Invalid => {
                crate::connectivity::FollowsDecl::Malformed(crate::prereq::E_CONN_PROFILE)
            }
            PrereqState::Absent | PrereqState::Anchored(_) => {
                crate::connectivity::FollowsDecl::Absent
            }
        };
        NodeInfo {
            id: id.clone(),
            path: std::path::PathBuf::from(format!("{id}.lute")),
            follows,
            prereq,
            span: dummy_span(),
        }
    }

    /// `edges` is deliberately left empty — [`propagate`] only ever reads
    /// `g.nodes`/`g.topo_order` (mirrors `check_reachability`'s own usage);
    /// tests supply `topo_order` directly since fixtures are small enough
    /// to hand-order by construction.
    fn graph(infos: Vec<NodeInfo>, topo_order: Vec<NodeId>) -> ConnGraph {
        ConnGraph {
            nodes: infos.into_iter().map(|n| (n.id.clone(), n)).collect(),
            edges: BTreeMap::new(),
            topo_order,
            ..ConnGraph::default()
        }
    }

    #[test]
    fn invalid_node_is_tainted_with_placeholder_d_env() {
        let d = BTreeSet::from(["run.def".to_string()]);
        let bad = NodeId::Scene("bad".into());
        let g = graph(
            vec![node(bad.clone(), PrereqState::Invalid)],
            vec![bad.clone()],
        );
        let (envs, tainted) = propagate(&g, &PerDocEffects::default());
        assert!(tainted.contains(&bad));
        let env = envs[&bad].clone().with_floor(&d);
        assert_eq!(env.guaranteed, d);
        assert_eq!(env.possible, d);
    }

    #[test]
    fn visited_of_invalid_node_is_tainted() {
        let bad = NodeId::Scene("bad".into());
        let n = NodeId::Scene("n".into());
        let g = graph(
            vec![
                node(bad.clone(), PrereqState::Invalid),
                node(
                    n.clone(),
                    PrereqState::Valid(PrereqFormula::Visited("bad".into())),
                ),
            ],
            vec![bad.clone(), n.clone()],
        );
        // `bad` has a real `per_doc.scene` entry (resolvable) — the ONLY
        // reason `n` must end up tainted here is that `bad` is ITSELF
        // tainted (its `PrereqState::Invalid`), isolating that rule from
        // the separate "unresolvable atom" rule tested below.
        let mut per_doc = PerDocEffects::default();
        per_doc
            .scene
            .insert("bad".to_string(), (BTreeSet::new(), BTreeSet::new()));
        let (_envs, tainted) = propagate(&g, &per_doc);
        assert!(tainted.contains(&bad));
        assert!(
            tainted.contains(&n),
            "a formula referencing a tainted node must itself be tainted"
        );
    }

    #[test]
    fn visited_of_unresolvable_key_is_tainted() {
        // `n`'s formula references `visited("ghost")`, but `ghost` has NO
        // `per_doc.scene` entry at all (unknown/unresolved target,
        // E-CONN-UNKNOWN-NODE's own separate concern) — contributing
        // nothing for it would silently under-approximate `possible`, so
        // `n` must be tainted even though NO node's `PrereqState` is
        // `Invalid` anywhere in this graph.
        let n = NodeId::Scene("n".into());
        let g = graph(
            vec![node(
                n.clone(),
                PrereqState::Valid(PrereqFormula::Visited("ghost".into())),
            )],
            vec![n.clone()],
        );
        let (_envs, tainted) = propagate(&g, &PerDocEffects::default());
        assert!(
            tainted.contains(&n),
            "visited() of an unresolvable key must taint the node"
        );
    }

    #[test]
    fn completed_of_unresolvable_quest_is_tainted() {
        // `n`'s formula references `completed("ghost_quest")`, but
        // `ghost_quest` has NO `quest_writes_on_complete` entry (unknown or
        // ambiguous quest id — [`PerDocEffects`]'s contract requires the
        // caller to omit it, never guess) — must taint, same rule as a
        // missing `visited` target.
        let n = NodeId::Scene("n".into());
        let g = graph(
            vec![node(
                n.clone(),
                PrereqState::Valid(PrereqFormula::Completed("ghost_quest".into())),
            )],
            vec![n.clone()],
        );
        let (_envs, tainted) = propagate(&g, &PerDocEffects::default());
        assert!(
            tainted.contains(&n),
            "completed() of an unresolvable quest id must taint the node"
        );
    }

    #[test]
    fn or_with_unresolvable_arm_taints_even_with_a_clean_arm() {
        // Same shape as `or_with_one_invalid_arm_taints_the_whole_node`,
        // but the "bad" arm is unresolvable (missing `per_doc.scene` entry)
        // rather than `PrereqState::Invalid` — `||`'s UNION-both-arms
        // `possible` rule means a clean `live` arm must NOT let the node
        // recover; `live` itself stays untainted.
        let live = NodeId::Scene("live".into());
        let n = NodeId::Scene("n".into());
        let f = PrereqFormula::Or(
            Box::new(PrereqFormula::Visited("ghost".into())),
            Box::new(PrereqFormula::Visited("live".into())),
        );
        let g = graph(
            vec![
                node(live.clone(), PrereqState::Absent),
                node(n.clone(), PrereqState::Valid(f)),
            ],
            vec![live.clone(), n.clone()],
        );
        let mut per_doc = PerDocEffects::default();
        per_doc
            .scene
            .insert("live".to_string(), (BTreeSet::new(), BTreeSet::new()));
        let (_envs, tainted) = propagate(&g, &per_doc);
        assert!(
            !tainted.contains(&live),
            "live's own node must stay untainted"
        );
        assert!(
            tainted.contains(&n),
            "|| with an unresolvable arm must taint the whole node, even with a clean arm"
        );
    }

    #[test]
    fn or_with_one_invalid_arm_taints_the_whole_node() {
        // KEY divergence from `check_reachability`: `Or`'s dominance lets a
        // clean arm recover `Reachable` there, but the envelope's `||`
        // UNIONS `possible` across BOTH arms (spec line 418), so
        // `InvalidY`'s unreliable contribution always leaks into the whole
        // node's `possible` — it must be tainted even though `live`'s own
        // arm is untainted.
        let bad = NodeId::Scene("bad".into());
        let live = NodeId::Scene("live".into());
        let n = NodeId::Scene("n".into());
        let f = PrereqFormula::Or(
            Box::new(PrereqFormula::Visited("bad".into())),
            Box::new(PrereqFormula::Visited("live".into())),
        );
        let g = graph(
            vec![
                node(bad.clone(), PrereqState::Invalid),
                node(live.clone(), PrereqState::Absent),
                node(n.clone(), PrereqState::Valid(f)),
            ],
            vec![bad.clone(), live.clone(), n.clone()],
        );
        // Both `bad` and `live` have real `per_doc.scene` entries — the
        // ONLY reason `n` must end up tainted here is `bad`'s OWN
        // `PrereqState::Invalid`, isolating this rule from the separate
        // "unresolvable atom" rule (`or_with_unresolvable_arm_taints_even_
        // with_a_clean_arm`, above).
        let mut per_doc = PerDocEffects::default();
        per_doc
            .scene
            .insert("bad".to_string(), (BTreeSet::new(), BTreeSet::new()));
        per_doc
            .scene
            .insert("live".to_string(), (BTreeSet::new(), BTreeSet::new()));
        let (_envs, tainted) = propagate(&g, &per_doc);
        assert!(
            !tainted.contains(&live),
            "live's own arm must stay untainted"
        );
        assert!(
            tainted.contains(&n),
            "|| with an invalid arm must taint the whole node"
        );
    }

    #[test]
    fn and_with_one_invalid_arm_taints_the_whole_node() {
        let bad = NodeId::Scene("bad".into());
        let live = NodeId::Scene("live".into());
        let n = NodeId::Scene("n".into());
        let f = PrereqFormula::And(
            Box::new(PrereqFormula::Visited("bad".into())),
            Box::new(PrereqFormula::Visited("live".into())),
        );
        let g = graph(
            vec![
                node(bad.clone(), PrereqState::Invalid),
                node(live.clone(), PrereqState::Absent),
                node(n.clone(), PrereqState::Valid(f)),
            ],
            vec![bad.clone(), live.clone(), n.clone()],
        );
        let mut per_doc = PerDocEffects::default();
        per_doc
            .scene
            .insert("bad".to_string(), (BTreeSet::new(), BTreeSet::new()));
        per_doc
            .scene
            .insert("live".to_string(), (BTreeSet::new(), BTreeSet::new()));
        let (_envs, tainted) = propagate(&g, &per_doc);
        assert!(
            tainted.contains(&n),
            "&& with an invalid arm must taint the whole node"
        );
    }

    #[test]
    fn completed_only_node_still_carries_d() {
        let d = BTreeSet::from(["run.def".to_string()]);
        let n = NodeId::Scene("n".into());
        let g = graph(
            vec![node(
                n.clone(),
                PrereqState::Valid(PrereqFormula::Completed("q".into())),
            )],
            vec![n.clone()],
        );
        let mut per_doc = PerDocEffects::default();
        per_doc
            .quest_writes_on_complete
            .insert("q".to_string(), BTreeSet::from(["run.done".to_string()]));
        per_doc
            .quest_tiers
            .insert("q".to_string(), "run".to_string());
        let (envs, tainted) = propagate(&g, &per_doc);
        assert!(!tainted.contains(&n));
        let env = &envs[&n].clone().with_floor(&d);
        assert!(
            env.guaranteed.contains("run.def"),
            "D must survive a completed(Q)-only node, got {:?}",
            env.guaranteed
        );
        assert!(env.guaranteed.contains("run.done"));
        assert_eq!(
            env.guaranteed, env.possible,
            "completed(Q): G=P=writesOnComplete(Q), D unioned into both"
        );
    }

    #[test]
    fn or_intersects_guaranteed_union_possible() {
        let a = NodeId::Scene("a".into());
        let b = NodeId::Scene("b".into());
        let n = NodeId::Scene("n".into());
        let f = PrereqFormula::Or(
            Box::new(PrereqFormula::Visited("a".into())),
            Box::new(PrereqFormula::Visited("b".into())),
        );
        let g = graph(
            vec![
                node(a.clone(), PrereqState::Absent),
                node(b.clone(), PrereqState::Absent),
                node(n.clone(), PrereqState::Valid(f)),
            ],
            vec![a.clone(), b.clone(), n.clone()],
        );
        let mut per_doc = PerDocEffects::default();
        per_doc.scene.insert(
            "a".to_string(),
            (
                BTreeSet::from(["user.a".to_string(), "user.x".to_string()]),
                BTreeSet::from(["user.a".to_string(), "user.x".to_string()]),
            ),
        );
        per_doc.scene.insert(
            "b".to_string(),
            (
                BTreeSet::from(["user.b".to_string(), "user.x".to_string()]),
                BTreeSet::from(["user.b".to_string(), "user.x".to_string()]),
            ),
        );
        let (envs, tainted) = propagate(&g, &per_doc);
        assert!(!tainted.contains(&n));
        let env = &envs[&n];
        assert!(env.guaranteed.contains("user.x"), "in both arms");
        assert!(!env.guaranteed.contains("user.a"), "only one arm");
        assert!(!env.guaranteed.contains("user.b"), "only one arm");
        assert!(
            env.possible.contains("user.a")
                && env.possible.contains("user.b")
                && env.possible.contains("user.x")
        );
    }

    #[test]
    fn and_unions_guaranteed_and_possible() {
        let a = NodeId::Scene("a".into());
        let b = NodeId::Scene("b".into());
        let n = NodeId::Scene("n".into());
        let f = PrereqFormula::And(
            Box::new(PrereqFormula::Visited("a".into())),
            Box::new(PrereqFormula::Visited("b".into())),
        );
        let g = graph(
            vec![
                node(a.clone(), PrereqState::Absent),
                node(b.clone(), PrereqState::Absent),
                node(n.clone(), PrereqState::Valid(f)),
            ],
            vec![a.clone(), b.clone(), n.clone()],
        );
        let mut per_doc = PerDocEffects::default();
        per_doc.scene.insert(
            "a".to_string(),
            (
                BTreeSet::from(["user.a".to_string()]),
                BTreeSet::from(["user.a".to_string()]),
            ),
        );
        per_doc.scene.insert(
            "b".to_string(),
            (
                BTreeSet::from(["user.b".to_string()]),
                BTreeSet::from(["user.b".to_string()]),
            ),
        );
        let (envs, _tainted) = propagate(&g, &per_doc);
        let env = &envs[&n];
        assert!(env.guaranteed.contains("user.a") && env.guaranteed.contains("user.b"));
        assert!(env.possible.contains("user.a") && env.possible.contains("user.b"));
    }

    #[test]
    fn default_set_survives_every_node() {
        let d = BTreeSet::from(["run.def".to_string()]);
        let a = NodeId::Scene("a".into());
        let n = NodeId::Scene("n".into());
        let g = graph(
            vec![
                node(a.clone(), PrereqState::Absent),
                node(
                    n.clone(),
                    PrereqState::Valid(PrereqFormula::Visited("a".into())),
                ),
            ],
            vec![a.clone(), n.clone()],
        );
        let mut per_doc = PerDocEffects::default();
        per_doc
            .scene
            .insert("a".to_string(), (BTreeSet::new(), BTreeSet::new()));
        let (envs, tainted) = propagate(&g, &per_doc);
        assert!(
            tainted.is_empty(),
            "a fully-resolved graph must never taint"
        );
        for env in envs.values() {
            let env = env.clone().with_floor(&d);
            assert!(env.guaranteed.contains("run.def"));
            assert!(env.possible.contains("run.def"));
        }
    }

    // ---- algebraic identity (spec lines 432-440), property-based -----

    /// Minimal deterministic PRNG (splitmix64) — this workspace has no
    /// `rand`/`proptest` dependency; good enough for a bounded, reproducible
    /// sweep over small formula ASTs.
    struct Rng(u64);
    impl Rng {
        fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        fn next_range(&mut self, n: usize) -> usize {
            usize::try_from(self.next_u64() % (n as u64)).unwrap()
        }
        fn next_bool(&mut self) -> bool {
            self.next_u64() & 1 == 0
        }
    }

    fn random_formula(rng: &mut Rng, atom_names: &[&str], depth: usize) -> PrereqFormula {
        if depth == 0 || rng.next_range(3) == 0 {
            let name = atom_names[rng.next_range(atom_names.len())];
            return PrereqFormula::Visited(name.to_string());
        }
        let l = random_formula(rng, atom_names, depth - 1);
        let r = random_formula(rng, atom_names, depth - 1);
        if rng.next_bool() {
            PrereqFormula::And(Box::new(l), Box::new(r))
        } else {
            PrereqFormula::Or(Box::new(l), Box::new(r))
        }
    }

    fn random_atom_envs(
        rng: &mut Rng,
        atom_names: &[&str],
        universe: &[&str],
    ) -> BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> {
        let mut out = BTreeMap::new();
        for name in atom_names {
            let mut p = BTreeSet::new();
            for path in universe {
                if rng.next_bool() {
                    p.insert((*path).to_string());
                }
            }
            let mut g = BTreeSet::new();
            for path in &p {
                if rng.next_bool() {
                    g.insert(path.clone());
                }
            }
            out.insert((*name).to_string(), (g, p));
        }
        out
    }

    /// Brute-force per-route reference (spec lines 432-440): an atom's own
    /// route family is exactly its two extremes `{G_atom, P_atom}` — every
    /// concrete route through it writes AT LEAST `G_atom` and AT MOST
    /// `P_atom`, so intersecting `{G_atom, P_atom}` recovers `G_atom` and
    /// unioning recovers `P_atom`. `X && Y`'s routes are the cross product
    /// `{aᵢ ∪ bⱼ}` (both fire unconditionally); `X || Y`'s are the plain
    /// union `routes(X) ∪ routes(Y)` (exactly one arm fires).
    fn bruteforce_routes(
        f: &PrereqFormula,
        atoms: &BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    ) -> Vec<BTreeSet<String>> {
        match f {
            PrereqFormula::Visited(key) | PrereqFormula::Completed(key) => {
                let (g_atom, p_atom) = atoms.get(key).cloned().unwrap_or_default();
                vec![g_atom, p_atom]
            }
            PrereqFormula::Active(key) => {
                // lang 0.8.0: the weaker lifecycle atom guarantees NOTHING and
                // admits the quest's completion writes only as possible — its
                // route family is `{∅, P_atom}`, so intersecting recovers `∅`
                // and unioning recovers `P_atom`, exactly `eval_formula`'s
                // `Env { guaranteed: {}, possible: writes }`.
                let (_g_atom, p_atom) = atoms.get(key).cloned().unwrap_or_default();
                vec![BTreeSet::new(), p_atom]
            }
            PrereqFormula::And(l, r) => {
                let rl = bruteforce_routes(l, atoms);
                let rr = bruteforce_routes(r, atoms);
                let mut out = Vec::with_capacity(rl.len() * rr.len());
                for a in &rl {
                    for b in &rr {
                        out.push(a.union(b).cloned().collect());
                    }
                }
                out
            }
            PrereqFormula::Or(l, r) => {
                let mut out = bruteforce_routes(l, atoms);
                out.extend(bruteforce_routes(r, atoms));
                out
            }
        }
    }

    /// Guaranteed = intersect ALL routes; Possible = union ALL routes.
    fn bruteforce_env(
        f: &PrereqFormula,
        atoms: &BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    ) -> (BTreeSet<String>, BTreeSet<String>) {
        let routes = bruteforce_routes(f, atoms);
        let mut guaranteed: Option<BTreeSet<String>> = None;
        let mut possible: BTreeSet<String> = BTreeSet::new();
        for r in &routes {
            possible.extend(r.iter().cloned());
            guaranteed = Some(match guaranteed {
                None => r.clone(),
                Some(acc) => acc.intersection(r).cloned().collect(),
            });
        }
        (guaranteed.unwrap_or_default(), possible)
    }

    fn graph_for_formula(atom_names: &[&str], f: PrereqFormula) -> (ConnGraph, NodeId) {
        let mut infos = Vec::new();
        let mut topo = Vec::new();
        for name in atom_names {
            let id = NodeId::Scene((*name).to_string());
            infos.push(node(id.clone(), PrereqState::Absent));
            topo.push(id);
        }
        let n = NodeId::Scene("n_test".to_string());
        infos.push(node(n.clone(), PrereqState::Valid(f)));
        topo.push(n.clone());
        (graph(infos, topo), n)
    }

    #[test]
    fn structural_recursion_equals_bruteforce_per_route() {
        let atom_names = ["x0", "x1", "x2"];
        let universe = ["user.p0", "user.p1", "user.p2", "user.p3"];
        for seed in 0..500u64 {
            let mut rng = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D).wrapping_add(1));
            let atom_envs = random_atom_envs(&mut rng, &atom_names, &universe);
            let f = random_formula(&mut rng, &atom_names, 3);

            let (expected_g, expected_p) = bruteforce_env(&f, &atom_envs);

            let mut per_doc = PerDocEffects::default();
            for (name, (g, p)) in &atom_envs {
                per_doc.scene.insert(name.clone(), (g.clone(), p.clone()));
            }
            let (graph, n) = graph_for_formula(&atom_names, f.clone());
            let (envs, tainted) = propagate(&graph, &per_doc);
            assert!(
                !tainted.contains(&n),
                "seed {seed}: an all-`Absent`/`Valid` fixture must never taint"
            );
            let env = &envs[&n];
            assert_eq!(env.guaranteed, expected_g, "seed {seed}: formula {f:?}");
            assert_eq!(env.possible, expected_p, "seed {seed}: formula {f:?}");
        }
    }

    #[test]
    fn quest_without_after_gets_defaults_only_non_empty() {
        let (q, _schema) = quest_fixture("---\nkind: quest\n---\n<quest id=\"q\">\n</quest>\n");
        assert!(
            q.follows.is_none(),
            "fixture must declare no after attribute"
        );

        let g = ConnGraph::default();
        let envs: BTreeMap<NodeId, Env> = BTreeMap::new();
        let d = BTreeSet::from(["run.def".to_string()]);
        let qe = quest_envelope(&q, &g, &envs, &d);

        assert_eq!(qe.env.guaranteed, qe.env.possible);
        assert!(
            qe.env.guaranteed.contains("run.def"),
            "got {:?}",
            qe.env.guaranteed
        );
        assert!(
            qe.enrichment_note,
            "no-after quest must carry the enrichment note"
        );
    }

    #[test]
    fn quest_with_after_gets_full_tables() {
        let (q, _schema) = quest_fixture(
            "---\nkind: quest\n---\n<quest id=\"q\" follows=\"visited(a)\">\n</quest>\n",
        );
        assert_eq!(q.follows.as_deref(), Some("visited(a)"));

        let a = NodeId::Scene("a".to_string());
        let quest_node = NodeId::Quest("q".to_string());
        let f = PrereqFormula::Visited("a".to_string());
        let g = graph(
            vec![
                node(a.clone(), PrereqState::Absent),
                node(quest_node.clone(), PrereqState::Valid(f)),
            ],
            vec![a.clone(), quest_node.clone()],
        );
        let mut per_doc = PerDocEffects::default();
        per_doc.scene.insert(
            "a".to_string(),
            (
                BTreeSet::from(["user.a".to_string()]),
                BTreeSet::from(["user.a".to_string()]),
            ),
        );
        let d = BTreeSet::new();
        let (envs, tainted) = propagate(&g, &per_doc);
        assert!(!tainted.contains(&quest_node));

        let qe = quest_envelope(&q, &g, &envs, &d);
        assert!(
            qe.env.guaranteed.contains("user.a"),
            "got {:?}",
            qe.env.guaranteed
        );
        assert!(
            !qe.enrichment_note,
            "after-opted quest must not carry the enrichment note"
        );
    }

    #[test]
    fn quest_with_empty_after_attribute_still_counts_as_declared() {
        // `after=""` is `Some("")`, not `None` (`assemble_graph` still
        // admits it as an opted-in node, `PrereqState::Absent`) — the
        // WITH/WITHOUT split is attribute PRESENCE, never text/formula
        // emptiness, so this must resolve through the graph-lookup arm and
        // carry NO enrichment note even though its table ends up D/D.
        let (q, _schema) =
            quest_fixture("---\nkind: quest\n---\n<quest id=\"q\" follows=\"\">\n</quest>\n");
        assert_eq!(q.follows.as_deref(), Some(""));

        let quest_node = NodeId::Quest("q".to_string());
        let g = graph(
            vec![node(quest_node.clone(), PrereqState::Absent)],
            vec![quest_node.clone()],
        );
        let per_doc = PerDocEffects::default();
        let d = BTreeSet::from(["run.def".to_string()]);
        let (envs, _tainted) = propagate(&g, &per_doc);

        let qe = quest_envelope(&q, &g, &envs, &d);
        assert!(qe.env.guaranteed.contains("run.def"));
        assert!(
            !qe.enrichment_note,
            "attribute was declared (even empty) -> no enrichment note"
        );
    }

    #[test]
    fn tainted_after_quest_returns_placeholder_without_erroring() {
        // `after="completed(ghost)"` with `ghost` unresolved -> `propagate`
        // taints the node and stores a `D`/`D` placeholder `Env`. As an
        // INVENTORY (not a diagnostic), reusing that placeholder verbatim
        // is the sound, non-empty, non-error answer.
        let (q, _schema) = quest_fixture(
            "---\nkind: quest\n---\n<quest id=\"q\" follows=\"completed(ghost)\">\n</quest>\n",
        );
        let quest_node = NodeId::Quest("q".to_string());
        let f = PrereqFormula::Completed("ghost".to_string());
        let g = graph(
            vec![node(quest_node.clone(), PrereqState::Valid(f))],
            vec![quest_node.clone()],
        );
        let per_doc = PerDocEffects::default(); // "ghost" has no entry -> unresolvable
        let d = BTreeSet::from(["run.def".to_string()]);
        let (envs, tainted) = propagate(&g, &per_doc);
        assert!(tainted.contains(&quest_node));

        let qe = quest_envelope(&q, &g, &envs, &d);
        assert_eq!(qe.env.guaranteed, qe.env.possible);
        assert!(
            qe.env.guaranteed.contains("run.def"),
            "tainted quest must still surface a non-empty D placeholder, got {:?}",
            qe.env.guaranteed
        );
        assert!(
            !qe.enrichment_note,
            "quest DID declare after; no misleading enrichment note"
        );
    }

    #[test]
    fn quest_with_after_missing_from_envs_falls_back_to_defaults_without_note() {
        // A cycle-affected graph never populates `envs` for ANY node
        // (`propagate` only walks `g.topo_order`, empty on `E-CONN-CYCLE`)
        // -- even an `after`-declaring quest can hit this. Must still
        // return a real, non-empty, non-error answer.
        let (q, _schema) = quest_fixture(
            "---\nkind: quest\n---\n<quest id=\"q\" follows=\"visited(a)\">\n</quest>\n",
        );
        let g = ConnGraph::default();
        let envs: BTreeMap<NodeId, Env> = BTreeMap::new();
        let d = BTreeSet::from(["run.def".to_string()]);

        let qe = quest_envelope(&q, &g, &envs, &d);
        assert_eq!(qe.env.guaranteed, qe.env.possible);
        assert!(
            qe.env.guaranteed.contains("run.def"),
            "got {:?}",
            qe.env.guaranteed
        );
        assert!(
            !qe.enrichment_note,
            "quest DID declare after; no misleading enrichment note"
        );
    }
}
