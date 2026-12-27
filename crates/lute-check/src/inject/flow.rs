//! `::jump` / `::label` / `<hub>` routing of the stage state, and its loop-head iteration.

use std::collections::{BTreeMap, BTreeSet};

use lute_core_span::Diagnostic;
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_syntax::ast::{Choice, Directive, Hub, Node};

use super::reducer::attr_str;
use crate::inject::{Departure, SpriteState, StageState};

/// The top-level sections a stage walk's loop regions run on through (dsl
/// 0.53.0 §9.2): the walked document's, or inside a `::use` body the
/// component's own — the speaker-bound copies the fold walks when the use
/// binds speakers ([`StageFlow::component_sections`]).
#[derive(Clone, Debug)]
pub(crate) enum Sections<'a> {
    Doc(&'a [lute_syntax::ast::Section]),
    Bound(std::rc::Rc<[lute_syntax::ast::Section]>),
}

impl std::ops::Deref for Sections<'_> {
    type Target = [lute_syntax::ast::Section];

    fn deref(&self) -> &Self::Target {
        match self {
            Sections::Doc(sections) => sections,
            Sections::Bound(sections) => sections,
        }
    }
}

/// The stage-state routing of `::jump`s and `::label`s for one walk (dsl
/// 0.51.0 §3.4), shared by `check()`'s injection fold and `lute compile`'s
/// stage walk, so both bind the same state at every label and loop head:
///
/// - [`StageFlow::jump`] sends a jump's state to its label (an unguarded
///   jump without `max` leaves no fall-through, a guarded one falls through,
///   a bounded one is a back edge);
/// - [`StageFlow::label`] joins the pending states into the fall-through
///   region with the checker's fold run without emission until the head is
///   stable — the one head-state function both walks call;
/// - [`StageFlow::hub`] is the same iteration at a `<hub>` (dsl 0.52.0
///   §5.4): the state at its options is the hub head, the fixed point of
///   the hub's re-presentation edge.
///
/// A walk's diagnostics collect in [`StageFlow::diags`] as it goes, so the
/// states the routing copies and joins carry none. A `::use` body (the
/// checker's fold) or an inlined component (the compiler's sentinels) is
/// routed in its own scope: its own document's loops and labels.
pub struct StageFlow<'a> {
    loops: &'a crate::next_labels::LoopTable,
    /// The current scope's top-level sections, one loop scope (dsl 0.53.0
    /// §9.2): a loop region runs on into the following ones
    /// ([`Self::top_level`], [`Self::component_sections`]).
    top: Sections<'a>,
    /// The enclosing scopes' sections, innermost last.
    outer_top: Vec<Sections<'a>>,
    pub(crate) domains: &'a BTreeMap<String, Domain>,
    pub(crate) snapshot: &'a CapabilitySnapshot,
    pub(crate) components: Option<&'a crate::component_import::ComponentSet>,
    kind: crate::loop_walk::WalkKind,
    /// What a `<match>` subject resolves against: decides whether a match
    /// may take no arm ([`Self::may_take_no_arm`]).
    subjects: crate::match_check::SubjectScope<'a>,
    /// Label → the join of the states jumping to it.
    pending: BTreeMap<String, StageState>,
    /// The head whose probe pass is walking (nested heads' passes included).
    probing: Option<String>,
    /// The component scopes entered, innermost last: each one's loops.
    scopes: Vec<crate::next_labels::LoopTable>,
    /// How many hub option / `<return>` bodies the walk is inside: there an
    /// unguarded `::end` ends the route ([`Self::ends`]).
    hub_bodies: usize,
    /// The pending maps of the enclosing scopes.
    outer: Vec<BTreeMap<String, StageState>>,
    /// Each component's loops, computed once.
    component_loops: BTreeMap<String, crate::next_labels::LoopTable>,
    /// The components on the current `::use` expansion path (a cycle stops).
    pub(crate) using: Vec<String>,
    /// The diagnostics the walk raised, in walk order.
    pub diags: Vec<Diagnostic>,
}

/// The routing state; not the vocabulary, snapshot or component table it
/// reads (they would print the whole capability surface).
impl std::fmt::Debug for StageFlow<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StageFlow")
            .field("loops", &self.loops)
            .field("kind", &self.kind)
            .field("pending", &self.pending)
            .field("probing", &self.probing)
            .field("scopes", &self.scopes)
            .field("using", &self.using)
            .field("diags", &self.diags)
            .finish_non_exhaustive()
    }
}

impl<'a> StageFlow<'a> {
    /// The routing of one document's walk: its loops, vocabulary, snapshot,
    /// match subjects and (for a walk that enters `::use` bodies or inlined
    /// components) its component table. `kind` names the walk in the loop
    /// counters.
    pub fn new(
        loops: &'a crate::next_labels::LoopTable,
        domains: &'a BTreeMap<String, Domain>,
        snapshot: &'a CapabilitySnapshot,
        subjects: crate::match_check::SubjectScope<'a>,
        components: Option<&'a crate::component_import::ComponentSet>,
        kind: crate::loop_walk::WalkKind,
    ) -> Self {
        StageFlow {
            loops,
            top: Sections::Doc(&[]),
            outer_top: Vec::new(),
            domains,
            snapshot,
            components,
            kind,
            subjects,
            pending: BTreeMap::new(),
            probing: None,
            scopes: Vec::new(),
            hub_bodies: 0,
            outer: Vec::new(),
            component_loops: BTreeMap::new(),
            using: Vec::new(),
            diags: Vec::new(),
        }
    }

    /// The document's top-level `sections`, walked one after another with
    /// this routing: a loop whose head is in one of them runs through its
    /// last back edge in any later one (dsl 0.53.0 §9.3).
    pub fn top_level(&mut self, sections: &'a [lute_syntax::ast::Section]) {
        self.top = Sections::Doc(sections);
    }

    fn loops(&self) -> &crate::next_labels::LoopTable {
        self.scopes.last().unwrap_or(self.loops)
    }

    /// `true` when control may pass `node` without taking any of its arms:
    /// a `<branch>` whose choices are all guarded (`E-BRANCH-ALL-GUARDED`),
    /// a `<match>` that is not exhaustive (`E-NONEXHAUSTIVE`, by its own
    /// rule: a domain-covering match without `<otherwise>` takes an arm).
    /// When every arm of such a node jumps away, the stage after it is
    /// still the stage before it (dsl 0.51.0 §3.4). Only a document with
    /// that error has such a route (a `timeout` runs its `default=` choice),
    /// so it never decides what `lute compile` emits; the fold keeps
    /// reporting past the error. A component's param subject resolves to no
    /// domain here, so such a match is taken as possibly armless — keeping
    /// the entry stage, the conservative side.
    pub(crate) fn may_take_no_arm(&self, node: &Node) -> bool {
        match node {
            Node::Branch(b) => b.choices.iter().all(|c| c.when.is_some()),
            Node::Match(m) => !self.subjects.is_exhaustive(m),
            _ => false,
        }
    }

    /// `true` inside a probe pass: nothing the walk emits there is kept.
    pub fn probing(&self) -> bool {
        self.probing.is_some()
    }

    /// Count one node a walk visits (a probe node inside a probe pass).
    pub fn visit(&self) {
        if self.probing.is_some() {
            crate::loop_walk::probe_node(self.kind);
        }
    }

    /// Enter component `name`'s body: its labels and loops are its own
    /// document's, and it has no sections until
    /// [`Self::component_sections`] names them (an inlined body is flat
    /// inside its caller's); [`Self::leave_component`] returns to the
    /// enclosing ones.
    pub fn enter_component(&mut self, name: &str) {
        let loops = match self.component_loops.get(name) {
            Some(loops) => loops.clone(),
            None => {
                let loops = self
                    .components
                    .and_then(|set| set.table.get(name))
                    .filter(|def| has_bounded_jump(&def.body))
                    .map_or_default(|def| crate::next_labels::check_next_labels(&def.body).loops);
                self.component_loops.insert(name.to_string(), loops.clone());
                loops
            }
        };
        self.scopes.push(loops);
        self.outer.push(std::mem::take(&mut self.pending));
        self.outer_top
            .push(std::mem::replace(&mut self.top, Sections::Doc(&[])));
    }

    /// The top-level sections of the component body just entered, as the
    /// walk folds them: a loop region in one runs on into the later ones.
    pub(crate) fn component_sections(&mut self, sections: Sections<'a>) {
        self.top = sections;
    }

    /// Leave the component scope [`Self::enter_component`] entered.
    pub fn leave_component(&mut self) {
        self.scopes.pop();
        self.pending = self.outer.pop().unwrap_or_default();
        self.top = self.outer_top.pop().unwrap_or(Sections::Doc(&[]));
    }

    /// Route `::jump` `d` from `state` (dsl 0.51.0 §3.4): an unguarded jump
    /// without `max` takes the state (nothing falls through); a guarded one
    /// sends a copy; a bounded one sends a copy only in a probe pass of its
    /// own head.
    pub fn jump(&mut self, d: &Directive, state: &mut Option<StageState>) {
        use crate::loop_walk::JumpRoute;
        let Some(to) = crate::loop_walk::jump_target(d) else {
            return;
        };
        let sent = match JumpRoute::of(d) {
            JumpRoute::Away => state.take().map(|mut s| {
                self.diags.append(&mut s.diags);
                s
            }),
            JumpRoute::Guarded(_) => state.as_ref().map(StageState::bare),
            JumpRoute::Bounded(_) if self.probing.as_deref() == Some(to) => {
                state.as_ref().map(StageState::bare)
            }
            JumpRoute::Bounded(_) => None,
        };
        let Some(sent) = sent else {
            return;
        };
        let joined = match self.pending.remove(to) {
            Some(earlier) => StageState::join(&earlier, vec![earlier.bare(), sent]),
            None => sent,
        };
        self.pending.insert(to.to_string(), joined);
    }

    /// The state at label `id`, whose following nodes in its body are
    /// `rest`: the fall-through `state` joined with the states jumping to
    /// it, and at a loop head the stable state of its region. `None`: no
    /// route reaches the label.
    pub fn label(
        &mut self,
        id: &str,
        rest: &[Node],
        state: Option<StageState>,
    ) -> Option<StageState> {
        let state = match (state, self.pending.get(id)) {
            (Some(mut fall), Some(jumped)) => {
                let diags = std::mem::take(&mut fall.diags);
                let mut joined = StageState::join(&fall, vec![fall.bare(), jumped.bare()]);
                joined.diags = diags;
                Some(joined)
            }
            (None, Some(jumped)) => Some(jumped.bare()),
            (state, None) => state,
        };
        let state = if self.loops().is_head(id) {
            state.map(|mut entry| {
                let diags = std::mem::take(&mut entry.diags);
                let top = self.top.clone();
                let region = crate::loop_walk::region(rest, &top, id);
                let mut head = self.head(id, entry, HeadAt::Loop(region));
                head.diags = diags;
                head
            })
        } else {
            state
        };
        self.log_label(id, state.as_ref());
        state
    }

    /// Record the state bound at `label` for the agreement test (outside
    /// probe passes, when recording).
    fn log_label(&self, label: &str, state: Option<&StageState>) {
        if self.probing.is_some() {
            return;
        }
        LABEL_LOG.with(|log| {
            if let Some(log) = log.borrow_mut().as_mut() {
                log.push(StageLabel {
                    kind: self.kind,
                    label: label.to_string(),
                    state: state.map(StageState::bare),
                });
            }
        });
    }

    /// The hub head `H` of `hub` entered with `entry` (dsl 0.52.0 §5.4): the
    /// stage at every option, the least fixed point of `H = join(entry,
    /// back(H))`, where `back(H)` is the `<return>` body walked from `C(H)`,
    /// the join of the non-exit option bodies that complete from `H`.
    /// `C(H) = None` (no non-exit option completes) or a `<return>` that
    /// never completes leaves no back edge. Probe passes run as at a loop
    /// head ([`Self::label`]): the checker's fold, emission off, a fresh
    /// pending map, the same bound and top; they count as a head in
    /// [`crate::LoopWalkStats`]. The head is recorded as label `hub:<id>`.
    /// `None`: no route reaches the hub.
    ///
    /// The caller then walks every option body from `H` once
    /// ([`Self::enter_hub_body`]), the `<return>` body from
    /// [`Self::completion`] of the non-exit ones when it is `Some`, and
    /// continues after the hub with `join(H, [H, the exit options' exit
    /// states])`.
    pub fn hub(&mut self, hub: &Hub, entry: Option<StageState>) -> Option<StageState> {
        let id = format!("hub:{}", attr_str(&hub.attrs, "id").unwrap_or_default());
        let head = entry.map(|mut entry| {
            let diags = std::mem::take(&mut entry.diags);
            let mut head = self.head(&id, entry, HeadAt::Hub(hub));
            head.diags = diags;
            head
        });
        self.log_label(&id, head.as_ref());
        head
    }

    /// One round of `hub` from head `h` in a probe pass: `back(h)`.
    fn hub_round(&mut self, hub: &Hub, h: &StageState) -> Option<StageState> {
        let mut emitted = Vec::new();
        let mut completed = Vec::new();
        for c in hub.choices.iter().filter(|c| !Self::exit_option(c)) {
            let mut state = Some(h.bare());
            self.enter_hub_body();
            crate::check::injections::fold_injections(&c.body, &mut state, &mut emitted, self);
            self.leave_hub_body();
            completed.extend(state);
        }
        let mut back = Self::completion(completed);
        if let (Some(r), true) = (&hub.on_return, back.is_some()) {
            self.enter_hub_body();
            crate::check::injections::fold_injections(&r.body, &mut back, &mut emitted, self);
            self.leave_hub_body();
        }
        back
    }

    /// `C`: the join of the states the hub's non-exit option bodies
    /// complete with; `None` when none completes (`StageState::join` of no
    /// arms is its entry, so it cannot say "unreachable").
    pub fn completion(completed: Vec<StageState>) -> Option<StageState> {
        (!completed.is_empty()).then(|| StageState::join(&StageState::default(), completed))
    }

    /// `true` for a hub `<choice exit>`: its completion leaves the hub.
    pub fn exit_option(c: &Choice) -> bool {
        c.attrs
            .iter()
            .find(|a| a.key == "exit")
            .and_then(|a| a.value.flag())
            .unwrap_or(false)
    }

    /// Enter a hub option or `<return>` body ([`Self::leave_hub_body`]
    /// leaves it).
    pub fn enter_hub_body(&mut self) {
        self.hub_bodies += 1;
    }

    /// Leave the body [`Self::enter_hub_body`] entered.
    pub fn leave_hub_body(&mut self) {
        self.hub_bodies = self.hub_bodies.saturating_sub(1);
    }

    /// `true` when `d` ends the route here: an `::end` inside a hub body,
    /// which therefore does not complete (dsl 0.52.0 §5.4). Only there:
    /// elsewhere both stage walks carry the state past an `::end` into the
    /// enclosing joins, as before 0.52 (a global change would move
    /// branch/match joins outside hubs).
    pub fn ends(&self, d: &Directive) -> bool {
        self.hub_bodies > 0 && d.tag == lute_manifest::core::END_DIRECTIVE
    }

    /// The stable stage at loop head `id`: `H₀ = entry`, `Hₙ₊₁ = join(Hₙ,
    /// back(Hₙ))` — accumulated from the last head, never re-joined from
    /// the entry alone, so the iteration only descends even though an
    /// `::actor` of an unknown sprite injects like a fresh show (#222, the
    /// S4 review's two-cycle): once a sprite is unknown at the head it stays
    /// unknown. Each probe pass folds `regions` with the checker's fold,
    /// emission off and a fresh pending map. Bound, a safety net only: 5 ×
    /// the characters the entry state and the regions name, + 2 (each
    /// character moves at most once from a known sprite to an unknown one,
    /// off the stage, into `maybe_on_stage`, into `exited` and into `dirty`,
    /// plus `bg`/`music`; a character neither names cannot reach the head).
    /// Top: the last head's presence with unknown sprites and its `dirty`
    /// (every iterate had them: presence only shrinks), every other such
    /// character maybe on stage, `exited` as reached, no `bg`/`music`. A
    /// loop head's region is the loop's; a hub head's (`id` = `hub:<id>`,
    /// [`Self::hub`]) are the hub's bodies, and a pass is one
    /// [`Self::hub_round`].
    fn head(&mut self, id: &str, entry: StageState, at: HeadAt<'_>) -> StageState {
        use crate::loop_walk::head_fixpoint;
        let characters = match at {
            HeadAt::Loop(region) => characters_of(&entry, region.parts()),
            HeadAt::Hub(hub) => characters_of(&entry, hub.bodies().map(Vec::as_slice)),
        };
        let bound = 5 * characters.len() + 2;
        let kind = self.kind;
        head_fixpoint(
            kind,
            entry,
            bound,
            |h| {
                let pending = std::mem::take(&mut self.pending);
                let probing = self.probing.replace(id.to_string());
                let diags = std::mem::take(&mut self.diags);
                let back = match at {
                    HeadAt::Hub(hub) => self.hub_round(hub, h),
                    HeadAt::Loop(region) => {
                        let mut state = Some(h.bare());
                        let mut emitted = Vec::new();
                        for part in region.parts() {
                            crate::check::injections::fold_injections(
                                part,
                                &mut state,
                                &mut emitted,
                                self,
                            );
                        }
                        self.pending.remove(id)
                    }
                };
                self.pending = pending;
                self.probing = probing;
                self.diags = diags;
                back
            },
            &StageHead::new(characters),
        )
    }
}

/// What a head iterates: a loop's region, or a hub's bodies.
#[derive(Clone, Copy)]
enum HeadAt<'n> {
    Loop(crate::loop_walk::Region<'n>),
    Hub(&'n Hub),
}

/// The stage state's operations at a head (dsl 0.51.0 §3.4, 0.52.0 §5.4):
/// the next head joins the current head with the back edges (it only
/// descends: presence shrinks, sprites turn unknown, `maybe_on_stage`,
/// `exited` and `dirty` grow); the same stage, diagnostics ignored; top:
/// the last head's presence with unknown sprites and its `dirty`, every
/// other one of `characters` maybe on stage, `exited` the union of every
/// state the iteration reached, no `bg`/`music`.
struct StageHead {
    characters: BTreeSet<String>,
    /// The `exited` of every head reached (each is `join(head, back)`, so
    /// its `exited` is the union of both), collected as the meets run.
    seen: std::cell::RefCell<BTreeMap<String, Departure>>,
}

impl StageHead {
    fn new(characters: BTreeSet<String>) -> Self {
        StageHead {
            characters,
            seen: std::cell::RefCell::new(BTreeMap::new()),
        }
    }
}

impl crate::loop_walk::HeadLattice<StageState> for StageHead {
    fn meet(&self, _entry: &StageState, head: &StageState, back: Option<StageState>) -> StageState {
        let Some(back) = back else {
            return head.bare();
        };
        let next = StageState::join(head, vec![head.bare(), back]);
        let mut seen = self.seen.borrow_mut();
        for (ch, how) in &next.exited {
            seen.entry(ch.clone()).or_insert_with(|| how.clone());
        }
        next
    }

    fn same(&self, a: &StageState, b: &StageState) -> bool {
        a.same_stage(b)
    }

    fn top(&self, last: &StageState) -> StageState {
        let mut exited = self.seen.take();
        for (ch, how) in &last.exited {
            exited.entry(ch.clone()).or_insert_with(|| how.clone());
        }
        // Presence only shrinks along the iteration, so every iterate had
        // the last head's: keep it (its sprite no longer known) and its
        // pending pose resets.
        let on_stage: BTreeMap<String, SpriteState> = last
            .on_stage
            .keys()
            .map(|ch| {
                let sprite = SpriteState {
                    unknown: true,
                    ..SpriteState::default()
                };
                (ch.clone(), sprite)
            })
            .collect();
        StageState {
            maybe_on_stage: self
                .characters
                .iter()
                .filter(|ch| !on_stage.contains_key(*ch))
                .cloned()
                .collect(),
            dirty: last
                .dirty
                .iter()
                .filter(|ch| on_stage.contains_key(*ch))
                .cloned()
                .collect(),
            on_stage,
            exited,
            ..StageState::default()
        }
    }
}

/// One label's bound stage state, as a walk recorded it
/// ([`record_stage_labels`]).
#[derive(Clone, Debug)]
pub struct StageLabel {
    pub kind: crate::loop_walk::WalkKind,
    pub label: String,
    /// `None`: no route reaches the label.
    pub state: Option<StageState>,
}

impl StageLabel {
    /// The same label bound to the same stage (diagnostics ignored).
    pub fn same_state(&self, other: &StageLabel) -> bool {
        match (&self.state, &other.state) {
            (Some(a), Some(b)) => a.same_stage(b),
            (None, None) => true,
            _ => false,
        }
    }
}

thread_local! {
    /// The label states this thread's walks bound since
    /// [`record_stage_labels`], when recording.
    static LABEL_LOG: std::cell::RefCell<Option<Vec<StageLabel>>> =
        const { std::cell::RefCell::new(None) };
}

/// Start recording the stage state every walk on this thread binds at a
/// label (outside probe passes): the checker/compiler agreement test reads
/// it with [`take_stage_labels`].
#[doc(hidden)]
pub fn record_stage_labels() {
    LABEL_LOG.with(|log| *log.borrow_mut() = Some(Vec::new()));
}

/// Stop recording and return what [`record_stage_labels`] recorded.
#[doc(hidden)]
pub fn take_stage_labels() -> Vec<StageLabel> {
    LABEL_LOG.with(|log| log.borrow_mut().take().unwrap_or_default())
}

/// The characters `entry` holds and `regions` name (a line's speaker, an
/// `::actor`'s `character`).
fn characters_of<'n>(
    entry: &StageState,
    regions: impl IntoIterator<Item = &'n [Node]>,
) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = entry
        .on_stage
        .keys()
        .chain(&entry.maybe_on_stage)
        .chain(entry.exited.keys())
        .cloned()
        .collect();
    for region in regions {
        crate::cast::visit(region, &mut |node| match node {
            Node::Line(l) => {
                out.insert(l.speaker.clone());
            }
            Node::Directive(d) => {
                if let Some(c) = attr_str(&d.attrs, "character") {
                    out.insert(c);
                }
            }
            _ => {}
        });
    }
    out
}

/// `true` when `doc` holds a `::jump` with `max` (a loop to iterate).
fn has_bounded_jump(doc: &lute_syntax::ast::Document) -> bool {
    let mut found = false;
    for body in doc
        .sections
        .iter()
        .map(|s| &s.body)
        .chain(doc.quests.iter().map(|q| &q.body))
        .chain(doc.entries.iter().map(|e| &e.body))
        .chain(doc.beats.iter().map(|b| &b.body))
    {
        crate::cast::visit(body, &mut |node| {
            if let Node::Directive(d) = node {
                found |= d.tag == lute_manifest::core::JUMP_DIRECTIVE
                    && matches!(
                        crate::loop_walk::JumpRoute::of(d),
                        crate::loop_walk::JumpRoute::Bounded(_)
                    );
            }
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inject::staged;
    /// S4 review P1: a back edge that would make the head alternate — it
    /// takes `mira` off stage while she is on it at the head and returns
    /// the entry otherwise — no longer does: the head accumulates from the
    /// last one (`join(Hₙ, back(Hₙ))`), so once she may be off stage she
    /// stays so, and the head stabilizes on the second pass. Re-joined from
    /// the entry it alternated until the bound and took the top.
    #[test]
    fn an_alternating_back_edge_stabilizes_once_the_head_descends() {
        use crate::loop_walk::{WalkKind, head_fixpoint, loop_walk_stats, reset_loop_walk_stats};
        reset_loop_walk_stats();
        let entry = staged("mira");
        let characters: BTreeSet<String> = ["mira".to_string(), "theo".to_string()].into();
        let gone = {
            let mut s = StageState::default();
            s.exited.insert("mira".into(), Departure::Exit { line: 3 });
            s
        };
        let head = head_fixpoint(
            WalkKind::Stage,
            entry.clone(),
            5 * characters.len() + 2,
            |h| {
                Some(if h.on_stage.contains_key("mira") {
                    gone.clone()
                } else {
                    entry.bare()
                })
            },
            &StageHead::new(characters),
        );
        assert!(head.on_stage.is_empty());
        assert_eq!(head.maybe_on_stage, ["mira".to_string()].into());
        assert!(head.exited.contains_key("mira"));
        let stats = loop_walk_stats(WalkKind::Stage);
        assert_eq!((stats.probe_passes, stats.widened), (2, 0));
    }

    /// The widening top, a safety net only: a head still moving at the
    /// bound keeps the presence and pending pose resets every iterate had
    /// (presence only shrinks), with unknown sprites; every other character
    /// is maybe on stage, `exited` as reached, no `bg`/`music`.
    #[test]
    fn a_stage_head_still_moving_at_the_bound_keeps_definite_presence() {
        use crate::loop_walk::{WalkKind, head_fixpoint, loop_walk_stats, reset_loop_walk_stats};
        reset_loop_walk_stats();
        let mut entry = staged("mira");
        entry.on_stage.insert("theo".into(), SpriteState::default());
        entry.dirty.insert("mira".into());
        let characters: BTreeSet<String> = ["mira".to_string(), "theo".to_string()].into();
        // The back edge drops `theo`; one pass is not enough to see the head
        // stable.
        let back = {
            let mut s = entry.bare();
            s.on_stage.remove("theo");
            s.exited.insert("theo".into(), Departure::Exit { line: 4 });
            s
        };
        let head = head_fixpoint(
            WalkKind::Stage,
            entry.clone(),
            1,
            |_| Some(back.clone()),
            &StageHead::new(characters),
        );
        assert_eq!(
            head.on_stage.keys().collect::<Vec<_>>(),
            ["mira"],
            "{head:?}"
        );
        assert!(head.on_stage["mira"].unknown);
        assert_eq!(head.dirty, ["mira".to_string()].into());
        assert_eq!(head.maybe_on_stage, ["theo".to_string()].into());
        assert!(head.exited.contains_key("theo"));
        assert_eq!((head.bg.clone(), head.music), (None, None));
        let stats = loop_walk_stats(WalkKind::Stage);
        assert_eq!((stats.probe_passes, stats.widened), (1, 1));
    }
}
