//! Screen documents (`kind: screen`): what declares a tag, the keys written
//! on it, and where the document reads the `data.` model.

use lute_core_span::Span;
use lute_manifest::schema::{AttrDecl, DirectiveDecl};
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::{Field, Literal, Type};
use lute_syntax::ast::{Arm, Attr, AttrValue, CelSlot, Document, Node};

use crate::cursor::{byte_span, node_span, path_tokens, span_contains};

/// The built-in `::check`, which adds a check to the input it is written in.
pub const CHECK_TAG: &str = "check";

const UNIVERSAL_KEYS: &[TagAttr<'static>] = &[
    TagAttr {
        name: "id",
        ty: &Type::Str,
        required: false,
        default: None,
        description: Some("names the component; assigned when omitted"),
    },
    TagAttr {
        name: "when",
        ty: &Type::Bool,
        required: false,
        default: None,
        description: Some("a condition over `data.` that keeps the component"),
    },
    // Last: only a component that takes many children has it.
    TagAttr {
        name: "each",
        ty: &Type::Str,
        required: false,
        default: None,
        description: Some(
            "a `data.` list: repeats the one child, which reads its row as `item.<field>`",
        ),
    },
];

const CHECK_ATTRS: &[TagAttr<'static>] = &[
    TagAttr {
        name: "call",
        ty: &Type::Action,
        required: true,
        default: None,
        description: Some(
            "the function that checks the input; the bound value is its first argument",
        ),
    },
    TagAttr {
        name: "message",
        ty: &Type::Str,
        required: true,
        default: None,
        description: Some("shown when the check fails"),
    },
];

/// Whether `doc` declares `kind: screen`, so its tags name components.
pub fn is_screen(doc: &Document) -> bool {
    !doc.screen.is_empty()
        || lute_check::resolve_doc_kind(&doc.meta).0 == Some(lute_check::DocKind::Screen)
}

/// What declares a tag of a screen document.
#[derive(Clone, Copy, Debug)]
pub enum TagDecl<'s> {
    /// A component of `snapshot.elements`.
    Component(&'s DirectiveDecl),
    /// A row of the list-of-record attribute `name`.
    Row {
        name: &'s str,
        description: Option<&'s str>,
        fields: &'s [Field],
    },
    /// A block named after a further child slot of the enclosing component or
    /// row.
    Slot {
        name: &'s str,
        description: Option<&'s str>,
    },
    /// [`CHECK_TAG`].
    Check,
}

/// One attribute of a tag, whether a component, a row or `::check` declares it.
#[derive(Clone, Copy, Debug)]
pub struct TagAttr<'s> {
    pub name: &'s str,
    pub ty: &'s Type,
    pub required: bool,
    pub default: Option<&'s Literal>,
    pub description: Option<&'s str>,
}

/// Whether the attribute type holds child components.
fn is_child_slot(ty: &Type) -> bool {
    match ty {
        Type::List(inner) => **inner == Type::Component,
        ty => *ty == Type::Component,
    }
}

/// The row fields of a list-of-record type.
pub fn row_fields(ty: &Type) -> Option<&[Field]> {
    match ty {
        Type::List(inner) => match &**inner {
            Type::Record(fields) => Some(fields),
            _ => None,
        },
        _ => None,
    }
}

impl<'s> TagDecl<'s> {
    pub fn name(self) -> &'s str {
        match self {
            TagDecl::Component(decl) => &decl.name,
            TagDecl::Row { name, .. } | TagDecl::Slot { name, .. } => name,
            TagDecl::Check => CHECK_TAG,
        }
    }

    pub fn description(self) -> Option<&'s str> {
        match self {
            TagDecl::Component(decl) => decl.description.as_deref(),
            TagDecl::Row { description, .. } | TagDecl::Slot { description, .. } => description,
            TagDecl::Check => Some("adds a check to the input it is written in"),
        }
    }

    /// Every declared attribute, those written as children included.
    pub fn attrs(self) -> impl Iterator<Item = TagAttr<'s>> {
        let (attrs, fields, built_in): (&'s [AttrDecl], &'s [Field], &'s [TagAttr<'s>]) = match self
        {
            TagDecl::Component(decl) => (&decl.attrs, &[], &[]),
            TagDecl::Row { fields, .. } => (&[], fields, &[]),
            TagDecl::Slot { .. } => (&[], &[], &[]),
            TagDecl::Check => (&[], &[], CHECK_ATTRS),
        };
        attrs
            .iter()
            .map(|a| TagAttr {
                name: &a.name,
                ty: &a.ty,
                required: a.required,
                default: a.default.as_ref(),
                description: a.description.as_deref(),
            })
            .chain(fields.iter().map(|f| TagAttr {
                name: &f.name,
                ty: &f.ty,
                required: f.required,
                default: f.default.as_ref(),
                description: None,
            }))
            .chain(built_in.iter().copied())
    }

    /// The keys written in the tag's head: the attributes that are not written
    /// as children and, on a component, `id`, `when` and — when it takes many
    /// children — `each`.
    pub fn keys(self) -> impl Iterator<Item = TagAttr<'s>> {
        let universal: &'s [TagAttr<'s>] = match self {
            TagDecl::Component(decl) => {
                let many = decl.child_slots().any(|a| matches!(a.ty, Type::List(_)));
                &UNIVERSAL_KEYS[..if many { 3 } else { 2 }]
            }
            _ => &[],
        };
        self.attrs()
            .filter(|a| !is_child_slot(a.ty) && row_fields(a.ty).is_none())
            .chain(universal.iter().copied())
    }

    pub fn key(self, name: &str) -> Option<TagAttr<'s>> {
        self.keys().find(|a| a.name == name)
    }

    /// The child tags that name an attribute of this declaration: one per row
    /// list, and one per child slot after the first (which direct children
    /// fill).
    pub fn named_children(self) -> impl Iterator<Item = TagDecl<'s>> {
        let mut slots = 0_usize;
        self.attrs().filter_map(move |a| {
            if let Some(fields) = row_fields(a.ty) {
                return Some(TagDecl::Row {
                    name: a.name,
                    description: a.description,
                    fields,
                });
            }
            if !is_child_slot(a.ty) {
                return None;
            }
            slots += 1;
            (slots > 1).then_some(TagDecl::Slot {
                name: a.name,
                description: a.description,
            })
        })
    }
}

/// What the child tag `tag` of `parent` is: a tag naming one of the parent's
/// row lists or further slots is that; any other is a component.
fn child_decl<'s>(
    snapshot: &'s CapabilitySnapshot,
    parent: Option<TagDecl<'s>>,
    tag: &str,
) -> Option<TagDecl<'s>> {
    if tag == CHECK_TAG {
        return Some(TagDecl::Check);
    }
    parent
        .and_then(|parent| parent.named_children().find(|c| c.name() == tag))
        .or_else(|| snapshot.elements.get(tag).map(TagDecl::Component))
}

/// A tag as written: a `<name …>` block or a `::name{…}` leaf.
#[derive(Clone, Copy, Debug)]
pub struct ScreenHead<'d, 's> {
    pub tag: &'d str,
    /// The whole node, a block's body and close included.
    pub span: Span,
    pub attrs: &'d [Attr],
    pub when: Option<&'d CelSlot>,
    pub block: bool,
    pub decl: Option<TagDecl<'s>>,
}

impl ScreenHead<'_, '_> {
    /// The byte just past the tag name.
    pub fn name_end(&self) -> usize {
        let sigil = if self.block { "<" } else { "::" };
        self.span.byte_start + sigil.len() + self.tag.len()
    }
}

/// Where an offset sits in a screen document's tree.
#[derive(Debug, Default)]
pub struct ScreenSite<'d, 's> {
    /// The innermost tag whose node holds the offset.
    pub head: Option<ScreenHead<'d, 's>>,
    /// The `each` paths of the elements around `head`, outermost first.
    pub each: Vec<&'d str>,
}

/// The innermost tag holding `off`, and the repetitions it sits in.
pub fn site_at<'d, 's>(
    doc: &'d Document,
    snapshot: &'s CapabilitySnapshot,
    off: usize,
) -> ScreenSite<'d, 's> {
    let mut site = ScreenSite::default();
    let mut nodes: &[Node] = &doc.screen;
    let mut parent = None;
    while let Some(node) = nodes.iter().find(|n| span_contains(node_span(n), off)) {
        let head = match node {
            Node::Element(e) => ScreenHead {
                tag: &e.tag,
                span: e.span,
                attrs: &e.attrs,
                when: e.when.as_ref(),
                block: true,
                decl: child_decl(snapshot, parent, &e.tag),
            },
            Node::Directive(d) => ScreenHead {
                tag: &d.tag,
                span: d.span,
                attrs: &d.attrs,
                when: d.when.as_ref(),
                block: false,
                decl: child_decl(snapshot, parent, &d.tag),
            },
            Node::Match(m) => {
                let arm = m.arms.iter().find_map(|arm| {
                    let (Arm::When { body, span, .. } | Arm::Otherwise { body, span, .. }) = arm;
                    span_contains(*span, off).then_some(body)
                });
                let Some(body) = arm else { break };
                nodes = body;
                continue;
            }
            _ => break,
        };
        if let Some(each) = site.head.and_then(|h| str_attr(h.attrs, "each")) {
            site.each.push(each);
        }
        parent = head.decl;
        site.head = Some(head);
        match node {
            Node::Element(e) => nodes = &e.body,
            _ => break,
        }
    }
    site
}

fn str_attr<'d>(attrs: &'d [Attr], key: &str) -> Option<&'d str> {
    attrs.iter().find_map(|a| match &a.value {
        AttrValue::Str(value) if a.key == key => Some(value.as_str()),
        _ => None,
    })
}

/// The declaration of the block still open at the end of `before` — a body up
/// to the line a tag is being typed on — and whether a `<match>` arm lies
/// between that block and the line. Read from the tag lines, not the tree: a
/// block being written has no close yet.
pub fn open_block_at<'s>(
    snapshot: &'s CapabilitySnapshot,
    before: &str,
) -> (Option<TagDecl<'s>>, bool) {
    let code = lute_syntax::lex::strip_comments(before);
    let mut open: Vec<&str> = Vec::new();
    for line in code.lines().map(str::trim) {
        if let Some(close) = line.strip_prefix("</") {
            let name = tag_ident(close);
            if let Some(at) = open.iter().rposition(|tag| *tag == name) {
                open.truncate(at);
            }
        } else if let Some(rest) = line.strip_prefix('<') {
            let name = tag_ident(rest);
            if !name.is_empty() && line.ends_with('>') && !line.ends_with("/>") {
                open.push(name);
            }
        }
    }
    let mut block = None;
    let mut in_arm = false;
    for tag in open {
        if matches!(tag, "match" | "when" | "otherwise") {
            in_arm = true;
        } else {
            block = child_decl(snapshot, block, tag);
            in_arm = false;
        }
    }
    (block, in_arm)
}

/// The tag name `text` starts with.
fn tag_ident(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(text.len());
    &text[..end]
}

/// Every `data.` path an attribute value reads — a `{{…}}` binding, or any path
/// of an expression (`each`, an `action`, a `::check` call) — canonical, with
/// the span of `src` it is written over. Conditions are CEL slots, which
/// [`crate::cursor::path_uses`] walks.
pub fn data_reads(doc: &Document, snapshot: &CapabilitySnapshot, src: &str) -> Vec<(String, Span)> {
    let mut out = Vec::new();
    reads_in_nodes(&doc.screen, snapshot, src, None, &mut out);
    out
}

fn reads_in_nodes<'s>(
    nodes: &[Node],
    snapshot: &'s CapabilitySnapshot,
    src: &str,
    parent: Option<TagDecl<'s>>,
    out: &mut Vec<(String, Span)>,
) {
    for node in nodes {
        match node {
            Node::Element(e) => {
                let decl = child_decl(snapshot, parent, &e.tag);
                reads_in_attrs(&e.attrs, decl, src, out);
                reads_in_nodes(&e.body, snapshot, src, decl, out);
            }
            Node::Directive(d) => {
                let decl = child_decl(snapshot, parent, &d.tag);
                reads_in_attrs(&d.attrs, decl, src, out);
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    reads_in_nodes(body, snapshot, src, parent, out);
                }
            }
            _ => {}
        }
    }
}

fn reads_in_attrs(
    attrs: &[Attr],
    decl: Option<TagDecl<'_>>,
    src: &str,
    out: &mut Vec<(String, Span)>,
) {
    for attr in attrs {
        if !matches!(attr.value, AttrValue::Str(_)) {
            continue;
        }
        // The source as written, not the decoded value, so spans are exact.
        let base = attr.value_span.byte_start;
        let Some(raw) = src.get(base..attr.value_span.byte_end) else {
            continue;
        };
        let expression = attr.key == "each"
            || decl
                .and_then(|d| d.key(&attr.key))
                .is_some_and(|a| *a.ty == Type::Action);
        if expression {
            push_reads(raw, base, out);
        } else {
            for (start, end) in lute_syntax::line_text::interp_markers(raw) {
                push_reads(&raw[start + 2..end - 2], base + start + 2, out);
            }
        }
    }
}

fn push_reads(raw: &str, base: usize, out: &mut Vec<(String, Span)>) {
    out.extend(
        path_tokens(raw)
            .into_iter()
            .filter(|(path, _)| path.starts_with("data."))
            .map(|(path, (start, end))| (path, byte_span(base + start, base + end))),
    );
}
