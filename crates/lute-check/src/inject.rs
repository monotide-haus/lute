//! Stage-state injection reducer + provenance (architecture.md §"Compiler —
//! stateful resolution (auto-injection)").
//!
//! Lowering a `.lute` node stream is **not** a pure 1:1 map: the compiler carries
//! scene state while it walks and *injects* the implicit commands the author
//! never wrote (auto-anchor a fresh entrance, `posReset` a dirty pose, pre-load a
//! sprite's first emotion, auto-hide lingering sprites on a scene change). The
//! arch doc frames this as a **deterministic compile-time GC** for stage
//! entities: the named rules are the collector and [`Provenance`] is the visible
//! free-list. An explicit value the author wrote always wins and is never
//! double-injected (0.10.0 §12.3, D-U).
//!
//! This module implements that as the arch doc prescribes:
//! 1. an explicit typed [`StageState`] threaded through — *one value passed
//!    through, not scattered loop-local sets*;
//! 2. lowering as a **pure reducer** — [`lower_node`] takes `state` by value and
//!    a read-only `node` + `lookahead` slice + the resolved `domains` vocabulary
//!    and returns `(state', emit)`. No globals, no I/O, deterministic — testable
//!    by feeding a node + state and asserting the emitted commands + the next
//!    state;
//! 3. the injection ruleset as **named, ordered, pure** functions, each
//!    unit-testable:
//!    - [`auto_anchor_on_show`] — a show/stage with no explicit anchor → inject
//!      an anchor (`by = "auto-anchor-on-show"`);
//!    - [`auto_pose_reset`] — a dirty (pose-changed) character speaking a plain,
//!      non-stateful line → inject a `posReset` (`by = "auto-pose-reset"`);
//!    - [`entry_emotion_lookahead`] — on entrance, look ahead for the character's
//!      first emotion and pre-load that sprite (`by = "entry-emotion-lookahead"`);
//!    - [`stage_bookkeeping`] — thread `on_stage`/`dirty`/`bg`/`music`, and
//!      auto-hide sprites left on stage across a scene change (`::bg`), the one
//!      implicit command this rule emits (`by = "stage-bookkeeping"`);
//!    - [`stage_clear`] — `::clear` (dsl 0.24.0 §4) takes every character on
//!      stage off it, one hide per character (`by = "stage-clear"`);
//! 4. [`Provenance`] `{ injected, by, explanation }` on every injected command.
//!
//! ## Implicit vocabulary reads are CHECKED reads
//! A rule that consults a domain's declared semantics when the corresponding
//! attribute is ABSENT owns the diagnostic for that domain being undeclared:
//! `check_directive` validates AUTHORED attrs only, so on the absent-attribute
//! path no other pass ever names the domain. `auto_anchor_on_show`'s read of
//! `anchor`'s `default:` is the one such read in this ruleset, and it reports
//! `E-DOMAIN-UNKNOWN` (see [`missing_anchor_domain_diag`]). Every other rule
//! either reads no vocabulary at all (`auto_pose_reset`, `entry_emotion_lookahead`,
//! `stage_bookkeeping`'s scene-change arm) or reads it only from an attribute the
//! author WROTE (`is_declared_exit` on `::actor`'s `action`), which the attribute
//! check already covers. A new rule of the first shape must diagnose, not
//! silently skip: skipping turns an undeclared slot into a behavior change.
//!
//! ## Data-vs-code boundary
//! The reducer classifies a node by the staging record it lowers to: core
//! directives use their own lowering, while a declarative plugin directive is
//! resolved through `lower: { record, fields }` and then dispatched by that
//! record kind. The field bindings use the same resolver as compilation.
//! Builtin hooks are canonicalized to core tags before the compiler/trace walk;
//! `semantics:` flags still do not drive staging.
//!
//! ## Diagnostic channel
//! The fixed reducer signature returns only `(StageState, Vec<InjectedCommand>)`,
//! so a [`Diagnostic`] rides on the threaded state's [`StageState::diags`]
//! accumulator — the pure-reducer analogue of a third return value. The four
//! semantic fields the contract lists (`on_stage`, `dirty`, `bg`, `music`) are
//! present verbatim; `diags` is the additive diagnostic channel the T4.9
//! `Resolved` view reads alongside the injections. It carries
//! `E-DOMAIN-UNKNOWN` from [`missing_anchor_domain_diag`] and, as of 0.10.0
//! §11.2, [`W_EXIT_INERT`] from [`exit_inert_diag`] and [`W_STAGE_ABSENT`] from
//! [`stage_absent_diag`].

use std::collections::{BTreeMap, BTreeSet};

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::schema::Lowering;
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_syntax::ast::{Attr, AttrValue, Choice, Directive, Hub, Line, Node};

/// A resolved declarative-lowering field. Only string and boolean record
/// fields are bindable; absent or malformed sources stay absent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedRecordField {
    String(String),
    Bool(bool),
}

impl ResolvedRecordField {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            Self::Bool(_) => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::String(_) => None,
        }
    }
}

pub type ResolvedRecordFields = BTreeMap<String, ResolvedRecordField>;

/// Resolve a declarative lowering's `fromAttr`/literal fields. This is shared
/// by the compiler's record construction and the staging reducer's view, so
/// stage state cannot drift from the emitted artifact.
pub fn resolve_record_fields(
    record: &str,
    fields: &yaml_serde::Value,
    directive: &Directive,
) -> ResolvedRecordFields {
    let Some(table) = lute_manifest::validate::lower_record_fields(record) else {
        return BTreeMap::new();
    };
    let yaml_serde::Value::Mapping(map) = fields else {
        return BTreeMap::new();
    };
    let mut resolved = BTreeMap::new();
    for (key, source) in map {
        let Some(target) = key.as_str() else { continue };
        let Some((_, kind)) = table.iter().find(|(name, _)| *name == target) else {
            continue;
        };
        let value = if let Some(attr_name) = source.get("fromAttr").and_then(|value| value.as_str())
        {
            directive
                .attrs
                .iter()
                .find(|attr| attr.key == attr_name)
                .and_then(|attr| match kind {
                    lute_manifest::validate::LowerFieldKind::Str => {
                        Some(ResolvedRecordField::String(attr_value_string(&attr.value)?))
                    }
                    lute_manifest::validate::LowerFieldKind::Bool => {
                        Some(ResolvedRecordField::Bool(attr.value.flag()?))
                    }
                })
        } else {
            match (kind, source) {
                (
                    lute_manifest::validate::LowerFieldKind::Str,
                    yaml_serde::Value::String(value),
                ) => Some(ResolvedRecordField::String(value.clone())),
                (lute_manifest::validate::LowerFieldKind::Bool, yaml_serde::Value::Bool(value)) => {
                    Some(ResolvedRecordField::Bool(*value))
                }
                _ => None,
            }
        };
        if let Some(value) = value {
            resolved.insert(target.to_string(), value);
        }
    }
    resolved
}

/// The staging meaning of one AST node. `core` distinguishes the core lowering
/// rules (notably actor exits by the action domain) from plugin record fields
/// (actor exits by the resolved `exit` field).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageKind {
    Actor {
        fields: ResolvedRecordFields,
        core: bool,
    },
    Bg {
        fields: ResolvedRecordFields,
        core: bool,
    },
    Music {
        fields: ResolvedRecordFields,
        core: bool,
    },
    Clear,
    Other,
}

impl StageKind {
    pub fn is_actor(&self) -> bool {
        matches!(self, Self::Actor { .. })
    }
}

/// Classify a directive by the record it lowers to, including resolved plugin
/// fields. Builtin hooks are expected to have been canonicalized to core tags.
pub fn classify_node(node: &Node, snapshot: &CapabilitySnapshot) -> StageKind {
    let Node::Directive(directive) = node else {
        return StageKind::Other;
    };
    let tag = match snapshot.directive(&directive.tag).map(|decl| &decl.lower) {
        Some(Lowering::Builtin { name, .. }) => {
            crate::builtin_lowering::core_tag(name).unwrap_or(directive.tag.as_str())
        }
        _ => directive.tag.as_str(),
    };
    match tag {
        lute_manifest::core::ACTOR_DIRECTIVE => StageKind::Actor {
            fields: core_fields(directive, &["character", "anchor", "action", "emotion"]),
            core: true,
        },
        "bg" => StageKind::Bg {
            fields: core_fields(directive, &["location", "assetId"]),
            core: true,
        },
        "music" => StageKind::Music {
            fields: core_fields(directive, &["mood", "playback"]),
            core: true,
        },
        lute_manifest::core::CLEAR_DIRECTIVE => StageKind::Clear,
        _ => match snapshot.directive(&directive.tag).map(|decl| &decl.lower) {
            Some(Lowering::Record { record, fields }) => {
                let fields = resolve_record_fields(record, fields, directive);
                match record.as_str() {
                    "actor" => StageKind::Actor {
                        fields,
                        core: false,
                    },
                    "bg" => StageKind::Bg {
                        fields,
                        core: false,
                    },
                    "music" => StageKind::Music {
                        fields,
                        core: false,
                    },
                    _ => StageKind::Other,
                }
            }
            _ => StageKind::Other,
        },
    }
}

fn core_fields(directive: &Directive, names: &[&str]) -> ResolvedRecordFields {
    names
        .iter()
        .filter_map(|name| {
            directive
                .attrs
                .iter()
                .find(|attr| attr.key == *name)
                .and_then(|attr| {
                    attr_value_string(&attr.value)
                        .map(ResolvedRecordField::String)
                        .or_else(|| attr.value.flag().map(ResolvedRecordField::Bool))
                })
                .map(|value| ((*name).to_string(), value))
        })
        .collect()
}

fn attr_value_string(value: &AttrValue) -> Option<String> {
    match value {
        AttrValue::Str(value) => Some(value.clone()),
        AttrValue::Ref(slot) => Some(slot.raw.clone()),
        AttrValue::BoolTrue => Some("true".to_string()),
    }
}

/// Per-character stage entity: where the sprite stands and its current
/// pose/emotion. `Default` = an as-yet-unpositioned sprite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpriteState {
    /// Resolved anchor (`left|center|right`), explicit or injected.
    pub anchor: Option<String>,
    /// Current pose/action id (`pose-*`, `sway`, …); `Some` ⇒ potentially dirty.
    pub pose: Option<String>,
    /// Current emotion sprite (`delighted`, `neutral`, …).
    pub emotion: Option<String>,
    /// On stage on every route to here, with a sprite the routes disagree on
    /// ([`StageState::join`], #222): the other fields are `None`, and an
    /// `::actor` here injects what a fresh show does (anchor, preload).
    pub unknown: bool,
}

impl SpriteState {
    /// The sprite of a character present on every joined route: the one
    /// they all agree on, else [`Self::unknown`].
    fn merge<'s>(mut sprites: impl Iterator<Item = &'s SpriteState>) -> SpriteState {
        let Some(first) = sprites.next() else {
            return SpriteState::default();
        };
        if sprites.all(|s| s == first) {
            first.clone()
        } else {
            SpriteState {
                unknown: true,
                ..SpriteState::default()
            }
        }
    }
}

/// Explicit, typed scene state threaded through the reducer — the arch doc's
/// "one value passed through, not scattered loop-local sets". Feeds the T4.9
/// `Resolved` view (`resolved.commands` + `resolved.injections`).
#[derive(Clone, Debug, Default)]
pub struct StageState {
    /// Characters currently on stage → their sprite state.
    pub on_stage: BTreeMap<String, SpriteState>,
    /// Characters whose pose changed and hasn't been reset yet.
    pub dirty: BTreeSet<String>,
    /// Characters taken off stage — by an **explicit declared exit** (dsl
    /// 0.10.0 §11.2, **D-X**), by a `::bg` scene change's auto-hide (dsl
    /// 0.22.0 §12) or by a `::clear` (dsl 0.24.0 §4) — and not re-shown since,
    /// with how they left.
    ///
    /// `on_stage` cannot answer this on its own: a character who has never been
    /// shown and one who has left are both simply absent from it, and only the
    /// second is a staging impossibility. `W-STAGE-ABSENT` fires only for a
    /// member of this set, which is what keeps a character's FIRST line — an
    /// implicit entrance, and the overwhelmingly common shape — silent.
    ///
    /// Cleared per character on a re-show ([`stage_bookkeeping_show`]). At a
    /// convergence it is the UNION over the incoming arms ([`StageState::join`]).
    pub exited: BTreeMap<String, Departure>,
    /// Characters on stage on SOME path to here but not provably on every
    /// one — shown in only some arms of a `<match>` / `<branch>`, or in every
    /// arm with differing sprite state (seven F7). A `::bg` scene change hides
    /// them too, so no path carries a sprite through the cut (dsl 0.23.1).
    pub maybe_on_stage: BTreeSet<String>,
    /// Current background (`::bg` location / assetId).
    pub bg: Option<String>,
    /// Current music (`::music` mood / action).
    pub music: Option<String>,
    /// Conflict diagnostics accumulated while folding (see module docs on the
    /// conflict channel). Not scene state proper — the reducer's diagnostic
    /// out-channel, since the fixed `lower_node` return can't carry a third slot.
    pub diags: Vec<Diagnostic>,
}

/// How a character in [`StageState::exited`] left the stage — names the cause
/// in `W-STAGE-ABSENT`, with the 1-based line of the exit / `::bg` / `::clear`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Departure {
    /// An `::actor` whose `action` is a declared exit member.
    Exit { line: u32 },
    /// Auto-hidden by a scene-change record while on stage.
    SceneChange { line: u32, tag: String },
    /// Taken off stage by a `::clear` (dsl 0.24.0 §4).
    Clear { line: u32 },
}

impl StageState {
    /// The state at a convergence of parallel arms (choice / match / hub
    /// arms; dsl 0.22.0 §12), with the fact must-set discipline: the join
    /// claims only what holds on EVERY incoming path.
    ///
    /// * `on_stage`: a character is present only if present in every arm.
    ///   Identical sprites carry; differing ones merge to an unknown sprite
    ///   ([`SpriteState::unknown`], #222): presence-driven injections
    ///   (`auto-pose-reset`) still follow, and a later `::actor` injects
    ///   like a fresh show (anchor + preload), the conservative side.
    /// * `dirty` survives for a carried character if ANY arm marks it (a
    ///   redundant posReset beats a missing one — a `variant`/`dialogMotion`-
    ///   only line dirties without changing `SpriteState`).
    /// * `exited` is the UNION: a character who left on some path is not
    ///   must-present, so staging them after the join warns (may-absent →
    ///   `W-STAGE-ABSENT`), exactly as a fact asserted on only some arms is
    ///   not must-set. The first arm's departure names the cause.
    /// * `maybe_on_stage`: every character on stage (or maybe on stage) in
    ///   some arm that the join does not carry as present (dsl 0.23.1).
    /// * `bg`/`music` carry only when identical across arms.
    ///
    /// Arms' diagnostics concatenate in arm order. No arms → `entry`.
    pub fn join(entry: &StageState, mut exits: Vec<StageState>) -> StageState {
        let Some(first) = exits.first().cloned() else {
            return entry.clone();
        };
        let mut joined = StageState::default();
        for e in &mut exits {
            joined.diags.append(&mut e.diags);
        }
        'chars: for ch in first.on_stage.keys() {
            for e in &exits[1..] {
                if !e.on_stage.contains_key(ch) {
                    continue 'chars;
                }
            }
            let sprite = SpriteState::merge(exits.iter().filter_map(|e| e.on_stage.get(ch)));
            joined.on_stage.insert(ch.clone(), sprite);
        }
        let kept: Vec<String> = joined.on_stage.keys().cloned().collect();
        for ch in kept {
            if exits.iter().any(|e| e.dirty.contains(&ch)) {
                joined.dirty.insert(ch);
            }
        }
        for e in &exits {
            for (ch, how) in &e.exited {
                joined
                    .exited
                    .entry(ch.clone())
                    .or_insert_with(|| how.clone());
            }
        }
        for e in &exits {
            for ch in e.on_stage.keys().chain(&e.maybe_on_stage) {
                if !joined.on_stage.contains_key(ch) {
                    joined.maybe_on_stage.insert(ch.clone());
                }
            }
        }
        joined.bg = if exits.iter().all(|e| e.bg == first.bg) {
            first.bg.clone()
        } else {
            None
        };
        joined.music = if exits.iter().all(|e| e.music == first.music) {
            first.music.clone()
        } else {
            None
        };
        joined
    }

    /// This state without its diagnostics: a copy one route carries to a
    /// label (the diagnostics stay with the walk that raised them).
    pub(crate) fn bare(&self) -> StageState {
        StageState {
            on_stage: self.on_stage.clone(),
            dirty: self.dirty.clone(),
            exited: self.exited.clone(),
            maybe_on_stage: self.maybe_on_stage.clone(),
            bg: self.bg.clone(),
            music: self.music.clone(),
            diags: Vec::new(),
        }
    }

    /// The same stage (diagnostics ignored): the head iteration's
    /// convergence test.
    fn same_stage(&self, other: &StageState) -> bool {
        self.on_stage == other.on_stage
            && self.dirty == other.dirty
            && self.exited == other.exited
            && self.maybe_on_stage == other.maybe_on_stage
            && self.bg == other.bg
            && self.music == other.music
    }
}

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

/// Provenance stamp on every injected command (arch doc §5): *which* named rule
/// inserted it and *why*. Surfaced in the resolved/injection view so injection
/// is visible, not silent magic.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Provenance {
    /// The named rule responsible (e.g. `"auto-anchor-on-show"`).
    pub by: String,
    /// Human-readable justification, surfaced in the LSP injection view.
    /// Named `explanation`, not `reason`: `end.reason` is an opaque author
    /// token a host dispatches on, and these two share no contract (#36, D-AE).
    pub explanation: String,
}

/// The concrete implicit command a rule injects.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum InjectKind {
    /// Position a freshly shown character at `anchor`.
    Anchor { character: String, anchor: String },
    /// Reset a dirty character's pose to neutral before a plain line.
    PosReset { character: String },
    /// Pre-load a character's entrance sprite at the emotion seen ahead.
    SpriteLoad { character: String, emotion: String },
    /// Auto-hide a character left on stage across a scene change.
    Hide { character: String },
}

/// One implicit command the resolver inserted, with its provenance.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct InjectedCommand {
    pub kind: InjectKind,
    pub provenance: Provenance,
}

/// Pure reducer core (arch doc §2): fold one `node` through the `state`, using
/// `lookahead` (the following sibling nodes) for entry-emotion resolution, and
/// return the next state + the commands injected for this node.
///
/// Deterministic and side-effect-free: same `(state, node, lookahead, domains)`
/// ⇒ same `(state', emit)`. The named rules run in the arch doc's order per node
/// kind. Nested nodes (`<branch>`/`<match>`/`<timeline>` bodies) are walked by
/// the caller (T4.9); this reducer resolves one flat node at a time.
///
/// `domains` is the resolved vocabulary (dsl 0.9.0 D-D): the member-level facts
/// this reducer needs — the `anchor` domain's `default:` and the `action`
/// domain's `exits:` — are DECLARED there, never compiled in.
///
/// Core-only compatibility wrapper used by reducer unit tests and callers that
/// have no capability snapshot. Pipeline/compiler callers use
/// [`lower_node_with_snapshot`] so plugin record lowerings are visible.
pub fn lower_node(
    state: StageState,
    node: &Node,
    lookahead: &[Node],
    domains: &BTreeMap<String, Domain>,
) -> (StageState, Vec<InjectedCommand>) {
    lower_node_with_snapshot(
        state,
        node,
        lookahead,
        domains,
        &CapabilitySnapshot::default(),
    )
}

/// Pure reducer step with the resolved capability snapshot used to classify
/// declarative plugin directives by their lowered record kind and fields.
pub fn lower_node_with_snapshot(
    mut state: StageState,
    node: &Node,
    lookahead: &[Node],
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
) -> (StageState, Vec<InjectedCommand>) {
    let mut emit = Vec::new();
    match classify_node(node, snapshot) {
        StageKind::Actor { fields, core } => lower_actor(
            &mut state,
            node_directive(node),
            &fields,
            core,
            lookahead,
            &mut emit,
            domains,
        ),
        StageKind::Bg { fields, .. } => {
            stage_bookkeeping_bg(&mut state, node_directive(node), &fields, &mut emit);
        }
        StageKind::Clear => stage_clear(&mut state, node_directive(node), &mut emit),
        StageKind::Music { fields, .. } => {
            state.music = field_str(&fields, "mood").or_else(|| field_str(&fields, "playback"));
        }
        StageKind::Other => {
            if let Node::Line(line) = node {
                lower_line(&mut state, line, lookahead, &mut emit, domains, snapshot);
            }
        }
    }
    (state, emit)
}

fn node_directive(node: &Node) -> &Directive {
    match node {
        Node::Directive(directive) => directive,
        _ => unreachable!("stage classification only returns directive kinds"),
    }
}

fn field_str(fields: &ResolvedRecordFields, key: &str) -> Option<String> {
    fields
        .get(key)
        .and_then(ResolvedRecordField::as_str)
        .map(str::to_owned)
}

fn field_bool(fields: &ResolvedRecordFields, key: &str) -> Option<bool> {
    fields.get(key).and_then(ResolvedRecordField::as_bool)
}

/// Lower an `::actor` directive — the character entrance / exit / pose node.
/// Runs the show rules in arch-doc order: `auto-anchor-on-show`, then
/// `entry-emotion-lookahead`, then `stage-bookkeeping`. An authored `emotion`
/// updates the stage emotion like a line's (dsl 0.37.0 §5.1) and makes the
/// entrance lookahead unnecessary.
fn lower_actor(
    state: &mut StageState,
    d: &Directive,
    fields: &ResolvedRecordFields,
    core: bool,
    lookahead: &[Node],
    emit: &mut Vec<InjectedCommand>,
    domains: &BTreeMap<String, Domain>,
) {
    let Some(character) = field_str(fields, "character") else {
        return;
    };
    let action = field_str(fields, "action");
    let authored_emotion = field_str(fields, "emotion");
    let is_exit = if core {
        action
            .as_deref()
            .is_some_and(|a| is_declared_exit(a, domains))
    } else {
        field_bool(fields, "exit") == Some(true)
    };

    // Exit: the `actor` record IS the hide command — bookkeeping just frees the slot.
    if is_exit {
        if let Some(how) = state.exited.get(&character).cloned() {
            state
                .diags
                .push(stage_absent_diag(&character, how, Staged::Exit, d.span));
        }
        state.on_stage.remove(&character);
        state.maybe_on_stage.remove(&character);
        state.dirty.remove(&character);
        state
            .exited
            .insert(character, Departure::Exit { line: d.span.line });
        return;
    }

    // Already on stage ⇒ reposition / pose change, not a fresh show — unless
    // the routes here disagree on the sprite (#222): then the `::actor`
    // injects what a fresh show does, and settles the sprite.
    if state.on_stage.get(&character).is_some_and(|sp| !sp.unknown) {
        let mut mark_dirty = false;
        if let Some(sp) = state.on_stage.get_mut(&character) {
            if let Some(a) = field_str(fields, "anchor") {
                sp.anchor = Some(a);
            }
            if let Some(p) = &action {
                sp.pose = Some(p.clone());
                mark_dirty = true;
            }
            if let Some(e) = &authored_emotion {
                sp.emotion = Some(e.clone());
                mark_dirty = true;
            }
        }
        if mark_dirty {
            state.dirty.insert(character);
        }
        return;
    }

    auto_anchor_on_show(
        state,
        d,
        &character,
        field_str(fields, "anchor"),
        emit,
        domains,
    );
    let emotion = match authored_emotion {
        Some(e) => Some(e),
        None => entry_emotion_lookahead(&character, lookahead, emit),
    };
    stage_bookkeeping_show(
        state,
        &character,
        field_str(fields, "anchor"),
        emotion,
        domains,
    );
}

/// Rule `auto-anchor-on-show`: a character shown with **no** explicit anchor
/// gets an injected anchor command, at the `anchor` domain's DECLARED
/// `default:`. An anchor the author DID write is honoured verbatim and nothing
/// is injected.
///
/// 0.10.0 §12.3 (**D-U**) removed `W-INJECT-CONFLICT` from the explicit arm.
/// Injection happens only in the no-attribute arm below, so "the author wrote
/// X and the rule would have injected Y ≠ X" cannot arise; the code's only
/// emission condition was the author writing a value EQUAL to the default —
/// agreement, never a conflict. `--deny-warnings` in CI could not express
/// "centre, on purpose" (`0.6.1 §6` refuses an `--allow`, and that refusal is
/// untouched), so the code was removed rather than narrowed.
///
/// **The information is dropped, not migrated** (**D-AA**). This was the only
/// record anywhere in the toolchain that an author wrote what a rule would have
/// injected. There is no `injected: false` provenance entry and none is built:
/// `lute-compile`'s `inject_cmd` turns every `InjectedCommand` into a `sprite`
/// record, so one would plant a spurious anchor command in the artifact beside
/// the author's own.
///
/// The no-attribute arm makes the `anchor` domain an **implicit dependency of
/// the `::actor` itself**, and therefore a CHECKED one: see
/// [`missing_anchor_domain_diag`].
fn auto_anchor_on_show(
    state: &mut StageState,
    d: &Directive,
    character: &str,
    anchor: Option<String>,
    emit: &mut Vec<InjectedCommand>,
    domains: &BTreeMap<String, Domain>,
) {
    // A resolved authored anchor (including a plugin field binding) is honored.
    if anchor.is_some() {
        return;
    }
    match default_anchor(domains) {
        Some(default) => emit.push(InjectedCommand {
            kind: InjectKind::Anchor {
                character: character.to_string(),
                anchor: default.to_string(),
            },
            provenance: Provenance {
                by: "auto-anchor-on-show".to_string(),
                explanation: format!(
                    "`{character}` shown without an explicit anchor; defaulting to `{default}`"
                ),
            },
        }),
        // No `anchor` domain at all: the implicit read has nothing to read,
        // and nobody else will say so (see `missing_anchor_domain_diag`).
        None if !domains.contains_key("anchor") => state
            .diags
            .push(missing_anchor_domain_diag(character, d.span, domains)),
        // DECLARED but with no `default:` — already `E-ENUM-MISSING-SEMANTICS`
        // at the declaration (dsl 0.9.0 D-D makes `default:` mandatory for
        // the `anchor` slot), so this arm stays silent instead of piling a
        // second diagnostic onto one mistake.
        None => {}
    }
}

/// Rule `entry-emotion-lookahead`: on a character's entrance, scan the lookahead
/// slice for that character's first spoken line carrying an `emotion` attr and
/// pre-load the sprite at that emotion, so the entrance renders correctly.
/// Returns the emotion so bookkeeping can seed the sprite state.
fn entry_emotion_lookahead(
    character: &str,
    lookahead: &[Node],
    emit: &mut Vec<InjectedCommand>,
) -> Option<String> {
    let emotion = first_emotion_for(character, lookahead)?;
    emit.push(InjectedCommand {
        kind: InjectKind::SpriteLoad {
            character: character.to_string(),
            emotion: emotion.clone(),
        },
        provenance: Provenance {
            by: "entry-emotion-lookahead".to_string(),
            explanation: format!(
                "pre-loading `{character}`'s first emotion `{emotion}` seen ahead of the entrance"
            ),
        },
    });
    Some(emotion)
}

/// Rule `auto-pose-reset`: a character marked `dirty` (pose changed) who speaks a
/// plain, non-stateful `:line` (no pose/emotion/variant override) gets an
/// injected `posReset` first, restoring the neutral pose; the dirty flag clears.
/// A stateful line instead applies its own sprite state and (re)marks dirty.
///
/// dsl 0.10.0 §11.2 (**D-X**): also the site of [`W_EXIT_INERT`]. The resolved
/// `action` domain is demonstrably in hand here — `content_line.rs` already
/// enumerates its members on this exact attribute for `E-BAD-ENUM` — and the
/// reducer already consults `exits:` one construct away, in [`lower_actor`]. The
/// missing piece was only ever a lookup.
fn lower_line(
    state: &mut StageState,
    line: &Line,
    lookahead: &[Node],
    emit: &mut Vec<InjectedCommand>,
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
) {
    let speaker = &line.speaker;
    let stateful = line_is_stateful(line);

    // §11.2: a content-line `action=` naming a declared exit member. The
    // attribute IS honoured as an action — the sprite's pose changes below —
    // and it does NOT remove the character from the stage; the artifact gets no
    // `exit` record. That gap is the whole finding. Silent when the author
    // already wrote the two-event form, which is remedy 1 (see
    // [`exit_is_written_next`]).
    if let Some(a) = line.attrs.iter().find(|a| a.key == "action") {
        if let Some(action) = attr_value_str(&a.value) {
            if is_declared_exit(&action, domains)
                && !exit_is_written_next(speaker, lookahead, domains, snapshot)
            {
                state
                    .diags
                    .push(exit_inert_diag(speaker, &action, a.value_span));
            }
        }
    }

    // §11.2 position 1 (**D-X**): a spoken line whose speaker was taken off
    // stage earlier in the walk — a declared exit or a `::bg` auto-hide
    // (dsl 0.22.0 §12) — with no intervening show.
    if let Some(how) = state.exited.get(speaker).cloned() {
        state
            .diags
            .push(stage_absent_diag(speaker, how, Staged::Line, line.span));
    }

    if !stateful && state.dirty.contains(speaker) && state.on_stage.contains_key(speaker) {
        emit.push(InjectedCommand {
            kind: InjectKind::PosReset {
                character: speaker.clone(),
            },
            provenance: Provenance {
                by: "auto-pose-reset".to_string(),
                explanation: format!(
                    "`{speaker}` had a dirty pose before a plain line; resetting to neutral"
                ),
            },
        });
        state.dirty.remove(speaker);
        if let Some(sp) = state.on_stage.get_mut(speaker) {
            sp.pose = None;
        }
    }

    if stateful {
        stage_bookkeeping_line(state, line);
    }
}

/// Rule `stage-bookkeeping` (scene-change arm): a `::bg` is a scene change, so
/// auto-hide every sprite left on stage — the one implicit command this rule
/// emits — then clear the stage and record the new background. An auto-hidden
/// character is recorded as exited (dsl 0.22.0 §12), so a later line by them
/// without a re-show is `W-STAGE-ABSENT` like one after a declared exit. A
/// character on stage on only SOME path here is hidden too (seven F7, dsl
/// 0.23.1): on the paths where they are, their sprite must not survive the cut.
fn stage_bookkeeping_bg(
    state: &mut StageState,
    d: &Directive,
    fields: &ResolvedRecordFields,
    emit: &mut Vec<InjectedCommand>,
) {
    hide_everyone(
        state,
        Departure::SceneChange {
            line: d.span.line,
            tag: d.tag.clone(),
        },
        "stage-bookkeeping",
        |character, some_paths| {
            if some_paths {
                format!(
                    "auto-hiding `{character}`, on stage on some paths to here, across a scene \
                     change"
                )
            } else {
                format!("auto-hiding `{character}` left on stage across a scene change")
            }
        },
        emit,
    );
    state.bg = field_str(fields, "location").or_else(|| field_str(fields, "assetId"));
}

/// Rule `stage-clear` (dsl 0.24.0 §4): `::clear` takes every character on
/// stage off it — exactly the `::bg` auto-hide without the scene change (the
/// background and music stay). Each character leaves as a `Hide`, the same
/// per-character exit record, and is recorded as exited, so a later line by
/// them without a re-show is `W-STAGE-ABSENT` naming the `::clear`. A
/// character on stage on only SOME path here leaves too, as at a `::bg`. An
/// empty stage emits nothing and says nothing: there is nobody to take off.
fn stage_clear(state: &mut StageState, d: &Directive, emit: &mut Vec<InjectedCommand>) {
    hide_everyone(
        state,
        Departure::Clear { line: d.span.line },
        "stage-clear",
        |character, some_paths| {
            if some_paths {
                format!("`::clear` takes `{character}`, on stage on some paths to here, off stage")
            } else {
                format!("`::clear` takes `{character}` off stage")
            }
        },
        emit,
    );
}

/// Take every character on stage off it — those provably on stage, then those
/// on stage on only some path here — as one `Hide` each, stamped `by` and
/// explained by `explain(character, on_some_paths_only)`, and record each as
/// exited `how`. A departure an earlier node already recorded on some path
/// stays the named cause. Shared by the `::bg` auto-hide and `::clear`.
fn hide_everyone(
    state: &mut StageState,
    how: Departure,
    by: &str,
    explain: impl Fn(&str, bool) -> String,
    emit: &mut Vec<InjectedCommand>,
) {
    let maybe = std::mem::take(&mut state.maybe_on_stage);
    let present = std::mem::take(&mut state.on_stage).into_keys();
    for (character, some_paths) in present
        .map(|c| (c, false))
        .chain(maybe.into_iter().map(|c| (c, true)))
    {
        emit.push(InjectedCommand {
            kind: InjectKind::Hide {
                character: character.clone(),
            },
            provenance: Provenance {
                by: by.to_string(),
                explanation: explain(&character, some_paths),
            },
        });
        state.exited.entry(character).or_insert_with(|| how.clone());
    }
    state.dirty.clear();
}

/// Rule `stage-bookkeeping` (show arm): record the entering character on stage
/// with its resolved anchor (explicit, else the `anchor` domain's declared
/// `default:`, else none) and looked-ahead emotion. Pure state update — the
fn stage_bookkeeping_show(
    state: &mut StageState,
    character: &str,
    anchor: Option<String>,
    emotion: Option<String>,
    domains: &BTreeMap<String, Domain>,
) {
    let anchor = anchor.or_else(|| default_anchor(domains).map(str::to_string));
    // A re-show ends the absence §11.2 warns about.
    state.exited.remove(character);
    state.maybe_on_stage.remove(character);
    state.on_stage.insert(
        character.to_string(),
        SpriteState {
            anchor,
            pose: None,
            emotion,
            unknown: false,
        },
    );
}

/// Rule `stage-bookkeeping` (line arm): a stateful line updates the speaker's
/// sprite (emotion/pose) and marks them dirty, so a later plain line triggers
/// `auto-pose-reset`.
fn stage_bookkeeping_line(state: &mut StageState, line: &Line) {
    if let Some(sp) = state.on_stage.get_mut(&line.speaker) {
        if let Some(e) = attr_str(&line.attrs, "emotion") {
            sp.emotion = Some(e);
        }
        if let Some(p) = attr_str(&line.attrs, "action") {
            sp.pose = Some(p);
        }
    }
    state.dirty.insert(line.speaker.clone());
}

/// A line is *stateful* when it carries any sprite-affecting attribute; such a
/// line changes the sprite (so it won't trigger a reset) and marks the speaker
/// dirty.
fn line_is_stateful(line: &Line) -> bool {
    line.attrs.iter().any(|a| {
        matches!(
            a.key.as_str(),
            "emotion" | "variant" | "action" | "dialogMotion"
        )
    })
}

/// The `anchor` domain's declared default, `None` when the project declares no
/// `anchor` vocabulary at all or declares it without a `default:` (dsl 0.9.0
/// D-D). Two very different shapes, so callers must distinguish them: the
/// second is already `E-ENUM-MISSING-SEMANTICS` at the declaration, the first is
/// diagnosed only where the read happens (see [`missing_anchor_domain_diag`]).
fn default_anchor(domains: &BTreeMap<String, Domain>) -> Option<&str> {
    domains.get("anchor")?.default.as_deref()
}

/// Whether `action` is a declared exit member of the resolved `action` domain
/// (dsl 0.9.0 D-D) — replaces the `fadeOut*`/`exit*`/`hide` prefix heuristic
/// that this crate and `lute-compile` each carried a hand-synced copy of.
/// Named for what it now asks (a lookup in declared data), not for the rule it
/// replaced.
///
/// `pub` so `lute-compile`'s lowerer asks the SAME function instead of
/// re-spelling the lookup: the point of moving this fact into the manifest is
/// that exactly one place reads it.
pub fn is_declared_exit(action: &str, domains: &BTreeMap<String, Domain>) -> bool {
    domains
        .get("action")
        .is_some_and(|d| d.exits.iter().any(|e| e == action))
}

/// First `emotion` attr on a spoken line by `character` in the lookahead slice.
fn first_emotion_for(character: &str, lookahead: &[Node]) -> Option<String> {
    lookahead.iter().find_map(|n| match n {
        Node::Line(l) if l.speaker == character => attr_str(&l.attrs, "emotion"),
        _ => None,
    })
}

/// Literal string value of an attribute by key (`@ref` → its raw CEL text).
fn attr_str(attrs: &[Attr], key: &str) -> Option<String> {
    attrs
        .iter()
        .find(|a| a.key == key)
        .and_then(|a| attr_value_str(&a.value))
}

/// Literal string of an [`AttrValue`]; a bare-`true` ident has no string form.
fn attr_value_str(value: &AttrValue) -> Option<String> {
    match value {
        AttrValue::Str(s) => Some(s.clone()),
        AttrValue::Ref(slot) => Some(slot.raw.clone()),
        AttrValue::BoolTrue => None,
    }
}

/// Whether the **two-event form** is written for `speaker` at this point:
/// scanning forward, the first node that concerns that character's stage
/// presence is an `::actor` whose `action` is a declared exit member.
///
/// This lookahead is not an optimisation. Spec §11.2 remedy 1 (**D-AD**) says
/// in as many words that writing the departure where it happens *discharges*
/// [`W_EXIT_INERT`] — so without this the message would name a remedy that does
/// not work, which is the exact defect §12.3 removes a code for. Anything else
/// the character does first (speaking again, being re-posed, or a `::bg` scene
/// change / `::clear` that takes the whole stage off) means the later exit is
/// not this line's departure, and the value on this line really is a pose.
fn exit_is_written_next(
    speaker: &str,
    lookahead: &[Node],
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
) -> bool {
    for node in lookahead {
        match classify_node(node, snapshot) {
            StageKind::Clear | StageKind::Bg { .. } => return false,
            StageKind::Actor { fields, core } => {
                if field_str(&fields, "character").as_deref() == Some(speaker) {
                    return if core {
                        field_str(&fields, "action").is_some_and(|a| is_declared_exit(&a, domains))
                    } else {
                        field_bool(&fields, "exit") == Some(true)
                    };
                }
            }
            _ => {
                if let Node::Line(line) = node {
                    if line.speaker == speaker {
                        return false;
                    }
                }
            }
        }
    }
    false
}

/// `W-EXIT-INERT`: a content-line `action=` whose value is a member of the
/// resolved `action` domain's `exits:` (dsl 0.10.0 §11.2, **D-X**).
pub const W_EXIT_INERT: &str = "W-EXIT-INERT";

/// Build the `W-EXIT-INERT` staging-layer warning.
///
/// **D-AD**: the message names BOTH remedies, in as many words. §12.3 removes
/// `W-INJECT-CONFLICT` in this same release for having no expressible remedy —
/// there is no `--allow` and no in-source acknowledgement (`0.6.1 §6`,
/// untouched) — so a warning added here must not repeat that defect. The
/// second remedy is also the argument for keeping the warning at all: if a
/// project declares `goUnder` an exit, then in that project `goUnder` MEANS
/// exit, and a pose sharing the name is ambiguous by construction. The
/// ambiguity lives in the vocabulary, which is where it is fixed.
fn exit_inert_diag(speaker: &str, action: &str, span: Span) -> Diagnostic {
    Diagnostic {
        code: W_EXIT_INERT.to_string(),
        severity: Severity::Warning,
        message: format!(
            "`{action}` is a declared exit of the `action` domain, but on a content line it is \
             honoured as an action and does NOT remove `{speaker}` from the stage — the artifact \
             gets no `exit` record. Either write the two-event form (keep this line, then \
             `::actor{{character=\"{speaker}\" action=\"{action}\"}}`), or, if `{action}` is a \
             pose rather than a departure, remove it from the `action` domain's `exits:` \
             (dsl 0.10.0 §11.2)"
        ),
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// `W-STAGE-ABSENT`: a staging event for a character the threaded stage state
/// records as off stage — after an explicit declared exit (dsl 0.10.0 §11.2,
/// **D-X**), a `::bg` auto-hide or a `::clear` (dsl 0.24.0 §4), on some path
/// reaching it (dsl 0.22.0 §12).
pub const W_STAGE_ABSENT: &str = "W-STAGE-ABSENT";

/// The plugin form the `W-STAGE-ABSENT` line hints name beside `::actor`
/// (0.50.0 §7): a directive lowered to the `actor` record stages like
/// `::actor` (0.45.0 §2). Spelled as the loader accepts it — a record
/// lowering needs `fields:`, and an `actor` one binds `character`
/// (`E-LOWER-RECORD-FIELD`) — so the hint never names a rejected spelling.
const ACTOR_LOWERING_HINT: &str =
    "lower: { record: actor, fields: { character: { fromAttr: character } } }";

/// The staging event `W-STAGE-ABSENT` is about.
#[derive(Clone, Copy)]
enum Staged {
    /// A spoken line.
    Line,
    /// Another declared exit — it does nothing (lamplight N15).
    Exit,
}

/// Build the `W-STAGE-ABSENT` staging-layer warning for `what` by a
/// character who left the stage `how`.
///
/// **D-X** keeps this separate from [`W_EXIT_INERT`]: they are different
/// claims. One says an attribute does not do what it looks like; this one says
/// the staging is impossible. `--deny <CODE>` must be able to separate them.
fn stage_absent_diag(character: &str, how: Departure, what: Staged, span: Span) -> Diagnostic {
    let message = match (what, how) {
        (Staged::Line, Departure::Exit { line }) => format!(
            "`{character}` left the stage on an earlier declared exit (line {line}) on a path \
             that reaches here and has not been shown again, so a spoken line here stages \
             someone who is not present. Show them again with an `::actor` (or a plugin \
             directive declared `{ACTOR_LOWERING_HINT}`) before this point, or remove the \
             earlier exit (dsl 0.10.0 §11.2, 0.22.0 §12)"
        ),
        (Staged::Line, Departure::SceneChange { line, tag }) => format!(
            "`{character}` was auto-hidden by an earlier `::{tag}` scene change (line {line}) on a \
             path that reaches here and has not been shown again, so a spoken line here stages \
             someone who is not present. Show them again with an `::actor` (or a plugin \
             directive declared `{ACTOR_LOWERING_HINT}`) after the `::{tag}` (dsl 0.10.0 \
             §11.2, 0.22.0 §12)"
        ),
        (Staged::Exit, Departure::Exit { line }) => format!(
            "`{character}` already left on the declared exit at line {line} on a path that \
             reaches here and has not been shown again, so this exit does nothing. Delete it, \
             or show them again with an `::actor` before it (dsl 0.10.0 §11.2)"
        ),
        (Staged::Exit, Departure::SceneChange { line, tag }) => format!(
            "`{character}` is already off stage (hidden by the `::{tag}` at line {line}) on a path \
             that reaches here, so this exit does nothing. Move it before the `::{tag}`, or delete \
             it (dsl 0.10.0 §11.2, 0.22.0 §12)"
        ),
        (Staged::Line, Departure::Clear { line }) => format!(
            "`{character}` was taken off stage by an earlier `::clear` (line {line}) on a path \
             that reaches here and has not been shown again, so a spoken line here stages \
             someone who is not present. Show them again with an `::actor` (or a plugin \
             directive declared `{ACTOR_LOWERING_HINT}`) after the `::clear` (dsl 0.24.0 §4)"
        ),
        (Staged::Exit, Departure::Clear { line }) => format!(
            "`{character}` is already off stage (taken off by the `::clear` at line {line}) on a \
             path that reaches here, so this exit does nothing. Move it before the `::clear`, or \
             delete it (dsl 0.24.0 §4)"
        ),
    };
    Diagnostic {
        code: W_STAGE_ABSENT.to_string(),
        severity: Severity::Warning,
        message,
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// Build the `E-DOMAIN-UNKNOWN` error for `auto-anchor-on-show`'s IMPLICIT read
/// of the `anchor` domain (dsl 0.9.0 D-C/D-D), anchored at the `::actor` that
/// carries the dependency — the only span an author can act on, since no
/// attribute exists to point at.
///
/// Why the reducer reports this at all: `auto.anchor` is OPTIONAL, and
/// `check_directive`/`check_domain_member` only validate AUTHORED attrs. So on
/// the no-attribute path nothing else in the pipeline ever names `anchor`, and
/// an undeclared `anchor` slot used to sail through `check` while silently
/// dropping the default-anchor command 0.8.0 injected unconditionally — an
/// undeclared slot turning into a behavior change rather than an error, which is
/// the exact failure dsl 0.9.0 exists to prevent.
///
/// The code is reused, not minted: this IS "a domain slot is used but no source
/// declares the domain", the whole meaning of `E-DOMAIN-UNKNOWN` — merely used
/// implicitly rather than spelled out. A separate code would split one fact
/// across two names and need registering in the CLI's code registry
/// (`crates/lute-cli/src/codes.rs`), where `E-DOMAIN-UNKNOWN` already sits.
fn missing_anchor_domain_diag(
    character: &str,
    span: Span,
    domains: &BTreeMap<String, Domain>,
) -> Diagnostic {
    Diagnostic {
        code: "E-DOMAIN-UNKNOWN".to_string(),
        severity: Severity::Error,
        message: format!(
            "`{character}` is shown without an explicit `anchor`, so this `::actor` uses the \
             `anchor` domain's declared `default:` — but no source declares an `anchor` domain. \
             Declare it in an `enums:` block in this document's own frontmatter, in a project \
             schema reached through `uses:`, or in a plugin's `enums` export, or write an \
             explicit `anchor` here (dsl 0.9.0 D-D)"
        ) + &crate::renames::renamed_domain_hint("anchor", domains),
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span() -> Span {
        Span {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        }
    }

    fn attr(key: &str, val: &str) -> Attr {
        Attr {
            key: key.to_string(),
            value: AttrValue::Str(val.to_string()),
            value_span: span(),
            span: span(),
        }
    }

    fn auto(attrs: Vec<Attr>) -> Node {
        Node::Directive(Directive {
            tag: lute_manifest::core::ACTOR_DIRECTIVE.to_string(),
            attrs,
            when: None,
            span: span(),
        })
    }

    fn line(speaker: &str, attrs: Vec<Attr>) -> Node {
        Node::Line(Line {
            speaker: speaker.to_string(),
            attrs,
            when: None,
            text: "…".to_string(),
            text_span: span(),
            interps: Vec::new(),
            inline: Vec::new(),
            span: span(),
        })
    }

    // --- brief helpers ---
    fn show_marina_no_anchor() -> Node {
        auto(vec![attr("character", "marina")])
    }
    fn line_marina() -> Node {
        line("marina", vec![])
    }

    // --- rule 1: auto-anchor-on-show (brief) ---
    #[test]
    fn show_without_anchor_injects_anchor_with_provenance() {
        let doms = anchor_domain("center");
        let st = StageState::default();
        let (st2, injected) = lower_node(st, &show_marina_no_anchor(), &[], &doms);
        assert!(
            injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        assert!(
            injected.iter().any(
                |c| matches!(&c.kind, InjectKind::Anchor { anchor, .. } if anchor == "center")
            )
        );
        assert!(st2.on_stage.contains_key("marina"));
    }

    // --- rule 2: auto-pose-reset (brief) ---
    #[test]
    fn dirty_pose_before_nonstateful_line_injects_posreset() {
        let mut st = StageState::default();
        st.dirty.insert("marina".into());
        st.on_stage.insert("marina".into(), SpriteState::default());
        let (st2, injected) = lower_node(st, &line_marina(), &[], &anchor_domain("center"));
        assert!(
            injected
                .iter()
                .any(|c| c.provenance.by == "auto-pose-reset")
        );
        assert!(!st2.dirty.contains("marina"), "dirty flag should clear");
    }

    #[test]
    fn stateful_line_does_not_pose_reset_and_marks_dirty() {
        let mut st = StageState::default();
        st.on_stage.insert("marina".into(), SpriteState::default());
        let (st2, injected) = lower_node(
            st,
            &line("marina", vec![attr("emotion", "delighted")]),
            &[],
            &anchor_domain("center"),
        );
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-pose-reset")
        );
        assert!(st2.dirty.contains("marina"), "a stateful line marks dirty");
        assert_eq!(st2.on_stage["marina"].emotion.as_deref(), Some("delighted"));
    }

    /// `pose` is not a content-line attribute (`lute_manifest::core::
    /// LINE_ATTRS`), so `@x{pose="…"}` is E-UNKNOWN-ATTR and the reducer could
    /// never observe one. The reads were unreachable; this pins that the
    /// stateful set is exactly the four real sprite-affecting slots.
    #[test]
    fn stateful_set_has_no_unreachable_attrs() {
        // `line()` yields a `Node`; `line_is_stateful` takes the inner `Line`.
        let spoken = |attrs: Vec<Attr>| match line("marina", attrs) {
            Node::Line(l) => l,
            other => panic!("expected a Line, got {other:?}"),
        };
        for key in ["emotion", "variant", "action", "dialogMotion"] {
            assert!(
                line_is_stateful(&spoken(vec![attr(key, "x")])),
                "`{key}` must mark a line stateful"
            );
        }
        assert!(!line_is_stateful(&spoken(vec![attr("pose", "x")])));
    }

    // --- rule 3: entry-emotion-lookahead ---
    #[test]
    fn entry_emotion_lookahead_preloads_first_emotion() {
        let st = StageState::default();
        let look = [line("marina", vec![attr("emotion", "delighted")])];
        let (st2, injected) = lower_node(
            st,
            &show_marina_no_anchor(),
            &look,
            &anchor_domain("center"),
        );
        let load = injected
            .iter()
            .find(|c| c.provenance.by == "entry-emotion-lookahead")
            .expect("expected an emotion pre-load");
        assert!(
            matches!(&load.kind, InjectKind::SpriteLoad { emotion, .. } if emotion == "delighted")
        );
        assert_eq!(st2.on_stage["marina"].emotion.as_deref(), Some("delighted"));
    }

    // --- rule 4: stage-bookkeeping ---
    #[test]
    fn stage_bookkeeping_autohides_on_scene_change() {
        let mut st = StageState::default();
        st.on_stage.insert("marina".into(), SpriteState::default());
        st.dirty.insert("marina".into());
        let bg = Node::Directive(Directive {
            tag: "bg".to_string(),
            attrs: vec![attr("location", "cafe")],
            when: None,
            span: span(),
        });
        let (st2, injected) = lower_node(st, &bg, &[], &anchor_domain("center"));
        assert!(
            injected
                .iter()
                .any(|c| c.provenance.by == "stage-bookkeeping"
                    && matches!(c.kind, InjectKind::Hide { .. }))
        );
        assert!(st2.on_stage.is_empty(), "scene change clears the stage");
        assert!(st2.dirty.is_empty());
        assert_eq!(st2.bg.as_deref(), Some("cafe"));
    }

    // --- 0.10.0 §12.3 (D-U): an explicit anchor equal to the declared default
    // is SILENT. `auto-anchor-on-show` injects only in the no-attribute arm, so
    // "author wrote X, rule would inject Y ≠ X" cannot arise; the only shape the
    // removed `W-INJECT-CONFLICT` fired on was agreement. ---
    #[test]
    fn explicit_default_anchor_is_silent() {
        let doms = anchor_domain("center");
        let st = StageState::default();
        let show = auto(vec![attr("character", "marina"), attr("anchor", "center")]);
        let (st2, emitted) = lower_node(st, &show, &[], &doms);
        assert!(
            !emitted
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show"),
            "an explicit anchor injects nothing; got {emitted:?}"
        );
        assert!(
            st2.diags.is_empty(),
            "an explicit anchor equal to the declared default is silent as of 0.10.0 \
             §12.3 (D-U); got {:?}",
            st2.diags.iter().map(|d| &d.code).collect::<Vec<_>>()
        );
        assert_eq!(
            st2.on_stage.get("marina").and_then(|s| s.anchor.as_deref()),
            Some("center"),
            "the character is still staged, at the author's anchor"
        );
    }

    #[test]
    fn explicit_override_anchor_is_silent() {
        // A *different* explicit anchor is a deliberate override: no injection,
        // no conflict.
        let st = StageState::default();
        let show = auto(vec![attr("character", "marina"), attr("anchor", "left")]);
        let (st2, injected) = lower_node(st, &show, &[], &anchor_domain("center"));
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        assert!(st2.diags.is_empty());
        assert_eq!(st2.on_stage["marina"].anchor.as_deref(), Some("left"));
    }

    #[test]
    fn exit_action_frees_the_stage_slot() {
        let mut st = StageState::default();
        st.on_stage.insert("marina".into(), SpriteState::default());
        st.dirty.insert("marina".into());
        let exit = auto(vec![
            attr("character", "marina"),
            attr("action", "fadeOutDown"),
        ]);
        // The shipped test vocabulary declares `fadeOutDown` an exit, which is
        // what this test always meant by it.
        let (st2, injected) = lower_node(st, &exit, &[], &lute_test_vocab::test_domains());
        assert!(injected.is_empty(), "the ::actor is itself the hide");
        assert!(!st2.on_stage.contains_key("marina"));
        assert!(!st2.dirty.contains("marina"));
    }

    #[test]
    fn reducer_is_pure_same_inputs_same_outputs() {
        let build = || {
            let mut st = StageState::default();
            st.on_stage.insert("marina".into(), SpriteState::default());
            st.dirty.insert("marina".into());
            st
        };
        let look = [line("marina", vec![attr("emotion", "sad")])];
        let doms = anchor_domain("center");
        let (a_st, a_em) = lower_node(build(), &show_marina_no_anchor(), &look, &doms);
        let (b_st, b_em) = lower_node(build(), &show_marina_no_anchor(), &look, &doms);
        assert_eq!(a_em, b_em);
        assert_eq!(a_st.on_stage, b_st.on_stage);
        assert_eq!(a_st.dirty, b_st.dirty);
    }

    /// dsl 0.9.0 D-E: `exits:` must reproduce the deleted prefix heuristic's
    /// verdict on every member the shipped fixtures use, so the replacement is
    /// proven equivalent rather than assumed. Kept after deletion as the
    /// regression pin: the literal list below IS the old heuristic.
    #[test]
    fn declared_exits_match_the_former_heuristic() {
        fn former_heuristic(action: &str) -> bool {
            action.starts_with("fadeOut") || action.starts_with("exit") || action == "hide"
        }
        let members = [
            "fadeInUp",
            "fadeInSlow",
            "slideInLeft",
            "walkIn",
            "idle",
            "wave",
            "sway",
            "lean",
            "poseTurn",
            "poseLean",
            "fadeOut",
            "fadeOutDown",
            "fadeOutSlow",
            "hide",
        ];
        let declared_exits = ["fadeOut", "fadeOutDown", "fadeOutSlow", "hide"];
        for m in members {
            assert_eq!(
                declared_exits.contains(&m),
                former_heuristic(m),
                "`{m}`: declared exits disagree with the former heuristic"
            );
        }
        // The `exit*` arm of the heuristic matched nothing repo-wide, so no
        // `exit*` member exists to reproduce.
        assert!(!members.iter().any(|m| m.starts_with("exit")));
        // The literals above are the HISTORICAL rule, so they stay literal; tie
        // them to the vocabulary the fixtures actually declare, or the pin would
        // only compare a copy against itself.
        let action = &lute_test_vocab::test_domains()["action"];
        assert_eq!(action.members, members.map(str::to_string).to_vec());
        assert_eq!(action.exits, declared_exits.map(str::to_string).to_vec());
    }

    fn anchor_domain(default: &str) -> BTreeMap<String, Domain> {
        let mut d = BTreeMap::new();
        d.insert(
            "anchor".to_string(),
            Domain {
                members: vec!["left".into(), "middle".into(), "right".into()],
                open: false,
                default: Some(default.to_string()),
                exits: Vec::new(),
                stops: Vec::new(),
                labels: BTreeMap::new(),
            },
        );
        d.insert(
            "action".to_string(),
            Domain {
                members: vec!["vanish".into(), "arrive".into()],
                open: false,
                default: None,
                exits: vec!["vanish".into()],
                stops: Vec::new(),
                labels: BTreeMap::new(),
            },
        );
        d
    }

    /// The injected anchor is the DECLARED default, not a compiled-in `center`.
    #[test]
    fn injected_anchor_comes_from_the_domain() {
        let doms = anchor_domain("middle");
        let (st, injected) =
            lower_node(StageState::default(), &show_marina_no_anchor(), &[], &doms);
        assert!(
            injected.iter().any(
                |c| matches!(&c.kind, InjectKind::Anchor { anchor, .. } if anchor == "middle")
            )
        );
        assert_eq!(st.on_stage["marina"].anchor.as_deref(), Some("middle"));
    }

    /// Exit detection follows `exits:`, so a vocabulary that does not use the
    /// `fadeOut*` convention still works.
    #[test]
    fn exit_follows_declared_exits() {
        let doms = anchor_domain("middle");
        let mut st = StageState::default();
        st.on_stage.insert("marina".into(), SpriteState::default());
        let exit = auto(vec![attr("character", "marina"), attr("action", "vanish")]);
        let (st2, _) = lower_node(st, &exit, &[], &doms);
        assert!(!st2.on_stage.contains_key("marina"), "`vanish` must exit");
    }

    /// A DECLARED `anchor` that supplies no `default:` injects nothing: that
    /// shape is already `E-ENUM-MISSING-SEMANTICS` at the declaration (dsl
    /// 0.9.0 D-D makes `default:` mandatory for the `anchor` slot), so the
    /// reducer stays silent rather than reporting it a second time.
    #[test]
    fn declared_anchor_without_a_default_injects_nothing() {
        let mut doms = BTreeMap::new();
        doms.insert(
            "anchor".to_string(),
            Domain {
                members: vec!["left".into()],
                open: false,
                default: None,
                exits: Vec::new(),
                stops: Vec::new(),
                labels: BTreeMap::new(),
            },
        );
        let (st, injected) =
            lower_node(StageState::default(), &show_marina_no_anchor(), &[], &doms);
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        assert!(st.diags.is_empty(), "got {:?}", st.diags);
        assert_eq!(st.on_stage["marina"].anchor, None);
    }

    // --- the IMPLICIT `anchor` domain read (dsl 0.9.0 D-D) -------------------

    /// `action` declared in the 0.9.0 long form with `anchor` NOT declared —
    /// the project shape that silently dropped 0.8.0's default anchor.
    fn action_only_domain() -> BTreeMap<String, Domain> {
        let mut d = anchor_domain("center");
        d.remove("anchor");
        d
    }

    /// An `::actor` with no `anchor` attr READS the `anchor` domain's `default:`,
    /// so the domain is a dependency of the DIRECTIVE. Nothing authored the
    /// domain name, and directive validation walks AUTHORED attrs only — so
    /// unless the reducer reports it, 0.8.0's default-anchor command simply
    /// vanishes with zero diagnostics.
    #[test]
    fn implicit_anchor_read_without_a_declared_domain_errors() {
        let (st, injected) = lower_node(
            StageState::default(),
            &show_marina_no_anchor(),
            &[],
            &action_only_domain(),
        );
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        let unknown: Vec<_> = st
            .diags
            .iter()
            .filter(|d| d.code == "E-DOMAIN-UNKNOWN")
            .collect();
        assert_eq!(unknown.len(), 1, "one E-DOMAIN-UNKNOWN, got {:?}", st.diags);
        assert_eq!(unknown[0].severity, Severity::Error);
        assert_eq!(unknown[0].layer, Layer::Staging);
        assert_eq!(st.on_stage["marina"].anchor, None);
    }

    /// The regression guard for the fix: the WORKING path still works. Same
    /// document, `anchor` declared ⇒ the declared default is injected and
    /// nothing is reported.
    #[test]
    fn implicit_anchor_read_with_a_declared_domain_stays_clean() {
        let (st, injected) = lower_node(
            StageState::default(),
            &show_marina_no_anchor(),
            &[],
            &anchor_domain("center"),
        );
        assert!(
            injected.iter().any(
                |c| matches!(&c.kind, InjectKind::Anchor { anchor, .. } if anchor == "center")
            )
        );
        assert!(st.diags.is_empty(), "got {:?}", st.diags);
        assert_eq!(st.on_stage["marina"].anchor.as_deref(), Some("center"));
    }

    /// An EXPLICIT `anchor` with no declared `anchor` domain is the ATTRIBUTE
    /// path's error (`check_domain_member`), never the reducer's. Pinned so the
    /// two paths keep reporting once each and never twice for one `::actor`.
    #[test]
    fn explicit_anchor_without_a_declared_domain_is_the_attributes_error() {
        let show = auto(vec![attr("character", "marina"), attr("anchor", "center")]);
        let (st, injected) = lower_node(StageState::default(), &show, &[], &action_only_domain());
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        assert!(
            st.diags.is_empty(),
            "the attribute check owns this one: {:?}",
            st.diags
        );
        assert_eq!(st.on_stage["marina"].anchor.as_deref(), Some("center"));
    }

    // --- 0.10.0 §11.2 (D-X): a declared-exit member in content-line `action=` ---

    fn action_domain_with_exits(exits: &[&str]) -> BTreeMap<String, Domain> {
        let mut m = BTreeMap::new();
        m.insert(
            "action".to_string(),
            Domain {
                members: vec!["brace".into(), "drift".into(), "goUnder".into()],
                open: false,
                default: None,
                exits: exits.iter().map(|s| (*s).to_string()).collect(),
                stops: Vec::new(),
                labels: BTreeMap::new(),
            },
        );
        m
    }

    fn line_with_action(speaker: &str, action: &str) -> Node {
        line(speaker, vec![attr("action", action)])
    }

    fn staged(character: &str) -> StageState {
        let mut st = StageState::default();
        st.on_stage
            .insert(character.to_string(), SpriteState::default());
        st
    }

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
            &StageHead::new(characters.clone()),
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
            &StageHead::new(characters.clone()),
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
        assert_eq!((head.bg.clone(), head.music.clone()), (None, None));
        let stats = loop_walk_stats(WalkKind::Stage);
        assert_eq!((stats.probe_passes, stats.widened), (1, 1));
    }

    /// The attribute is honoured as an action and does NOT remove the character
    /// from the stage. The two-event form is what does.
    #[test]
    fn content_line_exit_action_warns_inert() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let line = line_with_action("vesna", "goUnder");
        let (st2, _emit) = lower_node(staged("vesna"), &line, &[], &doms);
        let d = st2
            .diags
            .iter()
            .find(|d| d.code == "W-EXIT-INERT")
            .unwrap_or_else(|| panic!("expected W-EXIT-INERT; got {:?}", st2.diags));
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.layer, Layer::Staging);
        assert!(
            st2.on_stage.contains_key("vesna"),
            "the attribute is honoured as an ACTION; it does not remove the character"
        );
    }

    /// **D-AD**: the message names BOTH remedies. A warning whose remedy exists
    /// but is undocumented is `W-UNPROVEN-RELATIONAL` again by another route,
    /// and §12.3 removes a code in this same release for exactly that defect.
    #[test]
    fn exit_inert_message_names_both_remedies() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let line = line_with_action("vesna", "goUnder");
        let (st2, _emit) = lower_node(staged("vesna"), &line, &[], &doms);
        let m = &st2
            .diags
            .iter()
            .find(|d| d.code == "W-EXIT-INERT")
            .unwrap()
            .message;
        assert!(
            m.contains("::actor{"),
            "remedy 1, the two-event form, must be written out; got {m}"
        );
        assert!(
            m.contains("exits:"),
            "remedy 2, stop declaring that member an exit, must be named; got {m}"
        );
    }

    /// An ordinary (non-exit) action member on a content line is silent — that
    /// is the overwhelmingly common case and it is not the finding.
    #[test]
    fn content_line_non_exit_action_is_silent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let line = line_with_action("vesna", "brace");
        let (st2, _emit) = lower_node(staged("vesna"), &line, &[], &doms);
        assert!(
            !st2.diags.iter().any(|d| d.code == "W-EXIT-INERT"),
            "`brace` is not in `exits:`; got {:?}",
            st2.diags
        );
    }

    /// A project that declares no `exits:` at all cannot produce this warning.
    #[test]
    fn no_declared_exits_means_no_warning() {
        let doms = action_domain_with_exits(&[]);
        let line = line_with_action("vesna", "goUnder");
        let (st2, _emit) = lower_node(staged("vesna"), &line, &[], &doms);
        assert!(st2.diags.is_empty(), "got {:?}", st2.diags);
    }

    /// **D-AD remedy 1**, which spec §11.2 says *discharges* the warning: keep
    /// the line and follow it with the `::actor` that actually leaves. The
    /// message names this remedy, so the remedy must work.
    #[test]
    fn exit_inert_discharged_by_the_two_event_form() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let look = [auto(vec![
            attr("character", "vesna"),
            attr("action", "goUnder"),
        ])];
        let (st2, _emit) = lower_node(
            staged("vesna"),
            &line_with_action("vesna", "goUnder"),
            &look,
            &doms,
        );
        assert!(
            st2.diags.is_empty(),
            "the two-event form discharges it (§11.2 remedy 1); got {:?}",
            st2.diags
        );
    }

    /// The pose case is still the finding: the character keeps speaking, so the
    /// exit written later is not this line's departure.
    #[test]
    fn exit_inert_still_fires_when_the_speaker_carries_on() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let look = [
            line("vesna", vec![]),
            auto(vec![attr("character", "vesna"), attr("action", "goUnder")]),
        ];
        let (st2, _emit) = lower_node(
            staged("vesna"),
            &line_with_action("vesna", "goUnder"),
            &look,
            &doms,
        );
        assert!(
            st2.diags.iter().any(|d| d.code == "W-EXIT-INERT"),
            "`goUnder` here is a pose, not a departure; got {:?}",
            st2.diags
        );
    }

    // --- 0.10.0 §11.2 (D-X): a staging event for a character the threaded
    // stage state records as OFF stage, after an explicit declared exit. ---

    fn auto_with_action(character: &str, action: &str) -> Node {
        auto(vec![attr("character", character), attr("action", action)])
    }

    fn plain_line(speaker: &str) -> Node {
        line(speaker, vec![])
    }

    /// Position 1: a spoken content line whose speaker was removed by a declared
    /// exit earlier in the walk, with no intervening show.
    #[test]
    fn line_after_a_declared_exit_warns_absent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, _) = lower_node(
            staged("vesna"),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        assert!(!st.on_stage.contains_key("vesna"), "the exit removed them");
        let (st2, _) = lower_node(st, &plain_line("vesna"), &[], &doms);
        assert!(
            st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "a line after a declared exit is impossible staging; got {:?}",
            st2.diags
        );
    }

    /// Position 2: an `::actor` whose `action` is a declared exit member, for a
    /// character already off stage — the double exit T2.4 measured.
    #[test]
    fn second_declared_exit_warns_absent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, _) = lower_node(
            staged("vesna"),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        let (st2, _) = lower_node(st, &auto_with_action("vesna", "goUnder"), &[], &doms);
        assert!(
            st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "two exits with nothing between them; got {:?}",
            st2.diags
        );
    }

    /// **D-X's restriction, and the reason `exited` exists.** A character who
    /// has simply not been shown yet is put on stage by their first line, as
    /// today. That is not the finding and MUST NOT warn — `on_stage` alone
    /// cannot tell the two absences apart.
    #[test]
    fn a_never_shown_character_speaking_is_silent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st2, _) = lower_node(StageState::default(), &plain_line("vesna"), &[], &doms);
        assert!(
            st2.diags.is_empty(),
            "a first line is an implicit entrance, not impossible staging; got {:?}",
            st2.diags
        );
    }

    /// The same restriction on the `::actor` half: a first-ever declared exit for
    /// a character nothing ever staged is absent-but-never-departed, so it is
    /// silent too. Only a SECOND exit is impossible.
    #[test]
    fn a_first_declared_exit_for_a_never_shown_character_is_silent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st2, _) = lower_node(
            StageState::default(),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        assert!(
            !st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "never shown is not the same as departed; got {:?}",
            st2.diags
        );
    }

    /// A re-show clears it: exit, show again, speak — silent.
    #[test]
    fn a_re_show_clears_the_exited_mark() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, _) = lower_node(
            staged("vesna"),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        let (st, _) = lower_node(st, &auto_with_action("vesna", "brace"), &[], &doms);
        let (st2, _) = lower_node(st, &plain_line("vesna"), &[], &doms);
        assert!(
            !st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "the character is back on stage; got {:?}",
            st2.diags
        );
    }

    fn bg(location: &str) -> Node {
        Node::Directive(Directive {
            tag: "bg".to_string(),
            attrs: vec![attr("location", location)],
            when: None,
            span: span(),
        })
    }

    /// dsl 0.22.0 §12: a `::bg` auto-hides whoever is on stage and records
    /// them as exited, so a later line by them — with no re-show — stages
    /// someone who is not there.
    #[test]
    fn a_line_after_a_scene_change_auto_hide_warns_absent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, hid) = lower_node(staged("vesna"), &bg("hold"), &[], &doms);
        assert!(matches!(
            &*hid,
            [InjectedCommand {
                kind: InjectKind::Hide { .. },
                ..
            }]
        ));
        let (st2, _) = lower_node(st, &plain_line("vesna"), &[], &doms);
        let d = st2
            .diags
            .iter()
            .find(|d| d.code == "W-STAGE-ABSENT")
            .unwrap_or_else(|| panic!("auto-hidden then spoke; got {:?}", st2.diags));
        assert!(
            d.message.contains("auto-hidden by an earlier `::bg`"),
            "{}",
            d.message
        );
    }

    /// A scene change hides; it does not un-exit. A character who left on a
    /// declared exit is still off stage after the `::bg`, and a re-show after
    /// the auto-hide ends the absence as it always did.
    #[test]
    fn a_scene_change_keeps_the_exited_mark_and_a_re_show_clears_it() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, _) = lower_node(
            staged("vesna"),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        let (st, _) = lower_node(st, &bg("hold"), &[], &doms);
        let (st2, _) = lower_node(st.clone(), &plain_line("vesna"), &[], &doms);
        assert!(
            st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "still gone after the scene change; got {:?}",
            st2.diags
        );
        let (st, _) = lower_node(st, &auto_with_action("vesna", "brace"), &[], &doms);
        let (st3, _) = lower_node(st, &plain_line("vesna"), &[], &doms);
        assert!(
            !st3.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "re-shown; got {:?}",
            st3.diags
        );
    }

    /// The convergence join claims only what holds on every arm: a character
    /// who left on one arm and stayed on the other is not present after it,
    /// and is recorded as exited (may-absent → warn).
    #[test]
    fn join_keeps_presence_only_when_every_arm_agrees_and_unions_exits() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let entry = staged("vesna");
        let (left, _) = lower_node(
            entry.clone(),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        let stayed = entry.clone();
        let joined = StageState::join(&entry, vec![stayed.clone(), left]);
        assert!(!joined.on_stage.contains_key("vesna"));
        assert!(matches!(
            joined.exited.get("vesna"),
            Some(Departure::Exit { .. })
        ));
        let (after, _) = lower_node(joined, &plain_line("vesna"), &[], &doms);
        assert!(after.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"));

        let both = StageState::join(&entry, vec![stayed.clone(), stayed]);
        assert!(both.on_stage.contains_key("vesna") && both.exited.is_empty());
        assert!(
            StageState::join(&entry, Vec::new())
                .on_stage
                .contains_key("vesna")
        );
    }

    /// seven F7 (dsl 0.23.1): on stage in only one arm, then a `::bg` — the
    /// scene change still hides her (the path where she stayed must not carry
    /// her sprite through the cut), and records the auto-hide.
    #[test]
    fn a_bg_after_a_partial_join_hides_the_maybe_present_character() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let entry = StageState::default();
        let shown = staged("pell");
        let joined = StageState::join(&entry, vec![shown, entry.clone()]);
        assert!(!joined.on_stage.contains_key("pell"));
        assert!(joined.maybe_on_stage.contains("pell"));
        let (st, hid) = lower_node(joined, &bg("slipway"), &[], &doms);
        assert!(
            matches!(&*hid, [InjectedCommand { kind: InjectKind::Hide { character }, .. }] if character == "pell"),
            "{hid:?}"
        );
        assert!(st.maybe_on_stage.is_empty());
        assert!(matches!(
            st.exited.get("pell"),
            Some(Departure::SceneChange { .. })
        ));
    }
    #[test]
    fn plugin_bg_uses_record_kind_for_scene_change() {
        let mut snapshot = CapabilitySnapshot::default();
        snapshot.directives.insert(
            "backdrop".into(),
            lute_manifest::schema::DirectiveDecl {
                name: "backdrop".into(),
                attrs: vec![lute_manifest::schema::AttrDecl {
                    name: "location".into(),
                    required: true,
                    ty: lute_manifest::types::Type::Str,
                    default: None,
                }],
                lower: Lowering::Record {
                    record: "bg".into(),
                    fields: yaml_serde::from_str("{ location: { fromAttr: location } }").unwrap(),
                },
                layer: None,
                semantics: vec![],
                state: None,
                effects: None,
                bridge: None,
            },
        );
        let node = Node::Directive(Directive {
            tag: "backdrop".into(),
            attrs: vec![attr("location", "cafe")],
            when: None,
            span: span(),
        });
        let mut state = StageState::default();
        state
            .on_stage
            .insert("marina".into(), SpriteState::default());
        state.dirty.insert("marina".into());
        let (next, injected) =
            lower_node_with_snapshot(state, &node, &[], &anchor_domain("center"), &snapshot);
        assert!(injected.iter().any(|command| {
            command.provenance.by == "stage-bookkeeping"
                && matches!(command.kind, InjectKind::Hide { ref character } if character == "marina")
        }));
        assert!(next.on_stage.is_empty());
        assert_eq!(next.bg.as_deref(), Some("cafe"));
    }

    #[test]
    fn plugin_actor_uses_resolved_fields_for_entrance_and_exit() {
        let mut snapshot = CapabilitySnapshot::default();
        snapshot.directives.insert(
            "pose".into(),
            lute_manifest::schema::DirectiveDecl {
                name: "pose".into(),
                attrs: vec![
                    lute_manifest::schema::AttrDecl {
                        name: "who".into(),
                        required: true,
                        ty: lute_manifest::types::Type::Str,
                        default: None,
                    },
                    lute_manifest::schema::AttrDecl {
                        name: "gone".into(),
                        required: false,
                        ty: lute_manifest::types::Type::Bool,
                        default: None,
                    },
                ],
                lower: Lowering::Record {
                    record: "actor".into(),
                    fields: yaml_serde::from_str(
                        "{ character: { fromAttr: who }, exit: { fromAttr: gone } }",
                    )
                    .unwrap(),
                },
                layer: None,
                semantics: vec![],
                state: None,
                effects: None,
                bridge: None,
            },
        );
        let show = Node::Directive(Directive {
            tag: "pose".into(),
            attrs: vec![attr("who", "marina")],
            when: None,
            span: span(),
        });
        let (staged, injected) = lower_node_with_snapshot(
            StageState::default(),
            &show,
            &[],
            &anchor_domain("center"),
            &snapshot,
        );
        assert!(staged.on_stage.contains_key("marina"));
        assert!(
            injected
                .iter()
                .any(|command| command.provenance.by == "auto-anchor-on-show")
        );
        let exit = Node::Directive(Directive {
            tag: "pose".into(),
            attrs: vec![attr("who", "marina"), attr("gone", "true")],
            when: None,
            span: span(),
        });
        let (after, injected) =
            lower_node_with_snapshot(staged, &exit, &[], &anchor_domain("center"), &snapshot);
        assert!(injected.is_empty());
        assert!(!after.on_stage.contains_key("marina"));
        assert!(matches!(
            after.exited.get("marina"),
            Some(Departure::Exit { .. })
        ));
    }
}
