//! [`MAX_NESTING_DEPTH`] across `::use`. The parser bounds the blocks of one
//! file, but an expansion stacks a component's blocks on the blocks around its
//! `::use`. A `::use` that would pass the limit is removed here, before any
//! pass expands it.

use std::collections::{BTreeMap, BTreeSet};

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_syntax::ast::{Arm, AttrValue, Document, Node};
use lute_syntax::parser::{E_NESTING_DEPTH, MAX_NESTING_DEPTH};

use crate::component_import::ComponentDef;

type Table = BTreeMap<String, ComponentDef>;

/// Remove from `nodes`, `level` levels deep, every `::use` whose expansion
/// passes the limit, noting its component and span in `cut`. Returns the
/// deepest level the kept nodes reach.
fn bound_nodes(
    nodes: &mut Vec<Node>,
    level: usize,
    table: &Table,
    cut: &mut Vec<(String, Span)>,
) -> usize {
    let mut deepest = level;
    nodes.retain_mut(|node| {
        let reached = match node {
            Node::Directive(d) if d.tag == "use" => {
                let target = d.attrs.iter().find_map(|a| match (&*a.key, &a.value) {
                    ("component", AttrValue::Str(s)) => table.get(s).map(|def| (s, def.height)),
                    _ => None,
                });
                match target {
                    Some((name, height)) if level + 1 + height > MAX_NESTING_DEPTH => {
                        cut.push((name.clone(), d.span));
                        return false;
                    }
                    Some((_, height)) => level + 1 + height,
                    None => level,
                }
            }
            Node::Branch(b) => b.choices.iter_mut().fold(level + 1, |max, c| {
                max.max(bound_nodes(&mut c.body, level + 2, table, cut))
            }),
            Node::Hub(h) => h.bodies_mut().fold(level + 1, |max, body| {
                max.max(bound_nodes(body, level + 2, table, cut))
            }),
            Node::Match(m) => m.arms.iter_mut().fold(level + 1, |max, arm| {
                let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                max.max(bound_nodes(body, level + 2, table, cut))
            }),
            Node::On(o) => bound_nodes(&mut o.body, level + 1, table, cut),
            Node::Objective(o) => bound_nodes(&mut o.body, level + 1, table, cut),
            Node::Timeline(_) => level + 2,
            _ => level,
        };
        deepest = deepest.max(reached);
        true
    });
    deepest
}

/// Bound every component's expansion, each after the components it uses, and
/// record its [`ComponentDef::height`]. Iterative: a chain of uses can be
/// longer than the stack.
pub(crate) fn bound_components(table: &mut Table, at: Span, diags: &mut Vec<Diagnostic>) {
    let mut done = BTreeSet::new();
    let mut open = BTreeSet::new();
    let roots: Vec<String> = table.keys().cloned().collect();
    for root in roots {
        let mut stack = vec![root];
        while let Some(name) = stack.last().cloned() {
            if done.contains(&name) {
                stack.pop();
                continue;
            }
            open.insert(name.clone());
            let Some(def) = table.get(&name) else {
                stack.pop();
                continue;
            };
            let mut uses = Vec::new();
            for section in &def.body.sections {
                crate::check::collect_use_directives(&section.body, &mut uses);
            }
            let waiting = stack.len();
            for d in uses {
                // A target still open is a cycle (`E-COMPONENT-CYCLE`'s).
                stack.extend(d.attrs.iter().find_map(|a| match (&*a.key, &a.value) {
                    ("component", AttrValue::Str(s))
                        if table.contains_key(s) && !done.contains(s) && !open.contains(s) =>
                    {
                        Some(s.clone())
                    }
                    _ => None,
                }));
            }
            if stack.len() > waiting {
                continue;
            }
            stack.pop();
            let Some(def) = table.get_mut(&name) else {
                continue;
            };
            let mut sections = std::mem::take(&mut def.body.sections);
            let mut cut = Vec::new();
            let height = sections.iter_mut().fold(0, |max, s| {
                max.max(bound_nodes(&mut s.body, 0, table, &mut cut))
            });
            if let Some(def) = table.get_mut(&name) {
                def.body.sections = sections;
                def.height = height;
                for (target, _) in cut {
                    diags.push(too_deep(
                        format!(
                            "component `{name}` (`{}`) is nested too deeply: its \
                             `::use{{component=\"{target}\"}}` passes {MAX_NESTING_DEPTH} levels, \
                             so it is not expanded",
                            def.src.display()
                        ),
                        at,
                    ));
                }
            }
            done.insert(name);
        }
    }
}

/// Bound the `::use`s of a document against its [`bound_components`] table.
pub(crate) fn bound_document(doc: &mut Document, table: &Table, diags: &mut Vec<Diagnostic>) {
    let mut cut = Vec::new();
    for section in &mut doc.sections {
        bound_nodes(&mut section.body, 0, table, &mut cut);
    }
    let blocks = doc
        .quests
        .iter_mut()
        .map(|q| &mut q.body)
        .chain(doc.entries.iter_mut().map(|e| &mut e.body))
        .chain(doc.beats.iter_mut().map(|b| &mut b.body));
    for body in blocks {
        bound_nodes(body, 1, table, &mut cut);
    }
    diags.extend(cut.into_iter().map(|(target, span)| {
        too_deep(
            format!(
                "`::use{{component=\"{target}\"}}` is nested too deeply: the blocks around it \
                 and the component's own pass {MAX_NESTING_DEPTH} levels, so it is not expanded"
            ),
            span,
        )
    }));
}

fn too_deep(message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: E_NESTING_DEPTH.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}
