//! The envelope's declaration tables: gates, sections, prerequisite edges.

use lute_check::meta::canonical_scene_key;
use lute_check::{DefTable, FoldedEnv};
use lute_ir::{CelPair, GateEntry, PrereqEdge, PrereqEdgeEntry};
use lute_syntax::ast::Document;

use crate::{CelPairExt, expand, ir};

/// dsl 0.27.0 §4: every declared occasion gate, occasion-sorted, `@def`s
/// expanded exactly as a beat `when` is ([`expand::expand_beat_when`]);
/// expansion problems are the checker's to report.
pub(crate) fn seam_gates(folded: &FoldedEnv, defs: &DefTable<'_>) -> Vec<GateEntry> {
    folded
        .occasions
        .iter()
        .filter_map(|(name, decl)| {
            let gate = decl.raised_when.as_deref()?.trim();
            (!gate.is_empty()).then(|| GateEntry {
                occasion: name.clone(),
                raised_when: seam_cel(gate, defs),
            })
        })
        .collect()
}

/// A seam condition (a gate, `terminal:`) as the IR's `{cel, expr}` pair,
/// `@def`s expanded — with the author's text beside it when that changed.
pub(crate) fn seam_cel(raw: &str, defs: &DefTable<'_>) -> CelPair {
    let mut slot = lute_syntax::ast::CelSlot::raw(
        lute_syntax::ast::CelKind::Condition,
        raw.to_string(),
        lute_core_span::Span {
            byte_start: 0,
            byte_end: 0,
            line: 0,
            column: 0,
            utf16_range: (0, 0),
        },
    );
    let _ = expand::expand_beat_when(&mut slot, defs);
    CelPair::from_slot(&slot)
}

/// Collect the authored `## ` sections (dsl 0.37.0 §5.3) into the artifact's
/// descriptive `sections` table. The section number is the 1-based DOCUMENT
/// position, matching a `position`'s first segment. A section with neither a
/// heading nor an `{#id}` is skipped, so a document that titles none emits no
/// table at all. Quest documents have no sections (their addressing unit is
/// the `<quest>`), so this returns empty for them.
pub(crate) fn section_entries(doc: &lute_syntax::ast::Document) -> Vec<ir::SectionEntry> {
    doc.sections
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let heading = s.heading.trim();
            let id = s.id.as_ref().map(|(id, _)| id.clone());
            (!heading.is_empty() || id.is_some()).then(|| ir::SectionEntry {
                section: i64::try_from(i).expect("a position is at most isize::MAX") + 1,
                heading: heading.to_string(),
                id,
            })
        })
        .collect()
}

/// Advisory connectivity IR (connectivity spec §2.6, A-hybrid, T13): this
/// document's OWN raw declared `after` / `follows` edge formula(s), parallel to
/// [`rel_entries`](crate::rel_vocab::rel_entries)'s DATA-only lowering (D1 — declarations only, no
/// resolution/evaluation/interpretation). `compile` is single-document with
/// no resolved project root, so this NEVER validates a `visited`/
/// `completed` target, resolves it against any other document, or
/// assembles a project-wide graph — those stay entirely in
/// whole-project `check`/`lute scenario` (T3–T14).
///
/// **Raw means raw**: an entry is emitted whenever the edge slot is
/// AUTHORED (`Some(_)`), including an authored-but-empty `after: ""` /
/// `follows=""` — that entry's formula is then the empty string,
/// verbatim. Deciding an empty string "isn't a declared prerequisite"
/// (`PrereqState::Absent`, `check()`'s §6c gate) is itself an
/// interpretation step, not a raw-declaration fact — it stays entirely on
/// the checker/scenario side (T5/T12 already register attribute PRESENCE,
/// `Some("")` included, as their own node-existence signal). This lowering
/// mirrors ONLY presence, never emptiness-as-absence.
///
/// A scene doc contributes AT MOST ONE entry: its own frontmatter `after:`,
/// keyed by the shared canonical scene key
/// ([`lute_check::meta::canonical_scene_key`], dsl 0.15.0 §2) so authored
/// `id:` and derived legacy joins land on the same identity everywhere. A
/// quest-pack doc contributes ONE `follows` entry per `<quest>` that carries
/// a `follows` attribute (attribute present, any text), keyed by that quest's
/// id. dsl 0.25.0 §3: a lore doc contributes one per bundle `<beat after=…>`,
/// keyed by its canonical `<document id>.<beat id>`. Sorted by `node`
/// (byte-stable determinism).
pub(crate) fn prereq_edge_entries(doc: &Document, folded: &FoldedEnv) -> Vec<PrereqEdgeEntry> {
    let mut out = Vec::new();
    match folded.doc_kind {
        lute_check::DocKind::Scene => {
            if let Some(after) = folded.typed.after.as_deref() {
                // `canonical_scene_key` returns `Some` for every doc that
                // survives the D6 gate (`check()` bounces a missing `id:` AND
                // missing legacy triad); the `unwrap_or_default` is a totality
                // guard, not a real branch — the same string
                // `artifact_meta` stamps as `SceneMeta.id`.
                let node = canonical_scene_key(&folded.typed).unwrap_or_default();
                let span = lute_check::meta::meta_key_span(&doc.meta, "after");
                out.push(PrereqEdgeEntry {
                    node,
                    edge: PrereqEdge::After(after.to_string()),
                    formula: lute_check::parse_prereq(after, span).0,
                });
            }
        }
        lute_check::DocKind::Quest => {
            for quest in &doc.quests {
                if let Some(follows) = quest.follows.as_deref() {
                    out.push(PrereqEdgeEntry {
                        node: quest.id.clone(),
                        edge: PrereqEdge::Follows(follows.to_string()),
                        formula: None,
                    });
                }
            }
        }
        // dsl 0.19.0: an entry is looked up, never scheduled; dsl 0.25.0 §3:
        // a bundle beat's `after=` is a scene's `after:`.
        lute_check::DocKind::Lore => {
            if let Some(doc_id) = folded.typed.id.as_deref() {
                for beat in &doc.beats {
                    if let Some((after, span)) = &beat.after {
                        out.push(PrereqEdgeEntry {
                            node: lute_check::bundle_beat_key(doc_id, &beat.id),
                            edge: PrereqEdge::After(after.clone()),
                            formula: lute_check::parse_prereq(after, *span).0,
                        });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.node.cmp(&b.node));
    out
}
