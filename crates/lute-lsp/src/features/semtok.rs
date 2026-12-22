//! `textDocument/semanticTokens/full` (Task 6.4).
//!
//! A pure function over a parsed [`Document`] (plus the backend's
//! [`lute_core_span::TextIndex`]) that classifies each syntactic span by the
//! architecture's three LAYERS — kept DISTINCT — plus the CEL sub-tokens the
//! logic layer nests:
//!
//! | token type  | what carries it (classified STRUCTURALLY, by node kind)      |
//! |-------------|--------------------------------------------------------------|
//! | `content`   | an `@line` speaker + its text (the §7.1 content node)          |
//! | `staging`   | a `::directive` tag, `<timeline>` / `<track>` open keywords, |
//! |             | an inline text modifier's `:name[`/`]{…}` markup (§3.6)       |
//! | `logic`     | `::set` / `<branch>` / `<match>` open keywords and the core  |
//! |             | control directives `::jump` / `::label` / `::end`            |
//! | `cel`       | a CEL literal / bare token inside a slot (and the `$` subject)|
//! | `ref`       | an `@ref` inside a CEL slot                                   |
//! | `statePath` | a `::set` target path + a state/choice path inside a slot    |
//!
//! The layer of a construct follows its node kind and tag, never a snapshot
//! lookup: a `::camera` tag is Staging because a
//! [`Directive`](lute_syntax::ast::Directive) is a staging construct regardless
//! of what `camera` resolves to; the three core control-flow tags (dsl 0.37.0
//! §3.5) are Logic like `::set`. CEL slots are sub-classified: an `@ref` is
//! `ref`, a state/choice path is `statePath`, and everything else in the slot
//! is `cel`.
//!
//! ## Encoding
//! The result is the LSP DELTA encoding: tokens sorted by `(line, startChar)`,
//! each carrying `deltaLine` / `deltaStartChar` relative to the previous token
//! (the first relative to `0,0`), a UTF-16 `length`, the legend index of its
//! type, and a zero modifier bitset. Positions and lengths come from the shared
//! [`lute_core_span::TextIndex`] — the same UTF-16 accounting diagnostics use —
//! so the semantic surface never drifts a code unit from the headless one.
//!
//! ## Known limitation (shared with `nav`/`references`)
//! CEL sub-tokens are found by a lexical scan of the RAW slot text (never a CEL
//! re-parse — cel-parser drops positions on success). An identifier inside a
//! string literal (`$ == 'gold'`) is therefore tokenized as `cel`; this matches
//! the DSL-level scanning [`crate::features::path_tokens`] / [`lute_cel::scan_refs`]
//! already do for reference collection, and is cosmetic (highlight-only).

use lute_cel::scan_refs;
use lute_core_span::TextIndex;
use lute_manifest::core::{END_DIRECTIVE, JUMP_DIRECTIVE, LABEL_DIRECTIVE};
use lute_syntax::ast::{
    Arm, ClipNode, Directive, Document, InlineNode, Interp, InterpKind, Line, Node, Quest, Set,
};
use tower_lsp_server::ls_types::{SemanticToken, SemanticTokenType, SemanticTokensLegend};

use lute_resolve::cursor::{all_slots, interp_referent_span, is_state_path, path_tokens};

/// The token types this server emits, in legend order. The index of a variant in
/// this list is its wire `tokenType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokType {
    /// Content layer: `:line` speaker + text.
    Content,
    /// Staging layer: `::directive` tags, `<timeline>`/`<track>` keywords,
    /// inline text-modifier markup.
    Staging,
    /// Logic layer: `::set` / `<branch>` / `<match>` keywords, `::jump` /
    /// `::label` / `::end` tags.
    Logic,
    /// A plain CEL token (literal / operator-adjacent identifier / `$`).
    Cel,
    /// An `@ref` inside a CEL slot.
    Ref,
    /// A state (`scene.`/`run.`/`user.`/`app.`) or `scene.choices.<id>` path.
    StatePath,
}

impl TokType {
    /// The legend index (wire `tokenType`) of this variant.
    pub fn index(self) -> u32 {
        match self {
            TokType::Content => 0,
            TokType::Staging => 1,
            TokType::Logic => 2,
            TokType::Cel => 3,
            TokType::Ref => 4,
            TokType::StatePath => 5,
        }
    }

    /// The legend's `SemanticTokenType` name for this variant.
    fn type_name(self) -> SemanticTokenType {
        match self {
            TokType::Content => SemanticTokenType::new("content"),
            TokType::Staging => SemanticTokenType::new("staging"),
            TokType::Logic => SemanticTokenType::new("logic"),
            TokType::Cel => SemanticTokenType::new("cel"),
            TokType::Ref => SemanticTokenType::new("ref"),
            TokType::StatePath => SemanticTokenType::new("statePath"),
        }
    }
}

/// The full set of token types, legend order. Kept in sync with [`TokType`].
const LAYERS: [TokType; 6] = [
    TokType::Content,
    TokType::Staging,
    TokType::Logic,
    TokType::Cel,
    TokType::Ref,
    TokType::StatePath,
];

/// The legend advertised in `initialize` and used to decode the wire tokens: the
/// closed set of [`TokType`] names, with no modifiers.
pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: LAYERS.iter().map(|t| t.type_name()).collect(),
        token_modifiers: Vec::new(),
    }
}

/// A classified token as raw document byte offsets, before UTF-16 / delta encoding.
#[derive(Clone, Copy, Debug)]
struct RawTok {
    start: usize,
    end: usize,
    ty: TokType,
}

/// An absolute (pre-delta) token position, in 0-based line + 0-based UTF-16 char.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AbsTok {
    line: u32,
    ch: u32,
    len: u32,
    ty: u32,
}

/// Classify `doc` into DELTA-encoded [`SemanticToken`]s (LSP wire order).
pub fn semantic_tokens(doc: &Document, idx: &TextIndex) -> Vec<SemanticToken> {
    let mut raw = Vec::new();
    for section in &doc.sections {
        walk_nodes(&section.body, idx.text(), &mut raw);
    }
    // `<quest>` is a top-level declaration (dsl 0.2.0 §6.3), not a `Node` — it
    // gets its own header token + body walk mirroring the section loop above.
    for quest in &doc.quests {
        quest_tokens(quest, &mut raw);
        walk_nodes(&quest.body, idx.text(), &mut raw);
    }
    // A lore `<entry>` (dsl 0.19.0 §3) is a top-level declaration like `<quest>`.
    for entry in &doc.entries {
        push(
            &mut raw,
            entry.span.byte_start,
            entry.span.byte_start + "<entry".len(),
            TokType::Logic,
        );
        walk_nodes(&entry.body, idx.text(), &mut raw);
    }
    // A lore `<beat>` bundle (dsl 0.23.0 §4) is a top-level declaration like
    // `<entry>`.
    for beat in &doc.beats {
        push(
            &mut raw,
            beat.span.byte_start,
            beat.span.byte_start + "<beat".len(),
            TokType::Logic,
        );
        walk_nodes(&beat.body, idx.text(), &mut raw);
    }
    walk_nodes(&doc.screen, idx.text(), &mut raw);
    // CEL sub-tokens: every slot's `@ref`s, state paths, and plain tokens.
    for slot in all_slots(doc) {
        slot_tokens(slot.span.byte_start, &slot.raw, &mut raw);
    }
    delta_encode(to_absolute(raw, idx))
}

/// The quest-header keyword token: `<quest` (Logic layer, mirroring
/// `<branch`/`<hub`). `id`/`title` are plain strings (not separately
/// classified, same as a `<branch id>`); `start`/`fail` CEL values are covered
/// by the CEL-slot walk above.
fn quest_tokens(q: &Quest, out: &mut Vec<RawTok>) {
    push(
        out,
        q.span.byte_start,
        q.span.byte_start + "<quest".len(),
        TokType::Logic,
    );
}

/// Emit structural tokens for a body's nodes (recursing into nested blocks).
/// `src` is the document text, needed to locate `{{…}}` interp interiors.
fn walk_nodes(nodes: &[Node], src: &str, out: &mut Vec<RawTok>) {
    for node in nodes {
        match node {
            Node::Line(l) => {
                // Speaker sits just past the leading `@` (dsl §7.1: `@speaker`).
                let sp_start = l.span.byte_start + "@".len();
                push(out, sp_start, sp_start + l.speaker.len(), TokType::Content);
                if !l.text.is_empty() {
                    line_text_tokens(l, src, out);
                }
            }
            Node::Directive(d) => directive_tag(d, out),
            Node::Set(s) => set_tokens(s, out),
            Node::Branch(b) => {
                // `<branch` open keyword.
                push(
                    out,
                    b.span.byte_start,
                    b.span.byte_start + "<branch".len(),
                    TokType::Logic,
                );
                for c in &b.choices {
                    // `<choice` open keyword (the arm opener; §7.3 logic layer).
                    push(
                        out,
                        c.span.byte_start,
                        c.span.byte_start + "<choice".len(),
                        TokType::Logic,
                    );
                    walk_nodes(&c.body, src, out);
                }
            }
            Node::Match(m) => {
                push(
                    out,
                    m.span.byte_start,
                    m.span.byte_start + "<match".len(),
                    TokType::Logic,
                );
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, span, .. } => {
                            // `<when` open keyword.
                            push(
                                out,
                                span.byte_start,
                                span.byte_start + "<when".len(),
                                TokType::Logic,
                            );
                            walk_nodes(body, src, out);
                        }
                        Arm::Otherwise { body, span, .. } => {
                            // `<otherwise` open keyword.
                            push(
                                out,
                                span.byte_start,
                                span.byte_start + "<otherwise".len(),
                                TokType::Logic,
                            );
                            walk_nodes(body, src, out);
                        }
                    }
                }
            }
            Node::Timeline(t) => {
                push(
                    out,
                    t.span.byte_start,
                    t.span.byte_start + "<timeline".len(),
                    TokType::Staging,
                );
                for track in &t.tracks {
                    push(
                        out,
                        track.span.byte_start,
                        track.span.byte_start + "<track".len(),
                        TokType::Staging,
                    );
                    for clip in &track.clips {
                        match &clip.node {
                            ClipNode::Directive(d) => directive_tag(d, out),
                            ClipNode::Set(s) => set_tokens(s, out),
                        }
                    }
                }
            }
            Node::Hub(h) => {
                // `<hub` open keyword (§7.3.2 logic layer).
                push(
                    out,
                    h.span.byte_start,
                    h.span.byte_start + "<hub".len(),
                    TokType::Logic,
                );
                for c in &h.choices {
                    // `<choice` open keyword (the arm opener; §7.3 logic layer).
                    push(
                        out,
                        c.span.byte_start,
                        c.span.byte_start + "<choice".len(),
                        TokType::Logic,
                    );
                    walk_nodes(&c.body, src, out);
                }
                if let Some(r) = &h.on_return {
                    // `<return` open keyword (dsl 0.28.0 §5; logic layer).
                    push(
                        out,
                        r.span.byte_start,
                        r.span.byte_start + "<return".len(),
                        TokType::Logic,
                    );
                    walk_nodes(&r.body, src, out);
                }
            }
            Node::On(o) => {
                // `<on` open keyword (dsl 0.2.0 §4 ECA trigger; logic layer).
                push(
                    out,
                    o.span.byte_start,
                    o.span.byte_start + "<on".len(),
                    TokType::Logic,
                );
                walk_nodes(&o.body, src, out);
            }
            Node::Objective(ob) => {
                // `<objective` open keyword (dsl 0.2.0 §6.4; logic layer) —
                // covers the self-closing `<objective … />` form too, since it
                // is still the same leading bytes.
                push(
                    out,
                    ob.span.byte_start,
                    ob.span.byte_start + "<objective".len(),
                    TokType::Logic,
                );
                walk_nodes(&ob.body, src, out);
            }
            // A component block's `<name` reads as staging, like a leaf's
            // `::name`.
            Node::Element(e) => {
                push(
                    out,
                    e.span.byte_start,
                    e.span.byte_start + "<".len() + e.tag.len(),
                    TokType::Staging,
                );
                walk_nodes(&e.body, src, out);
            }
            // Semantic tokens for the payload are a non-goal; TextMate covers
            // coloring (0.3.0 T2/T3).
            Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// Sub-tokenize a content line's text (dsl §7.6, dsl 0.37.0 §3.6) from its
/// inline tree: `content` for plain runs (and modifier span text), a
/// referent sub-token for each `{{…}}` interior — `Path` → StatePath, `Ref` →
/// Ref, `Reserved` → Content — mirroring how [`slot_tokens`] sub-classifies a
/// CEL slot, and `staging` for an inline modifier's markup (`:name[` and the
/// closing `]{…}`). Everything from `text_span.start` to `text_span.end` is
/// covered (the `{{`/`}}` brackets fold into content), so the line is never
/// left as one opaque Content token. `src` is the document text, used to
/// locate each referent within its `{{…}}`.
fn line_text_tokens(l: &Line, src: &str, out: &mut Vec<RawTok>) {
    if l.inline.is_empty() {
        push(
            out,
            l.text_span.byte_start,
            l.text_span.byte_end,
            TokType::Content,
        );
        return;
    }
    inline_tokens(&l.inline, src, out);
}

fn inline_tokens(nodes: &[InlineNode], src: &str, out: &mut Vec<RawTok>) {
    for node in nodes {
        match node {
            InlineNode::Text { span, .. } => {
                push(out, span.byte_start, span.byte_end, TokType::Content);
            }
            InlineNode::Interpolation(i) => interp_tokens(i, src, out),
            InlineNode::Modifier(m) => {
                // `:name` plus the `[` that opens a span.
                let name_end = m.span.byte_start + ":".len() + m.name.len();
                let head_end = m.content_span.map_or(name_end, |c| c.byte_start);
                push(out, m.span.byte_start, head_end, TokType::Staging);
                inline_tokens(&m.children, src, out);
                // The closing `]` and any `{k=v}` attrs.
                let body_end = m
                    .content_span
                    .map_or(head_end, |c| c.byte_end)
                    .max(head_end);
                push(out, body_end, m.span.byte_end, TokType::Staging);
            }
        }
    }
}

/// One `{{…}}` interpolation: its referent sub-token, with the brackets and
/// any inner whitespace as content.
fn interp_tokens(i: &Interp, src: &str, out: &mut Vec<RawTok>) {
    let inner = interp_referent_span(src, i);
    push(out, i.span.byte_start, inner.byte_start, TokType::Content);
    let ty = match i.kind {
        InterpKind::Path => TokType::StatePath,
        InterpKind::Ref => TokType::Ref,
        InterpKind::Reserved => TokType::Content,
    };
    push(out, inner.byte_start, inner.byte_end, ty);
    push(out, inner.byte_end, i.span.byte_end, TokType::Content);
}

/// The `::name` head of a directive → one token (`::` + tag): Logic for the
/// core control-flow tags (`::jump`, `::label`, `::end`), Staging otherwise.
fn directive_tag(d: &Directive, out: &mut Vec<RawTok>) {
    let start = d.span.byte_start;
    let ty = match d.tag.as_str() {
        JUMP_DIRECTIVE | LABEL_DIRECTIVE | END_DIRECTIVE => TokType::Logic,
        _ => TokType::Staging,
    };
    push(out, start, start + "::".len() + d.tag.len(), ty);
}

/// A `::set` → the `::set` keyword (Logic) + its target path (StatePath). The
/// RHS CEL expr is handled by the slot walk.
fn set_tokens(s: &Set, out: &mut Vec<RawTok>) {
    let start = s.span.byte_start;
    push(out, start, start + "::set".len(), TokType::Logic);
    push(
        out,
        s.path_span.byte_start,
        s.path_span.byte_end,
        TokType::StatePath,
    );
}

/// Sub-classify one CEL slot: `@ref`s (Ref), state/choice paths (StatePath), and
/// the remaining bare tokens (Cel). `base` is the slot's document byte offset;
/// `raw` is its verbatim source (scanned, never re-parsed).
fn slot_tokens(base: usize, raw: &str, out: &mut Vec<RawTok>) {
    let mut ref_ranges: Vec<(usize, usize)> = Vec::new();
    for r in scan_refs(raw) {
        let s = base + r.span.byte_start;
        let e = base + r.span.byte_end;
        ref_ranges.push((s, e));
        // The `$` subject is a plain CEL token; a named `@ref` is a ref.
        let ty = if r.is_dollar {
            TokType::Cel
        } else {
            TokType::Ref
        };
        push(out, s, e, ty);
    }
    for (name, (ps, pe)) in path_tokens(raw) {
        let s = base + ps;
        let e = base + pe;
        // Skip the bare name inside an `@ref` (`fond` within `@fond`), already
        // emitted as a Ref above.
        if ref_ranges.iter().any(|&(rs, re)| s < re && rs < e) {
            continue;
        }
        let ty = if is_state_path(&name) {
            TokType::StatePath
        } else {
            TokType::Cel
        };
        push(out, s, e, ty);
    }
}

/// Record a token spanning `[start, end)` bytes, dropping the empty range.
fn push(out: &mut Vec<RawTok>, start: usize, end: usize, ty: TokType) {
    if end > start {
        out.push(RawTok { start, end, ty });
    }
}

/// Map raw byte tokens to 0-based line + UTF-16 positions via `idx`. A token that
/// would span more than one line is dropped: LSP semantic tokens are single-line
/// (the `length` field is a within-line UTF-16 count).
fn to_absolute(raw: Vec<RawTok>, idx: &TextIndex) -> Vec<AbsTok> {
    let mut out = Vec::with_capacity(raw.len());
    for t in raw {
        let sp = idx.position(t.start);
        let ep = idx.position(t.end);
        if sp.line != ep.line {
            continue;
        }
        out.push(AbsTok {
            line: sp.line - 1,
            ch: sp.utf16_col,
            len: ep.utf16_col - sp.utf16_col,
            ty: t.ty.index(),
        });
    }
    out
}

/// Sort by `(line, char)` and DELTA-encode: each token's line/char are stored
/// relative to the previous emitted token (the first relative to `0,0`).
fn delta_encode(mut toks: Vec<AbsTok>) -> Vec<SemanticToken> {
    toks.sort_by_key(|t| (t.line, t.ch));
    let mut out = Vec::with_capacity(toks.len());
    let (mut prev_line, mut prev_char) = (0u32, 0u32);
    for t in toks {
        let delta_line = t.line - prev_line;
        let delta_start = if delta_line == 0 {
            t.ch - prev_char
        } else {
            t.ch
        };
        out.push(SemanticToken {
            delta_line,
            delta_start,
            length: t.len,
            token_type: t.ty,
            token_modifiers_bitset: 0,
        });
        prev_line = t.line;
        prev_char = t.ch;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lute_syntax::parse;

    const MARINA: &str = include_str!("../../../../docs/examples/marina-s01ep02.lute");

    fn tokens(text: &str) -> Vec<SemanticToken> {
        let (doc, _) = parse(text);
        semantic_tokens(&doc, &TextIndex::new(text))
    }

    /// Decode the delta stream back to absolute `(line, char, len, ty)` tuples,
    /// so tests can look a token up by position.
    fn decode(toks: &[SemanticToken]) -> Vec<(u32, u32, u32, u32)> {
        let mut out = Vec::with_capacity(toks.len());
        let (mut line, mut ch) = (0u32, 0u32);
        for t in toks {
            if t.delta_line == 0 {
                ch += t.delta_start;
            } else {
                line += t.delta_line;
                ch = t.delta_start;
            }
            out.push((line, ch, t.length, t.token_type));
        }
        out
    }

    /// The legend index of a named token type, for readable assertions.
    fn ty(name: &str) -> u32 {
        u32::try_from(
            legend()
                .token_types
                .iter()
                .position(|t| t.as_str() == name)
                .unwrap(),
        )
        .unwrap()
    }

    /// ACCEPTANCE: a `::camera` directive tag carries the STAGING layer.
    #[test]
    fn camera_directive_tag_is_staging() {
        let idx = TextIndex::new(MARINA);
        // `::camera{` (with brace) matches only real directives; a bare `::camera`
        // also appears inside the file's block comment, which the parser blanks.
        let cam = MARINA.find("::camera{").unwrap();
        let p = idx.position(cam);
        let (want_line, want_ch) = (p.line - 1, p.utf16_col);
        let decoded = decode(&tokens(MARINA));
        let tok = decoded
            .iter()
            .find(|&&(l, c, _, _)| l == want_line && c == want_ch)
            .expect("a token anchored on the ::camera tag");
        assert_eq!(
            tok.3,
            ty("staging"),
            "::camera tag must be the staging layer"
        );
        assert_eq!(
            tok.2,
            u32::try_from("::camera".len()).unwrap(),
            "token covers `::camera`"
        );
    }

    /// ACCEPTANCE (added): an `@ref` gets the distinct `ref` type and a state path
    /// the distinct `statePath` type — the two CEL sub-token classes.
    #[test]
    fn ref_and_state_path_get_distinct_types() {
        let text = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\nstate:\n  scene.affect.marina: { type: number, default: 0 }\ndefs:\n  fond: { type: bool, cel: \"scene.affect.marina >= 1\" }\n---\n## Shot 1.\n<match subject=\"scene.choices.number\">\n  <when test=\"@fond\">\n    @f: a.\n  </when>\n  <otherwise>\n    @f: b.\n  </otherwise>\n</match>\n";
        let idx = TextIndex::new(text);
        let decoded = decode(&tokens(text));

        // `@fond` → ref.
        let at = idx.position(text.find("@fond").unwrap());
        let ref_tok = decoded
            .iter()
            .find(|&&(l, c, _, _)| l == at.line - 1 && c == at.utf16_col)
            .expect("token on @fond");
        assert_eq!(ref_tok.3, ty("ref"), "@fond is a ref");
        assert_eq!(ref_tok.2, u32::try_from("@fond".len()).unwrap());

        // `scene.choices.number` (match subject path) → statePath.
        let sp = idx.position(text.find("scene.choices.number").unwrap());
        let path_tok = decoded
            .iter()
            .find(|&&(l, c, _, _)| l == sp.line - 1 && c == sp.utf16_col)
            .expect("token on the match subject path");
        assert_eq!(
            path_tok.3,
            ty("statePath"),
            "scene.choices.number is a state path"
        );
        assert_eq!(
            path_tok.2,
            u32::try_from("scene.choices.number".len()).unwrap()
        );
    }

    /// S2: the logic layer must tokenize the `<choice>`/`<when>`/`<otherwise>`
    /// opening keywords, not only the enclosing `<branch>`/`<match>`. Otherwise
    /// the arm openers go untokenized and the logic layer is under-highlighted.
    #[test]
    fn choice_and_arm_openers_are_logic_tokens() {
        let text = "## Shot 1.\n<branch id=\"b\">\n<choice id=\"c\" text=\"L\">\n@f: a.\n</choice>\n</branch>\n<match subject=\"scene.x\">\n<when test=\"$ == 1\">\n@f: b.\n</when>\n<otherwise>\n@f: c.\n</otherwise>\n</match>\n";
        let idx = TextIndex::new(text);
        let decoded = decode(&tokens(text));
        for (kw, len) in [("<choice", 7u32), ("<when", 5), ("<otherwise", 10)] {
            let p = idx.position(text.find(kw).unwrap());
            let tok = decoded
                .iter()
                .find(|&&(l, c, _, _)| l == p.line - 1 && c == p.utf16_col)
                .unwrap_or_else(|| panic!("no token on `{kw}` opener"));
            assert_eq!(tok.3, ty("logic"), "`{kw}` opener must be a logic token");
            assert_eq!(tok.2, len, "`{kw}` token covers the keyword");
        }
    }

    /// The legend is the closed six-type set, indices matching [`TokType::index`].
    #[test]
    fn legend_is_the_six_layer_set() {
        let l = legend();
        assert_eq!(
            l.token_types
                .iter()
                .map(SemanticTokenType::as_str)
                .collect::<Vec<_>>(),
            ["content", "staging", "logic", "cel", "ref", "statePath"],
        );
        assert!(l.token_modifiers.is_empty());
        assert_eq!(TokType::StatePath.index(), 5);
    }

    /// Delta math on a hand-built two-token case: same-line tokens delta the
    /// char; a later-line token resets the char to absolute.
    #[test]
    fn delta_encoding_math() {
        let toks = vec![
            AbsTok {
                line: 0,
                ch: 5,
                len: 3,
                ty: 1,
            },
            AbsTok {
                line: 0,
                ch: 12,
                len: 2,
                ty: 4,
            }, // same line: ds = 12 - 5
            AbsTok {
                line: 3,
                ch: 4,
                len: 6,
                ty: 2,
            }, // new line: dl = 3, ds = 4
        ];
        let out = delta_encode(toks);
        assert_eq!(
            out[0],
            SemanticToken {
                delta_line: 0,
                delta_start: 5,
                length: 3,
                token_type: 1,
                token_modifiers_bitset: 0
            }
        );
        assert_eq!(
            out[1],
            SemanticToken {
                delta_line: 0,
                delta_start: 7,
                length: 2,
                token_type: 4,
                token_modifiers_bitset: 0
            }
        );
        assert_eq!(
            out[2],
            SemanticToken {
                delta_line: 3,
                delta_start: 4,
                length: 6,
                token_type: 2,
                token_modifiers_bitset: 0
            }
        );
    }

    /// Delta encoding sorts by position first, so out-of-order input is fine.
    #[test]
    fn delta_encoding_sorts_unordered_input() {
        let toks = vec![
            AbsTok {
                line: 2,
                ch: 0,
                len: 1,
                ty: 0,
            },
            AbsTok {
                line: 0,
                ch: 0,
                len: 1,
                ty: 0,
            },
        ];
        let out = delta_encode(toks);
        assert_eq!(out[0].delta_line, 0, "line 0 token comes first");
        assert_eq!(out[1].delta_line, 2);
    }

    /// A UTF-16 length is emitted, not a byte length. Line text `café` is 5 bytes
    /// (`é` = 2) but 4 UTF-16 units — so the content token's `length` must be 4,
    /// and a preceding multibyte char (here a `π` attr value; 0.1.0 speakers are
    /// ASCII idents, dsl §7.1) must shift the `startChar` in UTF-16 units too.
    #[test]
    fn lengths_are_utf16_not_bytes() {
        let text = "## Shot 1.\n@narrator{note=\"π\"}: café\n";
        let idx = TextIndex::new(text);
        let decoded = decode(&tokens(text));

        // Speaker `narrator` sits just past the leading `@` (dsl §7.1) — 8 units.
        let sp = idx.position(text.find("narrator").unwrap());
        let speaker = decoded
            .iter()
            .find(|&&(l, c, _, _)| l == sp.line - 1 && c == sp.utf16_col)
            .expect("token on the narrator speaker");
        assert_eq!(speaker.2, 8, "narrator is eight UTF-16 units");

        // Text `café`: 5 bytes but 4 UTF-16 units. Its startChar is measured past
        // the multibyte `π` attr value in UTF-16, not bytes.
        let tx = idx.position(text.find("café").unwrap());
        let content = decoded
            .iter()
            .find(|&&(l, c, _, _)| l == tx.line - 1 && c == tx.utf16_col)
            .expect("token on the café text");
        assert_eq!(content.2, 4, "café is four UTF-16 units");
    }

    /// D1: a content line's `{{…}}` interps are SUB-tokenized — a `Path` interior
    /// gets `statePath`, a `Ref` interior gets `ref` — not one opaque `content`
    /// token over the whole line text.
    #[test]
    fn interp_path_and_ref_get_sub_tokens() {
        let text = "---\ncharacter: marina\nseason: 1\nepisode: 2\nstate:\n  run.coins: { type: number, default: 0 }\ndefs:\n  fond: { type: bool, cel: \"run.coins >= 1\" }\n---\n## Shot 1.\n@marina: Hi {{userName}}, {{run.coins}} — {{@fond}}.\n";
        let idx = TextIndex::new(text);
        let decoded = decode(&tokens(text));

        // `run.coins` inside `{{run.coins}}` → statePath.
        let p = idx.position(text.find("{{run.coins}}").unwrap() + 2);
        let path_tok = decoded
            .iter()
            .find(|&&(l, c, _, _)| l == p.line - 1 && c == p.utf16_col)
            .expect("statePath sub-token on the {{run.coins}} interior");
        assert_eq!(
            path_tok.3,
            ty("statePath"),
            "interp path interior is statePath"
        );
        assert_eq!(path_tok.2, u32::try_from("run.coins".len()).unwrap());

        // `@fond` inside `{{@fond}}` → ref.
        let r = idx.position(text.find("{{@fond}}").unwrap() + 2);
        let ref_tok = decoded
            .iter()
            .find(|&&(l, c, _, _)| l == r.line - 1 && c == r.utf16_col)
            .expect("ref sub-token on the {{@fond}} interior");
        assert_eq!(ref_tok.3, ty("ref"), "interp ref interior is ref");
        assert_eq!(ref_tok.2, u32::try_from("@fond".len()).unwrap());
    }

    /// 0.52.0 §3.2: `\{{` in a label is literal text — no token starts inside
    /// the label's value (an escaped `{{` is no interpolation), while a live
    /// marker in a line still gets its sub-token.
    #[test]
    fn an_escaped_opener_in_a_label_is_text() {
        let text = "---\nstate:\n  run.x: { type: number, default: 0 }\n---\n## Shot 1.\n\
                    <branch id=\"b\">\n<choice id=\"c\" text=\"a \\{{run.x}}\">\n\
                    @f: {{run.x}}\n</choice>\n</branch>\n";
        let idx = TextIndex::new(text);
        let decoded = decode(&tokens(text));
        let value = text.find("a \\{{run.x}}").unwrap();
        let (start, end) = (
            idx.position(value),
            idx.position(value + "a \\{{run.x}}".len()),
        );
        assert!(
            decoded.iter().all(|&(l, c, _, _)| l != start.line - 1
                || c < start.utf16_col
                || c >= end.utf16_col),
            "a token inside the label value: {decoded:?}"
        );
        let marker = idx.position(text.find("{{run.x}}\n").unwrap() + 2);
        assert!(
            decoded.iter().any(|&(l, c, _, t)| l == marker.line - 1
                && c == marker.utf16_col
                && t == ty("statePath")),
            "the line's marker keeps its sub-token: {decoded:?}"
        );
    }

    // ---- dsl 0.2.0 §6.3/§4: quest / on / objective keyword tokens ----

    const QUEST_DOC: &str = "---\nkind: quest\n---\n\
        <quest id=\"q\">\n\
        <objective id=\"o\" done=\"a\">\n@narrator: hi\n</objective>\n\
        <on event=\"questComplete\">\n@narrator: bye\n</on>\n\
        </quest>\n";

    /// ACCEPTANCE: `<quest`/`<on`/`<objective` open keywords carry the LOGIC
    /// layer, and the CONTENT tokens inside their bodies are still emitted —
    /// before the fix, `semantic_tokens` walked `doc.sections` only (a quest doc
    /// has none) and `<on>`/`<objective>` were Plan-A no-ops, so a quest doc
    /// emitted NO structural tokens at all.
    #[test]
    fn quest_on_objective_keywords_are_logic_tokens() {
        let idx = TextIndex::new(QUEST_DOC);
        let decoded = decode(&tokens(QUEST_DOC));
        let logic = ty("logic");
        let content = ty("content");

        for (needle, kw_len) in [
            ("<quest", "<quest".len()),
            ("<on ", "<on".len()),
            ("<objective ", "<objective".len()),
        ] {
            let p = idx.position(QUEST_DOC.find(needle).unwrap());
            let tok = decoded
                .iter()
                .find(|&&(l, c, _, ty)| l == p.line - 1 && c == p.utf16_col && ty == logic)
                .unwrap_or_else(|| panic!("no LOGIC token for {needle:?}: {decoded:?}"));
            assert_eq!(
                tok.2,
                u32::try_from(kw_len).unwrap(),
                "{needle:?} keyword length"
            );
        }

        // The `@narrator:` lines inside both bodies still carry CONTENT tokens.
        assert_eq!(
            decoded
                .iter()
                .filter(|&&(_, _, _, ty)| ty == content)
                .count(),
            4,
            "two narrator lines * (speaker + text) = 4 content tokens: {decoded:?}"
        );
    }

    /// dsl 0.23.0 §4: a lore `<beat>` bundle's open keyword is a LOGIC token and
    /// its body lines still carry CONTENT tokens.
    #[test]
    fn bundle_beat_keyword_is_logic_and_body_is_content() {
        let text = "---\nid: ship.records\nkind: lore\n---\n<beat id=\"b\" on=\"talk\">\n@narrator: hi\n</beat>\n";
        let idx = TextIndex::new(text);
        let decoded = decode(&tokens(text));
        let p = idx.position(text.find("<beat").unwrap());
        let tok = decoded
            .iter()
            .find(|&&(l, c, _, t)| l == p.line - 1 && c == p.utf16_col && t == ty("logic"))
            .unwrap_or_else(|| panic!("no LOGIC token for <beat: {decoded:?}"));
        assert_eq!(tok.2, u32::try_from("<beat".len()).unwrap());
        assert_eq!(
            decoded
                .iter()
                .filter(|&&(_, _, _, t)| t == ty("content"))
                .count(),
            2,
            "speaker + text: {decoded:?}"
        );
    }

    /// The token anchored at byte `at` of `text`, as `(len, type)`.
    fn token_at(text: &str, at: usize) -> Option<(u32, u32)> {
        let p = TextIndex::new(text).position(at);
        decode(&tokens(text))
            .into_iter()
            .find(|&(l, c, _, _)| l == p.line - 1 && c == p.utf16_col)
            .map(|(_, _, len, t)| (len, t))
    }

    /// dsl 0.37.0 §3.3/§3.5: the staging directives (`::actor`, `::bg`,
    /// `::cg`, `::sequence`) are staging tokens; the control-flow tags
    /// (`::jump`, `::label`, `::end`) are logic tokens like `::set`.
    #[test]
    fn staging_and_control_directive_tags() {
        let text = "## Shot 1.\n::bg{location=\"diner\"}\n::actor{character=\"mira\"}\n::cg{assetId=\"cg.one\"}\n::sequence{name=\"intro\"}\n::jump{to=\"next\"}\n::label{name=\"next\"}\n::end\n";
        for tag in ["::bg", "::actor", "::cg", "::sequence"] {
            let at = text.find(&format!("{tag}{{")).unwrap();
            assert_eq!(
                token_at(text, at),
                Some((u32::try_from(tag.len()).unwrap(), ty("staging"))),
                "{tag} is staging"
            );
        }
        for tag in ["::jump", "::label", "::end"] {
            let at = text.find(tag).unwrap();
            assert_eq!(
                token_at(text, at),
                Some((u32::try_from(tag.len()).unwrap(), ty("logic"))),
                "{tag} is logic"
            );
        }
    }

    /// dsl 0.37.0 §3.6: an inline modifier's markup is staging while its span
    /// text (and the plain text around it) stays content; a leaf modifier is
    /// staging end to end.
    #[test]
    fn inline_modifier_markup_is_staging() {
        let text = "## Shot 1.\n@mira: Hi :emphasis[there]{} now :pause{s=0.5} ok\n";
        let staging = ty("staging");
        let content = ty("content");
        let open = text.find(":emphasis[").unwrap();
        assert_eq!(
            token_at(text, open),
            Some((u32::try_from(":emphasis[".len()).unwrap(), staging))
        );
        let inner = text.find("there").unwrap();
        assert_eq!(
            token_at(text, inner),
            Some((u32::try_from("there".len()).unwrap(), content))
        );
        let close = text.find("]{}").unwrap();
        assert_eq!(
            token_at(text, close),
            Some((u32::try_from("]{}".len()).unwrap(), staging))
        );
        let pause = text.find(":pause").unwrap();
        assert_eq!(
            token_at(text, pause),
            Some((u32::try_from(":pause".len()).unwrap(), staging))
        );
        let attrs = text.find("{s=0.5}").unwrap();
        assert_eq!(
            token_at(text, attrs),
            Some((u32::try_from("{s=0.5}".len()).unwrap(), staging))
        );
        let hi = text.find("Hi ").unwrap();
        assert_eq!(
            token_at(text, hi),
            Some((u32::try_from("Hi ".len()).unwrap(), content))
        );
    }
}
