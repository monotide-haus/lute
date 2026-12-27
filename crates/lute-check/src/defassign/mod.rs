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

mod handlers;
mod hints;
mod jumps;
mod matches;
mod menus;
mod presence;
mod reads;
mod uses;
mod writes;

pub use matches::exhaustive_match_subject_spans;
pub(crate) use presence::{is_declared, is_present, may_read_unset};

use hints::{hint_choice_records, hint_other_scenes};
use reads::{apply_condition, check_interp_reads, check_label_reads, check_use_arg_reads};
use writes::{apply_bridge_writes, walk_set, walk_timeline};

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::types::Type;
use lute_syntax::ast::{CelSlot, Node};

use crate::cel_expand::DefTable;
use crate::cel_paths::PathRole;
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
/// read-collection walk — see [`check_read`](reads::check_read)'s doc comment for why a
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
    (diags, left.map_or_default(|f| f.writes), reads)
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

/// Definite-assignment for a quest's `start`/`fail` CEL guard (dsl 0.2.0 §6.3,
/// §9.4). These are evaluated at QUEST
/// ENTRY — nothing dominates them (they are the first thing the engine
/// evaluates), so the assigned set starts EMPTY, exactly like a fresh
/// [`check_definite_assignment`] call.
///
/// dsl 0.10.0 §12.2: intra-expression narrowing DOES run here. Before 0.10.0
/// this reused [`check_reads`](reads::check_reads), on the argument that `has(p)` in a quest-entry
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
    use lute_cel::CelArena;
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
        let nodes = doc.sections.into_iter().next().map_or_default(|s| s.body);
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
