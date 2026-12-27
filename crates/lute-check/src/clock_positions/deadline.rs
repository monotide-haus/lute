//! `W-DEADLINE-BEFORE-WINDOW`: a deadline that holds before its `done` can.

use std::path::PathBuf;

use super::{Reads, Settle, build, parse, positions};
use crate::cel_expand::DefTable;
use crate::check::FoldedEnv;
use crate::decide::DecideCtx;
use crate::project_doc::ProjectDoc;
use lute_core_span::{Diagnostic, Severity};
use lute_manifest::clock::{ClockAt, ClockDecl};
use lute_syntax::ast::{Node, Objective};

/// `W-DEADLINE-BEFORE-WINDOW`: an objective's `done` can only hold at clock
/// positions where its `by=` deadline already holds, so the deadline fails
/// it before it can be done.
pub const W_DEADLINE_BEFORE_WINDOW: &str = "W-DEADLINE-BEFORE-WINDOW";

/// `W-DEADLINE-BEFORE-WINDOW` across one project root: `docs` parallel to
/// `foldeds`. An objective (not an `on=` one, whose `done` is judged only at
/// its occasion) whose `done` can first hold at some clock position, with a
/// `by=` deadline that holds before then — on arrival at a position, before
/// any of its beats is presented — and at every position `done` could
/// hold. `done` reads clock paths directly, a pure-schedule `holds(…)`
/// through its rules' guards, and `visited('<beat>')` from the earliest
/// position that beat's `when` can hold. Anchored at the `by`.
pub fn check_project_deadline_windows(
    docs: &[ProjectDoc<'_>],
    foldeds: &[&FoldedEnv],
) -> Vec<(PathBuf, Diagnostic)> {
    let params = Default::default();
    let beats = crate::beats::project_beats(docs, foldeds);
    let mut out = Vec::new();
    for (item, folded) in docs.iter().zip(foldeds) {
        let path = item.path;
        let doc = item.doc;
        let Some(clock) = folded.env.state.clock() else {
            continue;
        };
        let defs = DefTable {
            bodies: &folded.def_bodies,
            params: &folded.env.def_params,
        };
        let ctx = DecideCtx {
            schema: &folded.env.state,
            dollar: None,
            params: &params,
            facts: None,
        };
        // The earliest position beat `id` can be eligible at, by its `when`
        // read in its own document.
        let window = |id: &str| -> Option<ClockAt> {
            let mut earliest: Option<ClockAt> = None;
            for pb in beats
                .iter()
                .filter(|pb| pb.id == id && pb.kind != crate::beats::ProjectBeatKind::Entry)
            {
                let bctx = DecideCtx {
                    schema: &pb.folded.env.state,
                    dollar: None,
                    params: &params,
                    facts: None,
                };
                let bdefs = DefTable {
                    bodies: &pb.folded.def_bodies,
                    params: &pb.folded.env.def_params,
                };
                let at = match pb.when_slot.filter(|w| !w.raw.trim().is_empty()) {
                    None => crate::clock::first_at(clock, &folded.env.state),
                    Some(w) => {
                        let mut arena = lute_cel::CelArena::default();
                        let ided = parse(&w.raw, &bdefs, &mut arena)?;
                        let reads = Reads {
                            schedule: Some((&pb.folded.env.rel_vocab, &bdefs)),
                            visited: None,
                            ended: false,
                        };
                        let f = build(&ided.expr, &bctx, clock, &reads);
                        let all = positions(clock, &folded.env.state, &[&f], false)?;
                        *all.iter()
                            .find(|at| f.eval(clock, **at, Settle::Within) != Some(false))?
                    }
                };
                earliest = Some(earliest.map_or(at, |e| e.min(at)));
            }
            earliest
        };
        let reads = Reads {
            schedule: Some((&folded.env.rel_vocab, &defs)),
            visited: Some(&window),
            ended: false,
        };
        for quest in &doc.quests {
            for node in &quest.body {
                let Node::Objective(o) = node else { continue };
                if let Some(message) = deadline_window(o, clock, &defs, &ctx, &reads) {
                    let by = o.by.as_ref().expect("a deadline window needs a `by`");
                    out.push((
                        path.to_path_buf(),
                        crate::reachability::diag(
                            W_DEADLINE_BEFORE_WINDOW,
                            Severity::Warning,
                            message,
                            by.span,
                        ),
                    ));
                }
            }
        }
    }
    out
}

/// The `W-DEADLINE-BEFORE-WINDOW` message for objective `o`, when its
/// deadline holds before its `done` can.
fn deadline_window(
    o: &Objective,
    clock: &ClockDecl,
    defs: &DefTable<'_>,
    ctx: &DecideCtx<'_>,
    reads: &Reads<'_>,
) -> Option<String> {
    let by = o.by.as_ref().filter(|b| !b.raw.trim().is_empty())?;
    if o.on.is_some() || o.done.raw.trim().is_empty() {
        return None;
    }
    let (mut a1, mut a2) = (lute_cel::CelArena::default(), lute_cel::CelArena::default());
    let done = build(&parse(&o.done.raw, defs, &mut a1)?.expr, ctx, clock, reads);
    let deadline = build(&parse(&by.raw, defs, &mut a2)?.expr, ctx, clock, reads);
    let all = positions(clock, ctx.schema, &[&done, &deadline], false)?;
    let may = |at: ClockAt| {
        done.eval(clock, at, Settle::Arrival) != Some(false)
            || done.eval(clock, at, Settle::Within) != Some(false)
    };
    let first_done = *all.iter().find(|at| may(**at))?;
    // Where the deadline first certainly holds: before `done` can.
    let fails = *all
        .iter()
        .find(|at| deadline.eval(clock, **at, Settle::Arrival) == Some(true))?;
    let before = all.iter().take_while(|at| **at < fails).all(|at| !may(*at))
        && done.eval(clock, fails, Settle::Arrival) == Some(false);
    let every = all
        .iter()
        .filter(|at| may(**at))
        .all(|at| deadline.eval(clock, *at, Settle::Within) == Some(true));
    (before && every).then(|| {
        format!(
            "objective `{}` fails before it can be done: its `done` `{}` can first hold at {}, \
             but its deadline `by: {}` already holds at {} — move the deadline after that window",
            o.id,
            o.done.raw.trim(),
            clock.describe(first_done),
            by.raw.trim(),
            clock.describe(fails),
        )
    })
}
