//! Text to parser: the frontmatter split, line splitting, the public entry points.

use crate::ast::{Document, InlineNode, Meta, Node};
use crate::lex::{
    CommentError, peel_frontmatter, strip_comments_checked, unclosed_frontmatter_end,
};
use lute_core_span::{Diagnostic, Fixit, Layer, Severity, Span, TextEdit, TextIndex};

use super::comments::{find_unterminated_comment, strip_before_unterminated};
use super::{E_COMMENT_UNTERMINATED, Parser, framing};

/// Parse a `.lute` document into its AST and parse diagnostics.
///
/// Never panics: malformed structure degrades to diagnostics + best-effort AST.
pub fn parse(text: &str) -> (Document, Vec<Diagnostic>) {
    let idx = TextIndex::new(text);
    let mut diags = Vec::new();
    let frame = parse_frontmatter(text, &idx, &mut diags);
    let body = parse_body(text, frame.body_start, &idx, &mut diags);
    let mut p = initialize_parser(idx, body, frame.body_start, &frame.raw_yaml, diags);
    let (sections, quests, entries, beats) = p.parse_document_inner();
    let doc = Document {
        meta: Meta {
            raw_yaml: frame.raw_yaml,
            span: frame.meta_span,
        },
        sections,
        quests,
        entries,
        beats,
        span: Span::from_bytes(&p.idx, 0, text.len()),
    };
    (doc, p.diags)
}

struct ParseFrame {
    raw_yaml: String,
    meta_span: Span,
    body_start: usize,
}

fn parse_frontmatter(text: &str, idx: &TextIndex, diags: &mut Vec<Diagnostic>) -> ParseFrame {
    let (mut fm, mut body_start) = peel_frontmatter(text).unwrap_or((None, 0));
    if let Some(open) = unclosed_frontmatter_end(text) {
        let at = Span::from_bytes(idx, 0, 3);
        let (end, message, fix) = match &open.near_fence {
            Some((range, line, written)) => (
                range.start,
                format!(
                    "the frontmatter opened on line 1 is never closed — `{}` on line {line} is \
                     not a closing fence, which is exactly `---`",
                    written.trim()
                ),
                (
                    Span::from_bytes(idx, range.start, range.end),
                    "---".to_string(),
                ),
            ),
            None => {
                let lead = if text[..open.end].ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                (
                    open.end,
                    format!(
                        "the frontmatter opened on line 1 is never closed — add a `---` line \
                         after line {}",
                        open.last_line
                    ),
                    (
                        Span::from_bytes(idx, open.end, open.end),
                        format!("{lead}---\n"),
                    ),
                )
            }
        };
        diags.push(Diagnostic {
            code: "E-META-PARSE".into(),
            severity: Severity::Error,
            message,
            evidence: None,
            span: at,
            layer: Layer::Content,
            fixits: vec![Fixit {
                title: "Close the frontmatter with `---`".to_string(),
                kind: "quickfix".to_string(),
                edit: vec![TextEdit {
                    span: fix.0,
                    new_text: fix.1,
                }],
                confidence: 90,
            }],
            provenance: None,
            covered: Vec::new(),
            related: Vec::new(),
        });
        let body_at = open.near_fence.as_ref().map_or(end, |(range, _, _)| {
            text[range.end..]
                .find('\n')
                .map_or(text.len(), |n| range.end + n + 1)
        });
        let span = Span {
            byte_start: 0,
            byte_end: body_at,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        };
        fm = Some((text[4..end].to_string(), span));
        body_start = body_at;
    }
    let (raw_yaml, meta_span) = match fm {
        Some((yaml, span)) => (yaml, span),
        None => (String::new(), framing::zero_span()),
    };
    ParseFrame {
        raw_yaml,
        meta_span,
        body_start,
    }
}

fn parse_body(
    text: &str,
    body_start: usize,
    idx: &TextIndex,
    diags: &mut Vec<Diagnostic>,
) -> String {
    let body_slice = &text[body_start..];
    match strip_comments_checked(body_slice) {
        Ok(stripped) => stripped,
        Err(error @ CommentError::Unterminated) => {
            let pos = find_unterminated_comment(body_slice);
            diags.push(Diagnostic {
                code: E_COMMENT_UNTERMINATED.into(),
                severity: Severity::Error,
                message: error.to_string(),
                evidence: None,
                span: Span::from_bytes(idx, body_start + pos, text.len()),
                layer: Layer::Content,
                fixits: Vec::new(),
                provenance: None,
                covered: Vec::new(),
                related: Vec::new(),
            });
            strip_before_unterminated(body_slice, pos)
        }
    }
}

fn initialize_parser<'a>(
    idx: TextIndex<'a>,
    body: String,
    body_start: usize,
    raw_yaml: &str,
    diags: Vec<Diagnostic>,
) -> Parser<'a> {
    let lines = split_lines(&body);
    Parser {
        idx,
        body,
        body_start,
        lines,
        cursor: 0,
        diags,
        doc_kind: framing::frontmatter_scalar(raw_yaml, "kind"),
        template_component: framing::template_component(raw_yaml),
        top_block: None,
        hoisted: Vec::new(),
        open_blocks: Vec::new(),
    }
}
/// Parse a standalone sequence of shot-body constructs.
///
/// This is crate-internal because the stable public fragment API is
/// [`crate::incremental::IncrementalContinuationParser`]. Unlike [`parse`],
/// this helper does not synthesize a title, shot, or document around a
/// fragment: doing so would turn non-canonical continuation input into a
/// canonical artifact and would shift every source span.
pub(crate) fn parse_body_fragment(text: &str) -> (Vec<Node>, Vec<Diagnostic>) {
    let idx = TextIndex::new(text);
    let mut diags = Vec::new();
    let body = match strip_comments_checked(text) {
        Ok(stripped) => stripped,
        Err(error @ CommentError::Unterminated) => {
            let pos = find_unterminated_comment(text);
            diags.push(Diagnostic {
                code: E_COMMENT_UNTERMINATED.into(),
                severity: Severity::Error,
                message: error.to_string(),
                evidence: None,
                span: Span::from_bytes(&idx, pos, text.len()),
                layer: Layer::Content,
                fixits: Vec::new(),
                provenance: None,
                covered: Vec::new(),
                related: Vec::new(),
            });
            strip_before_unterminated(text, pos)
        }
    };
    let lines = split_lines(&body);
    let mut parser = Parser {
        idx,
        body,
        body_start: 0,
        lines,
        cursor: 0,
        diags,
        doc_kind: None,
        template_component: None,
        top_block: None,
        hoisted: Vec::new(),
        open_blocks: Vec::new(),
    };
    let nodes = parser.parse_section_body();
    (nodes, parser.diags)
}

/// Parse a content line's TEXT alone with the inline grammar (dsl 0.37.0
/// §3.6) — the same parser a `@speaker: text` line's text runs through. The
/// locale merge (§6) uses it on a translation, which has no document around
/// it; spans are offsets into `text`.
pub fn parse_inline_text(text: &str) -> (Vec<InlineNode>, Vec<Diagnostic>) {
    let mut parser = Parser {
        idx: TextIndex::new(text),
        body: text.to_string(),
        body_start: 0,
        lines: split_lines(text),
        cursor: 0,
        diags: Vec::new(),
        doc_kind: None,
        template_component: None,
        top_block: None,
        hoisted: Vec::new(),
        open_blocks: Vec::new(),
    };
    let nodes = parser
        .parse_inline_nodes(text, 0, 0, None, false, 0)
        .map_or_else(Vec::new, |(nodes, _)| nodes);
    (nodes, parser.diags)
}

fn split_lines(body: &str) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut start = 0;
    for (i, &byte) in body.as_bytes().iter().enumerate() {
        if byte == b'\n' {
            let crlf = i > start && body.as_bytes()[i - 1] == b'\r';
            v.push((start, i - usize::from(crlf)));
            start = i + 1;
        }
    }
    v.push((start, body.len()));
    v
}
