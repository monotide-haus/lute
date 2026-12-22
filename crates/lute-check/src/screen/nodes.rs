//! The walk over the nodes of a screen: the root, children, `<match>`, and
//! what does not belong in a screen.

use lute_core_span::Span;
use lute_manifest::suggest::did_you_mean;
use lute_manifest::types::Literal;
use lute_syntax::ast::{Arm, Document, IsPattern, Match, Node};
use lute_syntax::is_pattern::{classify_is_literal, IsLiteral};

use super::component::{is_rows, is_slot, Decl, Head};
use super::{
    Resolver, ScreenArm, ScreenNode, E_SCREEN_CHILD, E_SCREEN_CONTENT, E_SCREEN_ROOT,
    E_UNKNOWN_ATTR, E_UNKNOWN_COMPONENT,
};
use crate::ctx::ExpectedType;
use crate::directives::LANGUAGE_DIRECTIVES;
use crate::logic_attrs::{check_arm_attrs, check_match_attrs};
use crate::match_check::{
    check_match_with_domain, is_pattern_literals, literal_is_foreign, resolve_subject, Domain,
    DomainInfo, E_MATCH_NO_SUBJECT, E_WHEN_LITERAL_DOMAIN, E_WHEN_PATTERN, E_WHEN_RANGE,
};

/// The tag of `::check{call="…" message="…"}`.
pub(crate) const CHECK: &str = "check";

/// How many component names an `E-UNKNOWN-COMPONENT` lists.
const LISTED_COMPONENTS: usize = 12;

/// What a node stands in, for the messages about it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Parent<'p> {
    /// The top of the document.
    Root,
    Known {
        owner: &'p str,
        decls: &'p [Decl<'p>],
    },
    /// A tag no plugin declares: a tag inside it may be one of its rows.
    Unknown,
}

impl<'a> Resolver<'a> {
    /// The root component of `doc`.
    pub(crate) fn root(&mut self, doc: &Document) -> Option<ScreenNode> {
        let nodes = self.nodes(&doc.screen, Parent::Root);
        let (least, most) = presence(&doc.screen);
        if most == 0 {
            self.report(
                E_SCREEN_ROOT,
                "this screen has no component — write one component, and everything else inside \
                 it"
                .to_string(),
                doc.meta.span,
            );
            return None;
        }
        let mut shown = 0;
        let first_or_second = doc.screen.iter().find(|n| {
            shown += presence(std::iter::once(*n)).1;
            shown >= most.min(2)
        });
        let at = first_or_second.map_or(doc.meta.span, node_span);
        if most > 1 {
            self.report(
                E_SCREEN_ROOT,
                format!(
                    "this screen has {most} root components, and a screen has one — put them \
                     inside one layout component"
                ),
                at,
            );
            return None;
        }
        if least == 0 {
            self.report(
                E_SCREEN_ROOT,
                "the root component of a screen is always shown, and this one can be absent — \
                 remove its `when` and guard the components inside it, or give the `<match>` one \
                 component in every arm"
                    .to_string(),
                at,
            );
            return None;
        }
        nodes.into_iter().next()
    }

    /// Resolve sibling nodes, reporting each one that is no component.
    pub(crate) fn nodes<'n>(
        &mut self,
        nodes: impl IntoIterator<Item = &'n Node>,
        parent: Parent<'_>,
    ) -> Vec<ScreenNode> {
        let mut out = Vec::new();
        for node in nodes {
            out.extend(self.node(node, parent));
        }
        out
    }

    fn node(&mut self, node: &Node, parent: Parent<'_>) -> Option<ScreenNode> {
        match node {
            Node::Directive(d) if d.tag == CHECK => {
                self.report(
                    E_SCREEN_CHILD,
                    format!(
                        "`::{CHECK}` belongs directly inside the input it checks — move it \
                         between the opening and closing tags of that component"
                    ),
                    d.span,
                );
                None
            }
            Node::Element(e) if e.tag == CHECK => {
                self.report(
                    E_SCREEN_CHILD,
                    format!(
                        "a check holds nothing — write `::{CHECK}{{call=\"…\" message=\"…\"}}` \
                         inside the input it checks"
                    ),
                    e.tag_span,
                );
                None
            }
            Node::Directive(d) => self.component(Head::leaf(d), parent),
            Node::Element(e) => self.component(Head::block(e), parent),
            Node::Match(m) => self.match_node(m, parent),
            Node::Line(_) => self.story(
                node,
                "a content line",
                "put the text in an attribute of a component that shows it",
            ),
            Node::Set(_) => self.story(
                node,
                "`::set`",
                "a component changes data through a binding, `value=\"{{data.<path>}}\"`, or \
                 sends it with an `action`",
            ),
            Node::Assert(_) => self.story(node, "`::assert`", "send an event with an `action`"),
            Node::Retract(_) => self.story(node, "`::retract`", "send an event with an `action`"),
            Node::Branch(_) => self.story(
                node,
                "`<branch>`",
                "write one component with an `action` per choice, or `<match>` to choose by data",
            ),
            Node::Hub(_) => self.story(
                node,
                "`<hub>`",
                "write one component with an `action` per choice, or `<match>` to choose by data",
            ),
            Node::Timeline(_) => self.story(
                node,
                "`<timeline>`",
                "a screen shows its components at once; remove it",
            ),
            Node::On(_) => self.story(
                node,
                "`<on>`",
                "an interaction is the `action` of a component",
            ),
            Node::Objective(_) => self.story(
                node,
                "`<objective>`",
                "write it in a `kind: quest` document",
            ),
        }
    }

    /// `E-SCREEN-CONTENT` for a story construct.
    fn story(&mut self, node: &Node, what: &str, instead: &str) -> Option<ScreenNode> {
        self.report(
            E_SCREEN_CONTENT,
            format!("{what} tells a story and does not belong in a screen — {instead}"),
            node_span(node),
        );
        None
    }

    /// Report the tag of `head`, which names no component.
    pub(crate) fn unknown_component(&mut self, head: &Head<'_>, parent: Parent<'_>) {
        let tag = head.tag;
        let shown = head.shown();
        if let Parent::Known { owner, decls } = parent {
            if let Some(decl) = decls.iter().find(|d| d.name() == tag) {
                let (code, message) = if is_rows(decl.ty()) || is_slot(decl.ty()) {
                    // Directly inside `owner` it would have been a row or slot.
                    (
                        E_SCREEN_CHILD,
                        format!(
                            "`{shown}` is part of `{owner}`, and a `<match>` chooses whole \
                             components — write one `{owner}` per arm, with the `<match>` around \
                             them"
                        ),
                    )
                } else {
                    (
                        E_UNKNOWN_COMPONENT,
                        format!(
                            "`{tag}` is an attribute of `{owner}`, not a component — write it on \
                             the tag: `{tag}=\"…\"`"
                        ),
                    )
                };
                self.report(code, message, head.at);
                return;
            }
        }
        if matches!(parent, Parent::Unknown) {
            self.incomplete = true;
            return;
        }
        let snapshot = self.snapshot;
        if let Some(cause) = crate::depends::invalid(snapshot, "component", tag)
            .or_else(|| snapshot.failed.values().next())
        {
            self.incomplete = true;
            self.diags.push(crate::depends::depends_diag(
                &shown,
                cause,
                head.at,
                lute_core_span::Layer::Staging,
            ));
            return;
        }
        let near = did_you_mean(tag, snapshot.elements.keys().map(String::as_str));
        let story = head.body.is_none()
            && (snapshot.directive(tag).is_some()
                || LANGUAGE_DIRECTIVES.iter().any(|d| d.name == tag));
        if story {
            self.report(
                E_SCREEN_CONTENT,
                format!(
                    "`{shown}` is a story directive and does not belong in a screen — write a \
                     component{near}"
                ),
                head.at,
            );
            return;
        }
        let advice = if !near.is_empty() {
            near
        } else if snapshot.elements.is_empty() {
            " — no active plugin declares components; activate one in the project's profile"
                .to_string()
        } else {
            let mut listed: Vec<String> = snapshot
                .elements
                .keys()
                .take(LISTED_COMPONENTS)
                .map(|name| format!("`{name}`"))
                .collect();
            let more = snapshot.elements.len() - listed.len();
            if more > 0 {
                listed.push(format!("… ({more} more; `lute context` lists them)"));
            }
            format!(" — use one of {}", listed.join(", "))
        };
        self.report(
            E_UNKNOWN_COMPONENT,
            format!("`{shown}` names no component{advice}"),
            head.at,
        );
    }

    /// A `<match>`: its coverage, and every arm whichever is chosen.
    fn match_node(&mut self, m: &Match, parent: Parent<'_>) -> Option<ScreenNode> {
        let mut found = Vec::new();
        check_match_attrs(m, &mut found);
        for arm in &m.arms {
            check_arm_attrs(arm, &mut found);
        }
        self.take(found);
        let env = &self.folded.env;
        let (subject, info) = if m.subject.raw.trim().is_empty() {
            self.report(
                E_MATCH_NO_SUBJECT,
                "a `<match>` in a screen chooses by one value — write \
                 `<match subject=\"data.<path>\">`"
                    .to_string(),
                m.span,
            );
            (None, None)
        } else {
            let expected = crate::set_op::resolve_type(&m.subject.raw, &env.state)
                .cloned()
                .map(ExpectedType::Ty);
            let subject = self.condition(&m.subject, expected.as_ref());
            let (path, info) = resolve_subject(m, &self.defs(), &env.def_types, &env.state);
            let ctx = self.ctx();
            let found = check_match_with_domain(m, path.as_deref(), info.clone(), &ctx, &|_| false);
            self.take(found);
            (subject, Some(info))
        };

        // The arms exclude each other, so an `id` may repeat between them but
        // not between an arm and what surrounds the `<match>`.
        let outside = std::mem::take(&mut self.ids);
        let mut together = outside.clone();
        let mut arms = Vec::with_capacity(m.arms.len());
        let mut otherwise = None;
        for arm in &m.arms {
            self.ids.clone_from(&outside);
            let values = match arm {
                Arm::When { is, test, span, .. } => {
                    if !test.raw.trim().is_empty() {
                        self.report(
                            E_UNKNOWN_ATTR,
                            "a `<when>` in a screen takes `is=` only — list the values, \
                             `is=\"a | b\"`, or guard one component with `when=\"…\"`"
                                .to_string(),
                            test.span,
                        );
                    }
                    let values = is
                        .as_ref()
                        .map(|is| self.arm_values(is, info.as_ref(), *span));
                    Some(values.unwrap_or_default())
                }
                Arm::Otherwise { .. } => None,
            };
            let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
            let body = self.nodes(body, parent);
            for (id, line) in std::mem::take(&mut self.ids) {
                together.entry(id).or_insert(line);
            }
            match values {
                Some(values) => arms.push(ScreenArm { values, body }),
                None => {
                    otherwise = Some(ScreenArm {
                        values: Vec::new(),
                        body,
                    });
                }
            }
        }
        self.ids = together;
        arms.extend(otherwise);
        Some(ScreenNode::Match {
            subject: subject?,
            arms,
            span: m.span,
        })
    }

    /// The values of `is="…"`, typed as the subject is. The coverage check has
    /// already judged each against the subject's type.
    fn arm_values(&mut self, is: &IsPattern, info: Option<&DomainInfo>, arm: Span) -> Vec<Literal> {
        let written = is_pattern_literals(&is.raw, is.span);
        if written.is_empty() {
            self.report(
                E_WHEN_PATTERN,
                "`is` names no value — write the values this arm shows its components for, \
                 `is=\"a | b\"`"
                    .to_string(),
                arm,
            );
        }
        let mut values = Vec::with_capacity(written.len());
        for (text, span) in written {
            let Ok(literal) = classify_is_literal(&text) else {
                // The coverage check reported it, unless there is no subject.
                self.incomplete = true;
                continue;
            };
            let foreign = info.is_some_and(|info| literal_is_foreign(&literal, info));
            // Text that looks like a number or a bool, on a string subject.
            let text_subject =
                info.is_some_and(|info| info.resolved && info.domain == Domain::Infinite);
            values.push(match literal {
                IsLiteral::Unset | IsLiteral::Range(_) if foreign => continue,
                IsLiteral::Unset => {
                    self.report(
                        E_WHEN_LITERAL_DOMAIN,
                        "the data of a screen always has a value, so `unset` never matches — \
                         remove it, or declare a value that means none"
                            .to_string(),
                        span,
                    );
                    continue;
                }
                IsLiteral::Range(_) => {
                    self.report(
                        E_WHEN_RANGE,
                        format!(
                            "`{text}` is a range, and an arm of a screen lists single values — \
                             write them out, `is=\"1 | 2 | 3\"`, or declare the bands as an \
                             enum and let the host choose one"
                        ),
                        span,
                    );
                    continue;
                }
                _ if text_subject => Literal::Str(text),
                IsLiteral::Str(s) => Literal::Str(s),
                IsLiteral::Bool(b) => Literal::Bool(b),
                IsLiteral::Num(n) => number(n, info),
            });
        }
        values
    }
}

/// `n` as a literal of the subject's number type; without one, whole numbers
/// are integers.
fn number(n: f64, info: Option<&DomainInfo>) -> Literal {
    let double = info.is_some_and(|info| info.domain == Domain::Number);
    if double || n.fract() != 0.0 || n.abs() > MAX_EXACT {
        return Literal::Double(n);
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a whole number within ±2^53 (checked above), so the cast is exact"
    )]
    let whole = n as i64;
    Literal::Int(whole)
}

/// 2^53: every whole number up to it is exact in a double.
const MAX_EXACT: f64 = 9_007_199_254_740_992.0;

/// The fewest and the most components `nodes` show at once. Story constructs
/// and `::check` count as none.
pub(crate) fn presence<'n>(nodes: impl IntoIterator<Item = &'n Node>) -> (usize, usize) {
    let mut total = (0, 0);
    for node in nodes {
        let (least, most) = match node {
            Node::Directive(d) if d.tag == CHECK => (0, 0),
            Node::Element(e) if e.tag == CHECK => (0, 0),
            Node::Directive(d) => (usize::from(d.when.is_none()), 1),
            Node::Element(e) => (usize::from(e.when.is_none()), 1),
            Node::Match(m) => m
                .arms
                .iter()
                .map(|(Arm::When { body, .. } | Arm::Otherwise { body, .. })| presence(body))
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
                .unwrap_or_default(),
            _ => (0, 0),
        };
        total.0 += least;
        total.1 += most;
    }
    total
}

/// Where a message about `node` points: the tag of a block, not its whole
/// extent.
pub(crate) fn node_span(node: &Node) -> Span {
    match node {
        Node::Line(l) => l.span,
        Node::Directive(d) => d.span,
        Node::Set(s) => s.span,
        Node::Branch(b) => b.span,
        Node::Match(m) => m.span,
        Node::Timeline(t) => t.span,
        Node::Hub(h) => h.span,
        Node::Objective(o) => o.span,
        Node::On(o) => o.span,
        Node::Assert(a) => a.span,
        Node::Retract(r) => r.span,
        Node::Element(e) => e.tag_span,
    }
}
