//! Objectives whose completing beats have finite clock windows.

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::{PLAIN, Settle, build, parse, positions};
use crate::cel_expand::DefTable;
use crate::check::FoldedEnv;
use crate::decide::DecideCtx;
use crate::project_doc::ProjectDoc;
use cel_parser::ast::Expr;
use lute_core_span::{Diagnostic, Severity, Span};
use lute_manifest::clock::{ClockAt, ClockDecl};
use lute_syntax::ast::{ClipNode, Node, Objective};

/// `W-OBJECTIVE-STRANDED`: a required objective only beats with finite clock
/// windows can complete ([`completes_outside_beats`]), with no deadline to
/// turn a missed window into a failure. Conservative: an unclocked `when`
/// leaves an open path.
pub const W_OBJECTIVE_STRANDED: &str = "W-OBJECTIVE-STRANDED";

/// `W-SLOT-CONTENTION`: required objectives in one run compete for the same
/// single clock position, and every beat that can complete either consumes time.
pub const W_SLOT_CONTENTION: &str = "W-SLOT-CONTENTION";

/// One deterministic projection of an objective onto declared clock slots.
#[derive(Clone, Debug)]
pub struct ObjectiveSlotResult {
    pub quest: String,
    pub objective: String,
    pub declared_windows: Vec<lute_manifest::clock::ClockAt>,
    pub candidate_beats: Vec<(String, Span)>,
    pub verdict: Option<&'static str>,
}

/// Build the shared per-objective slot result used by both legacy warnings and
/// project constraint projections. No path search is performed.
pub fn project_objective_slot_results(
    docs: &[ProjectDoc<'_>],
    foldeds: &[&FoldedEnv],
) -> Vec<ObjectiveSlotResult> {
    let beats = crate::beats::project_beats(docs, foldeds);
    // Each beat's writes, once: objectives × beats lookups below would
    // otherwise rescan every document per pair.
    let writes = project_writes(docs, foldeds, &beats);
    let mut out = Vec::new();
    for (item, folded) in docs.iter().zip(foldeds) {
        let path = item.path;
        let doc = item.doc;
        let Some(clock) = folded.env.state.clock() else {
            continue;
        };
        for q in &doc.quests {
            for node in &q.body {
                let Node::Objective(o) = node else { continue };
                if o.optional || o.id.is_empty() {
                    continue;
                }
                let candidates = objective_completion_beats(o, folded, &beats, &writes.by_beat);
                let mut windows = Vec::new();
                let mut candidate_beats = Vec::new();
                let mut bounded = true;
                for beat in candidates {
                    let Some(window) = bounded_window(beat, clock) else {
                        bounded = false;
                        break;
                    };
                    windows.extend(window);
                    candidate_beats.push((beat.id.clone(), beat.anchor));
                }
                windows.sort();
                windows.dedup();
                let verdict = if !bounded || windows.is_empty() {
                    None
                } else if o.until.is_none() && o.by.is_none() {
                    Some(W_OBJECTIVE_STRANDED)
                } else {
                    Some("holds")
                };
                let _ = path;
                out.push(ObjectiveSlotResult {
                    quest: q.id.clone(),
                    objective: o.id.clone(),
                    declared_windows: windows,
                    candidate_beats,
                    verdict,
                });
            }
        }
    }
    out.sort_by(|a, b| (&a.quest, &a.objective).cmp(&(&b.quest, &b.objective)));
    out
}

fn visited_ids(raw: &str, defs: &DefTable<'_>) -> BTreeSet<String> {
    let mut arena = lute_cel::CelArena::default();
    let Some(ided) = parse(raw, defs, &mut arena) else {
        return BTreeSet::new();
    };
    fn walk(e: &Expr, out: &mut BTreeSet<String>) {
        match e {
            Expr::Call(c) => {
                if let Some(id) = crate::cel_resolve::visited_call_target(c) {
                    out.insert(id.to_string());
                }
                if let Some(t) = &c.target {
                    walk(&t.expr, out);
                }
                for a in &c.args {
                    walk(&a.expr, out);
                }
            }
            Expr::Select(s) => walk(&s.operand.expr, out),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(&ided.expr, &mut out);
    out
}

fn done_paths(raw: &str, defs: &DefTable<'_>) -> BTreeSet<String> {
    let mut arena = lute_cel::CelArena::default();
    let Some(ided) = parse(raw, defs, &mut arena) else {
        return BTreeSet::new();
    };
    crate::cel_paths::collect_path_uses(&ided.expr)
        .into_iter()
        .map(|u| u.path)
        .collect()
}

/// The state paths the project writes, as the objective window rules read
/// them.
struct ProjectWrites {
    /// Per beat, aligned with `beats`: its `::set` and `into=` paths.
    by_beat: Vec<BTreeSet<String>>,
    /// Paths written by anything else: a scene that is no beat, a quest, an
    /// entry or bundle beat with no `on`, or a directive's declared
    /// `effects.writes`.
    elsewhere: BTreeSet<String>,
}

fn project_writes(
    docs: &[ProjectDoc<'_>],
    foldeds: &[&FoldedEnv],
    beats: &[crate::beats::ProjectBeat<'_>],
) -> ProjectWrites {
    use crate::beats::ProjectBeatKind as Kind;
    let mut by_beat = vec![BTreeSet::new(); beats.len()];
    let mut elsewhere = BTreeSet::new();
    for (item, folded) in docs.iter().zip(foldeds) {
        let doc = item.doc;
        // A component's body writes nothing where it is declared: each
        // `::use`'s writes are already spliced into its host.
        if crate::meta::infer_meta_kind_from_shape(&doc.meta, true)
            == Some(crate::meta::MetaKind::Component)
        {
            continue;
        }
        let beat_at = |kind: Kind, unit: usize| {
            beats.iter().position(|pb| {
                pb.path == item.path && pb.kind == kind && (kind == Kind::Scene || pb.unit == unit)
            })
        };
        let scene = beat_at(Kind::Scene, 0);
        let units = doc
            .sections
            .iter()
            .map(|s| (scene, &s.body))
            .chain(doc.quests.iter().map(|q| (None, &q.body)))
            .chain(
                doc.entries
                    .iter()
                    .map(|e| (beat_at(Kind::Entry, e.span.byte_start), &e.body)),
            )
            .chain(
                doc.beats
                    .iter()
                    .map(|b| (beat_at(Kind::Bundle, b.span.byte_start), &b.body)),
            );
        for (beat, body) in units {
            let own = match beat {
                Some(i) => &mut by_beat[i],
                None => &mut elsewhere,
            };
            let mut by_directive = Vec::new();
            collect_writes(body, folded, own, &mut by_directive);
            elsewhere.extend(by_directive);
        }
    }
    ProjectWrites { by_beat, elsewhere }
}

/// The paths `nodes` write by `::set` or `<choice into>` into `out`, and
/// those a directive's `effects.writes` declares into `by_directive`.
fn collect_writes(
    nodes: &[Node],
    folded: &FoldedEnv,
    out: &mut BTreeSet<String>,
    by_directive: &mut Vec<String>,
) {
    let mut directive = |d: &lute_syntax::ast::Directive| {
        let effects = folded
            .snapshot
            .directive(&d.tag)
            .and_then(|decl| decl.effects.as_ref());
        by_directive.extend(
            effects
                .iter()
                .flat_map(|e| &e.writes)
                .filter_map(|w| crate::permissions::resolve_path(&w.scope, &w.path, &d.attrs)),
        );
    };
    crate::cast::visit(nodes, &mut |node| match node {
        Node::Set(s) => {
            out.insert(s.path.clone());
        }
        Node::Directive(d) => directive(d),
        Node::Timeline(t) => {
            for clip in t.tracks.iter().flat_map(|tr| &tr.clips) {
                match &clip.node {
                    ClipNode::Set(s) => {
                        out.insert(s.path.clone());
                    }
                    ClipNode::Directive(d) => directive(d),
                }
            }
        }
        Node::Branch(b) => out.extend(into_paths(&b.choices)),
        Node::Hub(h) => out.extend(into_paths(&h.choices)),
        _ => {}
    });
}

fn into_paths(choices: &[lute_syntax::ast::Choice]) -> impl Iterator<Item = String> + '_ {
    choices
        .iter()
        .filter_map(|c| crate::cast::literal_attr(&c.attrs, "into"))
        .map(|(path, _)| path.to_string())
}

/// Whether `o` can be done without any beat the window rule reads: its `done`
/// already holds on the schema defaults, or reads no state path and visits no
/// scene (the engine judges it whatever plays), or something unmodelled can
/// make it true — a relational query, a visit of a node that is no beat, or a
/// state path that content does not own, that no beat writes, or that is also
/// written outside every beat.
fn completes_outside_beats(
    o: &Objective,
    folded: &FoldedEnv,
    beats: &[crate::beats::ProjectBeat<'_>],
    writes: &ProjectWrites,
) -> bool {
    if crate::spent_by::holds_on_defaults(folded, &o.done.raw, o.span) {
        return true;
    }
    let defs = DefTable {
        bodies: &folded.def_bodies,
        params: &folded.env.def_params,
    };
    let mut arena = lute_cel::CelArena::default();
    let Some(ided) = parse(&o.done.raw, &defs, &mut arena) else {
        return true;
    };
    fn unmodelled(e: &Expr, beats: &[crate::beats::ProjectBeat<'_>]) -> bool {
        match e {
            Expr::Call(c) => {
                if let Some(id) = crate::cel_resolve::visited_call_target(c) {
                    return !beats.iter().any(|pb| pb.id == id);
                }
                crate::cel_resolve::is_profile_fact_query(c)
                    || c.target
                        .as_ref()
                        .is_some_and(|t| unmodelled(&t.expr, beats))
                    || c.args.iter().any(|a| unmodelled(&a.expr, beats))
            }
            Expr::Select(s) => unmodelled(&s.operand.expr, beats),
            _ => false,
        }
    }
    if unmodelled(&ided.expr, beats) {
        return true;
    }
    let paths = crate::cel_paths::collect_path_uses(&ided.expr);
    if paths.is_empty() {
        return visited_ids(&o.done.raw, &defs).is_empty();
    }
    paths.iter().any(|u| {
        crate::set_op::classify_write(&u.path, &folded.env.state)
            != crate::set_op::WriteOwner::Content
            || writes.elsewhere.contains(&u.path)
            || !writes.by_beat.iter().any(|w| w.contains(&u.path))
    })
}

fn bounded_window<'a>(
    pb: &crate::beats::ProjectBeat<'a>,
    clock: &ClockDecl,
) -> Option<Vec<ClockAt>> {
    let raw = pb.when.as_deref().filter(|w| !w.trim().is_empty())?;
    let defs = DefTable {
        bodies: &pb.folded.def_bodies,
        params: &pb.folded.env.def_params,
    };
    let params = Default::default();
    let ctx = DecideCtx {
        schema: &pb.folded.env.state,
        dollar: None,
        params: &params,
        facts: None,
    };
    let mut arena = lute_cel::CelArena::default();
    let ided = parse(raw, &defs, &mut arena)?;
    let f = build(&ided.expr, &ctx, clock, &PLAIN);
    if f.clock_atoms() == 0 {
        return None;
    }
    let all = positions(clock, &pb.folded.env.state, &[&f], false)?;
    let may: Vec<_> = all
        .into_iter()
        .filter(|at| f.eval(clock, *at, Settle::Within) != Some(false))
        .collect();
    (!may.is_empty()).then_some(may)
}

fn objective_completion_beats<'a>(
    o: &Objective,
    folded: &'a FoldedEnv,
    beats: &'a [crate::beats::ProjectBeat<'a>],
    beat_paths: &[BTreeSet<String>],
) -> Vec<&'a crate::beats::ProjectBeat<'a>> {
    let defs = DefTable {
        bodies: &folded.def_bodies,
        params: &folded.env.def_params,
    };
    let visited = visited_ids(&o.done.raw, &defs);
    let paths = done_paths(&o.done.raw, &defs);
    beats
        .iter()
        .zip(beat_paths)
        .filter(|(pb, set)| {
            o.on.as_ref().is_some_and(|(on, _)| pb.on == on)
                || visited.contains(&pb.id)
                || !paths.is_disjoint(set)
        })
        .map(|(pb, _)| pb)
        .collect()
}

fn run_tier(q: &lute_syntax::ast::Quest) -> bool {
    q.tier
        .as_ref()
        .is_some_and(|(t, _)| t == "run" || t.starts_with("season:"))
}

/// Run W-OBJECTIVE-STRANDED and W-SLOT-CONTENTION over one project root.
pub fn check_project_objective_clock_windows(
    docs: &[ProjectDoc<'_>],
    foldeds: &[&FoldedEnv],
) -> Vec<(PathBuf, Diagnostic)> {
    let beats = crate::beats::project_beats(docs, foldeds);
    // Each beat's writes, once: objectives × beats lookups below would
    // otherwise rescan every document per pair.
    let writes = project_writes(docs, foldeds, &beats);
    let mut out = Vec::new();
    let mut parents = std::collections::BTreeMap::<String, String>::new();
    for item in docs {
        let doc = item.doc;
        for q in &doc.quests {
            for node in &q.body {
                if let Node::Objective(o) = node
                    && let Some(child) = &o.quest
                {
                    parents.entry(child.clone()).or_insert_with(|| q.id.clone());
                }
            }
        }
    }
    let tree_root = |id: &str| {
        let mut root = id.to_string();
        let mut seen = BTreeSet::new();
        while let Some(parent) = parents.get(&root) {
            if !seen.insert(root.clone()) {
                break;
            }
            root = parent.clone();
        }
        root
    };
    let mut singletons: Vec<(PathBuf, String, bool, Span, ClockAt)> = Vec::new();
    for (item, folded) in docs.iter().zip(foldeds) {
        let path = item.path;
        let doc = item.doc;
        let Some(clock) = folded.env.state.clock() else {
            continue;
        };
        for q in &doc.quests {
            for node in &q.body {
                let Node::Objective(o) = node else { continue };
                if o.optional || o.id.is_empty() {
                    continue;
                }
                let has_deadline = o.until.as_ref().is_some_and(|x| !x.raw.trim().is_empty())
                    || o.by.as_ref().is_some_and(|x| !x.raw.trim().is_empty());
                let candidates = objective_completion_beats(o, folded, &beats, &writes.by_beat);
                if candidates.is_empty() {
                    continue;
                }
                let mut windows = Vec::new();
                let mut bounded = true;
                for pb in candidates {
                    let Some(window) = bounded_window(pb, clock) else {
                        bounded = false;
                        break;
                    };
                    windows.push((pb, window));
                }
                if !bounded || windows.is_empty() {
                    continue;
                }
                let positions: BTreeSet<ClockAt> = windows
                    .iter()
                    .flat_map(|(_, w)| w.iter().copied())
                    .collect();
                let Some(first) = positions.iter().next().copied() else {
                    continue;
                };
                let reset = run_tier(q);
                // 0.41.0 §3.4: a quest that re-arms (run/season tier, or a
                // `rearm=`) retries the objective, and one something other
                // than these beats can complete is not stranded by them.
                let rearms = reset || q.rearm.as_ref().is_some_and(|r| !r.raw.trim().is_empty());
                if !has_deadline && !rearms && !completes_outside_beats(o, folded, &beats, &writes)
                {
                    let mut diagnostic = crate::reachability::diag(
                        W_OBJECTIVE_STRANDED,
                        Severity::Warning,
                        format!(
                            "required objective `{}` can only be completed by beats whose clock \
                             windows close at {}; it has no `until=` or `by=` — add `until=` or \
                             `by=` so a missed window fails it (evidence: bounded — declared \
                             clock windows of those beats, no path search) (dsl 0.31.0 §3)",
                            o.id,
                            clock.describe(positions.last().copied().unwrap_or(first)),
                        ),
                        o.span,
                    );
                    if let Some(crate::evidence::DiagnosticClass::Analysis { evidence }) =
                        crate::evidence::classification(W_OBJECTIVE_STRANDED)
                    {
                        diagnostic.evidence = Some(evidence);
                    }
                    out.push((path.to_path_buf(), diagnostic));
                }
                if positions.len() == 1
                    && windows
                        .iter()
                        .all(|(pb, w)| pb.advances.is_some() && w.len() == 1)
                {
                    singletons.push((path.to_path_buf(), q.id.clone(), reset, o.span, first));
                }
            }
        }
    }
    for i in 0..singletons.len() {
        for j in i + 1..singletons.len() {
            let (path_a, quest_a, run_a, span_a, pos_a) = &singletons[i];
            let (path_b, quest_b, run_b, span_b, pos_b) = &singletons[j];
            if tree_root(quest_a) != tree_root(quest_b) || !run_a || !run_b || pos_a != pos_b {
                continue;
            }
            let Some(clock) = foldeds.iter().find_map(|f| f.env.state.clock()) else {
                continue;
            };
            let message = format!(
                "required objectives in quest `{}` contend for the same only clock position {}: \
                 each can complete only by an `advances` beat there (dsl 0.31.0 §4)",
                quest_a,
                clock.describe(*pos_a)
            );
            for (path, span) in [(path_a, span_a), (path_b, span_b)] {
                let mut diagnostic = crate::reachability::diag(
                    W_SLOT_CONTENTION,
                    Severity::Warning,
                    message.clone(),
                    *span,
                );
                if let Some(crate::evidence::DiagnosticClass::Analysis { evidence }) =
                    crate::evidence::classification(W_SLOT_CONTENTION)
                {
                    diagnostic.evidence = Some(evidence);
                }
                out.push((path.clone(), diagnostic));
            }
        }
    }
    out
}
