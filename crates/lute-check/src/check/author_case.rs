//! Authoring case (dsl 0.37.0 §2.1, D14): attribute, tag-attribute and
//! frontmatter keys are lowerCamelCase. A key containing `_` is
//! `E-AUTHOR-CASE`, naming its lowerCamelCase spelling.

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_syntax::ast::{Arm, Attr, ClipNode, Document, Node};

/// `E-AUTHOR-CASE`: an author key that is not lowerCamelCase (it contains
/// `_`).
pub const E_AUTHOR_CASE: &str = "E-AUTHOR-CASE";

/// The lowerCamelCase spelling of a `snake_case` key: `voice_key` →
/// `voiceKey`. Empty segments (`a__b`, `_a`) are dropped.
pub fn lower_camel(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for (i, seg) in key.split('_').filter(|s| !s.is_empty()).enumerate() {
        let mut chars = seg.chars();
        if let Some(first) = chars.next() {
            if i == 0 {
                out.extend(first.to_lowercase());
            } else {
                out.extend(first.to_uppercase());
            }
            out.push_str(chars.as_str());
        }
    }
    out
}

fn diag(what: &str, key: &str, span: Span, layer: Layer) -> Diagnostic {
    Diagnostic {
        code: E_AUTHOR_CASE.to_string(),
        severity: Severity::Error,
        message: format!(
            "{what} `{key}` is not lowerCamelCase — write `{}`; authoring keys never contain `_` \
             (dsl 0.37.0 §2.1)",
            lower_camel(key)
        ),
        evidence: None,
        span,
        layer,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

fn nodes<'a>(list: &'a [Node], f: &mut impl FnMut(Span, &'a [Attr], Layer)) {
    for node in list {
        match node {
            Node::Line(l) => f(l.span, &l.attrs, Layer::Content),
            Node::Directive(d) => f(d.span, &d.attrs, Layer::Staging),
            Node::Branch(b) => {
                f(b.span, &b.attrs, Layer::Logic);
                for c in &b.choices {
                    f(c.span, &c.attrs, Layer::Logic);
                    nodes(&c.body, f);
                }
            }
            Node::Hub(h) => {
                f(h.span, &h.attrs, Layer::Logic);
                for c in &h.choices {
                    f(c.span, &c.attrs, Layer::Logic);
                    nodes(&c.body, f);
                }
                if let Some(r) = &h.on_return {
                    f(r.span, &r.attrs, Layer::Logic);
                    nodes(&r.body, f);
                }
            }
            Node::Match(m) => {
                f(m.span, &m.attrs, Layer::Logic);
                for arm in &m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    nodes(body, f);
                }
            }
            Node::Objective(o) => {
                f(o.span, &o.attrs, Layer::Logic);
                for r in &o.rewards {
                    f(r.span, &r.attrs, Layer::Logic);
                }
                nodes(&o.body, f);
            }
            Node::On(o) => {
                f(o.span, &o.attrs, Layer::Logic);
                nodes(&o.body, f);
            }
            Node::Timeline(t) => {
                for clip in t.tracks.iter().flat_map(|track| &track.clips) {
                    match &clip.node {
                        ClipNode::Directive(d) => f(d.span, &d.attrs, Layer::Staging),
                        ClipNode::Set(_) => {}
                    }
                }
            }
            Node::Set(_) | Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// Every element of `doc` whose head takes authored keys: its span (where
/// [`lute_syntax::authored_attrs`] reads the head), the attributes the parser
/// left on it, and its layer. `E-AUTHOR-CASE` and `lute fix` visit the same
/// heads.
pub(crate) fn for_each_head<'a>(doc: &'a Document, f: &mut impl FnMut(Span, &'a [Attr], Layer)) {
    for s in &doc.sections {
        nodes(&s.body, f);
    }
    for q in &doc.quests {
        f(q.span, &q.attrs, Layer::Logic);
        for r in &q.rewards {
            f(r.span, &r.attrs, Layer::Logic);
        }
        nodes(&q.body, f);
    }
    for e in &doc.entries {
        f(e.span, &e.attrs, Layer::Logic);
        nodes(&e.body, f);
    }
    for b in &doc.beats {
        f(b.span, &b.attrs, Layer::Logic);
        nodes(&b.body, f);
    }
}

/// `E-AUTHOR-CASE` for every authored key of `doc` containing `_`: the
/// residual attributes of every line, directive and tag, and the top-level
/// frontmatter keys.
pub(crate) fn check_author_case(doc: &Document) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if let Ok(yaml_serde::Value::Mapping(map)) = yaml_serde::from_str::<yaml_serde::Value>(
        crate::chapters::authored_yaml(&doc.meta.raw_yaml),
    ) {
        for key in map.keys().filter_map(yaml_serde::Value::as_str) {
            if key.contains('_') {
                out.push(diag(
                    "frontmatter key",
                    key,
                    crate::meta::meta_key_span(&doc.meta, key),
                    Layer::Content,
                ));
            }
        }
    }
    for_each_head(doc, &mut |_, list, layer| {
        for a in list.iter().filter(|a| a.key.contains('_')) {
            out.push(diag("attribute", &a.key, a.span, layer));
        }
    });
    out
}
