//! The project-level relational guard pass (dsl 0.20.0 §5, §7): every guard
//! slot is re-decided with the root's [`FactEnv`] in scope, and a verdict
//! that only the fact envelope makes decidable is reported through the code
//! that slot already owns —
//!
//! | slot | decides false | decides true |
//! | --- | --- | --- |
//! | `<when test>`, `<choice when>`, `::jump{when}`, content line `when=` | `E-ARM-DEAD` | — |
//! | lore entry `when` | [`E_ENTRY_UNREACHABLE`] | — |
//! | scene beat `when` (dsl 0.21.0) | [`crate::beats::E_BEAT_UNREACHABLE`] | — |
//! | `<objective done>` | `E-OBJECTIVE-UNSATISFIABLE` | — |
//! | required `<objective when>` | `W-OBJECTIVE-HIDDEN` | — |
//! | `<quest start>` / `<quest fail>` | `E-QUEST-UNREACHABLE` | `fail` only |
//!
//! — plus [`W_FACT_GUARANTEED`] on a guard (line `when=`, `<choice when>`,
//! `<when test>`, entry `when`, scene beat `when`) that carries a guaranteed
//! relational query.
//!
//! **Never a duplicate of the per-file pass.** Single-file `check()` decides
//! the same slots with no fact envelope (`reachability.rs`). A slot that
//! already decides WITHOUT facts is that pass's verdict and is skipped here
//! (the relational cause is not load-bearing — `false && holds(x)` is dead
//! because of the literal), and a diagnostic the per-file pass already
//! reported under the same code at the same span is never repeated (an arm
//! subsumed by earlier `is` arms keeps its one `E-ARM-DEAD`). Every message
//! names the facts that decided it and why.
//!
//! **Slot identity.** A guard's must set is looked up by its document path
//! and its own `CelSlot` span ([`crate::fact_env::MustMap`]).

mod eval;
mod exclusive;
mod members;
mod quests;
mod reasons;
mod verdict;
mod walk;

pub use members::{beat_never_for, reconcile_member_matches};
pub use quests::{dead_lifecycle_quests, dead_required_objective_quests};

use std::collections::BTreeMap;
use std::path::Path;

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_syntax::ast::{CelSlot, Document};

use crate::cel_expand::DefTable;
use crate::check::FoldedEnv;
use crate::decide::Decided;
use crate::fact_env::{CountInterval, FactEnv, QueryPattern};
use crate::gates::{Interleaving, SeamVerdict, judged_later};
use crate::match_check::DomainInfo;
pub use crate::reachability::E_ENTRY_UNREACHABLE;
use crate::rel_schema::RelVocab;

/// `W-FACT-GUARANTEED` (dsl 0.20.0 §5): a relational query inside a guard
/// (line `when=`, `<choice when>`, `<when test>`, entry `when`) that is
/// guaranteed on every route to the guard — the condition is redundant.
pub const W_FACT_GUARANTEED: &str = "W-FACT-GUARANTEED";

/// `E-FACT-EXCLUSIVE` (dsl 0.25.0 §1): an `::assert{A(x)}` on a path where a
/// fact of a relation `A` excludes holds on the same arguments.
pub const E_FACT_EXCLUSIVE: &str = "E-FACT-EXCLUSIVE";

/// The relational guard diagnostics of one document (see the module doc).
/// `between` is the root's [`Interleaving`]; `reported` is what the per-file
/// `check()` already reported for this document; a verdict it already carries
/// (same code, same span) is dropped.
pub fn check_fact_guards(
    path: &Path,
    doc: &Document,
    folded: &FoldedEnv,
    env: &FactEnv,
    between: &Interleaving<'_>,
    reported: &[Diagnostic],
) -> Vec<Diagnostic> {
    let params = BTreeMap::new();
    let g = Guards::new(path, folded, env, &params);
    let mut out = Vec::new();
    // dsl 0.28.0: the members a kind or `for=` beat written at `at` runs for.
    let members_at = |at: Span| {
        folded
            .env
            .occasion_scopes
            .members_at(at.byte_start, at.byte_end)
    };
    // dsl 0.28.0: the arms of a kind or `for=` beat's body that can match
    // only members its `when` never holds for — pushed after its body walk.
    let mut member_arms: Vec<Diagnostic> = Vec::new();
    // dsl 0.21.0 §5: a scene beat's `when` — evaluated when its occasion is
    // raised, before the scene runs; the must set there is the scene's entry
    // set (`crate::fact_must`).
    if let Some(when) = folded.typed.beat.as_ref().and_then(|b| b.when.as_ref()) {
        let members = members_at(when.span).or_else(|| {
            folded
                .typed
                .beat
                .as_ref()
                .and_then(|b| b.for_kind.as_ref())
                .and_then(|(_, span)| members_at(*span))
        });
        if let Some(v) = g.eval_when(when, members) {
            if v.newly_false() {
                out.push(v.grade(diag(
                    crate::beats::E_BEAT_UNREACHABLE,
                    Severity::Error,
                    crate::beats::beat_unreachable_message(
                        &crate::beats::scene_beat_name(folded),
                        when.raw.trim(),
                        Some(&g.dead_reasons(&v)),
                    ),
                    when.span,
                )));
            } else {
                if members.is_none() {
                    g.push_guaranteed(&v, "`when` guard", when, &mut out);
                }
                for shot in &doc.sections {
                    member_arms.extend(g.member_arms(doc, &shot.body, when, &v));
                }
            }
        }
    }
    for shot in &doc.sections {
        g.walk(&shot.body, &mut out);
    }
    for quest in &doc.quests {
        g.quest(quest, &mut out);
        g.walk(&quest.body, &mut out);
        g.exclusive_rewards(quest, &folded.snapshot.reward_kinds, &mut out);
    }
    for entry in &doc.entries {
        // dsl 0.28.0: over the entry's own environment.
        let g = g.over(&folded.env_at(entry.span).state);
        if let Some(when) = &entry.when
            && let Some(v) = g.eval_when(when, members_at(entry.span))
        {
            if v.newly_false() {
                out.push(v.grade(diag(
                    E_ENTRY_UNREACHABLE,
                    Severity::Error,
                    format!(
                        "entry `{}` is never eligible: its `when` guard `{}` is provably false \
                             — {} (dsl 0.20.0 §5)",
                        entry.id,
                        when.raw.trim(),
                        g.dead_reasons(&v),
                    ),
                    when.span,
                )));
            } else {
                g.push_guaranteed(&v, "`when` guard", when, &mut out);
                member_arms.extend(g.member_arms(doc, &entry.body, when, &v));
            }
        }
        g.walk(&entry.body, &mut out);
    }
    // dsl 0.23.0 §4: a bundle beat's `when` is a beat `when`.
    let doc_id = folded.typed.id.as_deref().unwrap_or("this document");
    for beat in &doc.beats {
        let g = g.over(&folded.env_at(beat.span).state);
        if let Some(when) = &beat.when
            && let Some(v) = g.eval_when(when, members_at(beat.span))
        {
            if v.newly_false() {
                out.push(v.grade(diag(
                    crate::beats::E_BEAT_UNREACHABLE,
                    Severity::Error,
                    crate::beats::beat_unreachable_message(
                        &crate::bundles::bundle_beat_key(doc_id, &beat.id),
                        when.raw.trim(),
                        Some(&g.dead_reasons(&v)),
                    ),
                    when.span,
                )));
            } else {
                if members_at(beat.span).is_none() {
                    g.push_guaranteed(&v, "`when` guard", when, &mut out);
                }
                member_arms.extend(g.member_arms(doc, &beat.body, when, &v));
            }
        }
        g.walk(&beat.body, &mut out);
    }
    for d in member_arms {
        if !out.iter().any(|x| x.code == d.code && x.span == d.span) {
            out.push(d);
        }
    }
    // dsl 0.27.0 §4: each beat judged under its occasion's gate and the
    // project's `!terminal`, with the fact envelope in scope.
    for b in crate::gates::seam_beats(doc, folded) {
        let apart = between.may_run(folded, &b.on, path, b.unit);
        let Some(seam) = b.seam(folded, apart) else {
            continue;
        };
        // Already dead by its `when` alone — also when `--wip` graded that
        // report to `W-WIP`.
        let without_wip = format!("`{}` without `--wip`", b.code);
        if out.iter().any(|d| {
            d.span == b.span
                && (d.code == b.code || d.code == W_WIP && d.message.contains(&without_wip))
        }) {
            continue;
        }
        let slot = |cond: &str| {
            CelSlot::raw(
                lute_syntax::ast::CelKind::Condition,
                cond.to_string(),
                b.span,
            )
        };
        let dead = |v: &SlotVerdict| v.with == Some(Decided::Bool(false));
        let dead_by = |cond: &str| g.eval(&slot(cond), None).filter(dead);
        // A kind beat's members are not bound into the reading that leaves
        // `occasion.target` unbound.
        let dead_unbound = |cond: &str| -> Option<SlotVerdict> {
            let expanded = g.expand(&slot(cond))?;
            g.eval_bound(&expanded, b.span, None).filter(dead)
        };
        // [`BeatSeam::judge`], keeping the verdicts that decide it.
        let gate: Option<Vec<SlotVerdict>> = seam.gate_conds.iter().map(|c| dead_by(c)).collect();
        let (verdict, vs) = match gate.filter(|vs| !vs.is_empty()) {
            Some(vs) => (SeamVerdict::GateDead, vs),
            None => {
                let members: Option<Vec<SlotVerdict>> = seam
                    .conds
                    .iter()
                    .enumerate()
                    .map(|(i, c)| dead_by(c).or_else(|| dead_unbound(seam.pattern_conds.get(i)?)))
                    .collect();
                match members.filter(|vs| !vs.is_empty()) {
                    Some(vs) => (SeamVerdict::Dead, vs),
                    None => continue,
                }
            }
        };
        // Already dead without the facts: the per-file pass's verdict —
        // unless it left out a `when` this pass joins.
        if apart == judged_later(folded.occasions.get(&b.on))
            && vs.iter().all(|v| v.base == Some(Decided::Bool(false)))
        {
            continue;
        }
        let mut reasons: Vec<String> = Vec::new();
        for v in &vs {
            let r = v.atom_reasons();
            if !r.is_empty() && !reasons.contains(&r) {
                reasons.push(r);
            }
        }
        let mut d = diag(
            b.code,
            Severity::Error,
            seam.message(
                &b.name,
                &b.on,
                b.when.map(|w| w.raw.as_str()),
                verdict,
                Some(&(reasons.join("; ") + &g.closed_note(&vs))),
            ),
            b.span,
        );
        if let Some(v) = vs.iter().find(|v| v.wip) {
            d = v.grade(d);
        }
        out.push(d);
    }
    out.retain(|d| {
        !reported
            .iter()
            .any(|r| r.code == d.code && r.span == d.span)
    });
    out
}

/// One document's resolution environment for the pass: its `@def` table,
/// state schema, and own relational vocabulary, plus the root's envelope.
/// Component params are empty (a project document is never a standalone
/// component self-check), so `params` is always an empty map.
struct Guards<'a> {
    path: &'a Path,
    defs: DefTable<'a>,
    def_types: &'a BTreeMap<String, lute_manifest::types::Type>,
    schema: &'a crate::StateView,
    vocab: &'a RelVocab,
    env: &'a FactEnv,
    params: &'a BTreeMap<String, DomainInfo>,
    /// The members of each kind or `for=` beat of the document.
    scopes: &'a crate::occasion_bind::OccasionScopes,
}

/// One relational query of a guard and its §5 verdict.
enum Atom {
    Holds {
        pattern: QueryPattern,
        verdict: HoldsOutcome,
        /// Under an odd number of `!` — `!holds(P)`.
        negated: bool,
    },
    /// A `count(P) ⋈ n` / `countDistinct(P, V) ⋈ n` comparison the interval
    /// decided; `column` is `countDistinct`'s counted position.
    Count {
        pattern: QueryPattern,
        column: Option<usize>,
        interval: CountInterval,
        value: bool,
        /// Under an odd number of `!`.
        negated: bool,
    },
    /// A count query nothing decided. It holds its place, so that the queries
    /// of one condition line up across the members it is judged for.
    Undecided,
}

/// An owned [`HoldsVerdict`](crate::fact_env::HoldsVerdict); a guaranteed query carries its reason, an
/// impossible one the stable fact that defeats it, if any, an excluded one
/// (dsl 0.25.0 §1) why it cannot hold.
enum HoldsOutcome {
    Impossible(Option<String>),
    Guaranteed(String),
    /// With the relation whose guaranteed fact rules the query out.
    Excluded(String, String),
    Possible,
}

/// A guard decided without and with the fact envelope, plus its relational
/// queries.
struct SlotVerdict {
    base: Option<Decided>,
    with: Option<Decided>,
    atoms: Vec<Atom>,
    /// dsl 0.23.0 §10 (`--wip`): decided under the envelope, but not the
    /// same way under its work-in-progress twin — only producers not written
    /// yet decide the guard.
    wip: bool,
    /// dsl 0.25.0 §1: why pairs of the guard's required `holds` conjuncts
    /// can never hold together (each makes the guard false).
    exclusive: Vec<String>,
    /// dsl 0.25.0 §1: per `!holds(B)` conjunct, why it follows from a
    /// required `holds(A)` of the same guard (it is then redundant).
    redundant: Vec<Option<String>>,
    /// dsl 0.28.0: in a kind or `for=` beat, the verdict of each member with
    /// `occasion.target` bound to it — the whole condition per member, never
    /// one member per conjunct. Empty otherwise.
    members: Vec<(String, SlotVerdict)>,
}

/// whole-project `check --wip`: a dead-guard error (`E-ARM-DEAD`,
/// `E-BEAT-UNREACHABLE`, `E-ENTRY-UNREACHABLE`, `E-OBJECTIVE-UNSATISFIABLE`)
/// reported as a warning because only content not written yet kills it.
pub const W_WIP: &str = "W-WIP";

/// dsl 0.28.0 (T3-66): the error `d` as whole-project `check --wip` reports it —
/// [`W_WIP`], a warning, never an `E-` code at warning severity; the message
/// keeps its sentence and names the code it has without the flag, then
/// `why` the flag spares it.
pub fn wip_warning(mut d: Diagnostic, why: &str) -> Diagnostic {
    d.message = format!("{} — `{}` without `--wip`: {why}", d.message, d.code);
    d.code = W_WIP.to_string();
    d.severity = Severity::Warning;
    d
}

fn diag(code: &str, severity: Severity, message: String, span: Span) -> Diagnostic {
    let evidence = match crate::evidence::classification(code) {
        Some(crate::evidence::DiagnosticClass::Analysis { evidence }) => Some(evidence),
        _ => None,
    };
    Diagnostic {
        code: code.to_string(),
        severity,
        message,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
        evidence,
    }
}
