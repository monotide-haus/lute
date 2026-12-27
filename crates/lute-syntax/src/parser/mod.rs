//! Line-classification parser + recursive block assembly (dsl §4.3, §4.5, §7).
//!
//! [`parse`] turns a `.lute` document into a [`Document`](crate::ast::Document) AST plus a list of
//! parse [`Diagnostic`]s. The pipeline (see the SPAN-FIDELITY contract):
//! 1. [`peel_frontmatter`](crate::lex::peel_frontmatter) splits the leading YAML `---` envelope (§6.1).
//! 2. [`strip_comments_checked`](crate::lex::strip_comments_checked) blanks `/* … */` block comments over the whole
//!    post-frontmatter body **once** — it is length/newline preserving, so a
//!    byte offset in the stripped body plus `body_start` is the correct offset
//!    into the ORIGINAL text (no remap table). All [`Span`]s are original-source
//!    offsets and line/column come from a [`TextIndex`] over the original text.
//! 3. The body is split into lines and each non-blank line is classified by the
//!    normative §4.3 precedence (`## ` → `# ` → `::set{` → `::` → `@`ident →
//!    `<`tag → error). Block opens (`<branch>`/`<match>`/`<timeline>`) recurse
//!    via a per-block loop that matches the JSX self-naming close by tag name.

use crate::ast::{
    BundleBeat, CelKind, Entry, InlineAttr, InlineModifier, InlineNode, Interp, Line, Node, Quest,
    interp_from_inner,
};
use lute_core_span::{Diagnostic, Fixit, Layer, Severity, Span, TextEdit, TextIndex};

mod attrs;
pub use attrs::{AuthoredAttr, authored_attrs};
mod blocks;
mod codes;
mod comments;
mod directive;
mod document;
mod entrypoints;
mod foreign;
mod framing;
mod line;
mod writes;

pub use codes::*;
pub(crate) use entrypoints::parse_body_fragment;
pub use entrypoints::{parse, parse_inline_text};
pub use line::interp_brace_message;

// What `tests.rs` reads through `use super::*`.
#[cfg(test)]
use crate::ast::{CelSlot, Set};
#[cfg(test)]
use comments::find_unterminated_comment;

/// Parser state. Byte offsets used internally are **body-relative** (into
/// `body`); [`Parser::orig`] converts them to original-text offsets for spans.
pub(crate) struct Parser<'a> {
    idx: TextIndex<'a>,
    /// Comment-stripped post-frontmatter body (length-preserving vs. original).
    body: String,
    /// Original-text offset of `body`'s first byte (`body[i]` ↔ `text[body_start+i]`).
    body_start: usize,
    /// `(start, end)` body offsets of each line (end excludes the `\n` or `\r\n`).
    lines: Vec<(usize, usize)>,
    cursor: usize,
    diags: Vec<Diagnostic>,
    /// The frontmatter's literal `kind:` value, when written — only for
    /// kind-aware recovery messages (`lore`/`quest` bodies have no shots).
    doc_kind: Option<String>,
    /// A component that declares a `beat:` header template: its name. Its
    /// body is a beat body, written without a shot — content before any
    /// `## ` heading is a shot of its own, headed by that name.
    template_component: Option<String>,
    /// The top-level block (`<entry>` / `<beat>` / `<quest>`) whose body is
    /// being parsed — what a top-level opener nested inside it names
    /// (lamplight F23).
    top_block: Option<TopBlock>,
    /// Top-level blocks opened inside another one by mistake, parsed as its
    /// siblings; `parse_document_inner` files them after the outer block.
    hoisted: Vec<Hoisted>,
    /// Every block element whose body is being parsed, outermost first: its
    /// tag name and the 1-based line of its opener. A `</tag>` either names
    /// one of them — it ends every block opened inside that one — or none,
    /// and then it is a stray close reported against the block that IS open.
    open_blocks: Vec<(String, u32)>,
}

/// An open top-level block (see [`Parser::top_block`]).
pub(crate) struct TopBlock {
    tag: &'static str,
    id: String,
    /// 1-based line of its opener.
    line: u32,
    /// A nested opener was already reported against it (one error per
    /// unclosed block, however many siblings follow).
    reported: bool,
}

/// A top-level block parsed while another one was still open.
pub(crate) enum Hoisted {
    Entry(Entry),
    Beat(BundleBeat),
    Quest(Quest),
}

impl Parser<'_> {
    // -- span / offset helpers -------------------------------------------------

    /// Body-relative offset → original-text offset.
    fn orig(&self, body_pos: usize) -> usize {
        self.body_start + body_pos
    }

    /// Span from ORIGINAL-text offsets.
    fn span_o(&self, start: usize, end: usize) -> Span {
        Span::from_bytes(&self.idx, start, end)
    }

    /// Span from BODY-relative offsets.
    fn span(&self, start_body: usize, end_body: usize) -> Span {
        self.span_o(self.orig(start_body), self.orig(end_body))
    }

    /// Body offset of the first non-whitespace byte of line `i`.
    fn line_content_start(&self, i: usize) -> usize {
        let (s, e) = self.lines[i];
        s + leading_ws(&self.body[s..e])
    }

    /// Body offset just past the last non-whitespace byte of line `i`.
    fn line_content_end(&self, i: usize) -> usize {
        let (s, e) = self.lines[i];
        s + self.body[s..e].trim_end().len()
    }

    /// Trimmed content of line `i` (owned, to avoid holding a `self.body` borrow).
    fn trimmed(&self, i: usize) -> String {
        let (s, e) = self.lines[i];
        self.body[s..e].trim().to_string()
    }

    // -- diagnostics -----------------------------------------------------------

    fn emit_o(&mut self, code: &str, msg: String, start: usize, end: usize, layer: Layer) {
        self.diags.push(Diagnostic {
            code: code.into(),
            severity: Severity::Error,
            message: msg,
            evidence: None,
            span: self.span_o(start, end),
            layer,
            fixits: Vec::new(),
            provenance: None,
            covered: Vec::new(),
            related: Vec::new(),
        });
    }

    /// Emit a diagnostic spanning the content of line `i`.
    fn emit_line(&mut self, code: &str, msg: &str, i: usize, layer: Layer) {
        let a = self.orig(self.line_content_start(i));
        let b = self.orig(self.line_content_end(i));
        self.emit_o(code, msg.to_string(), a, b, layer);
    }

    /// Emit the residual [`E_UNCLASSIFIED`] "unrecognized line" catch-all
    /// (dsl 0.5.0 §2.1), with the most specific pointer the line allows: an
    /// Ink/Yarn shape names what Lute writes instead ([`foreign::foreign_line`],
    /// round-6 T3-60); a line that reads as the wrapped tail of the content
    /// line / `<tag` above gets the §2.3 one-physical-line note; other text
    /// is a line missing its `@speaker:` head ([`foreign::speakerless`]).
    fn emit_unclassified(&mut self, i: usize, layer: Layer) {
        let line = self.trimmed(i);
        let msg = if let Some(hint) = foreign::foreign_line(&line) {
            format!("unrecognized line: {hint}")
        } else if i > 0 && foreign::continues(&self.trimmed(i - 1), &line) {
            "unrecognized line (note: a content line / tag cannot span multiple physical lines)"
                .to_string()
        } else if let Some(hint) = foreign::speakerless(&line) {
            format!("unrecognized line: {hint}")
        } else {
            "unrecognized line".to_string()
        };
        self.emit_line(E_UNCLASSIFIED, &msg, i, layer);
    }
}

/// Whether the line `trimmed` is the write `name{…}` — with or without a
/// space before the `{`, which [`Parser::report_leftover`] reports.
pub(crate) fn is_write_head(trimmed: &str, name: &str) -> bool {
    trimmed
        .strip_prefix(name)
        .is_some_and(|rest| rest.trim_start_matches([' ', '\t']).starts_with('{'))
}

/// A byte permitted inside an `Ident` / attr key (`[A-Za-z0-9_-]`); the leading
/// alpha requirement is enforced by classification, not this predicate.
pub(crate) fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn leading_ws(s: &str) -> usize {
    s.len() - s.trim_start().len()
}

/// True when `trimmed` has the SHAPE of a content-shaped body construct —
/// `@speaker…`, a legacy `:speaker…`/`:line[…]` sigil, an `::directive`, or a
/// `<tag …>` open — regardless of whether it parses cleanly (dsl 0.5.0 §2.1
/// `E-CONTENT-OUTSIDE-SECTION`). Mirrors the content-line shape test in
/// `next_node` plus the `::`/`<` shapes; a truly unrecognized line (matching
/// none of these) stays the residual `E-UNCLASSIFIED` catch-all. A `</tag>`
/// CLOSE is explicitly excluded (RC1): it is never "content", so a stray
/// top-level close must reach the `E-UNCLOSED-TAG` check in
/// `parse_document_inner` instead of being misdiagnosed as
/// `E-CONTENT-OUTSIDE-SECTION`.
fn is_content_shaped_line(trimmed: &str) -> bool {
    if trimmed.starts_with("</") {
        return false;
    }
    if trimmed.starts_with("::") || trimmed.starts_with('<') {
        return true;
    }
    is_line_head(trimmed)
}

/// The content-line head shape: `@speaker`, the legacy `:speaker` sigil, or
/// (dsl 0.26.0 §3.2) a speaker param `@@who` — a sigil and an ident start.
fn is_line_head(trimmed: &str) -> bool {
    let b = trimmed.as_bytes();
    let ident_at = |k: usize| b.get(k).is_some_and(u8::is_ascii_alphabetic);
    match b.first() {
        Some(b'@') => ident_at(1) || (b.get(1) == Some(&b'@') && ident_at(2)),
        Some(b':') => ident_at(1),
        _ => false,
    }
}

/// Tag name of an open tag line (`<branch …>` → `Some("branch")`).
pub(crate) fn open_tag_name(trimmed: &str) -> Option<String> {
    if trimmed.starts_with("</") {
        return None;
    }
    let rest = trimmed.strip_prefix('<')?;
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    (!name.is_empty()).then_some(name)
}

/// Tag name of a close tag line (`</when>` → `Some("when")`).
pub(crate) fn close_tag_name(trimmed: &str) -> Option<String> {
    let rest = trimmed.strip_prefix("</")?;
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    (!name.is_empty()).then_some(name)
}

fn node_end(n: &Node) -> usize {
    match n {
        Node::Line(l) => l.span.byte_end,
        Node::Directive(d) => d.span.byte_end,
        Node::Set(s) => s.span.byte_end,
        Node::Branch(b) => b.span.byte_end,
        Node::Match(m) => m.span.byte_end,
        Node::Timeline(t) => t.span.byte_end,
        Node::Hub(h) => h.span.byte_end,
        Node::Objective(o) => o.span.byte_end,
        Node::On(o) => o.span.byte_end,
        Node::Assert(a) => a.span.byte_end,
        Node::Retract(r) => r.span.byte_end,
    }
}

#[cfg(test)]
mod tests;
