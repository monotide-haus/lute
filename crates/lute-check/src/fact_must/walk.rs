//! The forward walk of one document: what each guard slot and lore entry is guaranteed.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::path::Path;
use std::sync::Arc;

use cel_parser::ast::{Expr, operators as op};
use lute_core_span::Span;
use lute_manifest::fact::FactPattern;
use lute_syntax::ast::{Arm, Assert, CelSlot, Choice, Directive, Hub, Match, Node, Quest, Retract};

use super::flow::{FactMap, Facts, Flow, MustHead, meet, same};
use super::root::{Root, scan};
use crate::ProjectDoc;
use crate::cel_expand::{DefTable, expand_cel};
use crate::check::FoldedEnv;
use crate::fact_env::{GroundFact, MustClosure, MustMap, Provenance, QueryPattern};
use crate::rel_schema::RelVocab;
use crate::reward_effects::{GrantEffect, GrantPoint, QuestGrants};

/// dsl 0.24.0 §6: for every lore entry of the root, the crossing facts its
/// body guarantees on every route (seeds and `when` assumptions included —
/// they held when it was read and nothing removes a crossing fact) beyond
/// the seeds every route holds anyway. An entry id declared twice keeps the
/// facts both guarantee.
pub(crate) fn entry_outcomes(
    root: &Root<'_>,
    docs: &[ProjectDoc<'_>],
    foldeds: &[&FoldedEnv],
) -> BTreeMap<String, FactMap> {
    let mut out: BTreeMap<String, FactMap> = BTreeMap::new();
    for (item, folded) in docs.iter().zip(foldeds) {
        for entry in item.doc.entries.iter().filter(|e| !e.id.is_empty()) {
            let mut w = Walk::new(root, item.path, folded);
            let mut flow = Some(root.start());
            if let Some(when) = &entry.when {
                w.assume(when, &mut flow);
            }
            w.body_base = flow.clone().unwrap_or_else(|| root.start());
            w.walk(&entry.body, &mut flow);
            let mut end = w.exit.take();
            meet(&mut end, flow);
            let mut end = end.map_or_default(Facts::beyond_seeds);
            end.retain(|f, _| root.crosses(f));
            match out.entry(entry.id.clone()) {
                Entry::Vacant(v) => {
                    v.insert(end);
                }
                Entry::Occupied(mut o) => o.get_mut().retain(|f, _| end.contains_key(f)),
            }
        }
    }
    out
}

/// The fact writes — `(pattern, is_assert)`, in document order — of every
/// `<on>` handler in `body` that answers `point`'s lifecycle event
/// (`questComplete` / `questFailed`): `::assert` / `::retract` nodes and the
/// declared fact effects of the directives they call, nested bodies
/// included. Any of them may run before another handler's body, so none of
/// what they may remove is Must where a handler starts (0.50.0 §5.4).
fn handler_writes(
    body: &[Node],
    point: GrantPoint,
    directives: &crate::directive_facts::EffectDirectives,
) -> Vec<(FactPattern, bool)> {
    let Some(event) = point.handler_event() else {
        return Vec::new();
    };
    let mut writes = Vec::new();
    for node in body {
        let Node::On(o) = node else {
            continue;
        };
        if o.event != event {
            continue;
        }
        scan(&o.body, &mut |n| match n {
            Node::Assert(a) => writes.push((a.pattern.clone(), true)),
            Node::Retract(r) => writes.push((r.pattern.clone(), false)),
            Node::Directive(d) => {
                if let Some(facts) = crate::directive_facts::lookup(directives, d) {
                    writes.extend(facts.retracts.iter().map(|p| (p.clone(), false)));
                    writes.extend(facts.asserts.iter().map(|p| (p.clone(), true)));
                }
            }
            _ => {}
        });
    }
    writes
}

/// Walk one document from `entry` (its shots) and its quest / entry bodies
/// from their own bases; record every guard slot into `slots` (its derived
/// facts under `closure` are added when the slot is read). Returns the meet
/// of every route to the end of the shots (`None`: no route reaches it).
pub(crate) fn walk_doc(
    root: &Root<'_>,
    closure: &Arc<MustClosure>,
    item: &ProjectDoc<'_>,
    folded: &FoldedEnv,
    entry: Facts,
    slots: &mut MustMap,
) -> Flow {
    let path = item.path;
    let doc = item.doc;
    let mut flow = Some(entry);
    let mut w = Walk::new(root, path, folded);
    w.top = &doc.sections;
    if let Some(when) = item.meta.beat.as_ref().and_then(|b| b.when.as_ref()) {
        w.guard(when, &mut flow);
    }
    for shot in &doc.sections {
        w.walk(&shot.body, &mut flow);
    }
    let mut end = w.exit.take();
    meet(&mut end, flow);

    for quest in &doc.quests {
        let seeds = Some(root.start());
        for slot in [&quest.start, &quest.fail].into_iter().flatten() {
            w.record(slot, &seeds);
        }
        let mut base = root.start();
        if let Some(start) = &quest.start {
            for (fact, provenance) in w.assumptions(start) {
                if root.carried(&fact, quest.tier.as_ref().map(|(t, _)| t.as_str())) {
                    base.add(fact, provenance);
                }
            }
        }
        w.body_base = base.clone();
        w.quest = Some(quest);
        w.grants = QuestGrants::new(quest, &item.snapshot.reward_kinds);
        // 0.50.0 §5.4: each lifecycle grant point transfers its grants once,
        // whether or not a handler follows. Its handlers each start from
        // that set, independently, less every fact a handler of the same
        // event may remove (S3 re-review).
        for point in [GrantPoint::QuestComplete, GrantPoint::QuestFailed] {
            let mut at = Some(base.clone());
            w.complete(quest, point, &mut at);
            w.lifecycle.insert(point, at);
            let writes = handler_writes(&quest.body, point, root.vocab.effect_directives());
            w.handler_writes.insert(point, writes);
        }
        let mut flow = Some(base);
        w.walk(&quest.body, &mut flow);
    }
    w.quest = None;
    w.grants = QuestGrants::default();
    w.lifecycle.clear();
    w.handler_writes.clear();
    for entry in &doc.entries {
        let mut base = Some(root.start());
        if let Some(when) = &entry.when {
            w.guard(when, &mut base);
        }
        w.body_base = base.clone().unwrap_or_else(|| root.start());
        w.walk(&entry.body, &mut base);
    }
    // dsl 0.23.0 §4: a bundle beat is presented on its own like an entry
    // (it has no `after:`, so nothing but the seeds is known at its start).
    for beat in &doc.beats {
        let mut base = Some(root.start());
        if let Some(when) = &beat.when {
            w.guard(when, &mut base);
        }
        w.body_base = base.clone().unwrap_or_else(|| root.start());
        w.walk(&beat.body, &mut base);
    }

    let shared = root.seed_facts();
    for (span, facts) in w.slots.into_values() {
        slots.insert_closed(path, span, &shared, facts.own_facts(), closure);
    }
    end
}

/// One document's walk state.
struct Walk<'a> {
    root: &'a Root<'a>,
    path: &'a Path,
    defs: DefTable<'a>,
    schema: &'a crate::StateView,
    /// The document's own vocabulary: a fact of a relation it does not
    /// declare is never tracked (its queries are never decided either).
    vocab: &'a RelVocab,
    /// Guard slot → (span, the meet of its visits' sets).
    slots: BTreeMap<(usize, usize), (Span, Facts)>,
    /// `::jump{to}` label → the meet of the sets jumping to it. A probe pass
    /// swaps in a fresh map of its own (dsl 0.51.0 §3.4).
    pending: BTreeMap<String, Facts>,
    /// The document's loops ([`crate::next_labels::LoopTable`]).
    loops: &'a crate::next_labels::LoopTable,
    /// The document's top-level sections, one loop scope (dsl 0.53.0 §9.2);
    /// empty when no shot is walked.
    top: &'a [lute_syntax::ast::Section],
    /// The head whose probe pass is walking: a bounded jump to it sends its
    /// set there.
    probing: Option<String>,
    /// A probe pass: nothing is recorded and no `::end` route is kept.
    probe: bool,
    /// The meet of every `::end` route.
    exit: Flow,
    /// Where an `<on>` / `<objective>` body starts (engine-chosen time).
    body_base: Facts,
    /// The quest whose body is walked, and (0.50.0 §5.4) the effects its
    /// rewards apply at their grant points, grouped by owner.
    quest: Option<&'a Quest>,
    grants: QuestGrants<'a>,
    /// Per lifecycle grant point (`QuestComplete` / `QuestFailed`): the set
    /// after its grants, where every `questComplete` / `questFailed`
    /// handler starts (the engine grants once, then judges every handler's
    /// guard before running any body).
    lifecycle: BTreeMap<GrantPoint, Flow>,
    /// Per lifecycle grant point: the fact writes of every handler of its
    /// event ([`handler_writes`]). A fact one of them may remove is not
    /// Must at the start of any of them, nor through any one's guard.
    handler_writes: BTreeMap<GrantPoint, Vec<(FactPattern, bool)>>,
}

impl<'a> Walk<'a> {
    fn new(root: &'a Root<'a>, path: &'a Path, folded: &'a FoldedEnv) -> Self {
        Walk {
            root,
            path,
            defs: DefTable {
                bodies: &folded.def_bodies,
                params: &folded.env.def_params,
            },
            schema: &folded.env.state,
            vocab: &folded.env.rel_vocab,
            slots: BTreeMap::new(),
            pending: BTreeMap::new(),
            loops: &folded.labels.loops,
            top: &[],
            probing: None,
            probe: false,
            exit: None,
            body_base: root.start(),
            quest: None,
            grants: QuestGrants::default(),
            lifecycle: BTreeMap::new(),
            handler_writes: BTreeMap::new(),
        }
    }

    fn guard_provenance(&self, slot: &CelSlot) -> Provenance {
        Provenance::Guard {
            path: self.path.to_path_buf(),
            line: slot.span.line,
        }
    }

    /// Record the set reaching guard `slot` (before its own assumption).
    fn record(&mut self, slot: &CelSlot, flow: &Flow) {
        self.record_span(slot.span, flow);
    }

    /// Record the set reaching the slot at `span`.
    fn record_span(&mut self, span: Span, flow: &Flow) {
        if self.probe {
            return;
        }
        let Some(facts) = flow else {
            return;
        };
        match self.slots.entry((span.byte_start, span.byte_end)) {
            Entry::Vacant(v) => {
                v.insert((span, facts.clone()));
            }
            Entry::Occupied(mut o) => o.get_mut().1.retain(|f| facts.contains_key(f)),
        }
    }

    /// Add `slot`'s assumptions to `flow` (D-D).
    fn assume(&self, slot: &CelSlot, flow: &mut Flow) {
        let Some(facts) = flow else {
            return;
        };
        for (fact, provenance) in self.assumptions(slot) {
            facts.add(fact, provenance);
        }
    }

    /// Add `slot`'s assumptions that outlast a deferral
    /// ([`Root::outlasts_deferral`]) to `flow`: a deferred lifecycle
    /// handler's `when=` (#203).
    fn assume_lasting(&self, slot: &CelSlot, flow: &mut Flow) {
        let Some(facts) = flow else {
            return;
        };
        for (fact, provenance) in self.assumptions(slot) {
            if self.root.outlasts_deferral(&fact) {
                facts.add(fact, provenance);
            }
        }
    }

    /// Record, then assume.
    fn guard(&mut self, slot: &CelSlot, flow: &mut Flow) {
        self.record(slot, flow);
        self.assume(slot, flow);
    }

    /// The ground facts `slot`'s positive top-level `holds(F)` conjuncts
    /// require (provenance: this guard), plus what its `entry.X.read` /
    /// `entry.X.everRead` conjuncts guarantee (§6; provenance: where X's body
    /// establishes them), restricted to [`Self::trackable`] ones.
    fn assumptions(&self, slot: &CelSlot) -> Vec<(GroundFact, Provenance)> {
        if slot.raw.trim().is_empty() {
            return Vec::new();
        }
        let mut stack = Vec::new();
        let expanded = expand_cel(&slot.raw, &self.defs, Some("$"), &mut stack)
            .unwrap_or_else(|_| slot.raw.clone());
        let mut arena = lute_cel::CelArena::default();
        let Some(handle) = lute_cel::parse_slot_marked_refs(&mut arena, &expanded) else {
            return Vec::new();
        };
        let Some(node) = arena.get(handle) else {
            return Vec::new();
        };
        let mut conj = Vec::new();
        conjuncts(&node.expr, &mut conj);
        let mut facts: Vec<(GroundFact, Provenance)> = Vec::new();
        for c in conj {
            if let Some(f) = held_fact(c) {
                if self.guard_trackable(&f) {
                    facts.push((f, self.guard_provenance(slot)));
                }
            } else if let Some((id, ever)) = entry_read(c) {
                let Some(read) = self.root.entry_reads.get(&id) else {
                    continue;
                };
                // A new run clears `entry.X.read`; nothing clears `everRead`.
                let undone_by = (!ever).then_some("run");
                facts.extend(
                    read.iter()
                        .filter(|(f, _)| self.root.carried(f, undone_by) && self.trackable(f))
                        .map(|(f, p)| (f.clone(), p.clone())),
                );
            }
        }
        facts
    }

    /// A fact a guard's own `holds(F)` conjunct may put in the must set of
    /// its region: [`Self::trackable`], except that a reserved (or otherwise
    /// unbounded) relation counts too (crown M1, dsl 0.25.0 §1) — the engine
    /// changes such facts only between presentations (on its occasions), never
    /// inside the region the guard opens, and a region never outlives its
    /// presentation (only [`Root::crosses`] facts leave a document).
    fn guard_trackable(&self, f: &GroundFact) -> bool {
        let Some(decl) = self.vocab.relations.get(&f.relation) else {
            return false;
        };
        let q = QueryPattern {
            relation: f.relation.clone(),
            args: f.args.iter().cloned().map(Some).collect(),
        };
        decl.args.len() == f.args.len() && self.root.may.decides(&q)
    }

    /// A fact the must set may carry: a relation this document declares
    /// with this arity, arguments inside their closed domains, and neither
    /// reserved nor unbounded (the engine may change such facts at will).
    fn trackable(&self, f: &GroundFact) -> bool {
        let Some(decl) = self.vocab.relations.get(&f.relation) else {
            return false;
        };
        let q = QueryPattern {
            relation: f.relation.clone(),
            args: f.args.iter().cloned().map(Some).collect(),
        };
        decl.args.len() == f.args.len()
            && !decl.reserved
            && self.root.may.decides(&q)
            && !self.root.may.is_unbounded(&f.relation)
    }

    /// A label site: meet the jumps that target it; at a loop head, iterate
    /// the region `rest` starts (dsl 0.51.0 §3.4).
    fn label(&mut self, id: &str, rest: &[Node], flow: &mut Flow) {
        if let Some(jumped) = self.pending.get(id) {
            meet(flow, Some(jumped.clone()));
        }
        if !self.loops.is_head(id) {
            return;
        }
        if let Some(entry) = flow.take() {
            let region = crate::loop_walk::region(rest, self.top, id);
            *flow = Some(self.head(id, entry, region));
        }
    }

    /// The stable must set at loop head `id`: `meet(entry, back edges)`,
    /// iterated (Must only shrinks: at most `|entry| + 1` passes). Each
    /// probe pass walks `region` with recording off and a fresh pending map,
    /// whose entry under `id` is the meet of the back edges. Top: no fact
    /// beyond the seeds. The body's starting rules (grant points, handler
    /// writes, lasting guards, quest start facts) ran at the body's entry,
    /// outside every region, so no pass re-applies them.
    fn head(&mut self, id: &str, entry: Facts, region: crate::loop_walk::Region<'_>) -> Facts {
        use crate::loop_walk::{WalkKind, head_fixpoint};
        let bound = entry.own.len() + 1;
        head_fixpoint(
            WalkKind::Facts,
            entry,
            bound,
            |h| {
                let pending = std::mem::take(&mut self.pending);
                let probing = self.probing.replace(id.to_string());
                let probe = std::mem::replace(&mut self.probe, true);
                let mut flow = Some(h.clone());
                for part in region.parts() {
                    self.walk(part, &mut flow);
                }
                let back = self.pending.remove(id);
                self.pending = pending;
                self.probing = probing;
                self.probe = probe;
                back
            },
            &MustHead,
        )
    }

    fn jump(&mut self, to: &str, flow: Flow) {
        let Some(facts) = flow else {
            return;
        };
        match self.pending.entry(to.to_string()) {
            Entry::Vacant(v) => {
                v.insert(facts);
            }
            Entry::Occupied(mut o) => o.get_mut().retain(|f| facts.contains_key(f)),
        }
    }

    fn walk(&mut self, nodes: &[Node], flow: &mut Flow) {
        for (i, node) in nodes.iter().enumerate() {
            if self.probe {
                crate::loop_walk::probe_node(crate::loop_walk::WalkKind::Facts);
            }
            if let Some(id) = crate::loop_walk::label_of(node) {
                self.label(id, &nodes[i + 1..], flow);
                continue;
            }
            match node {
                Node::Line(l) => {
                    // dsl 0.24.0 §4: an unguarded line is its own slot —
                    // `W-CAST-ABSENT` reads the facts guaranteed there.
                    match &l.when {
                        Some(when) => self.record(when, flow),
                        None => self.record_span(l.span, flow),
                    }
                }
                Node::Directive(d) => self.directive(d, flow),
                Node::Assert(a) => {
                    // dsl 0.25.0 §1: the set an `::assert` meets —
                    // `E-FACT-EXCLUSIVE` reads it.
                    self.record_span(a.span, flow);
                    match &a.when {
                        // dsl 0.26.0 §4: a guarded assert may be skipped —
                        // never a Must fact; what it displaces is gone
                        // either way (the meet of both routes).
                        Some(when) => {
                            self.record(when, flow);
                            let mut taken = flow.clone();
                            self.assume(when, &mut taken);
                            self.assert(a, &mut taken);
                            meet(flow, taken);
                        }
                        None => self.assert(a, flow),
                    }
                }
                Node::Retract(r) => {
                    // dsl 0.26.0 §4: a guarded retract may run — it removes
                    // what it matches from the Must set exactly as one that
                    // always runs.
                    if let Some(when) = &r.when {
                        self.record(when, flow);
                    }
                    self.retract(r, flow);
                }
                Node::Branch(b) => self.branch(&b.choices, flow),
                Node::Hub(h) => self.hub(h, flow),
                Node::Match(m) => self.match_arms(m, flow),
                Node::On(o) => {
                    // 0.50.0 §5.4 (S3 re-review): a `questComplete` /
                    // `questFailed` handler of the walked quest starts from
                    // its grant point's set, independently of its siblings:
                    // the engine grants once, judges every handler's guard,
                    // then runs the selected bodies in order. A fact any
                    // handler of the event (itself included) may remove is
                    // therefore not Must at its start. Under a `judge:
                    // before` occasion the bodies run only after the
                    // occasion's beats, other quests' grants and handlers
                    // and the cadence's season openings (#203), so neither
                    // its `when=` nor its quest's `start=` (#205: a season
                    // opening also resets a same-season quest, yet the
                    // selected body still runs) contributes a fact that may
                    // be removed meanwhile ([`Root::outlasts_deferral`]).
                    let point = match o.event.as_str() {
                        "questComplete" => Some(GrantPoint::QuestComplete),
                        "questFailed" => Some(GrantPoint::QuestFailed),
                        _ => None,
                    };
                    let lifecycle = point.filter(|_| self.quest.is_some());
                    let mut body = match lifecycle {
                        Some(p) => self.lifecycle.get(&p).cloned().flatten().map(|mut b| {
                            let seeds = Arc::clone(&b.seeds);
                            b.retain(|f| seeds.contains_key(f) || self.root.outlasts_deferral(f));
                            b
                        }),
                        None => Some(self.body_base.clone()),
                    };
                    let writes = lifecycle
                        .and_then(|p| self.handler_writes.get(&p))
                        .cloned()
                        .unwrap_or_default();
                    self.remove_writes(&writes, &mut body);
                    if let Some(when) = &o.when {
                        match lifecycle {
                            Some(_) => self.assume_lasting(when, &mut body),
                            None => self.assume(when, &mut body),
                        }
                        self.remove_writes(&writes, &mut body);
                    }
                    self.walk(&o.body, &mut body);
                }
                Node::Objective(o) => {
                    let base = Some(self.body_base.clone());
                    self.record(&o.done, &base);
                    if let Some(when) = &o.visible_when {
                        self.record(when, &base);
                    }
                    for deadline in o.by.iter().chain(&o.until) {
                        self.record(deadline, &base);
                    }
                    let mut body = base;
                    self.assume(&o.done, &mut body);
                    // 0.50.0 §5.4: the objective's grants run at its `done`.
                    let grants = std::mem::take(&mut self.grants);
                    for g in grants.objective(o) {
                        self.apply_grant(g, &mut body, true);
                    }
                    self.grants = grants;
                    self.walk(&o.body, &mut body);
                }
                Node::Set(_) | Node::Timeline(_) => {}
            }
        }
    }

    /// 0.50.0 §5.4: the reward grants of `quest` at its completion
    /// (`QuestComplete`) or failure (`QuestFailed`), applied to `flow` in
    /// grant order. At completion the objective grants of its required
    /// objectives (every one, unless `complete="any"`) ran earlier, at each
    /// objective's `done`: what they may remove stays removed.
    fn complete(&mut self, quest: &Quest, point: GrantPoint, flow: &mut Flow) {
        let grants = std::mem::take(&mut self.grants);
        if point == GrantPoint::QuestComplete && !quest.completes_on_any() {
            for (o, owned) in grants.objectives() {
                if o.optional {
                    continue;
                }
                for g in owned {
                    self.apply_grant(g, flow, false);
                }
            }
        }
        for g in grants.at(point) {
            self.apply_grant(g, flow, true);
        }
        self.grants = grants;
    }

    /// The Must transfer of one reward effect (0.50.0 §5.4): it may run, so
    /// it removes what it may remove — a retract, guarded or not, what it
    /// matches; an assert, what it displaces — and adds nothing. A reward's
    /// assert is never Must: a `judge: before` occasion defers lifecycle
    /// handlers, so other quests' rewards and beats may run between a grant
    /// and any later read. `at_grant`: `flow` is the set at the grant point
    /// itself, so the reward's slots (its `kind=`, for `E-FACT-EXCLUSIVE`,
    /// and its `when=`) are recorded; an objective grant replayed at the
    /// quest's completion is judged at its own objective.
    fn apply_grant(&mut self, g: &GrantEffect<'_>, flow: &mut Flow, at_grant: bool) {
        if g.order.effect == 0 && at_grant {
            self.record_span(g.reward.kind_span, flow);
        }
        let Some((pattern, assert)) = g.fact() else {
            return;
        };
        if let (Some(when), true) = (g.guard(), at_grant) {
            self.record(when, flow);
        }
        self.remove_write(pattern, assert, flow);
    }

    /// Remove from `flow` every fact `writes` may remove ([`Self::remove_write`]).
    fn remove_writes(&self, writes: &[(FactPattern, bool)], flow: &mut Flow) {
        for (pattern, assert) in writes {
            self.remove_write(pattern, *assert, flow);
        }
    }

    /// Remove from `flow` every fact one write may remove: what a retract
    /// matches, and what an assert displaces (it may run), keeping nothing
    /// an assert would add. What stays keeps its own provenance: the assert
    /// is applied to a copy, which only decides membership.
    fn remove_write(&self, pattern: &FactPattern, assert: bool, flow: &mut Flow) {
        if assert {
            let mut after = flow.clone();
            self.assert_pattern(pattern, 0, &mut after);
            if let (Some(facts), Some(after)) = (flow.as_mut(), after) {
                facts.retain(|g| after.contains_key(g));
            }
        } else {
            self.retract_pattern(pattern, flow);
        }
    }

    fn directive(&mut self, d: &Directive, flow: &mut Flow) {
        use lute_manifest::core::{END_DIRECTIVE, JUMP_DIRECTIVE};
        match d.tag.as_str() {
            END_DIRECTIVE => {
                let ended = flow.take();
                if !self.probe {
                    meet(&mut self.exit, ended);
                }
            }
            JUMP_DIRECTIVE => {
                use crate::loop_walk::JumpRoute;
                let to = crate::loop_walk::jump_target(d);
                match (JumpRoute::of(d), to) {
                    (JumpRoute::Bounded(when), to) => {
                        if let Some(when) = when {
                            self.record(when, flow);
                        }
                        // A back edge: its set reaches the head only in a
                        // probe pass of that head; it falls through.
                        if let Some(to) = to.filter(|to| self.probing.as_deref() == Some(*to)) {
                            let mut sent = flow.clone();
                            if let Some(when) = when {
                                self.assume(when, &mut sent);
                            }
                            self.jump(to, sent);
                        }
                    }
                    (JumpRoute::Guarded(when), to) => {
                        self.record(when, flow);
                        if let Some(to) = to {
                            let mut jumped = flow.clone();
                            self.assume(when, &mut jumped);
                            self.jump(to, jumped);
                        }
                    }
                    (JumpRoute::Away, Some(to)) => {
                        let jumped = flow.take();
                        self.jump(to, jumped);
                    }
                    (JumpRoute::Away, None) => {}
                }
            }
            _ => {
                if let Some(when) = &d.when {
                    self.record(when, flow);
                }
                // dsl 0.26.0 §3.2: a `::use` is the slot of the `@@p:` lines
                // it speaks (`W-CAST-ABSENT`), under its own guard.
                if d.tag == "use" {
                    match &d.when {
                        Some(when) => {
                            let mut inner = flow.clone();
                            self.assume(when, &mut inner);
                            self.record_span(d.span, &inner);
                        }
                        None => self.record_span(d.span, flow),
                    }
                }
                // dsl 0.27.0 §4: a call's declared fact effects are its
                // `::retract`s then `::assert`s; a guarded call may be
                // skipped (the meet of both routes, as a guarded assert).
                if let Some(facts) =
                    crate::directive_facts::lookup(self.root.vocab.effect_directives(), d)
                {
                    let apply = |walk: &Self, flow: &mut Flow| {
                        for p in &facts.retracts {
                            walk.retract_pattern(p, flow);
                        }
                        for p in &facts.asserts {
                            walk.assert_pattern(p, d.span.line, flow);
                        }
                    };
                    // `E-FACT-EXCLUSIVE` reads the set the call meets.
                    match &d.when {
                        Some(when) => {
                            let mut taken = flow.clone();
                            self.assume(when, &mut taken);
                            if d.tag != "use" {
                                self.record_span(d.span, &taken);
                            }
                            apply(self, &mut taken);
                            meet(flow, taken);
                        }
                        None => {
                            self.record_span(d.span, flow);
                            apply(self, flow);
                        }
                    }
                }
            }
        }
    }

    fn assert(&self, a: &Assert, flow: &mut Flow) {
        self.assert_pattern(&a.pattern, a.span.line, flow);
    }

    /// The Must transfer of asserting `pattern` (at `line` of this walk's
    /// document) — an `::assert`'s, or a directive's declared one.
    fn assert_pattern(&self, pattern: &FactPattern, line: u32, flow: &mut Flow) {
        let Some(facts) = flow else {
            return;
        };
        facts.retain(|g| !self.root.is_derived(&g.relation));
        // An `occasion.target` write names one member of its domain, not
        // known here: every instance may displace, none is guaranteed.
        if crate::target_writes::has_target(pattern) {
            for fact in self.root.vocab.asserted_facts(pattern) {
                facts.retain(|g| !self.root.displaces(&fact, g));
            }
            return;
        }
        let Some(fact) = GroundFact::from_pattern(pattern) else {
            return;
        };
        if self.root.is_derived(&fact.relation) {
            return; // `E-DERIVED-WRITE`'s problem
        }
        facts.retain(|g| !self.root.displaces(&fact, g));
        if self.trackable(&fact) {
            facts.insert(
                fact,
                Provenance::Assert {
                    path: self.path.to_path_buf(),
                    line,
                },
            );
        }
    }

    fn retract(&self, r: &Retract, flow: &mut Flow) {
        self.retract_pattern(&r.pattern, flow);
    }

    /// The Must transfer of retracting `pattern` (`_` = any).
    fn retract_pattern(&self, pattern: &FactPattern, flow: &mut Flow) {
        let Some(facts) = flow else {
            return;
        };
        facts.retain(|g| !self.root.is_derived(&g.relation));
        if let Some(q) = QueryPattern::from_fact_pattern(pattern) {
            facts.retain(|g| !q.matches(g));
        }
    }

    fn branch(&mut self, choices: &[Choice], flow: &mut Flow) {
        let pre = flow.clone();
        let mut join: Flow = None;
        let mut unconditional = false;
        for c in choices {
            let mut arm = pre.clone();
            match &c.when {
                Some(when) => self.guard(when, &mut arm),
                None => unconditional = true,
            }
            self.walk(&c.body, &mut arm);
            meet(&mut join, arm);
        }
        if !unconditional {
            meet(&mut join, pre);
        }
        *flow = join;
    }

    /// Zero or more rounds of the hub body: the greatest fixpoint
    /// `X = pre ∩ ⋂ arm_out(X)`, where a non-`exit` arm's out runs on
    /// through the hub's `<return>` block (dsl 0.28.0 §5) before the next
    /// round. Every transfer function is monotone and the sets finite, so
    /// the descending sequence converges.
    fn hub(&mut self, h: &Hub, flow: &mut Flow) {
        let pre = flow.clone();
        let mut x = pre.clone();
        loop {
            let mut next = pre.clone();
            for c in &h.choices {
                let mut arm = x.clone();
                if let Some(when) = &c.when {
                    self.guard(when, &mut arm);
                }
                self.walk(&c.body, &mut arm);
                let exit = c
                    .attrs
                    .iter()
                    .find(|a| a.key == "exit")
                    .and_then(|a| a.value.flag());
                if let (Some(r), false) = (&h.on_return, exit.unwrap_or(false)) {
                    self.walk(&r.body, &mut arm);
                }
                meet(&mut next, arm);
            }
            if same(&next, &x) {
                break;
            }
            x = next;
        }
        *flow = x;
    }

    fn match_arms(&mut self, m: &Match, flow: &mut Flow) {
        let pre = flow.clone();
        let mut join: Flow = None;
        for arm in &m.arms {
            let mut a = pre.clone();
            match arm {
                Arm::When { test, body, .. } => {
                    self.guard(test, &mut a);
                    self.walk(body, &mut a);
                }
                Arm::Otherwise { body, .. } => self.walk(body, &mut a),
            }
            meet(&mut join, a);
        }
        if m.arms.is_empty() || !crate::match_check::is_exhaustive(m, self.schema) {
            meet(&mut join, pre);
        }
        *flow = join;
    }
}

/// The top-level `&&` conjuncts of `e`, in order.
fn conjuncts<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    if let Expr::Call(c) = e
        && c.func_name == op::LOGICAL_AND
        && c.target.is_none()
        && c.args.len() == 2
    {
        conjuncts(&c.args[0].expr, out);
        conjuncts(&c.args[1].expr, out);
        return;
    }
    out.push(e);
}

/// The ground fact of a `holds(F)` conjunct.
fn held_fact(e: &Expr) -> Option<GroundFact> {
    let Expr::Call(c) = e else {
        return None;
    };
    if c.func_name != "holds" || !crate::cel_resolve::is_profile_fact_query(c) {
        return None;
    }
    QueryPattern::from_call(c)?.ground()
}

/// `entry.X.read` / `entry.X.everRead` as a conjunct — bare or `== true` —
/// as `(X, is_ever_read)`.
fn entry_read(e: &Expr) -> Option<(String, bool)> {
    let e = match e {
        Expr::Call(c)
            if c.func_name == op::EQUALS
                && c.target.is_none()
                && c.args.len() == 2
                && matches!(
                    c.args[1].expr,
                    Expr::Literal(cel_parser::reference::Val::Boolean(true))
                ) =>
        {
            &c.args[0].expr
        }
        other => other,
    };
    let path = crate::cel_paths::select_path(e)?;
    let id = lute_manifest::semantics::cel_paths::reserved_entry_id(&path)?.to_string();
    Some((id, crate::cel_paths::is_entry_ever_read(&path)))
}
