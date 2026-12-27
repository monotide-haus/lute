//! Splicing `::use` arguments into line text, attributes and line heads.

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_syntax::ast::{
    AttrValue, InlineNode, Interp, InterpKind, Line, Node, classify_interp, interp_from_inner,
};
use lute_syntax::line_text::{InterpSite, interp_markers};

use super::visit::visit_directives;

/// 0.51.0 §5.4: bind each `{{@param}}` of the `text` attributes of the
/// `text` directive calls in `nodes` as a content line's text binds it
/// ([`bind_text`]): a literal argument (a speaker or kind-typed param's
/// display text, `names`, first) spliced, its hint applied; a `@ref`
/// argument rebound to the caller's ref. Every other marker is kept.
pub(crate) fn bind_text_attrs(
    nodes: &mut [Node],
    snapshot: &CapabilitySnapshot,
    args: &BTreeMap<String, AttrValue>,
    names: &BTreeMap<String, AttrValue>,
) {
    visit_directives(nodes, &mut |d| {
        let Some(decl) = snapshot.directive(&d.tag).filter(|d| d.has_text_attr()) else {
            return;
        };
        for a in &mut d.attrs {
            if !decl.text_attrs().any(|t| t.name == a.key) {
                continue;
            }
            if let AttrValue::Str(s) = &a.value
                && s.contains("{{")
            {
                a.value = AttrValue::Str(bind_attr_text(s, a.value_span, args, names));
            }
        }
    });
}

/// One `text` attribute value (at `span`) with its `{{@param}}` markers
/// bound ([`bind_text_attrs`]).
fn bind_attr_text(
    text: &str,
    span: Span,
    args: &BTreeMap<String, AttrValue>,
    names: &BTreeMap<String, AttrValue>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (s, e) in interp_markers(text) {
        let interp = interp_from_inner(&text[s + 2..e - 2], span);
        let value = (interp.kind == InterpKind::Ref)
            .then(|| interp.raw.strip_prefix('@'))
            .flatten()
            .and_then(|p| names.get(p).or_else(|| args.get(p)));
        let bound = match value {
            Some(AttrValue::Ref(slot)) => rebound_marker(&slot.raw, &interp),
            Some(AttrValue::Str(v)) => literal_text(&interp, v),
            Some(AttrValue::BoolTrue) => "true".to_string(),
            None => continue,
        };
        out.push_str(&text[copied..s]);
        out.push_str(&bound);
        copied = e;
    }
    out.push_str(&text[copied..]);
    out
}

/// `{{<referent>[:hint]}}`: `interp` rebound to the caller's ref `referent`,
/// keeping its hint (dsl 0.24.0 §4).
fn rebound_marker(referent: &str, interp: &Interp) -> String {
    match interp.hint_text() {
        Some(hint) => format!("{{{{{referent}:{hint}}}}}"),
        None => format!("{{{{{referent}}}}}"),
    }
}

/// The text a literal argument `arg` splices for `interp`: its decoded value
/// (lute 0.47.1 §3), or, under a hint, the form the hint renders.
fn literal_text(interp: &Interp, arg: &str) -> String {
    // lute 0.47.1 §3: what is spliced is the argument's decoded value, so
    // its `{{` escapes are judged on that — a `\\` pair before `{{` is one
    // backslash there (`p="\\{{x}}"` passes a literal `{{x}}`).
    let s = decode_opener_runs(arg);
    // dsl 0.24.0 §4: no placeholder survives a literal splice to carry the
    // hint, so it applies here — `ordinal` / `ordinalWord` / `cardinalWord`
    // on a number literal renders its word, `plural` (dsl 0.27.0 §7) its
    // form, and a text hint the literal's text (its fallback forms: the
    // spliced literal is text, not a member with forms).
    let shown = s.trim();
    let formatted = interp.format.as_deref().and_then(|f| {
        match shown.parse::<f64>() {
            Ok(n) => lute_manifest::text::format_number(f, interp.forms.as_deref(), n, shown),
            Err(_) => None,
        }
        .or_else(|| lute_manifest::text::format_text(f, &s, None, None))
    });
    formatted.unwrap_or(s)
}

/// dsl §13 / 0.21.1 T1-3: bind a component body line's `{{@param}}`
/// interpolations to the `::use` args. A param is a compile-time constant, so
/// a literal arg is spliced into `text` verbatim and its interp dropped — each
/// expansion ships its OWN text (`Outside: grey.` / `Outside: still.`), never
/// a ref to a param that no longer exists. A `@ref` arg (a caller-side def)
/// stays an interpolation, rebound to the caller's ref text (`{{@wdef}}`), so
/// it renders through the ordinary def-placeholder path.
///
/// Markers are walked with the line-text rule the parser reads them by
/// ([`lute_syntax::line_text::interp_sites`]: an odd backslash run before
/// `{{` makes it literal), so the k-th marker IS `l.interps[k]`.
///
/// dsl 0.24.0 T1-12: every surviving interp's `span` is recomputed against
/// the REWRITTEN `text` (base `l.text_span`), since a rebound `{{@def}}` and a
/// spliced literal change the text's length — consumers slice `l.text` by
/// `interp.span - text_span.byte_start` (trace's `render_line_text`).
///
/// 0.52.0 §3.1: returns the `E-INTERP-BRACE` the bound text has (a spliced
/// argument ending in an odd run of `{` directly before a marker,
/// [`spliced_brace`]); the caller reports it at the `::use`.
pub(crate) fn bind_text(l: &mut Line, args: &BTreeMap<String, AttrValue>) -> Option<Diagnostic> {
    let bound = |interp: &Interp| -> Option<&AttrValue> {
        (interp.kind == InterpKind::Ref)
            .then(|| interp.raw.strip_prefix('@'))
            .flatten()
            .and_then(|name| args.get(name))
    };
    if !l.interps.iter().any(|i| bound(i).is_some()) {
        return None;
    }
    let base = l.text_span.byte_start;
    let text = &l.text;
    let mut out = String::with_capacity(text.len());
    // Each kept interp with its `[start, end)` in `out`.
    let mut kept: Vec<(Interp, usize, usize)> = Vec::with_capacity(l.interps.len());
    // The `[start, end)` of each spliced literal argument in `out`.
    let mut spliced: Vec<(usize, usize)> = Vec::new();
    let mut interps = std::mem::take(&mut l.interps).into_iter();
    let mut copied = 0;
    for site in lute_syntax::line_text::interp_sites(text) {
        let (j, end) = match site {
            InterpSite::Marker { start, end, .. } => (start, end),
            InterpSite::Escaped { .. } => continue,
            InterpSite::Unterminated { .. } => break,
        };
        let Some(mut interp) = interps.next() else {
            break;
        };
        out.push_str(&text[copied..j]);
        copied = end;
        let at = out.len();
        match bound(&interp).cloned() {
            Some(AttrValue::Ref(slot)) => {
                // dsl 0.24.0 §4: the rebound marker keeps its hint.
                out.push_str(&rebound_marker(&slot.raw, &interp));
                interp.kind = classify_interp(&slot.raw);
                interp.raw = slot.raw;
                kept.push((interp, at, out.len()));
            }
            Some(AttrValue::Str(s)) => {
                // dsl 0.37.0 §3.6: an argument is literal text — its
                // inline punctuation is escaped so it can never become
                // modifier syntax (or close an authored span).
                let lit = escape_inline_literal(&literal_text(&interp, &s));
                out.push_str(&lit);
                spliced.push((at, out.len()));
                // dsl 0.26.0 §3.1: a `{{…}}` inside a string argument is
                // an interpolation exactly as in direct text — it keeps
                // its placeholder record.
                for (s0, e0) in interp_markers(&lit) {
                    let inner = &lit[s0 + 2..e0 - 2];
                    kept.push((interp_from_inner(inner, l.text_span), at + s0, at + e0));
                }
            }
            Some(AttrValue::BoolTrue) => out.push_str("true"),
            None => {
                out.push_str(&text[j..end]);
                kept.push((interp, at, out.len()));
            }
        }
    }
    // Markers the scan never reached keep their offset past `copied`, shifted
    // by the length change so far (the parser only emits well-formed pairs,
    // so this is defensive).
    let shift = |at: usize| (at + out.len()).saturating_sub(copied);
    for interp in interps {
        let (s, e) = (interp.span.byte_start, interp.span.byte_end);
        let (s, e) = (shift(s.saturating_sub(base)), shift(e.saturating_sub(base)));
        kept.push((interp, s, e));
    }
    out.push_str(&text[copied..]);
    l.interps = kept
        .into_iter()
        .map(|(mut interp, start, end)| {
            interp.span = text_sub_span(l.text_span, &out, start, end);
            interp
        })
        .collect();
    // The spliced text re-runs the inline grammar (dsl 0.37.0 §3.6), so the
    // lowered plain text and segments follow the bound text.
    l.inline = lute_syntax::parse_inline_text(&out).0;
    let brace = spliced_brace(&out, &l.inline, &spliced);
    l.text = out;
    brace
}

/// 0.52.0 §3.1: the `E-INTERP-BRACE` of bound text `out` (parsed as
/// `written`), judged with each spliced literal argument (`spliced`, ranges
/// of `out`) fenced by an empty leaf modifier on both sides (`:x{}`). A
/// literal argument ending in `{` is written `\{`, which fuses with a `{{`
/// after it (`\{{{run.a}}` reads as a literal `{{` and no marker); the fence
/// keeps the two apart, and since a modifier is no text, the fenced parse
/// is the text the expansion means. A leaf, not a span: a `{` right after a
/// span's `]` opens its attributes.
///
/// - An odd run of `{` before a marker in the meant text is the line-text
///   fault ([`lute_syntax::line_text::brace_before_marker`]).
/// - An even run cannot be written by a plain argument either: a plain `{{`
///   in an argument is an opener without its `}}` (dsl 0.26.0 §3.1), and its
///   `\{\{` fuses with the marker after it, which `written` then lacks
///   (#221). The one spelling of a literal `{{` in an argument is `\\{{`
///   (lute 0.47.1), which never fuses.
fn spliced_brace(
    out: &str,
    written: &[InlineNode],
    spliced: &[(usize, usize)],
) -> Option<Diagnostic> {
    const FENCE: &str = ":x{}";
    if spliced.is_empty() {
        return None;
    }
    let mut probe = String::with_capacity(out.len() + 2 * FENCE.len() * spliced.len());
    let mut copied = 0;
    for &(start, end) in spliced {
        probe.push_str(&out[copied..start]);
        probe.push_str(FENCE);
        probe.push_str(&out[start..end]);
        probe.push_str(FENCE);
        copied = end;
    }
    probe.push_str(&out[copied..]);
    let (meant, diags) = lute_syntax::parse_inline_text(&probe);
    if let Some(found) = diags
        .into_iter()
        .find(|d| d.code == lute_syntax::parser::E_INTERP_BRACE)
    {
        return Some(found);
    }
    let (mut meant_markers, mut written_markers) = (Vec::new(), Vec::new());
    markers(&meant, &mut meant_markers);
    markers(written, &mut written_markers);
    let lost = meant_markers
        .iter()
        .zip(&written_markers)
        .find(|(m, w)| m.source != w.source)
        .map(|(m, _)| *m)
        .or_else(|| meant_markers.get(written_markers.len()).copied())?;
    Some(Diagnostic {
        code: lute_syntax::parser::E_INTERP_BRACE.to_string(),
        severity: Severity::Error,
        message: format!(
            "a `::use` argument ending in a plain `{{{{` merges with the `{{{{{}}}}}` spliced after \
             it, and the marker is lost: pass a literal `{{{{` in an argument as `\\\\{{{{` (lute \
             0.47.1)",
            lost.source
        ),
        evidence: None,
        span: lost.span,
        layer: Layer::Content,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    })
}

/// Every `{{…}}` marker of `nodes`, in order, modifier spans included.
fn markers<'a>(nodes: &'a [InlineNode], out: &mut Vec<&'a Interp>) {
    for node in nodes {
        match node {
            InlineNode::Interpolation(i) => out.push(i),
            InlineNode::Modifier(m) => markers(&m.children, out),
            InlineNode::Text { .. } => {}
        }
    }
}

/// A `::use` string argument (kept with its `\\` pairs by the attribute
/// parser) with every backslash run directly before a `{{` decoded as dsl
/// §4.4 reads a String: each `\\` pair is one backslash (a lone trailing `\`
/// stays). The line-text rule then judges the `{{` on what is spliced, so
/// `p="\\{{x}}"` passes a literal `{{x}}` and `p="\\\\{{x}}"` a backslash
/// and the marker (lute 0.47.1 §3). Backslashes elsewhere are left as
/// written, as before.
fn decode_opener_runs(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let (mut copied, mut at) = (0, 0);
    while let Some(rel) = raw[at..].find("{{") {
        let open = at + rel;
        let mut run = open;
        while run > copied && b[run - 1] == b'\\' {
            run -= 1;
        }
        let n = open - run;
        out.push_str(&raw[copied..run]);
        for _ in 0..n / 2 + n % 2 {
            out.push('\\');
        }
        out.push_str("{{");
        copied = open + 2;
        at = copied;
    }
    out.push_str(&raw[copied..]);
    out
}

/// `lit` with its inline-grammar punctuation (`: [ ] { }`, dsl 0.37.0 §3.6)
/// escaped OUTSIDE its `{{…}}` markers and `\{{` literal escapes — each with
/// the backslash run before it, read by the line-text rule
/// ([`lute_syntax::line_text::interp_sites`]) — which stay verbatim: spliced
/// argument text re-parses to exactly its own characters plus its
/// interpolations, never to a modifier. A backslash is doubled only where it
/// would otherwise escape something (before punctuation, or last), so a stray
/// `\` reads as itself.
fn escape_inline_literal(lit: &str) -> String {
    fn copy_escaped(chunk: &str, out: &mut String) {
        let mut chars = chunk.chars().peekable();
        while let Some(ch) = chars.next() {
            let escape = match ch {
                ':' | '[' | ']' | '{' | '}' => true,
                '\\' => chars
                    .peek()
                    .is_none_or(|n| matches!(n, '\\' | ':' | '[' | ']' | '{' | '}')),
                _ => false,
            };
            if escape {
                out.push('\\');
            }
            out.push(ch);
        }
    }
    let mut out = String::with_capacity(lit.len());
    let mut at = 0;
    for site in lute_syntax::line_text::interp_sites(lit) {
        let (run, end) = match site {
            InterpSite::Escaped { run, end } | InterpSite::Marker { run, end, .. } => (run, end),
            InterpSite::Unterminated { .. } => break,
        };
        copy_escaped(&lit[at..run], &mut out);
        out.push_str(&lit[run..end]);
        at = end;
    }
    copy_escaped(&lit[at..], &mut out);
    out
}

/// dsl 0.26.0 §3.1/§3.2: bind the head of a component body line to its
/// `::use`. `@@who:` speaks as the cast member the `speaker` param's
/// argument names; `as=@who` over a `speaker` param shows that member's
/// display name (`names`, [`speaker_display_args`]) exactly as `{{@who}}` in
/// the text does; and a `{{@p}}` inside a line attribute string renders as
/// it would in the text — a speaker param's name, a literal argument
/// verbatim. Every other attribute position keeps binding the id
/// ([`bind_component_body`](lute_check::component_effects::bind_component_body)).
pub(crate) fn bind_line_head(
    l: &mut Line,
    args: &BTreeMap<String, AttrValue>,
    names: &BTreeMap<String, AttrValue>,
) {
    if let Some(AttrValue::Str(id)) = l.speaker.strip_prefix('@').and_then(|p| args.get(p)) {
        l.speaker = id.clone();
    }
    for a in &mut l.attrs {
        let bound = match &a.value {
            AttrValue::Ref(slot) if a.key == "as" => slot
                .raw
                .trim()
                .strip_prefix('@')
                .and_then(|p| names.get(p))
                .cloned(),
            AttrValue::Str(s) if s.contains("{{") => {
                Some(AttrValue::Str(interpolate_params(s, args, names)))
            }
            _ => None,
        };
        if let Some(v) = bound {
            a.value = v;
        }
    }
}

/// Replace each `{{@p}}` marker of `text` that names a param bound to a
/// literal: a speaker param by its display name (`names`), any other by its
/// literal argument. Every other marker is kept verbatim.
fn interpolate_params(
    text: &str,
    args: &BTreeMap<String, AttrValue>,
    names: &BTreeMap<String, AttrValue>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (s, e) in interp_markers(text) {
        let inner = text[s + 2..e - 2].trim();
        let value = inner
            .strip_prefix('@')
            .and_then(|p| names.get(p).or_else(|| args.get(p)));
        let lit = match value {
            Some(AttrValue::Str(v)) => v.as_str(),
            Some(AttrValue::BoolTrue) => "true",
            _ => continue,
        };
        out.push_str(&text[copied..s]);
        out.push_str(lit);
        copied = e;
    }
    out.push_str(&text[copied..]);
    out
}

/// The span of `text[start..end]` for a line text beginning at `text_span`
/// (single-line: `line` is the text's, the character column and UTF-16
/// offset advance by the prefix's own counts).
#[expect(
    clippy::cast_possible_truncation,
    reason = "a position within one source text: `Span` positions are `u32`, and a text over 4 GiB wraps, as before"
)]
fn text_sub_span(text_span: Span, text: &str, start: usize, end: usize) -> Span {
    let (start, end) = (start.min(text.len()), end.min(text.len()));
    let u16_len = |s: &str| {
        s.chars()
            .map(|c| u32::try_from(c.len_utf16()).expect("a char is 1 or 2 UTF-16 units"))
            .sum::<u32>()
    };
    let prefix = text.get(..start).unwrap_or("");
    let u16_start = text_span.utf16_range.0 + u16_len(prefix);
    Span {
        byte_start: text_span.byte_start + start,
        byte_end: text_span.byte_start + end,
        line: text_span.line,
        column: text_span.column + prefix.chars().count() as u32,
        utf16_range: (
            u16_start,
            u16_start + u16_len(text.get(start..end).unwrap_or("")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.52.0 §3.1: a spliced literal ending in an odd run of `{` before a
    /// marker is found although its `\{` fuses with the `{{` in `out`; so is
    /// a plain `{{` whose `\{\{` swallows the marker after it (#221). The
    /// `\\{{` spelling, a separated brace and a run before plain text are
    /// clean.
    #[test]
    fn spliced_brace_reads_the_meant_text() {
        let splice = |before: &str, arg: &str, after: &str| {
            let lit = escape_inline_literal(arg);
            let out = format!("{before}{lit}{after}");
            let written = lute_syntax::parse_inline_text(&out).0;
            spliced_brace(&out, &written, &[(before.len(), before.len() + lit.len())])
                .map(|d| (d.code, d.message))
        };
        let odd = |arg: &str, after: &str, braces: &str| {
            let (code, message) = splice("S ", arg, after).expect("an odd run");
            assert_eq!(code, "E-INTERP-BRACE");
            assert!(
                message.starts_with(&format!(
                    "a literal `{braces}` directly before `{{{{run.a}}}}`"
                )),
                "{message}"
            );
        };
        odd("{", "{{run.a}} E", "{");
        odd("x{", "{{run.a}}", "{");
        odd("{\\{{", "{{run.a}}", "{{{");
        // The marker inside the argument itself.
        odd("{\\{{{{run.a}}", " E", "{{{");
        for arg in ["{{", "x{{", "{{{{"] {
            let (code, message) = splice("S ", arg, "{{run.a}} E").expect("a swallowed marker");
            assert_eq!(code, "E-INTERP-BRACE");
            assert_eq!(
                message,
                "a `::use` argument ending in a plain `{{` merges with the `{{run.a}}` spliced \
                 after it, and the marker is lost: pass a literal `{{` in an argument as `\\\\{{` \
                 (lute 0.47.1)"
            );
        }
        assert_eq!(splice("S ", "{ ", "{{run.a}}"), None);
        assert_eq!(splice("S ", "\\{{", "{{run.a}}"), None);
        assert_eq!(splice("S ", "{", "x{{run.a}}"), None);
        assert_eq!(splice("S ", "{{", " x"), None);
        assert_eq!(splice("S ", "a\\", "{{run.a}}"), None);
    }
}
