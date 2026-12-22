//! One component, or one row (a record or a map written as a child): its
//! attributes, its rows and its child slots. Both are a set of named, typed
//! fields, so one walk ([`Resolver::fields`]) fills either.

use std::borrow::Cow;
use std::collections::BTreeMap;

use lute_core_span::Span;
use lute_manifest::schema::AttrDecl;
use lute_manifest::suggest::did_you_mean;
use lute_manifest::types::{Field, Type};
use lute_syntax::ast::{Attr, AttrValue, CelSlot, Directive, Element, Node};

use super::nodes::{node_span, presence, Parent, CHECK};
use super::{
    DataPath, Item, Resolver, ScreenComponent, ScreenNode, ScreenValue, E_ATTR_TYPE,
    E_MISSING_ATTR, E_SCREEN_CHILD, E_SCREEN_ID_DUP, E_UNKNOWN_ATTR,
};

/// The keys every component takes beside its own attributes.
const COMPONENT_KEYS: &[&str] = lute_manifest::reserved::SCREEN_COMPONENT_KEYS;

/// A named, typed field: an attribute of a component or a field of a row.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Decl<'d> {
    Attr(&'d AttrDecl),
    Field(&'d Field),
    /// An entry of a map row, named by the author.
    Entry {
        name: &'d str,
        ty: &'d Type,
    },
}

impl<'d> Decl<'d> {
    pub(crate) fn name(self) -> &'d str {
        match self {
            Decl::Attr(a) => &a.name,
            Decl::Field(f) => &f.name,
            Decl::Entry { name, .. } => name,
        }
    }

    pub(crate) fn ty(self) -> &'d Type {
        match self {
            Decl::Attr(a) => &a.ty,
            Decl::Field(f) => &f.ty,
            Decl::Entry { ty, .. } => ty,
        }
    }

    fn required(self) -> bool {
        match self {
            Decl::Attr(a) => a.required,
            Decl::Field(f) => f.required,
            Decl::Entry { .. } => false,
        }
    }

    /// The field as the attribute declaration the shared value check reads.
    pub(crate) fn as_attr(self) -> Cow<'d, AttrDecl> {
        match self {
            Decl::Attr(a) => Cow::Borrowed(a),
            Decl::Field(_) | Decl::Entry { .. } => Cow::Owned(AttrDecl {
                name: self.name().to_string(),
                required: self.required(),
                ty: self.ty().clone(),
                default: None,
                description: None,
            }),
        }
    }
}

/// Whether `ty` holds child components.
pub(crate) fn is_slot(ty: &Type) -> bool {
    match ty {
        Type::Component => true,
        Type::List(item) => **item == Type::Component,
        _ => false,
    }
}

/// The type of one row, for a type written as child rows: a record or a map,
/// or a list of either.
fn row_type(ty: &Type) -> Option<&Type> {
    let row = match ty {
        Type::List(item) => &**item,
        ty => ty,
    };
    matches!(row, Type::Record(_) | Type::Map { .. }).then_some(row)
}

/// Whether `ty` is written as child rows.
pub(crate) fn is_rows(ty: &Type) -> bool {
    row_type(ty).is_some()
}

/// A tag of a screen document, leaf or block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Head<'n> {
    pub(crate) tag: &'n str,
    pub(crate) attrs: &'n [Attr],
    pub(crate) when: Option<&'n CelSlot>,
    /// `None` for a leaf, `::name{…}`.
    pub(crate) body: Option<&'n [Node]>,
    /// Where a message about the tag itself points.
    pub(crate) at: Span,
    pub(crate) span: Span,
}

impl<'n> Head<'n> {
    pub(crate) fn leaf(d: &'n Directive) -> Self {
        Head {
            tag: &d.tag,
            attrs: &d.attrs,
            when: d.when.as_ref(),
            body: None,
            at: d.span,
            span: d.span,
        }
    }

    pub(crate) fn block(e: &'n Element) -> Self {
        Head {
            tag: &e.tag,
            attrs: &e.attrs,
            when: e.when.as_ref(),
            body: Some(&e.body),
            at: e.tag_span,
            span: e.span,
        }
    }

    /// The head of a component, row or slot node.
    fn of(node: &'n Node) -> Option<Self> {
        match node {
            Node::Directive(d) => Some(Self::leaf(d)),
            Node::Element(e) => Some(Self::block(e)),
            _ => None,
        }
    }

    /// The tag as it is written.
    pub(crate) fn shown(&self) -> String {
        if self.body.is_some() {
            format!("<{}>", self.tag)
        } else {
            format!("::{}", self.tag)
        }
    }

    fn attr(&self, key: &str) -> Option<&'n Attr> {
        self.attrs.iter().find(|a| a.key == key)
    }

    /// The entries of a map row whose values are `ty`: every name written, as
    /// an attribute or, for values written as children, as a child.
    fn entries<'d>(&self, ty: &'d Type) -> Vec<Decl<'d>>
    where
        'n: 'd,
    {
        let children = self
            .body
            .filter(|_| is_rows(ty) || is_slot(ty))
            .unwrap_or_default();
        self.attrs
            .iter()
            .map(|a| a.key.as_str())
            .chain(children.iter().filter_map(Head::of).map(|c| c.tag))
            .map(|name| Decl::Entry { name, ty })
            .collect()
    }
}

/// The children of one slot, with where they were first written.
struct Group<'n> {
    nodes: Vec<&'n Node>,
    at: Span,
    /// Filled more than once, as reported: its children are not counted.
    twice: bool,
}

/// The list an `each` repeats over, when the head has one.
struct Each<'n, 'a> {
    attr: &'n Attr,
    rows: Option<DataPath>,
    item: Item<'a>,
}

/// The fields a head filled.
struct Filled {
    props: Vec<(String, ScreenValue)>,
    /// An attribute was written whose value was refused.
    faulty: bool,
}

impl<'a> Resolver<'a> {
    pub(crate) fn component(&mut self, head: Head<'_>, parent: Parent<'_>) -> Option<ScreenNode> {
        let id = head.attr("id").and_then(|attr| self.id(&head, attr));
        let guard = head.when.map(|when| self.guard(when));
        let Some(decl) = self.snapshot.element(head.tag) else {
            self.unknown_component(&head, parent);
            // Its children are still judged; its rows cannot be told from
            // components, so an unknown tag among them is not reported.
            let item = self.item;
            if head.attr("each").is_some() {
                self.item = Item::Unknown;
            }
            let body = head.body.unwrap_or_default();
            self.nodes(body.iter().filter(|n| !is_check(n)), Parent::Unknown);
            self.item = item;
            return None;
        };
        let owner = head.shown();
        let decls: Vec<Decl<'a>> = decl.attrs.iter().map(Decl::Attr).collect();
        let each = head.attr("each").map(|attr| {
            let (rows, item) = self.each_rows(&owner, attr);
            Each { attr, rows, item }
        });
        let filled = self.fields(&head, &owner, &decls, COMPONENT_KEYS, each);
        // `value` is what an input edits; without one, the first bound
        // attribute is.
        let bound = filled
            .props
            .iter()
            .filter_map(|(name, value)| match value {
                ScreenValue::Bind(path) => Some((name, path)),
                _ => None,
            })
            .min_by_key(|(name, _)| *name != "value")
            .map(|(_, path)| path.clone());
        let mut checks = Vec::new();
        for node in head.body.unwrap_or_default() {
            if let Node::Directive(d) = node {
                if d.tag == CHECK {
                    checks.extend(self.check(d, &owner, bound.as_ref(), filled.faulty));
                }
            }
        }
        Some(ScreenNode::Component(ScreenComponent {
            wire_name: decl
                .component
                .as_ref()
                .map_or_else(|| head.tag.to_string(), |c| c.name.clone()),
            id,
            guard: guard.flatten(),
            props: filled.props,
            checks,
            span: head.span,
        }))
    }

    /// The authored `id`, reported when it is not one name or is taken by a
    /// component that can be shown together with this one.
    fn id(&mut self, head: &Head<'_>, attr: &Attr) -> Option<String> {
        let id = match &attr.value {
            AttrValue::Str(s) if !s.trim().is_empty() && !s.contains("{{") => s,
            _ => {
                self.report(
                    E_ATTR_TYPE,
                    format!(
                        "`id` of `{}` is one fixed name — write `id=\"<name>\"`, or leave it out \
                         to have one assigned",
                        head.shown()
                    ),
                    attr.span,
                );
                return None;
            }
        };
        if let Some(line) = self.ids.get(id) {
            let message = format!(
                "`{id}` is already the `id` of the component on line {line}, and both can be \
                 shown together — give this one another `id`, or put the two in different arms of \
                 one `<match>`"
            );
            self.report(E_SCREEN_ID_DUP, message, attr.span);
        } else {
            self.ids.insert(id.clone(), attr.span.line);
        }
        Some(id.clone())
    }

    /// Fill the fields `decls` of `head` from its attributes and its body.
    /// `keys` are the attributes the caller reads itself, empty for a row.
    fn fields<'n>(
        &mut self,
        head: &Head<'n>,
        owner: &str,
        decls: &[Decl<'_>],
        keys: &[&str],
        each: Option<Each<'n, 'a>>,
    ) -> Filled {
        let mut values: Vec<Option<ScreenValue>> = decls.iter().map(|_| None).collect();
        let mut written = vec![false; decls.len()];
        self.attributes(head, owner, decls, keys, &mut values, &mut written);
        let faulty = written.iter().zip(&values).any(|(w, v)| *w && v.is_none());

        // Sort the body into rows, slot blocks and plain children.
        let first_slot = decls.iter().position(|d| is_slot(d.ty()));
        let mut rows: BTreeMap<usize, Vec<&'n Node>> = BTreeMap::new();
        let mut slots: BTreeMap<usize, Group<'n>> = BTreeMap::new();
        let mut plain: Vec<&'n Node> = Vec::new();
        for node in head.body.unwrap_or_default() {
            if !keys.is_empty() && is_check(node) {
                continue;
            }
            let child = Head::of(node);
            let field = child.and_then(|c| decls.iter().position(|d| d.name() == c.tag));
            match (child, field) {
                (Some(_), Some(i)) if is_rows(decls[i].ty()) => {
                    rows.entry(i).or_default().push(node);
                }
                (Some(child), Some(i))
                    if is_slot(decls[i].ty())
                        && (Some(i) != first_slot
                            || self.snapshot.element(child.tag).is_none()) =>
                {
                    let nodes = self.slot_block(owner, &child, Some(i) == first_slot);
                    self.join(&mut slots, i, nodes, child.at, owner, decls[i].name());
                }
                _ => plain.push(node),
            }
        }

        for (i, nodes) in rows {
            let twice = std::mem::replace(&mut written[i], true);
            if twice {
                self.report(
                    E_SCREEN_CHILD,
                    format!(
                        "`{}` of `{owner}` is filled twice, by an attribute and by rows — keep one",
                        decls[i].name()
                    ),
                    node_span(nodes[0]),
                );
            }
            values[i] = self.rows(owner, decls[i], &nodes);
        }

        if let Some(at) = plain.first().map(|n| node_span(n)) {
            match first_slot {
                Some(i) => {
                    let nodes = std::mem::take(&mut plain);
                    self.join(&mut slots, i, nodes, at, owner, decls[i].name());
                }
                None => self.leaf_children(owner, decls, &plain, each.as_ref()),
            }
        }

        let list_slot = decls
            .iter()
            .position(|d| is_slot(d.ty()) && *d.ty() != Type::Component);
        if let Some(each) = &each {
            self.each_target(owner, each, list_slot, &slots);
        }
        let parent = Parent::Known { owner, decls };
        let outer = self.item;
        if let (Some(each), None) = (&each, list_slot) {
            // Misplaced, as just reported: its children still read its rows.
            self.item = each.item;
        }
        for (i, group) in slots {
            written[i] = true;
            values[i] = match &each {
                Some(each) if list_slot == Some(i) => self.template(owner, each, &group, parent),
                _ => self.slot(owner, decls[i], &group, parent),
            };
        }
        self.item = outer;
        // A block that writes no child of its required list holds none.
        if let Some(i) = list_slot.filter(|&i| {
            head.body.is_some() && each.is_none() && !written[i] && decls[i].required()
        }) {
            written[i] = true;
            values[i] = Some(ScreenValue::Children(Vec::new()));
        }

        for (i, decl) in decls.iter().enumerate() {
            let repeated = each.is_some() && list_slot == Some(i);
            if decl.required() && !written[i] && !repeated {
                self.missing(head, owner, *decl, Some(i) == first_slot);
            }
        }
        let props = decls
            .iter()
            .zip(values)
            .filter_map(|(d, v)| Some((d.name().to_string(), v?)))
            .collect();
        Filled { props, faulty }
    }

    /// The attributes written in the head.
    fn attributes(
        &mut self,
        head: &Head<'_>,
        owner: &str,
        decls: &[Decl<'_>],
        keys: &[&str],
        values: &mut [Option<ScreenValue>],
        written: &mut [bool],
    ) {
        for (at, attr) in head.attrs.iter().enumerate() {
            let twice = head.attrs[..at].iter().any(|a| a.key == attr.key)
                // `when` was lifted out of the list, so another one is a second.
                || (attr.key == "when" && head.when.is_some());
            if twice {
                self.report(
                    E_UNKNOWN_ATTR,
                    format!("`{}` is written twice on `{owner}` — remove one", attr.key),
                    attr.span,
                );
                continue;
            }
            if keys.contains(&attr.key.as_str()) {
                continue;
            }
            match decls.iter().position(|d| d.name() == attr.key) {
                Some(i) => {
                    written[i] = true;
                    values[i] = self.attribute(owner, decls[i], attr);
                }
                None => self.unknown_attr(owner, decls, keys, attr),
            }
        }
    }

    fn unknown_attr(&mut self, owner: &str, decls: &[Decl<'_>], keys: &[&str], attr: &Attr) {
        let names = || decls.iter().map(|d| d.name()).chain(keys.iter().copied());
        let near = did_you_mean(&attr.key, names());
        let advice = if !near.is_empty() {
            near
        } else if decls.is_empty() && keys.is_empty() {
            "; it takes no attributes".to_string()
        } else {
            let listed: Vec<String> = names().map(|n| format!("`{n}`")).collect();
            format!("; its attributes are {}", listed.join(", "))
        };
        self.report(
            E_UNKNOWN_ATTR,
            format!("`{owner}` has no attribute `{}`{advice}", attr.key),
            attr.span,
        );
    }

    /// The children of a block named after a slot, `<content>` … `</content>`.
    fn slot_block<'n>(&mut self, owner: &str, block: &Head<'n>, first: bool) -> Vec<&'n Node> {
        let name = block.tag;
        if first {
            self.report(
                E_SCREEN_CHILD,
                format!(
                    "children written directly inside `{owner}` already fill `{name}` — remove \
                     the `<{name}>` tags around them"
                ),
                block.at,
            );
        } else if block.body.is_none() {
            self.report(
                E_SCREEN_CHILD,
                format!(
                    "`{name}` of `{owner}` holds a component — write it as a block, `<{name}>` … \
                     `</{name}>`, with the component inside"
                ),
                block.at,
            );
        }
        for attr in block.attrs {
            self.report(
                E_UNKNOWN_ATTR,
                format!(
                    "`<{name}>` only marks a slot of `{owner}` and takes no attributes — write \
                     `{}` on the component inside it",
                    attr.key
                ),
                attr.span,
            );
        }
        if let Some(when) = block.when {
            self.report(
                E_UNKNOWN_ATTR,
                format!(
                    "`<{name}>` only marks a slot of `{owner}` and takes no `when` — guard the \
                     component inside it"
                ),
                when.span,
            );
        }
        block.body.unwrap_or_default().iter().collect()
    }

    /// Add `nodes` to slot `i`; filling it again is `E-SCREEN-CHILD`.
    fn join<'n>(
        &mut self,
        slots: &mut BTreeMap<usize, Group<'n>>,
        i: usize,
        nodes: Vec<&'n Node>,
        at: Span,
        owner: &str,
        name: &str,
    ) {
        match slots.get_mut(&i) {
            Some(group) => {
                group.nodes.extend(nodes);
                group.twice = true;
                self.report(
                    E_SCREEN_CHILD,
                    format!(
                        "`{name}` of `{owner}` is filled twice — keep all its children in one \
                         place"
                    ),
                    at,
                );
            }
            None => {
                let twice = false;
                slots.insert(i, Group { nodes, at, twice });
            }
        }
    }

    /// Children of a component that has no slot. They are still judged.
    fn leaf_children(
        &mut self,
        owner: &str,
        decls: &[Decl<'_>],
        nodes: &[&Node],
        each: Option<&Each<'_, 'a>>,
    ) {
        if let Some(child) = nodes.iter().find(|n| presence(std::iter::once(**n)).1 > 0) {
            let rows: Vec<String> = decls
                .iter()
                .filter(|d| is_rows(d.ty()))
                .map(|d| format!("`::{}{{…}}`", d.name()))
                .collect();
            let advice = if rows.is_empty() {
                format!("move this next to `{owner}`, or put both in a layout component")
            } else {
                format!(
                    "inside it write only its rows, {}, and move this next to it",
                    rows.join(", ")
                )
            };
            self.report(
                E_SCREEN_CHILD,
                format!("`{owner}` holds no components — {advice}"),
                node_span(child),
            );
        }
        let outer = self.item;
        if let Some(each) = each {
            self.item = each.item;
        }
        self.nodes(nodes.iter().copied(), Parent::Known { owner, decls });
        self.item = outer;
    }

    /// `each` needs a `{ list: component }` slot with a child to repeat.
    fn each_target(
        &mut self,
        owner: &str,
        each: &Each<'_, 'a>,
        list_slot: Option<usize>,
        slots: &BTreeMap<usize, Group<'_>>,
    ) {
        match list_slot {
            None => self.report(
                E_SCREEN_CHILD,
                format!(
                    "`{owner}` does not hold a list of components, so `each` has nothing to \
                     repeat — put `each` on a component that does, with this one as its child"
                ),
                each.attr.span,
            ),
            Some(i) if !slots.contains_key(&i) => self.report(
                E_SCREEN_CHILD,
                format!(
                    "`each` of `{owner}` repeats one child, and there is none — write it inside \
                     the block, reading the row as `{{{{item.<field>}}}}`"
                ),
                each.attr.span,
            ),
            Some(_) => {}
        }
    }

    /// The one child an `each` repeats.
    fn template(
        &mut self,
        owner: &str,
        each: &Each<'_, 'a>,
        group: &Group<'_>,
        parent: Parent<'_>,
    ) -> Option<ScreenValue> {
        let outer = std::mem::replace(&mut self.item, each.item);
        let children = self.nodes(group.nodes.iter().copied(), parent);
        self.item = outer;
        if group.twice {
            return None;
        }
        let (least, most) = presence(group.nodes.iter().copied());
        if most > 1 {
            self.report(
                E_SCREEN_CHILD,
                format!(
                    "`each` of `{owner}` repeats one child, and there are {most} — put them in \
                     one layout component, and move a child that does not repeat out of `{owner}`"
                ),
                second_child(&group.nodes).unwrap_or(group.at),
            );
            return None;
        }
        if least == 0 {
            self.report(
                E_SCREEN_CHILD,
                format!(
                    "the child `each` of `{owner}` repeats can be absent — put the `when` on \
                     `{owner}`, or give the `<match>` a component in every arm"
                ),
                group.at,
            );
            return None;
        }
        Some(ScreenValue::Each {
            rows: each.rows.clone()?,
            child: Box::new(children.into_iter().next()?),
        })
    }

    /// The children of one slot.
    fn slot(
        &mut self,
        owner: &str,
        decl: Decl<'_>,
        group: &Group<'_>,
        parent: Parent<'_>,
    ) -> Option<ScreenValue> {
        let children = self.nodes(group.nodes.iter().copied(), parent);
        if *decl.ty() != Type::Component {
            return Some(ScreenValue::Children(children));
        }
        if group.twice {
            return None;
        }
        let name = decl.name();
        let (least, most) = presence(group.nodes.iter().copied());
        if most > 1 {
            self.report(
                E_SCREEN_CHILD,
                format!(
                    "`{name}` of `{owner}` holds one component, and there are {most} — put them \
                     in one layout component"
                ),
                second_child(&group.nodes).unwrap_or(group.at),
            );
            return None;
        }
        if most == 0 {
            if decl.required() {
                self.report(
                    E_MISSING_ATTR,
                    format!(
                        "`{owner}` requires `{name}`, and nothing is written in it — write one \
                         component there"
                    ),
                    group.at,
                );
            }
            return None;
        }
        if least == 0 && decl.required() {
            self.report(
                E_MISSING_ATTR,
                format!(
                    "`{owner}` requires `{name}`, and the component written for it can be absent \
                     — put the `when` on `{owner}`, or give the `<match>` a component in every arm"
                ),
                group.at,
            );
            return None;
        }
        children
            .into_iter()
            .next()
            .map(|child| ScreenValue::Child(Box::new(child)))
    }

    /// The rows of a list attribute, or the one row of a record or a map.
    fn rows(&mut self, owner: &str, decl: Decl<'_>, nodes: &[&Node]) -> Option<ScreenValue> {
        let row_type = row_type(decl.ty())?;
        let mut rows = Vec::with_capacity(nodes.len());
        for row in nodes.iter().copied().filter_map(Head::of) {
            let shown = row.shown();
            if let Some(when) = row.when {
                self.report(
                    E_UNKNOWN_ATTR,
                    format!(
                        "`{shown}` is a row of `{owner}`, not a component, and takes no `when` — \
                         guard `{owner}`, or choose between two of them with a `<match>`"
                    ),
                    when.span,
                );
            }
            let fields: Vec<Decl<'_>> = match row_type {
                Type::Record(fields) => fields.iter().map(Decl::Field).collect(),
                Type::Map { value, .. } => row.entries(value),
                _ => Vec::new(),
            };
            rows.push(self.fields(&row, &shown, &fields, &[], None).props);
        }
        if matches!(decl.ty(), Type::List(_)) {
            return Some(ScreenValue::Rows(rows));
        }
        if let Some(second) = nodes.get(1) {
            let name = decl.name();
            self.report(
                E_SCREEN_CHILD,
                format!(
                    "`{name}` of `{owner}` is one record, and this writes it again — put its \
                     fields on one `::{name}{{…}}`"
                ),
                node_span(second),
            );
            return None;
        }
        rows.pop().map(ScreenValue::Record)
    }

    /// `E-MISSING-ATTR` for a required field nothing writes.
    fn missing(&mut self, head: &Head<'_>, owner: &str, decl: Decl<'_>, first_slot: bool) {
        let name = decl.name();
        let write = match decl.ty() {
            Type::Action => format!("write `{name}=\"<event>()\"`"),
            ty if is_slot(ty) && first_slot => format!(
                "write the component inside a block, `<{tag} …>` … `</{tag}>`",
                tag = head.tag
            ),
            ty if is_slot(ty) => {
                format!("write it inside, as a block `<{name}>` … `</{name}>`")
            }
            ty if is_rows(ty) => format!(
                "write it inside a block, `<{tag} …>` … `</{tag}>`, as `::{name}{{…}}`{}",
                if matches!(ty, Type::List(_)) {
                    ", one per row"
                } else {
                    ""
                },
                tag = head.tag
            ),
            Type::Enum(members) => format!("write `{name}=\"…\"`, one of {}", members.join(", ")),
            _ => format!("write `{name}=\"…\"`"),
        };
        self.report(
            E_MISSING_ATTR,
            format!("`{owner}` requires `{name}` — {write}"),
            head.at,
        );
    }
}

/// `::check{…}`, which belongs to the component around it.
fn is_check(node: &Node) -> bool {
    matches!(node, Node::Directive(d) if d.tag == CHECK)
}

/// Where the child that makes a slot hold two stands.
fn second_child(nodes: &[&Node]) -> Option<Span> {
    let mut shown = 0;
    nodes.iter().find_map(|n| {
        shown += presence(std::iter::once(*n)).1;
        (shown > 1).then(|| node_span(n))
    })
}
