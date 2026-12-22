//! `textDocument/foldingRange` (Task 6.4).
//!
//! A pure function over a parsed [`Document`] (plus the backend's
//! [`lute_core_span::TextIndex`], which owns the byte -> line math) that emits one
//! [`FoldingRange`] per FOLDABLE multi-line region:
//!
//! - every section (`## …` heading, `{#id}` suffix included, through its last
//!   body node);
//! - every `<...>` logic/staging block: `<branch>`, `<match>`, `<timeline>`;
//! - every `<track>` inside a `<timeline>`;
//! - every `<quest>` (dsl 0.2.0 §6.3, a top-level declaration like a section) and
//!   its nested `<on>`/`<objective>` bodies (dsl 0.2.0 §4, §6.4);
//! - every lore `<entry>` (dsl 0.19.0 §3, a top-level declaration like a
//!   quest) and every lore `<beat>` bundle (dsl 0.23.0 §4), with the blocks
//!   nested in their bodies.
//!
//! A region that begins and ends on the SAME source line is not foldable (there
//! is nothing to collapse), so single-line blocks are dropped. `<choice>` /
//! `<when>` / `<otherwise>` bodies are traversed for the nested `<branch>`/
//! `<match>`/`<timeline>` they may contain, but the arm/choice wrappers
//! themselves are not folded — the brief scopes folds to sections, `<...>` blocks,
//! and per-`<track>`, matching the architecture's structural units.
//!
//! ## Why a `TextIndex`
//! A [`FoldingRange`] is line-based: `start_line`/`end_line` are 0-based document
//! lines. A [`lute_core_span::Span`] carries a 1-based start `line`, but its END
//! line must be derived from `byte_end`. Rather than re-count newlines here, we
//! map both endpoints through the same `TextIndex` the backend already built —
//! the one convention the whole crate shares, so no positions ever drift.

use lute_core_span::{Span, TextIndex};
use lute_syntax::ast::{Arm, Document, Node};
use tower_lsp_server::ls_types::{FoldingRange, FoldingRangeKind};

/// Every foldable multi-line region of `doc`, as 0-based line ranges.
///
/// Order follows a depth-first document walk: each section's own range is
/// emitted before the ranges of the blocks nested inside it.
pub fn folding_ranges(doc: &Document, idx: &TextIndex) -> Vec<FoldingRange> {
    let mut out = Vec::new();
    for section in &doc.sections {
        push_fold(&mut out, &section.span, idx);
        fold_nodes(&section.body, idx, &mut out);
    }
    // `<quest>` is a top-level declaration (dsl 0.2.0 §6.3), not a `Node` — it
    // gets its own fold entry point mirroring the section loop above.
    for quest in &doc.quests {
        push_fold(&mut out, &quest.span, idx);
        fold_nodes(&quest.body, idx, &mut out);
    }
    // A lore `<entry>` (dsl 0.19.0 §3) is a top-level declaration like `<quest>`.
    for entry in &doc.entries {
        push_fold(&mut out, &entry.span, idx);
        fold_nodes(&entry.body, idx, &mut out);
    }
    // A lore `<beat>` bundle (dsl 0.23.0 §4) is a top-level declaration like
    // `<entry>`.
    for beat in &doc.beats {
        push_fold(&mut out, &beat.span, idx);
        fold_nodes(&beat.body, idx, &mut out);
    }
    fold_nodes(&doc.screen, idx, &mut out);
    out
}

/// Emit the folds for a body's `<...>` blocks (and their nested blocks).
fn fold_nodes(nodes: &[Node], idx: &TextIndex, out: &mut Vec<FoldingRange>) {
    for node in nodes {
        match node {
            Node::Branch(b) => {
                push_fold(out, &b.span, idx);
                for c in &b.choices {
                    fold_nodes(&c.body, idx, out);
                }
            }
            Node::Match(m) => {
                push_fold(out, &m.span, idx);
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            fold_nodes(body, idx, out);
                        }
                    }
                }
            }
            Node::Timeline(t) => {
                push_fold(out, &t.span, idx);
                for track in &t.tracks {
                    push_fold(out, &track.span, idx);
                }
            }
            Node::Hub(h) => {
                push_fold(out, &h.span, idx);
                for b in h.bodies() {
                    fold_nodes(b, idx, out);
                }
            }
            Node::On(o) => {
                push_fold(out, &o.span, idx);
                fold_nodes(&o.body, idx, out);
            }
            Node::Objective(ob) => {
                push_fold(out, &ob.span, idx);
                fold_nodes(&ob.body, idx, out);
            }
            Node::Element(e) => {
                push_fold(out, &e.span, idx);
                fold_nodes(&e.body, idx, out);
            }
            // Leaf nodes (`:line`, `::directive`, `::set`) are single
            // constructs, not foldable regions.
            Node::Line(_) | Node::Directive(_) | Node::Set(_) => {}
            Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// Push a `region` fold for `span` if it covers more than one line. `start_line`
/// / `end_line` come from the shared `TextIndex` (0-based, de-1-indexed).
fn push_fold(out: &mut Vec<FoldingRange>, span: &Span, idx: &TextIndex) {
    let start_line = idx.position(span.byte_start).line - 1;
    let end_line = idx.position(span.byte_end).line - 1;
    if end_line <= start_line {
        return; // single-line region: nothing to collapse.
    }
    out.push(FoldingRange {
        start_line,
        end_line,
        kind: Some(FoldingRangeKind::Region),
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use lute_syntax::parse;

    /// The full worked example — the fold-count acceptance fixture.
    const MARINA: &str = include_str!("../../../../docs/examples/marina-s01ep02.lute");

    fn folds(text: &str) -> Vec<FoldingRange> {
        let (doc, _) = parse(text);
        folding_ranges(&doc, &TextIndex::new(text))
    }

    /// Independently count the foldable multi-line regions of `doc` by the SAME
    /// structural rule the impl uses, so the assertion is derived, not guessed.
    fn expected_multiline(text: &str) -> (usize, usize, usize, usize, usize) {
        let (doc, _) = parse(text);
        let idx = TextIndex::new(text);
        let ml = |s: &Span| idx.position(s.byte_end).line > idx.position(s.byte_start).line;
        let (mut sections, mut timelines, mut tracks, mut branches, mut matches) = (0, 0, 0, 0, 0);
        for section in &doc.sections {
            if ml(&section.span) {
                sections += 1;
            }
            count_nodes(
                &section.body,
                &idx,
                &mut timelines,
                &mut tracks,
                &mut branches,
                &mut matches,
            );
        }
        (sections, timelines, tracks, branches, matches)
    }

    fn count_nodes(
        nodes: &[Node],
        idx: &TextIndex,
        tl: &mut usize,
        tr: &mut usize,
        br: &mut usize,
        mt: &mut usize,
    ) {
        let ml = |s: &Span| idx.position(s.byte_end).line > idx.position(s.byte_start).line;
        for node in nodes {
            match node {
                Node::Branch(b) => {
                    if ml(&b.span) {
                        *br += 1;
                    }
                    for c in &b.choices {
                        count_nodes(&c.body, idx, tl, tr, br, mt);
                    }
                }
                Node::Match(m) => {
                    if ml(&m.span) {
                        *mt += 1;
                    }
                    for arm in &m.arms {
                        match arm {
                            Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                                count_nodes(body, idx, tl, tr, br, mt);
                            }
                        }
                    }
                }
                Node::Timeline(t) => {
                    if ml(&t.span) {
                        *tl += 1;
                    }
                    for track in &t.tracks {
                        if ml(&track.span) {
                            *tr += 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// ACCEPTANCE: fold count on the marina example. The document contributes
    /// 5 sections + 1 `<timeline>` + 4 `<track>`s + 1 `<branch>` + 1 `<match>` =
    /// 12 foldable multi-line regions. We assert the exact per-category
    /// breakdown (so a regression that drops or double-counts a category is
    /// caught) and the total.
    #[test]
    fn marina_fold_count_is_sections_plus_blocks() {
        let (sections, timelines, tracks, branches, matches) = expected_multiline(MARINA);
        assert_eq!(
            (sections, timelines, tracks, branches, matches),
            (5, 1, 4, 1, 1)
        );
        let expected = sections + timelines + tracks + branches + matches;
        assert_eq!(
            expected, 12,
            "5 sections + 1 timeline + 4 tracks + 1 branch + 1 match"
        );
        assert_eq!(folds(MARINA).len(), expected);
    }

    /// ACCEPTANCE (added): the `<timeline>` fold spans its full line range. In the
    /// marina example the block opens at `<timeline duration="1.4">` and closes at
    /// `</timeline>` fifteen lines later.
    #[test]
    fn timeline_fold_spans_full_block() {
        let idx = TextIndex::new(MARINA);
        // The real open tag carries `duration=`; a bare `<timeline>` also appears
        // in the file's block comment, which the parser blanks.
        let open = MARINA.find("<timeline duration").unwrap();
        let close = MARINA.find("</timeline>").unwrap();
        let want_start = idx.position(open).line - 1;
        let want_end = idx.position(close).line - 1;
        assert!(
            want_end > want_start + 1,
            "timeline is genuinely multi-line"
        );
        let tl = folds(MARINA)
            .into_iter()
            .find(|f| f.start_line == want_start)
            .expect("a fold starting on the <timeline> line");
        assert_eq!(tl.end_line, want_end, "fold ends on the </timeline> line");
        assert_eq!(tl.kind, Some(FoldingRangeKind::Region));
    }

    /// Each of the five sections yields exactly one section-level fold, starting
    /// on its `## ` heading line.
    #[test]
    fn every_section_folds_from_its_heading() {
        let idx = TextIndex::new(MARINA);
        let all = folds(MARINA);
        for marker in [
            "## Arrival at Venny's",
            "## The Hostess with a Name",
            "## The Vanishing Mouse",
            "## Trading Numbers",
            "## Filed as a Mishap",
        ] {
            let head = idx.position(MARINA.find(marker).unwrap()).line - 1;
            assert!(
                all.iter()
                    .any(|f| f.start_line == head && f.end_line > head),
                "no fold anchored on {marker}"
            );
        }
    }

    /// Leaf nodes never contribute a fold: a section whose body is a single
    /// `:line` is two source lines (heading + line), so the SECTION folds — but
    /// the lone `:line` node inside it does not add a second fold.
    #[test]
    fn leaf_nodes_do_not_fold() {
        let text = "## Shot 1.\n@narrator: only prose.\n";
        let all = folds(text);
        assert_eq!(
            all.len(),
            1,
            "only the section folds; the lone :line does not"
        );
    }

    /// dsl 0.37.0 §3.1: a section carrying a `{#id}` suffix folds from its
    /// heading like any other; every section folds.
    #[test]
    fn sections_with_ids_fold_from_their_heading() {
        let text = "## Intro {#intro}\n@narrator: a.\n@narrator: b.\n## Detail {#detail}\n::label{name=\"x\"}\n@narrator: c.\n## Plain\n@narrator: d.\n";
        let all = folds(text);
        let starts: Vec<u32> = all.iter().map(|f| f.start_line).collect();
        assert_eq!(starts, [0, 3, 6], "one fold per section: {all:?}");
        assert_eq!(all[0].end_line, 2);
        assert_eq!(all[1].end_line, 5);
    }

    // ---- dsl 0.2.0 §6.3/§4: quest / on / objective folding ----

    const QUEST_DOC: &str = "---\nkind: quest\n---\n\
        <quest id=\"q\">\n\
        <objective id=\"o\" done=\"a\">\n@narrator: hi\n</objective>\n\
        <on event=\"questComplete\">\n@narrator: bye\n</on>\n\
        </quest>\n";

    /// ACCEPTANCE: a `<quest>` folds its own multi-line span, and its nested
    /// `<on>`/`<objective>` bodies fold too — before the fix, `folding_ranges`
    /// walked `doc.sections` only (a quest doc has none) and `<on>`/`<objective>`
    /// were Plan-A no-ops, so a quest doc folded NOTHING.
    #[test]
    fn quest_and_on_and_objective_all_fold() {
        let idx = TextIndex::new(QUEST_DOC);
        let all = folds(QUEST_DOC);
        assert!(!all.is_empty(), "a quest doc must fold something");

        let quest_start = idx.position(QUEST_DOC.find("<quest").unwrap()).line - 1;
        assert!(
            all.iter().any(|f| f.start_line == quest_start),
            "no fold anchored on <quest>: {all:?}"
        );

        let on_start = idx.position(QUEST_DOC.find("<on ").unwrap()).line - 1;
        assert!(
            all.iter().any(|f| f.start_line == on_start),
            "no fold anchored on <on>: {all:?}"
        );

        let obj_start = idx.position(QUEST_DOC.find("<objective ").unwrap()).line - 1;
        assert!(
            all.iter().any(|f| f.start_line == obj_start),
            "no fold anchored on <objective>: {all:?}"
        );
    }

    /// dsl 0.19.0 §3: a lore `<entry>` folds its multi-line span, and a
    /// `<match>` inside its body folds too.
    #[test]
    fn entry_and_its_match_fold() {
        let text = "---\nkind: lore\n---\n\
            <entry id=\"e\">\n<match subject=\"run.x\">\n<when is=\"true\">\n@narrator: y\n</when>\n\
            <otherwise>\n@narrator: n\n</otherwise>\n</match>\n</entry>\n";
        let idx = TextIndex::new(text);
        let all = folds(text);
        for needle in ["<entry", "<match"] {
            let start = idx.position(text.find(needle).unwrap()).line - 1;
            assert!(
                all.iter().any(|f| f.start_line == start),
                "no fold anchored on {needle}: {all:?}"
            );
        }
    }

    /// dsl 0.23.0 §4: a lore `<beat>` bundle folds its multi-line span, and a
    /// `<branch>` inside its body folds too.
    #[test]
    fn bundle_beat_and_its_branch_fold() {
        let text = "---\nid: ship.records\nkind: lore\n---\n\
            <beat id=\"b\" on=\"talk\">\n<branch id=\"ask\">\n<choice id=\"c\" text=\"C\">\n\
            @narrator: y\n</choice>\n</branch>\n</beat>\n";
        let idx = TextIndex::new(text);
        let all = folds(text);
        for needle in ["<beat", "<branch"] {
            let start = idx.position(text.find(needle).unwrap()).line - 1;
            assert!(
                all.iter().any(|f| f.start_line == start),
                "no fold anchored on {needle}: {all:?}"
            );
        }
    }

    #[test]
    fn a_screens_component_tree_folds_at_every_block() {
        let text =
            "---\nkind: screen\n---\n<card>\n<column>\n::text{text=\"a\"}\n</column>\n</card>\n";
        let (doc, _) = lute_syntax::parse(text);
        let lines: Vec<(u32, u32)> = folding_ranges(&doc, &TextIndex::new(text))
            .into_iter()
            .map(|f| (f.start_line, f.end_line))
            .collect();
        assert_eq!(lines, [(3, 7), (4, 6)]);
    }
}
