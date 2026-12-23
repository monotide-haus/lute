//! Path-sensitive definite-assignment analysis (dsl §9.4).
//!
//! A forward data-flow walk over a shot's node stream that tracks, per execution
//! path, the set of state paths *provably assigned* at each point, and flags a
//! state read that is not provably set. Two diagnostics, kept distinct:
//!
//! - **`E-UNDECLARED`** — a `::set` *target* path whose tier exists but whose
//!   sub-path is absent from the inline `state:` schema (dsl §9.3/§9.4). Read
//!   sites inside CEL are NOT re-reported here: T4.3 ([`crate::cel_resolve`])
//!   already owns `E-UNDECLARED` / `E-CHOICELOG-READ` for reads.
//! - **`E-MAYBE-UNSET`** — a `scene.`/`run.`/`user.`/`app.` read of a declared
//!   path that has no schema `default`, no dominating `::set{p = …}` write, and
//!   no enclosing `has(p)` guard on the current path.
//!
//! ## Flow model
//! The lattice element is an "assigned set" of dotted paths (each a *maximal*
//! chain, e.g. `run.x`). A path `p` is **proven** at a read when the schema decl
//! it resolves to carries a `default`, or when some assigned entry is `p` or an
//! ancestor of `p` (`run.x` proves `run.x.hp`). A write assigns exactly its
//! target path.
//!
//! - `=` is a pure write → assigns the target (a valid first assignment).
//! - `+=`/`-=`/`*=` **read the old value first** → the target is itself checked
//!   as a read before being assigned.
//! - An *arm-level* guard `has(p)` in a `<when test>` / `<choice when>`
//!   condition adds `p` to the assigned set **within that arm only**. A `<match
//!   on>` SUBJECT guard is NOT a proof: the subject is checked purely as value
//!   reads, so a subject `has(p)` never adds `p` to any arm base or the
//!   block-surviving set (a subject match may fall through, and proving `p`
//!   there leaks past a non-exhaustive match / survives `intersect_all`).
//! - `<branch>` `<choice>` arms and `<match>` `<when>`/`<otherwise>` arms **fork**
//!   the incoming set; the join after the block is the **intersection** of the
//!   arms' assigned-after sets — a path is assigned-after only if assigned on
//!   *every* path. A block that need not take any arm (a `<branch>` whose choices
//!   are all guarded, a `<match>` with no `<otherwise>`) contributes a possible
//!   fall-through, so the join is just the pre-block set.
//!
//! ## Tiers (dsl §9.1)
//! `scene.*`, `run.*`, `user.*`, and `app.*` all follow the SAME path-sensitive
//! proof rules: a read not provably assigned on the current path is
//! `E-MAYBE-UNSET` unless the decl is schema-defaulted or guarded (§9.4). A
//! `scene.*` read-before-write within the analyzed node stream therefore flags;
//! a defaulted scene decl is seeded at scene entry and stays safe.
//!
//! ## Cross-shot scope (dsl §9.1)
//! `scene.*` persists across shots within an episode and `run.*` persists across
//! the whole run, so a sound cross-shot analysis MUST drive this pass over the
//! WHOLE-DOCUMENT ordered node stream (all shots concatenated). This module
//! analyzes exactly the `&[Node]` slice it is given and does NOT reach across
//! shots itself; the document-level wiring is T4.9's responsibility. `app.*` is
//! engine-owned and read-only (§9.5, T4.5) but reads still follow the proof rules.
//!
//! ## Write vs. available lattices (connectivity T8 review, RevT8 P1)
//! This pass threads TWO PARALLEL lattices (`Flow`) through the walk under
//! IDENTICAL fork/join control-flow rules: `available` (writes ∪
//! `apply_condition` guard-proofs) drives `E-MAYBE-UNSET` exactly as before —
//! a read guard-proven present by `has(p)` stays accepted even though nothing
//! wrote `p`. `writes` tracks ONLY WRITE targets: `::set`, `into=` sugar
//! and, when the scope carries the snapshot, a blocking bridge call's result
//! writes (0.49.0 §5.2); [`check_definite_assignment`] returns `writes`'
//! end-of-document join as the envelope's guaranteed-write must-set `G`
//! (`crate::envelope::guaranteed`, dsl §4.3), so a guard proof can never leak
//! into `G` without a matching write. `possible_writes` counts no directive
//! effect, so a scene's `P` is `possible_writes ∪ G`
//! (`envelope::scene_effects`): `G ⊆ P` holds per document.
//!
//! A third set, `stale`, is a may-set of the result paths a `wait="false"`
//! bridge call writes (plugin §9): a read of one that is otherwise satisfied
//! is `W-BRIDGE-STALE-READ`.
//!
//! ## Spans (cel-parser 0.10.1 carry-forward, T3.1/T4.3)
//! Per-node CEL byte offsets are unavailable, so a read diagnostic falls back to
//! the enclosing slot's span; a target-path diagnostic uses the `::set` path span.
//! A read reached through a `@def` anchors at that `@def` token instead.
//!
//! ## Defs, assumptions, short-circuits (dsl 0.24.0)
//! - A `@def` is a macro: every use site — a CEL slot, a `{{@def}}`
//!   interpolation, a `::use` argument, a `<match subject="@def">` subject — is
//!   checked on its EXPANDED text, so a maybe-unset read inside a def body is
//!   `E-MAYBE-UNSET` at the use, naming the def.
//! - A beat `when:` / bundle `<beat when>` / entry `when=` is an assumption
//!   for its body: its dominating guards seed the `available` set
//!   ([`check_definite_assignment`]'s `assume`).
//! - A presence guard proves the reads its short-circuit protects inside the
//!   expression ([`crate::cel_paths::PathUse::local`]) without proving the body.
//! - `prev.run.*` is one snapshot taken at run end: once any `prev.run.<p>` is
//!   proven present, every `prev.run.<q>` whose `run.<q>` has a `default` is
//!   present too (a defaulted `run.*` path always holds a value at run end).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use lute_cel::CelArena;
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::types::Type;
use lute_syntax::ast::{
    Arm, AttrValue, Branch, CelSlot, Choice, ClipNode, Hub, Interp, InterpKind, Match, Node,
    Objective, On, Set, Timeline,
};

use crate::cel_expand::{expand_cel, DefTable};
use crate::cel_paths::{
    collect_path_uses_in, is_reserved_quest_activated_at, is_reserved_quest_state, is_state_path,
    PathRole,
};
use lute_manifest::semantics::cel_paths::{
    is_reserved_entry_read, is_reserved_quest_objective_done, is_reserved_quest_path,
};
// (no `Ctx` import — `check_definite_assignment`'s `_ctx` param was always
// dead; connectivity T11 dropped it so `lute-cli`'s project-wide envelope
// wiring needs no throwaway `Ctx`/`Env` construction at all.)

/// What a definite-assignment walk resolves names against: the folded state
/// schema, the def table every `@def` use expands through, and the def result
/// types a `<match subject="@def">` subject takes its domain from (dsl 0.24.0).
#[derive(Debug)]
pub struct Scope<'a> {
    pub schema: &'a crate::StateView,
    pub defs: DefTable<'a>,
    pub def_types: &'a BTreeMap<String, Type>,
    /// dsl 0.27.0 (round-5 T3-21): the document is a scene another scene
    /// may run before — it declares `after:` or a beat `on:` — so a read of
    /// a `run.*`/`user.*` path it never writes may be settled by that other
    /// scene, which only whole-project `check` can see.
    pub preceded: bool,
    /// The components a `::use` names — an omitted param's `default: "@def"`
    /// is read at the call like the argument it stands for (dsl 0.27.0 §2,
    /// T1-10). `None` outside a full document check.
    pub components: Option<&'a crate::component_import::ComponentSet>,
    /// The directive declarations a blocking bridge call's result writes are
    /// read from (0.49.0 §5.2): the folded document's ([`Self::of`]), so
    /// `check()` and the project recomputation walk alike. `None` in a bare
    /// scope (`writesOnComplete`'s re-derivation), which sees `::set`/`into=`
    /// writes only.
    pub snapshot: Option<&'a lute_manifest::snapshot::CapabilitySnapshot>,
    /// The document's loops (dsl 0.51.0 §3.2): each head's flow is iterated.
    /// `None` in a bare scope: a back edge's flow then contains its head's
    /// (both lattices only grow along a path), so the head is its entry
    /// either way and the result is the same.
    pub loops: Option<&'a crate::next_labels::LoopTable>,
    /// Parsed path uses are immutable for a scope. Share this cache with
    /// `with_schema` scopes so one CEL fragment is parsed once even when the
    /// document is checked through several nested environments.
    pub(crate) parse_cache: Rc<RefCell<HashMap<String, Vec<crate::cel_paths::PathUse>>>>,
}

fn new_parse_cache() -> Rc<RefCell<HashMap<String, Vec<crate::cel_paths::PathUse>>>> {
    Rc::new(RefCell::new(HashMap::new()))
}

static NO_BODIES: BTreeMap<String, String> = BTreeMap::new();
static NO_PARAMS: BTreeMap<String, Vec<(String, Type)>> = BTreeMap::new();
static NO_TYPES: BTreeMap<String, Type> = BTreeMap::new();

impl<'a> Scope<'a> {
    /// A document's scope: its folded schema and merged def tables.
    pub fn of(folded: &'a crate::check::FoldedEnv) -> Self {
        Self {
            schema: &folded.env.state,
            defs: DefTable {
                bodies: &folded.def_bodies,
                params: &folded.env.def_params,
            },
            def_types: &folded.env.def_types,
            preceded: folded.typed.after.is_some() || folded.typed.beat.is_some(),
            components: None,
            snapshot: Some(&*folded.snapshot),
            loops: Some(&folded.labels.loops),
            parse_cache: new_parse_cache(),
        }
    }

    /// `schema` with no defs in scope.
    pub fn bare(schema: &'a crate::StateView) -> Self {
        Self {
            schema,
            defs: DefTable {
                bodies: &NO_BODIES,
                params: &NO_PARAMS,
            },
            def_types: &NO_TYPES,
            preceded: false,
            components: None,
            snapshot: None,
            loops: None,
            parse_cache: new_parse_cache(),
        }
    }
    /// This scope over `schema` — a kind beat's own environment
    /// ([`crate::check::FoldedEnv::env_at`]).
    pub fn with_schema(&self, schema: &'a crate::StateView) -> Self {
        Self {
            schema,
            defs: DefTable {
                bodies: self.defs.bodies,
                params: self.defs.params,
            },
            def_types: self.def_types,
            preceded: self.preceded,
            components: self.components,
            snapshot: self.snapshot,
            loops: self.loops,
            parse_cache: Rc::clone(&self.parse_cache),
        }
    }
}

/// Set of provably-assigned state paths on the current execution path.
pub(crate) type Assigned = BTreeSet<String>;

/// Two parallel must-lattices threaded together through the walk (see the
/// module doc's "Write vs. available lattices"): `available` is the
/// pre-existing read-satisfaction set (writes ∪ guard-proofs); `writes` is the
/// narrower WRITE-only must-set exported for the envelope. Fork/join
/// (branch/match `intersect_flows`; hub/on/objective may-only fork+discard)
/// apply to both fields identically. `stale` is the one may-set.
#[derive(Clone, Default)]
struct Flow {
    /// writes ∪ `apply_condition` guard-proofs — unchanged read-satisfaction
    /// lattice; drives `E-MAYBE-UNSET` exactly as before this change.
    available: Assigned,
    /// `::set` / `<choice into>` record / blocking bridge result WRITES only —
    /// the envelope guaranteed-write must-set (`crate::envelope::guaranteed`).
    writes: Assigned,
    /// Result paths a `wait="false"` bridge call asked for and nothing has
    /// written since (plugin §9): a read that is otherwise satisfied sees the
    /// default or the earlier value, not the call's outcome
    /// (`W-BRIDGE-STALE-READ`). A may-set: a join takes the union.
    stale: Assigned,
}

/// Run the §9.4 definite-assignment analysis over a shot's node stream.
///
/// Returns the diagnostics, the final end-of-document WRITE-ONLY `Assigned`
/// set — the must-write join (`intersect_flows`) of every execution path's
/// `::set`/record-sugar writes, i.e. every path provably WRITTEN on ALL
/// paths through `nodes` (guard-proofs from `has`, still drive
/// `E-MAYBE-UNSET` internally via the `available` lattice but are NOT part
/// of this set; the envelope layer's `crate::envelope::guaranteed`,
/// connectivity T8/§4.3, reuses it directly as its guaranteed-write set
/// `G`) — AND every value READ that fell back to entry state: declared,
/// non-`run.choiceLog.*`, with no schema `default` and no dominating LOCAL
/// write/guard at the read point — exactly the read set that earns
/// `E-MAYBE-UNSET` here, mirrored by path (connectivity T11/§4.3's
/// `crate::envelope::check_envelope` reclassifies exactly these reads
/// against a node's project-wide `Env` instead of re-deriving its own
/// read-collection walk — see [`check_read`]'s doc comment for why a
/// schema-defaulted read is safely excluded here too).
///
/// `assume` is the condition the whole node stream runs under (dsl 0.24.0): a
/// scene's beat `when:`, a bundle `<beat when>`, an entry `when=`. Its
/// dominating guards seed `available` — never `writes` — and its own reads
/// are that slot's own check ([`check_quest_guard_defassign`]), not repeated
/// here.
pub fn check_definite_assignment(
    nodes: &[Node],
    cx: &Scope<'_>,
    assume: Option<&CelSlot>,
) -> (Vec<Diagnostic>, Assigned, Vec<(String, Span)>) {
    let entry = Flow {
        available: assumed_present(assume, cx),
        writes: Assigned::new(),
        stale: Assigned::new(),
    };
    let bridges = cx.snapshot.is_some_and(|snapshot| {
        snapshot.directives.values().any(|decl| {
            decl.effects.iter().flat_map(|e| &e.writes).any(|w| {
                matches!(
                    w.value,
                    lute_manifest::schema::WriteValue::FromBridgeResult { .. }
                )
            })
        })
    });
    let mut walk = Walk {
        cx,
        diags: Vec::new(),
        reads: Vec::new(),
        pending: BTreeMap::new(),
        probing: None,
        entry: entry.clone(),
        bridges,
        silent: false,
    };
    let mut flow = Some(entry);
    walk.nodes(nodes, &mut flow);
    let Walk {
        mut diags,
        reads,
        pending,
        ..
    } = walk;
    hint_choice_records(nodes, &reads, &mut diags);
    if cx.preceded {
        hint_other_scenes(nodes, &reads, &mut diags);
    }
    // A jump to a label outside `nodes` (a handler jumping to its quest's
    // label) leaves the body too: what it wrote is written on that route.
    let left = join_flows(
        std::iter::once(flow)
            .chain(pending.into_values().map(Some))
            .collect(),
    );
    (diags, left.map(|f| f.writes).unwrap_or_default(), reads)
}

/// One definite-assignment walk over a node stream (dsl 0.51.0 §3.4): the
/// diagnostics and reads it reports, and the `Flow` of every `::jump`
/// pending at its label. A flow of `None` is a point no route reaches (after
/// an unguarded jump without `max`), the identity of the join.
struct Walk<'s, 'a> {
    cx: &'s Scope<'a>,
    diags: Vec<Diagnostic>,
    reads: Vec<(String, Span)>,
    /// `::jump{to}` label → the join (`intersect_flows`) of the complete
    /// flows jumping to it. A probe pass swaps in a fresh map of its own.
    pending: BTreeMap<String, Flow>,
    /// The head whose probe pass is walking (`Some` in every probe pass,
    /// nested heads' included): nothing is reported then.
    probing: Option<String>,
    /// The walk's starting flow: what an `<on>` handler or `<objective>`
    /// body (run by the engine on its own, not reached through the body's
    /// flow) starts from at a point no route of the body reaches.
    entry: Flow,
    /// Whether any directive writes a bridge result: without one nothing
    /// enters `stale`, and a hub needs no first pass over its arms.
    bridges: bool,
    /// Inside [`Walk::silently`], where only the flows count: a hub returns
    /// the same `stale` without a first pass of its own, so nested hubs do not
    /// double the work at each level.
    silent: bool,
}

/// The join of `flows`, `None` being the identity.
fn join_flows(flows: Vec<Option<Flow>>) -> Option<Flow> {
    let reached: Vec<Flow> = flows.into_iter().flatten().collect();
    (!reached.is_empty()).then(|| intersect_flows(reached))
}

/// dsl 0.27.0 (round-5 T3-21): an `E-MAYBE-UNSET` on a `user.*` path (a
/// `run.*` one a new run clears behind `visited()`, 0.50.0 §5.4)
/// `nodes` never writes, in a scene another scene may precede, says
/// that a single file cannot see those scenes and whole-project `lute check`
/// decides it. `reads[i]` is the path of the i-th `E-MAYBE-UNSET` in
/// `diags` ([`check_read`] pushes both together). The hint is part of the
/// message both `check()` and whole-project `check`'s envelope pass derive, so
/// the project pass still recognises the per-file diagnostic it replaces.
fn hint_other_scenes(nodes: &[Node], reads: &[(String, Span)], diags: &mut [Diagnostic]) {
    let written = crate::envelope::possible_writes(nodes);
    let overlaps = |p: &str, w: &str| {
        p == w || p.starts_with(&format!("{w}.")) || w.starts_with(&format!("{p}."))
    };
    let maybe_unset = diags.iter_mut().filter(|d| d.code == "E-MAYBE-UNSET");
    for (d, (path, _)) in maybe_unset.zip(reads) {
        if crate::envelope::in_envelope_scope(path)
            && crate::envelope::survives(path, None)
            && !written.iter().any(|w| overlaps(path, w))
        {
            d.message.push_str(
                "; this file never sets it, and a single file cannot see the scenes that \
                 run before it — run whole-project `lute check`, which decides reads ordered by `after:`",
            );
        }
    }
}

/// The state paths `assume` proves present for the body it guards (its
/// dominating `has` guards, `@def`s expanded) — empty for `None`.
pub(crate) fn assumed_present(assume: Option<&CelSlot>, cx: &Scope<'_>) -> Assigned {
    let mut assigned = Assigned::new();
    if let Some(slot) = assume {
        apply_condition(
            slot,
            cx,
            &mut assigned,
            &Assigned::new(),
            &mut Vec::new(),
            &mut Vec::new(),
        );
    }
    assigned
}

/// Whether `path` is provably present given the `assigned` set: an entry is
/// the path or an ancestor of it, or `path` is a `prev.run.*` mirror the
/// atomic run-end snapshot covers (see the module doc).
pub(crate) fn is_present(path: &str, assigned: &Assigned, schema: &crate::StateView) -> bool {
    proven(path, assigned, &[], schema)
}

/// Recursively collect the subject `Span` of every domain-exhaustive
/// `<match>` reachable from `nodes` (arms recursed through exactly like
/// [`walk_nodes`]/[`walk_match`] above — `Branch`/`Hub` choice bodies,
/// `On`/`Objective` bodies, nested `Match` arm bodies; a `Timeline` clip can
/// only be a `Set`/`Directive`, never a nested `Match`, matching
/// `walk_timeline`'s own shape).
///
/// Mirrors `check.rs`'s own `Walker::walk` traversal, which collects this
/// SAME span set (`exhaustive_subject_spans`) to drive
/// `suppress_exhaustive_subject_reads` (T4.4/T4.6 carry-forward): a `<match
/// on>` subject that reads maybe-unset is nonetheless SAFE when the match is
/// exhaustive (every case, including "unset", is handled by an arm) — the
/// read can never escape unhandled, so standalone `check()` never reports
/// `E-MAYBE-UNSET` for it.
///
/// Exposed so any OTHER consumer that independently re-derives
/// `check_definite_assignment`'s raw `reads`/diagnostics (connectivity T11's
/// project-envelope reconciliation, `lute-cli::run_check_project`) can apply
/// the IDENTICAL exemption before treating a read as "entry-dependent" —
/// otherwise a subject read `check()` proves safe would wrongly re-enter the
/// project-wide read set and risk a false `E-STATE-MAYBE-UNAVAILABLE`,
/// violating the dsl §7 soundness invariant (a project run must never newly
/// error a file single-file `check` reports clean).
pub fn exhaustive_match_subject_spans(nodes: &[Node], cx: &Scope<'_>) -> Vec<Span> {
    let mut spans = Vec::new();
    collect_exhaustive_spans(nodes, cx, &mut spans);
    spans
}

fn collect_exhaustive_spans(nodes: &[Node], cx: &Scope<'_>, spans: &mut Vec<Span>) {
    for node in nodes {
        match node {
            Node::Branch(b) => {
                for choice in &b.choices {
                    collect_exhaustive_spans(&choice.body, cx, spans);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies() {
                    collect_exhaustive_spans(b, cx, spans);
                }
            }
            Node::On(o) => collect_exhaustive_spans(&o.body, cx, spans),
            Node::Objective(o) => collect_exhaustive_spans(&o.body, cx, spans),
            Node::Match(m) => {
                let (subject, info) = resolve_subject(m, cx);
                if crate::match_check::is_exhaustive_resolved(
                    m,
                    subject.as_deref(),
                    &info,
                    cx.schema,
                ) || crate::match_check::handles_unset_resolved(m, subject.as_deref(), cx.schema)
                {
                    spans.push(m.subject.span);
                }
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            collect_exhaustive_spans(body, cx, spans);
                        }
                    }
                }
            }
            Node::Line(_)
            | Node::Set(_)
            | Node::Directive(_)
            | Node::Timeline(_)
            | Node::Assert(_)
            | Node::Retract(_) => {}
        }
    }
}

/// `m`'s subject resolved for domain inference in `cx`
/// ([`crate::match_check::resolve_subject`]).
fn resolve_subject(m: &Match, cx: &Scope<'_>) -> (Option<String>, crate::match_check::DomainInfo) {
    crate::match_check::resolve_subject(m, &cx.defs, cx.def_types, cx.schema)
}

/// Definite-assignment for a quest's `start`/`fail` CEL guard (dsl 0.2.0 §6.3,
/// §9.4). These are evaluated at QUEST
/// ENTRY — nothing dominates them (they are the first thing the engine
/// evaluates), so the assigned set starts EMPTY, exactly like a fresh
/// [`check_definite_assignment`] call.
///
/// dsl 0.10.0 §12.2: intra-expression narrowing DOES run here. Before 0.10.0
/// this reused [`check_reads`], on the argument that `has(p)` in a quest-entry
/// predicate "proves nothing, because there is no guarded body to prove into".
/// That conflated two different guarantees. There is indeed no body — nothing
/// here may leak into a caller's lattice, and nothing does: the `Assigned` below
/// is local and dropped on return. But `has(p) && p == 'x'` short-circuits, so
/// the guard dominates the read **inside the expression**, which is a property
/// of the expression and holds in every slot the language has, as it does for
/// a content line's `when=` and an `<objective when>`.
///
/// [`walk_objective`] applies the same narrowing to an `<objective done>`
/// inline rather than through this helper, because `done=` inherits the
/// enclosing flow's assigned set and must keep inheriting it.
///
/// Quest guards stay OUTSIDE the envelope's read-collection (connectivity T11,
/// dsl §4.4): only the diagnostics are returned.
pub fn check_quest_guard_defassign(slot: &CelSlot, cx: &Scope<'_>) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut assigned = Assigned::new();
    let mut reads = Vec::new();
    apply_condition(
        slot,
        cx,
        &mut assigned,
        &Assigned::new(),
        &mut diags,
        &mut reads,
    );
    diags
}

impl Walk<'_, '_> {
    /// Forward-walk a node sequence, threading the flow through in order.
    /// An unreached point (`None`) still descends into nested bodies, where
    /// a label may be reached by a jump.
    fn nodes(&mut self, nodes: &[Node], flow: &mut Option<Flow>) {
        let cx = self.cx;
        for (i, node) in nodes.iter().enumerate() {
            if self.probing.is_some() {
                crate::loop_walk::probe_node(crate::loop_walk::WalkKind::Assign);
            }
            if let Some(id) = crate::loop_walk::label_of(node) {
                self.label(id, &nodes[i + 1..], flow);
                continue;
            }
            match node {
                Node::Branch(branch) => self.branch(branch, flow),
                Node::Match(m) => self.match_arms(m, flow),
                Node::Hub(hub) => {
                    let asked = self.hub(hub, flow.as_ref());
                    if let Some(f) = flow.as_mut() {
                        f.stale.extend(asked);
                    }
                }
                Node::On(on) => self.on(on, flow.as_ref()),
                Node::Objective(o) => self.objective(o, flow.as_ref()),
                // Fact args are ground (entity ids / bools), never `state:`
                // paths — no definite-assignment read/write to track (0.3.0
                // T2; write policy is Task 10).
                Node::Assert(_) | Node::Retract(_) => {}
                Node::Directive(d) => self.directive(d, flow),
                Node::Set(_) | Node::Timeline(_) | Node::Line(_) => {
                    let Some(f) = flow.as_mut() else {
                        continue;
                    };
                    let (diags, reads) = (&mut self.diags, &mut self.reads);
                    match node {
                        Node::Set(set) => walk_set(set, cx, f, diags, reads),
                        Node::Timeline(tl) => walk_timeline(tl, cx, f, diags, reads),
                        // A `{{path}}` interpolation on a content line is a
                        // state READ at the line's position (dsl §7.6, §9.4):
                        // give it the SAME definite-assignment treatment as a
                        // guard / `::set` read — a maybe-unset path (declared,
                        // no default, no dominating write, no guard) is
                        // `E-MAYBE-UNSET`. A `{{@def}}` reads what its
                        // expanded body reads (dsl 0.24.0); `Reserved` interps
                        // carry no state path. (`E-UNDECLARED` for the path
                        // and `E-UNDECLARED-REF` for the ref are the cel-layer
                        // resolver's job, mirroring how guard reads split.)
                        //
                        // dsl 0.4.0 §7.2: a `when=` guard is a one-arm,
                        // NON-DOMINATING construct — the line may or may not
                        // emit, exactly like an `<on>`/`<hub>` arm: fork the
                        // incoming set, let `apply_condition` prove reads for
                        // THIS line's interps only, then DISCARD the fork
                        // (nothing folds back past a line that may not show)
                        // — so `when="isSet(run.tip)"` proves `{{run.tip}}`,
                        // but the outer set is untouched either way.
                        Node::Line(line) => match &line.when {
                            Some(when) => {
                                let mut fork = f.available.clone();
                                apply_condition(when, cx, &mut fork, &f.stale, diags, reads);
                                check_interp_reads(
                                    &line.interps,
                                    cx,
                                    &fork,
                                    &f.stale,
                                    diags,
                                    reads,
                                );
                            }
                            None => {
                                check_interp_reads(
                                    &line.interps,
                                    cx,
                                    &f.available,
                                    &f.stale,
                                    diags,
                                    reads,
                                );
                            }
                        },
                        _ => {}
                    }
                }
            }
        }
    }

    /// dsl 0.12.0 / 0.26.0 §4: a directive `when=` (`::jump`, `::use`,
    /// `::give`, …) is a one-arm, NON-DOMINATING construct — the SAME
    /// treatment a gated line's `when=` gets: fork, prove THIS guard's own
    /// reads via `apply_condition`, check the directive's own reads against
    /// the fork, then discard it. A `::use` `@def` argument is spliced into
    /// the component body, so it is read here, at the call, under the
    /// call's guard. A `::jump` routes the flow (dsl 0.51.0 §3.4).
    fn directive(&mut self, d: &lute_syntax::ast::Directive, flow: &mut Option<Flow>) {
        let cx = self.cx;
        let Some(f) = flow.as_mut() else {
            return;
        };
        let guarded = d.when.as_ref().map(|when| {
            let mut fork = f.available.clone();
            apply_condition(
                when,
                cx,
                &mut fork,
                &f.stale,
                &mut self.diags,
                &mut self.reads,
            );
            fork
        });
        if d.tag == "use" {
            let available = guarded.as_ref().unwrap_or(&f.available);
            check_use_arg_reads(d, cx, available, &f.stale, &mut self.diags, &mut self.reads);
        }
        // 0.51.0 §5.2: a `text` attribute's `{{path}}` is read when the call
        // runs — after its own `when` guard proves, as a choice label's.
        if let Some(snapshot) = cx.snapshot {
            let available = guarded.as_ref().unwrap_or(&f.available);
            for (attr, text) in crate::directives::text_values(d, snapshot) {
                check_label_reads(
                    text,
                    cx,
                    available,
                    &f.stale,
                    attr.value_span,
                    &mut self.diags,
                    &mut self.reads,
                );
            }
        }
        if d.tag == lute_manifest::core::JUMP_DIRECTIVE {
            self.jump(d, guarded, flow);
            return;
        }
        apply_bridge_writes(d, cx, guarded.is_some(), f);
    }

    /// A `::jump` (dsl 0.51.0 §3.4): the complete flow — `available`, with
    /// the jump's own guard proofs (`guarded`), and `writes` — goes to its
    /// label; an unguarded jump without `max` leaves no fall-through. A
    /// bounded jump's flow reaches its head only in a probe pass of it.
    fn jump(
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
    fn label(&mut self, id: &str, rest: &[Node], flow: &mut Option<Flow>) {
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
        use crate::loop_walk::{head_fixpoint, WalkKind};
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

/// What the plugin call `d`'s bridge result writes do to `flow`.
fn apply_bridge_writes(
    d: &lute_syntax::ast::Directive,
    cx: &Scope<'_>,
    guarded: bool,
    flow: &mut Flow,
) {
    match bridge_result_writes(d, cx) {
        // 0.49.0 §5.2: an unguarded blocking bridge call's result writes are
        // applied before the next command, so they are definite assignments
        // after the call. Under `when=` they would enter only the discarded
        // fork: nothing to record.
        Some((true, paths)) if !guarded => {
            for path in paths {
                flow.stale.remove(&path);
                flow.available.insert(path.clone());
                flow.writes.insert(path);
            }
        }
        // plugin §9: a fire-and-continue call's writes do not dominate what
        // follows — guarded or not, it may have run. A path with no default
        // and no earlier write stays `E-MAYBE-UNSET` instead.
        Some((false, paths)) => {
            for path in paths {
                if has_default(&path, cx.schema) || flow.available.contains(&path) {
                    flow.stale.insert(path);
                }
            }
        }
        _ => {}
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

/// The result paths a bridge call `d` writes, and whether it blocks on them
/// (0.49.0 §5.2): its declaration has ≥1 `effects.writes` entry valued
/// `fromBridgeResult`, and a blocking call — effective core `wait` not
/// `false` — has the answer applied before the next command. Each such
/// write's path is resolved with the call's attrs
/// (`permissions::resolve_path`); a path whose `fromAttr` the call leaves out
/// is skipped. `None` when it writes no result, for a `wait` that cannot be
/// decided statically, and without a snapshot. A plugin's own `sync`
/// attribute is not read: a fire-and-continue call is `wait="false"`.
fn bridge_result_writes(
    d: &lute_syntax::ast::Directive,
    cx: &Scope<'_>,
) -> Option<(bool, Vec<String>)> {
    use lute_manifest::schema::WriteValue;
    let decl = cx.snapshot?.directive(&d.tag)?;
    let effects = decl.effects.as_ref()?;
    let results = || {
        effects
            .writes
            .iter()
            .filter(|w| matches!(w.value, WriteValue::FromBridgeResult { .. }))
    };
    results().next()?;
    let blocking = effective_wait(d, decl, cx)?;
    let paths = results()
        .filter_map(|w| crate::permissions::resolve_path(&w.scope, &w.path, &d.attrs))
        .collect();
    Some((blocking, paths))
}

/// A plugin call's effective core `wait`: the authored value (a flag, or an
/// `@def` whose body is a bool literal) → the declaration's `wait` default →
/// `true` (a plugin record has no builtin `wait`, and the runtime blocks on a
/// result write). `None` when the authored value cannot be decided here.
fn effective_wait(
    d: &lute_syntax::ast::Directive,
    decl: &lute_manifest::schema::DirectiveDecl,
    cx: &Scope<'_>,
) -> Option<bool> {
    if let Some(attr) = d.attrs.iter().find(|a| a.key == "wait") {
        return match &attr.value {
            AttrValue::Ref(slot) => {
                let name = slot.raw.trim().strip_prefix('@')?;
                match cx.defs.bodies.get(name)?.trim() {
                    "true" => Some(true),
                    "false" => Some(false),
                    _ => None,
                }
            }
            value => value.flag(),
        };
    }
    match decl
        .attrs
        .iter()
        .find(|a| a.name == "wait")
        .and_then(|a| a.default.as_ref())
    {
        Some(lute_manifest::types::Literal::Bool(b)) => Some(*b),
        _ => Some(true),
    }
}

/// The reads of a line's (or label's) `{{…}}` interpolations: a `{{path}}`
/// reads its path; a `{{@def}}` reads its expanded body, anchored at the
/// interpolation.
fn check_interp_reads(
    interps: &[Interp],
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    for interp in interps {
        match interp.kind {
            // `{{user.bond[occasion.target]}}` reads through its CEL, like a guard.
            InterpKind::Path
                if crate::cel_paths::occasion_indexed_family(&interp.raw).is_some() =>
            {
                for u in uses_of(&interp.raw, interp.span, cx) {
                    if u.role == PathRole::Read {
                        check_read(&u, cx, assigned, stale, diags, reads);
                    }
                }
            }
            InterpKind::Path => check_read(
                &Use::plain(interp.raw.clone(), interp.span),
                cx,
                assigned,
                stale,
                diags,
                reads,
            ),
            InterpKind::Ref => {
                for u in uses_of(&interp.raw, interp.span, cx) {
                    if u.role == PathRole::Read {
                        check_read(&u, cx, assigned, stale, diags, reads);
                    }
                }
            }
            InterpKind::Reserved => {}
        }
    }
}

/// The reads of a `::use`'s `@def` arguments (dsl 0.24.0) — and of the
/// `default: "@def"` of every param it omits, which is spliced in at the call
/// exactly like a written argument (dsl 0.27.0 §2, T1-10).
fn check_use_arg_reads(
    d: &lute_syntax::ast::Directive,
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    for attr in &d.attrs {
        if let AttrValue::Ref(slot) = &attr.value {
            check_reads(slot, cx, assigned, stale, diags, reads);
        }
    }
    let def = cx.components.and_then(|set| {
        d.attrs.iter().find_map(|a| match &a.value {
            AttrValue::Str(name) if a.key == "component" => set.table.get(name),
            _ => None,
        })
    });
    let Some(def) = def else { return };
    for (param, value) in &def.defaults {
        if d.attrs.iter().any(|a| &a.key == param) {
            continue;
        }
        if let AttrValue::Ref(slot) = value {
            let mut slot = slot.clone();
            slot.span = d.span;
            check_reads(&slot, cx, assigned, stale, diags, reads);
        }
    }
}

/// A `::set{path op expr}` (dsl §7.3.4). The RHS reads are checked; a compound
/// op additionally reads the OLD target value; then the target is assigned —
/// into BOTH `flow.available` (read-satisfaction) and `flow.writes` (the
/// envelope guaranteed-write must-set): a `::set` is unconditionally a WRITE.
///
/// dsl 0.24.0 §1: a GUARDED `::set{… when="g"}` is a one-arm, NON-DOMINATING
/// write — the same treatment a gated line gets in [`walk_nodes`]: `g`'s
/// reads are checked and its `has(p)`/`isSet(p)` proofs narrow THIS set's
/// own RHS/compound reads on a discarded fork, and the target is assigned in
/// NEITHER lattice (the write may not happen, so a later read stays
/// maybe-unset and the path never enters the guaranteed-write set).
fn walk_set(
    set: &Set,
    cx: &Scope<'_>,
    flow: &mut Flow,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    let guarded = set.when.as_ref().map(|when| {
        let mut fork = flow.available.clone();
        apply_condition(when, cx, &mut fork, &flow.stale, diags, reads);
        fork
    });
    let available = guarded.as_ref().unwrap_or(&flow.available);
    // RHS value reads (guards here don't gate the arm; only their unset-safety).
    check_reads(&set.expr, cx, available, &flow.stale, diags, reads);

    let target = &set.path;
    // dsl 0.24.0 §3/§4: `run.approval[@who]` in a component body names no
    // member until a `::use` binds it; each `::use` checks the bound member.
    // dsl 0.28.0 §3: `run.approval[occasion.target]` names the member the
    // beat runs for; the walker judges the write once per member.
    if crate::component_effects::set_path_index(target).is_some()
        || lute_manifest::semantics::target_writes::indexed_family(target).is_some()
    {
        return;
    }
    if is_state_path(target) {
        // Compound assignment reads the old value first (dsl §9.4).
        if set.op != "=" {
            check_read(
                &Use::plain(target.clone(), set.span),
                cx,
                available,
                &flow.stale,
                diags,
                reads,
            );
        }
        // The write target itself must be declared (T4.3 covers read sites; the
        // `::set` LHS path is this pass's responsibility). A path the engine
        // records (`entry.*`, `scene.choices.*`, `occasion.*`, …) is not
        // "undeclared" but unwritable — `set_op`'s reserved-write rejection is
        // its one report.
        if !is_declared(target, cx.schema)
            && crate::set_op::classify_write(target, cx.schema)
                == crate::set_op::WriteOwner::Content
            && !cx.schema.is_faulty(target)
        {
            let mut msg = format!("state path `{target}` is not declared in `state:` (dsl §9.4)");
            if let Some(sugg) = crate::cel_paths::nearest_declared_path(target, cx.schema, 2) {
                msg.push_str(&format!(" — did you mean `{sugg}`?"));
            }
            diags.push(diag("E-UNDECLARED", msg, set.path_span));
        }
        // Assign regardless of declaredness so later reads don't cascade —
        // but only an unguarded write is definite.
        if guarded.is_none() {
            flow.stale.remove(target);
            flow.available.insert(target.clone());
            flow.writes.insert(target.clone());
        }
    }
}

/// `<choice into="run.<path>">` (dsl 0.6.0 §2) is EXACTLY a `::set{into =
/// value}` appended to the arm WHEN the choice is selected
/// (`envelope::scan_choice_record` mirrors this same sugar for `P`).
/// Well-formedness (declared `run.*` `into`, value policy, …) is
/// `check_choice_record`'s job (check.rs) — this only recovers the target path
/// when `into=` is a plain string. `into=` ALONE drives the record now (the
/// `persist=` attr was removed in 0.6.0). 0.49.0 §5.1: the record is the
/// arm's FIRST node (`normalize::synth_into`), so every caller applies it
/// BEFORE walking the arm body: a read of the same path inside the arm is
/// assigned. It enters both `available` and `writes` exactly like a `::set`.
fn choice_record_target(choice: &Choice) -> Option<&str> {
    choice
        .attrs
        .iter()
        .find(|a| a.key == "into")
        .and_then(|into| match &into.value {
            AttrValue::Str(path) => Some(path.as_str()),
            _ => None,
        })
}

/// Apply a choice's record-sugar write (if any) to `flow`, BEFORE the caller
/// walks its body — see [`choice_record_target`].
fn apply_choice_record(choice: &Choice, flow: &mut Flow) {
    if let Some(target) = choice_record_target(choice) {
        flow.stale.remove(target);
        flow.available.insert(target.to_string());
        flow.writes.insert(target.to_string());
    }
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
    fn branch(&mut self, branch: &Branch, flow: &mut Option<Flow>) {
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
            if let (Some(f), false) = (flow.as_mut(), had_record) {
                if branch.attrs.iter().any(|a| a.key == "timeout") {
                    f.available.remove(&record);
                }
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
                asks.push(arm.map(|a| a.stale).unwrap_or_default());
            }
            if let Some(r) = &hub.on_return {
                let mut back = Some(flow.clone());
                walk.nodes(&r.body, &mut back);
                asks.push(back.map(|b| b.stale).unwrap_or_default());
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
    fn hub(&mut self, hub: &Hub, flow: Option<&Flow>) -> Assigned {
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
fn hub_id(hub: &Hub) -> Option<&str> {
    hub.attrs
        .iter()
        .find(|a| a.key == "id")
        .and_then(|a| match &a.value {
            AttrValue::Str(s) if !s.is_empty() => Some(s.as_str()),
            _ => None,
        })
}

/// dsl 0.28.0 (T3-61): an `E-MAYBE-UNSET` on a pick record
/// `scene.choices.<id>` names the menu that can leave it unset and why.
/// `reads[i]` is the path of the i-th `E-MAYBE-UNSET` in `diags`.
fn hint_choice_records(nodes: &[Node], reads: &[(String, Span)], diags: &mut [Diagnostic]) {
    fn find<'n>(nodes: &'n [Node], id: &str) -> Option<&'n Node> {
        nodes.iter().find_map(|n| {
            let inner: Vec<&[Node]> = match n {
                Node::Branch(b) if b.id == id => return Some(n),
                Node::Hub(h) if hub_id(h) == Some(id) => return Some(n),
                Node::Branch(b) => b.choices.iter().map(|c| c.body.as_slice()).collect(),
                Node::Hub(h) => h.bodies().map(Vec::as_slice).collect(),
                Node::Match(m) => m
                    .arms
                    .iter()
                    .map(|a| match a {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => body.as_slice(),
                    })
                    .collect(),
                Node::On(o) => vec![o.body.as_slice()],
                Node::Objective(o) => vec![o.body.as_slice()],
                _ => Vec::new(),
            };
            inner.into_iter().find_map(|b| find(b, id))
        })
    }
    let maybe_unset = diags.iter_mut().filter(|d| d.code == "E-MAYBE-UNSET");
    for (d, (path, _)) in maybe_unset.zip(reads) {
        let Some(id) = path.strip_prefix("scene.choices.") else {
            continue;
        };
        let why = match find(nodes, id) {
            Some(Node::Branch(b)) if b.attrs.iter().any(|a| a.key == "timeout") => format!(
                "`<branch id=\"{id}\">` has a `timeout`, and its expiry can end it without a pick"
            ),
            Some(Node::Branch(b)) if b.choices.iter().all(|c| c.when.is_some()) => format!(
                "every choice of `<branch id=\"{id}\">` is guarded, so it can end without a pick"
            ),
            Some(Node::Branch(_)) => format!(
                "`<branch id=\"{id}\">` records its pick when a choice is picked, and this read \
                 can run where that branch has not"
            ),
            Some(Node::Hub(_)) => format!(
                "`<hub id=\"{id}\">` records a pick inside its options only; after the hub it may \
                 have picked nothing"
            ),
            _ => continue,
        };
        d.message.push_str(&format!("; {why}"));
    }
}

impl Walk<'_, '_> {
    /// An `<on>` arm (dsl 0.2.0 §4.4): `<on>` arms have NO dominance relation
    /// among one another (the same join rule as `<match>`/`<hub>` arms) — a
    /// write inside one arm is a **may-write**, never a definite assignment.
    /// Mirrors [`Self::hub`]: the `when` guard proves paths for THIS arm
    /// only, the body walks on a forked, DISCARDED set — nothing folds back
    /// into the surviving set (a path first written only inside `<on>` arms
    /// stays maybe-unset unless every arm writes it or it carries a schema
    /// `default`). The engine runs the handler on its own, so at a point no
    /// route of the body reaches it starts from the walk's entry flow.
    fn on(&mut self, on: &On, flow: Option<&Flow>) {
        let mut arm = Some(flow.unwrap_or(&self.entry).clone());
        if let (Some(a), Some(cond)) = (arm.as_mut(), &on.when) {
            apply_condition(
                cond,
                self.cx,
                &mut a.available,
                &a.stale,
                &mut self.diags,
                &mut self.reads,
            );
        }
        self.nodes(&on.body, &mut arm);
    }

    /// An `<objective>` (dsl 0.2.0 §6.4): the body emits ONCE, when `done`
    /// first holds — a discrete, non-dominating transition exactly like an
    /// `<on>` arm (§4.4), so it gets the SAME may-write join as [`Self::on`].
    /// `done` is a value READ (like a `<match>` subject,
    /// [`Self::match_arms`]) — it does not gate the body, so it is checked
    /// via [`check_reads`], not [`apply_condition`]. `when` DOES gate
    /// visibility (mirrors a hub/branch choice guard) and proves paths for
    /// this arm only. Like a handler, it starts from the walk's entry flow
    /// at a point no route of the body reaches.
    fn objective(&mut self, o: &Objective, flow: Option<&Flow>) {
        let cx = self.cx;
        let entry = flow.is_none().then(|| self.entry.clone());
        let flow = flow.or(entry.as_ref());
        let mut arm = flow.cloned();
        if let Some(a) = arm.as_mut() {
            let (diags, reads) = (&mut self.diags, &mut self.reads);
            // dsl 0.10.0 §12.2: `done=` is a quest-entry-shaped predicate like
            // `<quest start|fail>` — no body to prove into, but `isSet(p) && …`
            // short-circuits inside the expression, so the same
            // intra-expression narrowing applies. The narrowing is
            // slot-LOCAL: `apply_condition` runs against a CLONE of the
            // inherited set, which is dropped here and never reaches
            // `a.available` below.
            //
            // The clone starts from `a.available` rather than from empty,
            // which is what keeps this a relaxation: a `::set` dominating the
            // objective still proves the read, exactly as
            // `check_reads(&o.done, …, &a.available, …)` did before.
            let mut done_assigned = a.available.clone();
            apply_condition(&o.done, cx, &mut done_assigned, &a.stale, diags, reads);
            // dsl 0.23.0 §2 / 0.24.0 §2.1: `by=` / `until=` are read like
            // `done=` — slot-local narrowing only.
            for deadline in o.by.iter().chain(&o.until) {
                let mut deadline_assigned = a.available.clone();
                apply_condition(deadline, cx, &mut deadline_assigned, &a.stale, diags, reads);
            }
            if let Some(cond) = &o.visible_when {
                apply_condition(cond, cx, &mut a.available, &a.stale, diags, reads);
            }
        }
        self.nodes(&o.body, &mut arm);
        // dsl 0.16.0 §2: an objective `reward.when` is a slot-LOCAL guard —
        // same intra-expression narrowing `done=`/`when=` get, discarded so
        // it can never leak into the surviving set (a reward may or may not
        // fire, like an `<on>` arm). Runs after the body to keep the walk
        // order byte-identical to `lute_syntax::walk::objective`; a body no
        // route leaves is read from the objective's entry.
        let Some(after) = arm.as_ref().or(flow) else {
            return;
        };
        for r in &o.rewards {
            if let Some(cond) = &r.when {
                let mut fork = after.available.clone();
                apply_condition(
                    cond,
                    cx,
                    &mut fork,
                    &after.stale,
                    &mut self.diags,
                    &mut self.reads,
                );
            }
        }
    }
}

/// Definite-assignment for a `<choice label>`'s `{{…}}` interpolations (dsl
/// §7.6, §9.4). Choice labels are String attrs (not in the AST like content-line
/// interps), so they are recovered via the shared [`crate::check::scan_label_interps`]
/// scan and read exactly like a content line's ([`check_interp_reads`]).
/// Undeclared paths are the cel-layer resolver's job, so `check_read` no-ops
/// on them here.
fn check_label_reads(
    label: &str,
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    span: Span,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    let interps = crate::check::scan_label_interps(label, span);
    check_interp_reads(&interps, cx, assigned, stale, diags, reads);
}

impl Walk<'_, '_> {
    /// A `<match>`: the `on=` subject is checked for value-reads (it dominates
    /// every arm) but its position is NOT treated as a proving guard — a
    /// subject `has(p)`/`isSet(p)` must never add `p` to the block-surviving
    /// set or the arm bases (that would leak an unproven path past a
    /// non-exhaustive fall-through and survive `intersect_all` on exhaustive
    /// matches). Each `<when>`/`<otherwise>` still forks; join = intersection
    /// of the arms only when an `<otherwise>` makes the match exhaustive, else
    /// with the pre-block set too.
    ///
    /// dsl 0.23.1 (ashen N3): an arm NARROWS a plain state-path subject.
    /// Inside `<when is="x">` (no `unset` alternative) the subject equals a
    /// named value, so it is set; once an arm has taken every unset value
    /// (`is="unset"` with no narrowing `test`), every later arm and the
    /// `<otherwise>` see it set. The proof is arm-local (`available` only,
    /// never `writes`). dsl 0.24.0: a `@def` subject whose body is one state
    /// path narrows that path.
    fn match_arms(&mut self, m: &Match, flow: &mut Option<Flow>) {
        let cx = self.cx;
        // Subject is a value-read check only; subject-position guards do NOT
        // prove.
        if let Some(f) = flow.as_ref() {
            check_reads(
                &m.subject,
                cx,
                &f.available,
                &f.stale,
                &mut self.diags,
                &mut self.reads,
            );
        }

        let (resolved, mut info) = resolve_subject(m, cx);
        // dsl 0.28.0 (T3-61): a subject set on this path (a branch's pick
        // record after it) needs no `unset` arm to make the match exhaustive.
        if let (Some(p), Some(f)) = (resolved.as_deref(), flow.as_ref()) {
            if proven(p, &f.available, &[], cx.schema) {
                info.maybe_unset = false;
            }
        }
        let exhaustive =
            crate::match_check::is_exhaustive_resolved(m, resolved.as_deref(), &info, cx.schema);
        let subject = resolved.filter(|p| is_declared(p, cx.schema) && !is_choicelog(p));
        let mut unset_taken = false;
        let mut arm_finals: Vec<Option<Flow>> = Vec::new();
        for arm in &m.arms {
            let mut branch = flow.clone();
            match arm {
                Arm::When { is, test, body, .. } => {
                    if let Some(b) = branch.as_mut() {
                        if let Some(p) = &subject {
                            if unset_taken
                                || crate::match_check::is_pattern_proves_set(is.as_ref(), Some(p))
                            {
                                b.available.insert(p.clone());
                            }
                        }
                        apply_condition(
                            test,
                            cx,
                            &mut b.available,
                            &b.stale,
                            &mut self.diags,
                            &mut self.reads,
                        );
                    }
                    self.nodes(body, &mut branch);
                    unset_taken |= subject.as_deref().is_some_and(|p| {
                        crate::match_check::arm_takes_unset(
                            is.as_ref(),
                            &test.raw,
                            Some(p),
                            cx.schema,
                        )
                    });
                }
                Arm::Otherwise { body, .. } => {
                    if let (Some(b), Some(p), true) = (branch.as_mut(), &subject, unset_taken) {
                        b.available.insert(p.clone());
                    }
                    self.nodes(body, &mut branch);
                }
            }
            arm_finals.push(branch);
        }
        // Fold the arms' assignments into the surviving set iff the match is
        // exhaustive (a covered finite/nullable domain, or an `<otherwise>`):
        // every path then flows through exactly one arm, so the intersection
        // of arm-final sets is provably assigned afterward. A non-exhaustive
        // match may match nothing, so its pre-block set is met too (dsl
        // §9.4/§11.2).
        if !exhaustive || arm_finals.is_empty() {
            arm_finals.push(flow.take());
        }
        *flow = join_flows(arm_finals);
    }
}

/// A `<timeline>`: tracks nominally run in parallel; treat clip `::set`s and
/// plugin calls' bridge results as writes and duration/set reads as reads,
/// folded in stream order (conservative for "was it ever set").
fn walk_timeline(
    tl: &Timeline,
    cx: &Scope<'_>,
    flow: &mut Flow,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    if let Some(dur) = &tl.duration {
        check_reads(dur, cx, &flow.available, &flow.stale, diags, reads);
    }
    for track in &tl.tracks {
        for clip in &track.clips {
            match &clip.node {
                ClipNode::Set(set) => walk_set(set, cx, flow, diags, reads),
                ClipNode::Directive(d) if d.tag == "use" => {
                    check_use_arg_reads(d, cx, &flow.available, &flow.stale, diags, reads);
                }
                ClipNode::Directive(d) => {
                    // 0.51.0 §5.2: a clip's `text` attribute reads as a call's.
                    for (attr, text) in cx
                        .snapshot
                        .into_iter()
                        .flat_map(|s| crate::directives::text_values(d, s))
                    {
                        check_label_reads(
                            text,
                            cx,
                            &flow.available,
                            &flow.stale,
                            attr.value_span,
                            diags,
                            reads,
                        );
                    }
                    apply_bridge_writes(d, cx, d.when.is_some(), flow);
                }
            }
        }
    }
}

/// Evaluate a condition/guard slot: value reads are checked, then guard paths
/// (`has(p)`) are added to the (arm-local) assigned set. Guard paths are added
/// AFTER checking reads so a guard never masks a value read of the same slot;
/// a guard only proves the path for the guarded body. A read its own
/// short-circuit protects ([`crate::cel_paths::PathUse::local`]) is proven
/// there.
fn apply_condition(
    slot: &CelSlot,
    cx: &Scope<'_>,
    assigned: &mut Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    for u in slot_uses(slot, cx) {
        match u.role {
            PathRole::Read => check_read(&u, cx, assigned, stale, diags, reads),
            PathRole::Guard => {
                // A guard on an undeclared path is a read-site concern (T4.3).
                if is_declared(&u.path, cx.schema) && !is_choicelog(&u.path) {
                    assigned.insert(u.path);
                }
            }
            // A non-dominating presence test (under `||`/`!`/`?:`) proves
            // nothing for the body; its short-circuit reads carry it locally.
            PathRole::WeakGuard => {}
        }
    }
}

/// Check every value read in `slot` (guards are ignored — they tolerate unset).
fn check_reads(
    slot: &CelSlot,
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    for u in slot_uses(slot, cx) {
        if u.role == PathRole::Read {
            check_read(&u, cx, assigned, stale, diags, reads);
        }
    }
}

/// Classify one value read; emit `E-MAYBE-UNSET` for an unproven read. ALSO
/// records the read into `reads` (path + span) in the SAME branch — i.e.
/// exactly when a read falls back to entry state, is undefaulted, and would
/// earn `E-MAYBE-UNSET`. This is the read set connectivity T11's
/// `crate::envelope::check_envelope` reclassifies against a node's
/// PROJECT-WIDE `Env` (dsl §4.3) instead of re-deriving its own walk: a
/// path locally proven (write/guard, the `proven` check below) is THIS
/// pass's own concern, never the envelope's (soundness invariant, dsl §7 —
/// a path locally `::set` before the read stays defassign's problem). A
/// schema-defaulted path (`has_default`) is excluded from `reads` for the
/// same reason it never earns `E-MAYBE-UNSET`: `D ⊆ Guaranteed(X)` at
/// EVERY node (dsl §4.3 spec lines 442-457), so a defaulted read would
/// classify clean regardless — omitting it here changes no downstream
/// diagnostic, only avoids a redundant lookup.
fn check_read(
    u: &Use,
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    let path = u.path.as_str();
    // `run.choiceLog.*` reads are T4.3's territory; an undeclared (non-reserved)
    // path is ALSO T4.3's territory (`E-UNDECLARED`) -- but a reserved
    // `quest.<id>.*` read is always declared (dsl 0.2.0 §5.2, mirrors
    // `is_declared` below), so it falls through to `has_default`, which
    // treats every reserved quest shape as definite.
    // T3-1: a path whose own declaration was reported is judged no further
    // (it may lack the default the reported row meant to give it).
    if is_choicelog(path) || cx.schema.is_faulty(path) {
        return;
    }
    if !is_declared(path, cx.schema) {
        undeclared_through_def(u, cx.schema, diags);
        return;
    }
    if has_default(path, cx.schema) || proven(path, assigned, &u.local, cx.schema) {
        if stale.contains(path) {
            stale_read(u, diags);
        }
        return;
    }
    // One report per path and place: a guarded `::use`'s guard rides every
    // write it splices into the host (dsl 0.26.0 §4), so the same read is
    // walked once per write.
    if reads.iter().any(|(p, s)| {
        p == path && s.byte_start == u.span.byte_start && s.byte_end == u.span.byte_end
    }) {
        return;
    }
    let through = u
        .via
        .as_deref()
        .map(|def| format!(", read through {def}"))
        .unwrap_or_default();
    reads.push((path.to_string(), u.span));
    diags.push(diag(
        "E-MAYBE-UNSET",
        format!(
            "state path `{path}` may be read before it is set{through} \
             (no default, no dominating `::set`, no guard) (dsl §9.4)"
        ),
        u.span,
    ));
}

/// plugin §9, result-read-before-produced: `u` reads a result path a
/// `wait="false"` bridge call has not produced, so what it sees is stale.
/// Warned once per place; never part of the `E-MAYBE-UNSET` read set.
fn stale_read(u: &Use, diags: &mut Vec<Diagnostic>) {
    const CODE: &str = "W-BRIDGE-STALE-READ";
    let through = u
        .via
        .as_deref()
        .map(|def| format!(", read through {def}"))
        .unwrap_or_default();
    let message = format!(
        "state path `{}` is read before its bridge result is produced{through}: the \
         `wait=\"false\"` call does not block, so this reads the default or the earlier value, \
         not the call's outcome — drop `wait=\"false\"` to branch on the result (plugin §9)",
        u.path
    );
    if diags
        .iter()
        .any(|d| d.code == CODE && d.span == u.span && d.message == message)
    {
        return;
    }
    diags.push(Diagnostic {
        severity: Severity::Warning,
        ..diag(CODE, message, u.span)
    });
}

/// dsl 0.28.0 §1 (T1-17): a def body is checked where it is expanded, like
/// the site's own text — a path it reads that no declaration covers is
/// `E-UNDECLARED` at the use, naming the def. The site's own reads are the
/// cel-layer resolver's; a family read by index (`user.bond[…]`) and
/// `occasion.*` (typed per beat) are judged there too. One report per def,
/// path and place.
fn undeclared_through_def(u: &Use, schema: &crate::StateView, diags: &mut Vec<Diagnostic>) {
    let Some(def) = u.via.as_deref() else {
        return;
    };
    let path = u.path.as_str();
    let family = format!("{path}.");
    if path.split('.').next() == Some("occasion") || schema.keys().any(|k| k.starts_with(&family)) {
        return;
    }
    let hint = crate::cel_paths::nearest_declared_path(path, schema, 2)
        .map(|s| format!(" — did you mean `{s}`?"))
        .unwrap_or_default();
    let message = format!(
        "{def} reads state path `{path}`, which is not declared in `state:`{hint} (dsl §9.4)"
    );
    if diags
        .iter()
        .any(|d| d.span == u.span && d.message == message)
    {
        return;
    }
    diags.push(diag("E-UNDECLARED", message, u.span));
}

/// One state-path use at a use site: its role, the paths its enclosing
/// short-circuits prove there, where a diagnostic about it anchors, and how
/// a message names the `@def` it was read through (`None` for the site's own
/// text): the def whose own body reads it, and the def the site used to
/// reach it ([`crate::cel_expand::def_chain_label`]).
struct Use {
    path: String,
    role: PathRole,
    local: Vec<String>,
    span: Span,
    via: Option<String>,
}

impl Use {
    /// A bare read of `path` (a `{{path}}`, a compound `::set` target).
    fn plain(path: String, span: Span) -> Self {
        Self {
            path,
            role: PathRole::Read,
            local: Vec::new(),
            span,
            via: None,
        }
    }
}

/// A slot's path uses, `@def`s expanded ([`uses_of`]).
fn slot_uses(slot: &CelSlot, cx: &Scope<'_>) -> Vec<Use> {
    uses_of(&slot.raw, slot.span, cx)
}

/// The path uses of `raw` — a CEL slot's text or a `{{@def}}` referent —
/// with every `@def` expanded (dsl 0.24.0: a def is a macro, so its body's
/// reads are reads at the use site), all anchored at `span`. A read the
/// site's own text does not make is attributed to the first top-level `@def`
/// whose expansion makes it. A slot whose defs cannot be expanded (a cycle, a
/// bodiless component param) is read as written; that failure is another
/// pass's diagnostic.
///
/// Each distinct expanded fragment is parsed at most once per scope. The cache
/// is structure-only: source spans still come from the enclosing slot because
/// successful CEL ASTs do not retain source positions.
fn uses_of(raw: &str, span: Span, cx: &Scope<'_>) -> Vec<Use> {
    let refs: Vec<lute_cel::RefUse> = lute_cel::scan_refs(raw)
        .into_iter()
        .filter(|r| !r.is_dollar)
        .collect();
    let expanded = if refs.is_empty() {
        None
    } else {
        expand_cel(raw, &cx.defs, Some("$"), &mut Vec::new()).ok()
    };
    let Some(expanded) = expanded else {
        return parse_uses_cached(raw, cx)
            .into_iter()
            .map(|u| Use {
                path: u.path,
                role: u.role,
                local: u.local,
                span,
                via: None,
            })
            .collect();
    };
    let own: Vec<String> = parse_uses_cached(raw, cx)
        .into_iter()
        .map(|u| u.path)
        .collect();
    // Top-level refs only: a ref nested in another's `(args)` expands with it.
    let calls: Vec<(usize, usize)> = refs
        .iter()
        .filter_map(|r| r.call.as_ref())
        .map(|c| (c.span.byte_start, c.span.byte_end))
        .collect();
    let top: Vec<(&str, Vec<String>)> = refs
        .iter()
        .filter(|r| {
            !calls
                .iter()
                .any(|&(s, e)| s <= r.span.byte_start && r.span.byte_end <= e)
        })
        .map(|r| {
            let end = r.call.as_ref().map_or(r.span.byte_end, |c| c.span.byte_end);
            let paths = expand_cel(
                &raw[r.span.byte_start..end],
                &cx.defs,
                Some("$"),
                &mut Vec::new(),
            )
            .map(|text| {
                parse_uses_cached(&text, cx)
                    .into_iter()
                    .map(|u| u.path)
                    .collect()
            })
            .unwrap_or_default();
            (r.name.as_str(), paths)
        })
        .collect();
    parse_uses_cached(&expanded, cx)
        .into_iter()
        .map(|u| {
            let via = (u.role == PathRole::Read && !own.contains(&u.path))
                .then(|| {
                    top.iter()
                        .find(|(_, paths)| paths.contains(&u.path))
                        .map(|(name, _)| {
                            let reads = |body: &str| {
                                parse_uses_cached(body, cx)
                                    .iter()
                                    .any(|own| own.path == u.path)
                            };
                            let chain = crate::cel_expand::def_chain_where(name, &cx.defs, &reads)
                                .unwrap_or_else(|| vec![(*name).to_string()]);
                            crate::cel_expand::def_chain_label(&chain)
                        })
                })
                .flatten();
            Use {
                path: u.path,
                role: u.role,
                local: u.local,
                span,
                via,
            }
        })
        .collect()
}

/// The path uses of CEL text, or none when it does not parse (malformed CEL
/// is already reported in Phase 3).
fn parse_uses_cached(text: &str, cx: &Scope<'_>) -> Vec<crate::cel_paths::PathUse> {
    if let Some(cached) = cx.parse_cache.borrow().get(text) {
        return cached.clone();
    }
    let parsed = parse_uses_uncached(text, cx.schema);
    cx.parse_cache
        .borrow_mut()
        .insert(text.to_owned(), parsed.clone());
    parsed
}

fn parse_uses_uncached(text: &str, schema: &crate::StateView) -> Vec<crate::cel_paths::PathUse> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut arena = CelArena::default();
    match lute_cel::parse_slot(&mut arena, text, 0) {
        Ok(handle) => arena
            .get(handle)
            .map(|root| collect_path_uses_in(&root.expr, &|p| schema.is_family(p)))
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// A path is proven when some assigned entry — or some path its own
/// short-circuit proves (`local`) — is it or an ancestor of it (`run.x` proves
/// `run.x` and `run.x.hp`; a write to `run.x.a` does NOT prove the parent
/// `run.x`). dsl 0.24.0: `prev.run.*` is one snapshot, copied at run end from
/// every `run.*` value, and a `run.*` path with a `default` always holds a
/// value then — so once ANY `prev.run.*` path is proven present, a run has
/// ended and every `prev.run.<q>` whose `run.<q>` is defaulted is present.
fn proven(path: &str, assigned: &Assigned, local: &[String], schema: &crate::StateView) -> bool {
    let covers = |a: &String| {
        path.strip_prefix(a.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    if assigned.iter().any(covers) || local.iter().any(covers) {
        return true;
    }
    let Some(run_path) = path.strip_prefix("prev.") else {
        return false;
    };
    let snapshot_taken = assigned
        .iter()
        .chain(local)
        .any(|a| a.starts_with("prev.run."));
    snapshot_taken && run_path.starts_with("run.") && has_default(run_path, schema)
}

/// Whether evaluating `expr` from entry state may read an unset path: a
/// declared, undefaulted read its own short-circuits do not prove (a
/// `<match subject="@def">` domain's `unset` case, dsl 0.24.0).
pub(crate) fn may_read_unset(expr: &cel_parser::ast::Expr, schema: &crate::StateView) -> bool {
    collect_path_uses_in(expr, &|p| schema.is_family(p))
        .iter()
        .any(|u| {
            u.role == PathRole::Read
                && !is_choicelog(&u.path)
                && is_declared(&u.path, schema)
                && !has_default(&u.path, schema)
                && !proven(&u.path, &Assigned::new(), &u.local, schema)
        })
}

/// A path is declared when it exactly matches a `state:` key or is a
/// descendant field of one (`run.player` declared => `run.player.hp` reads are
/// ok), OR is a RESERVED `quest.<id>.*` path (dsl 0.2.0 §5.2): those are
/// implicitly declared UNCONDITIONALLY, independent of whether THIS
/// document's own `<quest>` fold populated the schema (a foreign-quest read
/// is always legal, never `E-UNDECLARED`) — see `cel_resolve::is_declared`,
/// which applies the identical rule for T4.3's read-site check.
pub(crate) fn is_declared(path: &str, schema: &crate::StateView) -> bool {
    is_reserved_quest_path(path) || is_reserved_entry_read(path) || schema.covers(path)
}

/// True when the schema decl that `path` resolves to (exact or nearest ancestor)
/// carries a `default` — the engine seeds it at scene entry (dsl §9.3) — OR
/// `path` is one of the two reserved quest shapes whose read is DEFINITE by
/// construction even when this document never locally folds a `<quest>` for
/// that id (a foreign-quest read must mirror the same synthetic decl the
/// owning document's own fold would produce):
///
/// * `quest.<id>.objectives.<oid>.done` (dsl 0.2.0 §5.2/§6.4) — `check_quest`
///   always seeds it with `default: false` (`match_check::check_quest`).
/// * `quest.<id>.activatedAt` (dsl 0.8.0 §5) — `Type::NarrativeTime` is
///   OPAQUE: no literal inhabits it, so it can carry no `default:`, AND the
///   only guard forms `check_read` accepts (`isSet(p)`/`has(p)`) are
///   themselves `E-TEMPORAL-ARG` on a narrative-time operand
///   ([`crate::temporal`], dsl 0.3.0 §6). A maybe-unset verdict here would
///   therefore be UNDISCHARGEABLE — every read of the anchor would error with
///   no author remedy — so the engine-populated anchor is treated as definite
///   and the `unset` case is left to the runtime, exactly as `validAt`'s own
///   semantics require. This is the one place `activatedAt` deliberately
///   diverges from `quest.<id>.state`.
/// * `quest.<id>.state` (0.21.1 T1-1) — an ALWAYS-ASSIGNED lifecycle enum,
///   `unset | active | complete | failed`: the engine writes `unset` for every
///   quest before activation, so a read is definite and `'unset'` is a value
///   (`crate::cel_paths::is_reserved_quest_state`). This used to be
///   `E-MAYBE-UNSET` on every read, with a message about `::set`.
/// * `quest.<id>.failedBy` / `quest.<id>.objectives.<oid>.failed` (dsl
///   0.24.0 §2) — engine-derived and always assigned: `failedBy` holds
///   `unset` until the quest fails, `failed` is `false` until the objective
///   fails.
///
/// `entry.<id>.read` (dsl 0.19.0 §5) always defaults to
/// `false` — the decl `crate::lore::entry_read_decl` folds for a local entry
/// — so a foreign entry's flag is definite too.
fn has_default(path: &str, schema: &crate::StateView) -> bool {
    is_reserved_quest_objective_done(path)
        || is_reserved_quest_activated_at(path)
        || is_reserved_quest_state(path)
        || crate::cel_paths::is_reserved_quest_failed_by(path)
        || crate::cel_paths::is_reserved_quest_objective_failed(path)
        || is_reserved_entry_read(path)
        // dsl 0.26.0 §5: bound whenever a kind beat runs.
        || path == lute_manifest::semantics::beats::OCCASION_TARGET
        // dsl 0.27.0 §3: bound by the raise its beat answers.
        || path.starts_with(&format!("{}.", lute_manifest::semantics::occasion_bind::OCCASION_PAYLOAD))
        || schema
            .lineage(path)
            .iter()
            .any(|(_, decl)| decl.default.is_some())
}

fn is_choicelog(path: &str) -> bool {
    path == "run.choiceLog" || path.starts_with("run.choiceLog.")
}

/// Intersection of every arm's assigned-after set (a path survives only if
/// assigned on every arm). Never called with an empty vec.
fn intersect_all(mut sets: Vec<Assigned>) -> Assigned {
    let mut acc = sets.pop().unwrap_or_default();
    for s in sets {
        acc.retain(|p| s.contains(p));
    }
    acc
}

/// Intersection of every arm's `Flow` — BOTH must-lattices fold under the
/// IDENTICAL join rule (`intersect_all`), so `writes` only ever grows via a
/// path `::set`/persisted on EVERY arm, exactly mirroring how `available`
/// folds; the may-set `stale` takes the union. Never called with an empty vec.
fn intersect_flows(flows: Vec<Flow>) -> Flow {
    let mut stale = Assigned::new();
    let (available, writes): (Vec<Assigned>, Vec<Assigned>) = flows
        .into_iter()
        .map(|f| {
            stale.extend(f.stale);
            (f.available, f.writes)
        })
        .unzip();
    Flow {
        available: intersect_all(available),
        writes: intersect_all(writes),
        stale,
    }
}

/// Build a `Layer::Logic` error diagnostic (def-assignment is a §9 logic check).
fn diag(code: &str, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use lute_cel::fill_document;
    use lute_syntax::parse;

    /// Build `(nodes, schema)` from a `.lute` snippet: parse the DSL, fill every
    /// CEL slot's AST, and lift the inline `state:` schema from frontmatter.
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
    /// A `StateSchema` declaring exactly `path`, typed and WITHOUT a default —
    /// the shape `E-MAYBE-UNSET` exists for.
    fn schema_with_undefaulted(path: &str) -> crate::StateView {
        let src = format!(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  \
             {path}: {{ type: string }}\n---\n## Shot 1.\n"
        );
        fixture(&src).1
    }

    /// A condition [`CelSlot`] over `raw`. `slot_uses` re-parses from `raw`, so
    /// the slot needs nothing but its text and its span.
    fn condition_slot(raw: &str) -> CelSlot {
        CelSlot::raw(
            lute_syntax::ast::CelKind::Condition,
            raw.to_string(),
            lute_core_span::Span {
                byte_start: 0,
                byte_end: raw.len(),
                line: 1,
                column: 1,
                utf16_range: (0, 0),
            },
        )
    }

    /// 0.10.0 §12.2: intra-expression `&&` narrowing runs in EVERY CEL slot.
    /// A quest-entry predicate has no guarded body to prove into — that is why
    /// `check_reads` was chosen over `apply_condition` — but a guard to the LEFT
    /// of `&&` in the SAME expression dominates the read to its right, and that
    /// is a property of the expression, not of the slot.
    #[test]
    fn quest_guard_narrows_within_the_expression() {
        let schema = schema_with_undefaulted("run.ending");
        let slot = condition_slot("isSet(run.ending) && run.ending == 'a'");
        let diags = check_quest_guard_defassign(&slot, &Scope::bare(&schema));
        assert!(
            diags.is_empty(),
            "`isSet(p) && …` is ok in every slot as of §12.2; got {:?}",
            diags.iter().map(|d| &d.code).collect::<Vec<_>>()
        );
    }

    /// 0.21.1 T1-1: `quest.<id>.state` is always assigned (`unset` until the
    /// quest activates), so reading it — even comparing it to `'unset'` — is
    /// never `E-MAYBE-UNSET`. It used to be, on every read, local or foreign.
    #[test]
    fn quest_state_read_is_definite() {
        let schema = crate::StateView::default();
        for raw in [
            "quest.q.state == 'active'",
            "quest.q.state == 'unset'",
            "quest.q.state != 'complete' && quest.q.state != 'failed'",
        ] {
            let diags = check_quest_guard_defassign(&condition_slot(raw), &Scope::bare(&schema));
            assert!(
                diags.iter().all(|d| d.code != "E-MAYBE-UNSET"),
                "{raw}: {diags:?}"
            );
        }
    }

    /// The quest-state exemption is scoped to `quest.<id>.state`. An ordinary
    /// undefaulted path keeps the definite-assignment error and message.
    #[test]
    fn ordinary_path_keeps_the_definite_assignment_message() {
        let schema = schema_with_undefaulted("run.ending");
        let slot = condition_slot("run.ending == 'a'");
        let diags = check_quest_guard_defassign(&slot, &Scope::bare(&schema));
        let d = diags
            .iter()
            .find(|d| d.code == "E-MAYBE-UNSET")
            .expect("one");
        assert!(
            d.message.contains("no dominating `::set`"),
            "got {}",
            d.message
        );
    }

    /// §12.2 relaxes; it does not blind. An UNGUARDED read in the same slot is
    /// still `E-MAYBE-UNSET`.
    #[test]
    fn quest_guard_still_reports_an_unguarded_read() {
        let schema = schema_with_undefaulted("run.ending");
        let slot = condition_slot("run.ending == 'a'");
        let diags = check_quest_guard_defassign(&slot, &Scope::bare(&schema));
        assert!(
            diags.iter().any(|d| d.code == "E-MAYBE-UNSET"),
            "an unguarded read is unchanged; got {diags:?}"
        );
    }

    /// A presence test under `||` proves nothing and must stay a `WeakGuard`:
    /// this is short-circuit narrowing, not "any isSet anywhere in the slot".
    #[test]
    fn quest_guard_does_not_narrow_under_or() {
        let schema = schema_with_undefaulted("run.ending");
        let slot = condition_slot("isSet(run.ending) || run.ending == 'a'");
        let diags = check_quest_guard_defassign(&slot, &Scope::bare(&schema));
        assert!(
            diags.iter().any(|d| d.code == "E-MAYBE-UNSET"),
            "`||` does not dominate its right operand; got {diags:?}"
        );
    }

    #[test]
    fn definite_assignment_returns_final_assigned_set() {
        // The end-of-document `Assigned` set is now returned alongside diags —
        // the envelope layer's `guaranteed()` (T8/§4.3) reuses this exact set.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.x: { type: int }\n---\n## Shot 1.\n::set{run.x = 1}\n";
        let (nodes, schema) = fixture(src);
        let (errs, assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(errs.is_empty(), "unexpected diagnostics: {errs:?}");
        assert!(assigned.contains("run.x"));
    }

    #[test]
    fn run_path_no_default_read_is_maybe_unset() {
        // `run.metHelpfully` declared without a default; read in a guarded arm's
        // body with no prior `::set` and no guard on THIS path.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.metHelpfully: { type: bool }\n  run.gate: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"run.gate\">\n<when test=\"run.gate\">\n::set{run.gate = run.metHelpfully}\n</when>\n</match>\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "expected E-MAYBE-UNSET, got {errs:?}"
        );
    }

    #[test]
    fn dominating_write_proves_path() {
        // `::set{run.x = 1}` dominates the later read `run.x` in the `<when>` test.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.x: { type: int }\n---\n## Shot 1.\n::set{run.x = 1}\n<match subject=\"run.x\">\n<when test=\"run.x > 0\">\n@narrator: hi\n</when>\n</match>\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            !errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "dominating write should prove the path, got {errs:?}"
        );
    }

    #[test]
    fn compound_assign_first_reads_old_value() {
        // `run.x += 1` reads the old value first; `run.x` has no default and no
        // prior write -> the old-value read is maybe-unset.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.x: { type: int }\n---\n## Shot 1.\n::set{run.x += 1}\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "compound += reads old value, expected E-MAYBE-UNSET, got {errs:?}"
        );
    }

    // ---- dsl 0.23.1 (ashen N3): a match arm narrows its own subject ---------

    /// The E-MAYBE-UNSET messages of `body` over a maybe-unset enum `run.mood`
    /// and number `run.rival`, in source order — `<match on>` subject reads
    /// excluded (`check.rs` settles those by exhaustiveness).
    fn narrowing_errs(body: &str) -> Vec<String> {
        let src = format!(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  \
             run.mood: {{ type: {{ enum: [calm, tense] }} }}\n  run.rival: {{ type: int }}\n---\n\
             ## Shot 1.\n{body}\n"
        );
        let (nodes, schema) = fixture(&src);
        let subjects: Vec<Span> = nodes
            .iter()
            .filter_map(|n| match n {
                Node::Match(m) => Some(m.subject.span),
                _ => None,
            })
            .collect();
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        errs.into_iter()
            .filter(|e| e.code == "E-MAYBE-UNSET" && !subjects.contains(&e.span))
            .map(|e| e.message)
            .collect()
    }

    #[test]
    fn is_arm_proves_its_subject_set() {
        let errs = narrowing_errs(
            "<match subject=\"run.mood\">\n<when is=\"calm|tense\">\n@narrator: Mood {{run.mood}}.\n</when>\n\
             <when is=\"unset\">\n@narrator: none.\n</when>\n</match>",
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn arms_after_an_unset_arm_see_the_subject_set() {
        let errs = narrowing_errs(
            "<match subject=\"run.rival\">\n<when is=\"unset\">\n@narrator: none.\n</when>\n\
             <when test=\"$ > 0\">\n@narrator: Rival {{run.rival}}.\n</when>\n\
             <otherwise>\n@narrator: Low {{run.rival}}.\n</otherwise>\n</match>",
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn narrowing_stops_where_unset_can_still_arrive() {
        // No unset arm: `<otherwise>` may see unset. An `is="unset"` arm
        // with a `test` does not take every unset value. After the match the
        // subject is as unknown as before.
        let errs = narrowing_errs(
            "<match subject=\"run.rival\">\n<when is=\"1..\">\n@narrator: {{run.rival}}.\n</when>\n\
             <otherwise>\n@narrator: Maybe {{run.rival}}.\n</otherwise>\n</match>\n\
             <match subject=\"run.mood\">\n<when is=\"unset\" test=\"1 > 0\">\n@narrator: a.\n</when>\n\
             <otherwise>\n@narrator: {{run.mood}}.\n</otherwise>\n</match>\n\
             @narrator: After {{run.mood}}.",
        );
        assert_eq!(errs.len(), 3, "{errs:?}");
        assert!(errs[0].contains("`run.rival`"), "{errs:?}");
        assert!(
            errs[1].contains("`run.mood`") && errs[2].contains("`run.mood`"),
            "{errs:?}"
        );
    }

    // ---- Finding 1: subject-guard leak (dsl §9.4) ---------------------------

    #[test]
    fn g1_subject_isset_guard_nonexhaustive_leaks() {
        // `<match subject="isSet(run.x)">` is a SUBJECT guard; a non-exhaustive match
        // may fall through, so the subject guard must NOT prove `run.x` past the
        // block. A later read of `run.x` is therefore maybe-unset.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.x: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n<match subject=\"isSet(run.x)\">\n<when test=\"true\">\n@narrator: hi\n</when>\n</match>\n::set{run.out = run.x}\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "subject isSet-guard must not prove run.x past a non-exhaustive match, got {errs:?}"
        );
    }

    #[test]
    fn g2_subject_has_guard_exhaustive_leaks() {
        // `<match subject="has(run.x)">` with an `<otherwise>` is exhaustive, but no
        // arm writes `run.x`; the subject guard must NOT survive `intersect_all`.
        // A later read of `run.x` is maybe-unset.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.x: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n<match subject=\"has(run.x)\">\n<when test=\"true\">\n@narrator: a\n</when>\n<otherwise>\n@narrator: b\n</otherwise>\n</match>\n::set{run.out = run.x}\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "subject has-guard must not survive intersect_all, got {errs:?}"
        );
    }

    // ---- Finding 2: scene.* read-before-write (dsl §9.4) --------------------

    #[test]
    fn j2_scene_read_before_write_is_maybe_unset() {
        // A non-defaulted `scene.s` read before any write follows ordinary
        // path-sensitive analysis (§9.4) -> maybe-unset.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.s: { type: int }\n  scene.out: { type: int }\n---\n## Shot 1.\n::set{scene.out = scene.s}\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "non-defaulted scene.s read before write should flag, got {errs:?}"
        );
    }

    #[test]
    fn j1_defaulted_scene_read_is_ok() {
        // A schema-defaulted `scene.d` read is seeded at scene entry -> no error.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.d: { type: int, default: 0 }\n  scene.out: { type: int }\n---\n## Shot 1.\n::set{scene.out = scene.d}\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            !errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "defaulted scene.d read should be safe, got {errs:?}"
        );
    }

    #[test]
    fn scene_write_then_read_is_ok() {
        // A dominating `::set{scene.s = 1}` proves the later read -> no error.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.s: { type: int }\n  scene.out: { type: int }\n---\n## Shot 1.\n::set{scene.s = 1}\n::set{scene.out = scene.s}\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            !errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "dominating scene write should prove the path, got {errs:?}"
        );
    }

    // ---- RevT8 P1 Fix 1: guard-proof vs. write (connectivity T8 review) ----

    #[test]
    fn g3_exhaustive_arm_guard_proves_read_but_never_enters_write_set() {
        // Two arms of an exhaustive match guard on `isSet(run.x)` (an
        // arm-level, dominating guard — NOT a subject guard) and neither
        // WRITES `run.x`; the `<otherwise>` writes it. `<otherwise>` makes the
        // match exhaustive (a guarded `is=` arm covers nothing it cannot
        // decide — 0.21.1 T1-12), so every path is either guard-proven or
        // written: a read after the match is satisfied (diagnostic behavior
        // unchanged). But the guard-proofs must NOT survive into the returned
        // WRITE-ONLY set — that write-only set is the envelope's `G`
        // (`crate::envelope::guaranteed`), which must never claim a path is
        // guaranteed WRITTEN when two of three arms never wrote it (RevT8 P1).
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.flag: { type: bool, default: false }\n  run.x: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n<match subject=\"run.flag\">\n<when is=\"true\" test=\"isSet(run.x)\">\n@narrator: a\n</when>\n<when is=\"false\" test=\"isSet(run.x)\">\n@narrator: b\n</when>\n<otherwise>\n::set{run.x = 1}\n</otherwise>\n</match>\n::set{run.out = run.x}\n";
        let (nodes, schema) = fixture(src);
        let (errs, assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            !errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "exhaustive arm-level isSet guard should still prove the later read, got {errs:?}"
        );
        assert!(
            !assigned.contains("run.x"),
            "a guard-proof with no write must not enter the guaranteed WRITE set, got {assigned:?}"
        );
    }

    // ---- RevT8 P1 Fix 2: `<choice into>` record sugar is an arm-flow write --

    #[test]
    fn record_sugar_write_satisfies_a_later_read() {
        // `<choice into="run.x">` (dsl 0.6.0 §2) is sugar for an appended
        // `::set{run.x = …}` on selection. A sole/unconditional choice always
        // runs, so its record write must satisfy a read AFTER the branch
        // exactly like an ordinary `::set` would — and land in the returned
        // guaranteed WRITE set. `into=` alone drives the record now.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.x: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n<branch id=\"b\">\n<choice id=\"c1\" text=\"L1\" into=\"run.x\" value=\"1\">\n@narrator: pick\n</choice>\n</branch>\n::set{run.out = run.x}\n";
        let (nodes, schema) = fixture(src);
        let (errs, assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            !errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "unconditional record should satisfy the later read (no false positive), got {errs:?}"
        );
        assert!(
            assigned.contains("run.x"),
            "record target should join the guaranteed WRITE set, got {assigned:?}"
        );
    }

    #[test]
    fn record_sugar_satisfies_a_read_inside_its_own_body() {
        // 0.49.0 §5.1 (#158): the record write is the arm's first node, ahead
        // of the body (the engine writes it on selection, before the arm
        // runs), so a read of the same path INSIDE that body is assigned.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.x: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n<branch id=\"b\">\n<choice id=\"c1\" text=\"L1\" into=\"run.x\" value=\"1\">\n::set{run.out = run.x}\n</choice>\n</branch>\n";
        let (nodes, schema) = fixture(src);
        let (errs, _assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(
            !errs.iter().any(|e| e.code == "E-MAYBE-UNSET"),
            "a read inside the recording choice's own body is assigned, got {errs:?}"
        );
    }

    #[test]
    fn exhaustive_record_on_every_branch_arm_enters_guaranteed_writes() {
        // Every `<branch>` arm records `run.x` (one guarded, one unconditional
        // so the branch is exhaustive) -> `run.x` must join the returned
        // guaranteed WRITE set, exactly like an exhaustive `::set`.
        let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  run.flag: { type: bool, default: false }\n  run.x: { type: int }\n---\n## Shot 1.\n<branch id=\"b\">\n<choice id=\"c1\" text=\"L1\" when=\"run.flag\" into=\"run.x\" value=\"1\">\n@narrator: a\n</choice>\n<choice id=\"c2\" text=\"L2\" into=\"run.x\" value=\"2\">\n@narrator: b\n</choice>\n</branch>\n";
        let (nodes, schema) = fixture(src);
        let (errs, assigned, _reads) =
            check_definite_assignment(&nodes, &Scope::bare(&schema), None);
        assert!(errs.is_empty(), "unexpected diagnostics: {errs:?}");
        assert!(
            assigned.contains("run.x"),
            "an exhaustive per-arm record should join the guaranteed WRITE set, got {assigned:?}"
        );
    }
}
