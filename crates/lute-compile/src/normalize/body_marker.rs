//! The `::body` markers that split a template expansion.

use lute_syntax::ast::{Attr, AttrValue, Directive, Node};

use super::sentinel::BODY_SPLIT_ATTR;

/// dsl 0.27.0 §6: a `::body` directive — a template body's split point, or
/// the host marker a `<beat use>` desugars to.
pub(crate) fn is_body_marker(n: &Node) -> bool {
    matches!(n, Node::Directive(d) if d.tag == lute_check::templates::BODY_DIRECTIVE)
}

/// A sentinel copy marked [`BODY_SPLIT_ATTR`].
pub(crate) fn body_split(mut node: Node) -> Node {
    if let Node::Directive(d) = &mut node {
        d.attrs.push(Attr {
            key: BODY_SPLIT_ATTR.to_string(),
            value: AttrValue::Str(String::new()),
            value_span: d.span,
            span: d.span,
        });
    }
    node
}

/// The template a host `::body{component="…"}` marker closes.
pub(crate) fn body_marker_for(n: &Node) -> Option<&str> {
    match n {
        Node::Directive(d) => marker_component(d),
        _ => None,
    }
}

/// A directive's plain `component="…"` attribute.
pub(crate) fn marker_component(d: &Directive) -> Option<&str> {
    d.attrs.iter().find_map(|a| match (&*a.key, &a.value) {
        ("component", AttrValue::Str(s)) => Some(s.as_str()),
        _ => None,
    })
}
