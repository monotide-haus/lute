//! D4: compile-time `@ref`/`@fn(args)`/`$` → inline-CEL expansion.
//!
//! The text-level expander (`DefTable`, `expand_cel`, `expand_ref`,
//! `substitute_params`, `subject_text`) moved to `lute_check::cel_expand`
//! (0.4.0 T1, D2 — the checker performs `@def` expansion itself ahead of
//! `decide()`). This module keeps the AST-walking driver: it threads the
//! enclosing `<match>` subject through every CEL slot in the document and
//! calls the moved `expand_cel` per slot. The artifact carries no defs
//! table — output CEL is `@`/`$`-free.

use lute_check::cel_expand::{expand_cel, DefTable};
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_syntax::ast::{Arm, Attr, AttrValue, CelSlot, ClipNode, Document, Node};

use crate::ir::{CelPairExt, Command, Placeholder};
use lute_ir::CelPair;

/// Expand every CEL slot in the document in place. Returns diagnostics for
/// expander failures (`E-COMPILE-EXPAND`: cycle / unknown def / arity — the
/// latter two gate-proven unreachable, kept total). Never panics.
///
/// `pub` for the `lute-trace` consumer (dsl 0.4 §4.4: trace walks the
/// document exactly as compile expansion binds it — D14), called AFTER
/// [`crate::normalize::normalize_document`] so the walked tree is fully
/// `@`/`$`-free by construction.
pub fn expand_document(doc: &mut Document, defs: &DefTable<'_>) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for shot in &mut doc.sections {
        expand_nodes(&mut shot.body, defs, None, &mut diags);
    }
    for quest in &mut doc.quests {
        if let Some(s) = &mut quest.start {
            expand_slot(s, defs, None, &mut diags);
        }
        if let Some(f) = &mut quest.fail {
            expand_slot(f, defs, None, &mut diags);
        }
        // dsl 0.27.0 §5: `rearm` expands like `start`.
        if let Some(r) = &mut quest.rearm {
            expand_slot(r, defs, None, &mut diags);
        }
        expand_attrs(&mut quest.attrs, defs, None, &mut diags);
        expand_nodes(&mut quest.body, defs, None, &mut diags);
    }
    // dsl 0.19.0 §3: an entry's `when` eligibility slot expands like a
    // quest's `start`; its body like any other node stream.
    for entry in &mut doc.entries {
        if let Some(w) = &mut entry.when {
            expand_slot(w, defs, None, &mut diags);
        }
        // dsl 0.27.0 §5: `spentBy` expands like `when`.
        if let Some(s) = &mut entry.spent_by {
            expand_slot(s, defs, None, &mut diags);
        }
        expand_attrs(&mut entry.attrs, defs, None, &mut diags);
        expand_nodes(&mut entry.body, defs, None, &mut diags);
    }
    // dsl 0.23.0 §4: a bundle beat's `when` expands like an entry's.
    for beat in &mut doc.beats {
        if let Some(w) = &mut beat.when {
            expand_slot(w, defs, None, &mut diags);
        }
        if let Some(s) = &mut beat.spent_by {
            expand_slot(s, defs, None, &mut diags);
        }
        expand_attrs(&mut beat.attrs, defs, None, &mut diags);
        expand_nodes(&mut beat.body, defs, None, &mut diags);
    }
    diags
}

/// dsl 0.21.0 §5: a scene beat's frontmatter `when` expands exactly like a
/// quest's `start` (no enclosing `<match>` subject). The slot lives on the
/// typed frontmatter (`TypedMeta.beat`), not in the document tree, so the
/// driver hands it over separately. Returns `E-COMPILE-EXPAND` diagnostics
/// as [`expand_document`] does.
pub fn expand_beat_when(slot: &mut CelSlot, defs: &DefTable<'_>) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    expand_slot(slot, defs, None, &mut diags);
    diags
}

fn expand_nodes(
    nodes: &mut Vec<Node>,
    defs: &DefTable<'_>,
    subject: Option<&str>,
    diags: &mut Vec<Diagnostic>,
) {
    let mut i = 0;
    while i < nodes.len() {
        // dsl 0.26.0 §4: a guarded `::use` expansion (its guard rides the
        // begin sentinel, `normalize::expand_use`) runs whole or not at all:
        // expand the run against the ENCLOSING `$`, then wrap it.
        if let Some(end) = guarded_use_end(nodes, i) {
            let mut run: Vec<Node> = nodes.drain(i..=end).collect();
            let Some(Node::Directive(begin)) = run.first_mut() else {
                unreachable!("guarded_use_end starts at a begin sentinel");
            };
            let (guard, span) = (begin.when.take().expect("guarded"), begin.span);
            let authored = begin
                .attrs
                .iter()
                .position(|a| a.key == crate::normalize::AUTHORED_ATTR)
                .map(|at| begin.attrs.remove(at));
            expand_nodes(&mut run, defs, subject, diags);
            let mut wrapped = guarded(guard, run, span, defs, diags);
            if let (Node::Match(m), Some(a)) = (&mut wrapped, authored) {
                m.attrs.push(a);
            }
            nodes.insert(i, wrapped);
            i += 1;
            continue;
        }
        let node = &mut nodes[i];
        match node {
            Node::Line(l) => expand_attrs(&mut l.attrs, defs, subject, diags),
            Node::Directive(d) => {
                expand_attrs(&mut d.attrs, defs, subject, diags);
                // dsl 0.26.0 §4: a guarded directive, like a guarded `::set`
                // below. (A guarded `::jump` was desugared by `normalize`.)
                if let Some(guard) = d.when.take() {
                    let span = d.span;
                    let leaf = std::mem::replace(node, Node::Directive(placeholder(span)));
                    *node = guarded(guard, vec![leaf], span, defs, diags);
                }
            }
            Node::Assert(lute_syntax::ast::Assert { when, span, .. })
            | Node::Retract(lute_syntax::ast::Retract { when, span, .. })
                if when.is_some() =>
            {
                // Fact args are ground: only the guard expands.
                let (guard, span) = (when.take().expect("guarded"), *span);
                let leaf = std::mem::replace(node, Node::Directive(placeholder(span)));
                *node = guarded(guard, vec![leaf], span, defs, diags);
            }
            Node::Set(s) => {
                expand_slot(&mut s.expr, defs, subject, diags);
                if let Some(mut guard) = s.when.take() {
                    // dsl 0.24.0 §1: `$` is out of scope in the guard (the
                    // checker's D9 rule), so it expands with no subject; the
                    // RHS above already saw the ENCLOSING `$`. Then wrap the
                    // write in its one-arm match, whose `$` test expands
                    // against the guard exactly as a `<match>` arm would.
                    expand_slot(&mut guard, defs, None, diags);
                    s.when = Some(guard);
                    let mut wrapped = crate::normalize::synth_when_set_match(s.clone());
                    if let Node::Match(m) = &mut wrapped {
                        let inner = m.subject.raw.clone();
                        for arm in &mut m.arms {
                            if let Arm::When { test, .. } = arm {
                                expand_slot(test, defs, Some(&inner), diags);
                            }
                        }
                    }
                    *node = wrapped;
                }
            }
            Node::Branch(b) => {
                expand_attrs(&mut b.attrs, defs, subject, diags);
                for c in &mut b.choices {
                    if let Some(w) = &mut c.when {
                        expand_slot(w, defs, subject, diags);
                    }
                    expand_attrs(&mut c.attrs, defs, subject, diags);
                    expand_nodes(&mut c.body, defs, subject, diags);
                }
            }
            Node::Match(m) => {
                // The subject itself expands in the OUTER scope (a nested
                // match's `$` refers to its own subject only after this).
                expand_slot(&mut m.subject, defs, subject, diags);
                let inner = m.subject.raw.clone();
                for arm in &mut m.arms {
                    match arm {
                        Arm::When { test, body, .. } => {
                            expand_slot(test, defs, Some(&inner), diags);
                            expand_nodes(body, defs, Some(&inner), diags);
                        }
                        Arm::Otherwise { body, .. } => {
                            expand_nodes(body, defs, Some(&inner), diags);
                        }
                    }
                }
            }
            Node::Timeline(t) => {
                if let Some(d) = &mut t.duration {
                    expand_slot(d, defs, subject, diags);
                }
                for track in &mut t.tracks {
                    for clip in &mut track.clips {
                        match &mut clip.node {
                            ClipNode::Directive(d) => {
                                expand_attrs(&mut d.attrs, defs, subject, diags);
                            }
                            ClipNode::Set(s) => expand_slot(&mut s.expr, defs, subject, diags),
                        }
                    }
                }
            }
            Node::Hub(h) => {
                expand_attrs(&mut h.attrs, defs, subject, diags);
                for c in &mut h.choices {
                    if let Some(w) = &mut c.when {
                        expand_slot(w, defs, subject, diags);
                    }
                    expand_attrs(&mut c.attrs, defs, subject, diags);
                    expand_nodes(&mut c.body, defs, subject, diags);
                }
                if let Some(r) = &mut h.on_return {
                    expand_nodes(&mut r.body, defs, subject, diags);
                }
            }
            Node::On(on) => {
                if let Some(w) = &mut on.when {
                    expand_slot(w, defs, subject, diags);
                }
                expand_attrs(&mut on.attrs, defs, subject, diags);
                expand_nodes(&mut on.body, defs, subject, diags);
            }
            Node::Objective(o) => {
                expand_slot(&mut o.done, defs, subject, diags);
                if let Some(w) = &mut o.visible_when {
                    expand_slot(w, defs, subject, diags);
                }
                for deadline in o.by.iter_mut().chain(o.until.iter_mut()) {
                    expand_slot(deadline, defs, subject, diags);
                }
                expand_attrs(&mut o.attrs, defs, subject, diags);
                expand_nodes(&mut o.body, defs, subject, diags);
            }
            Node::Element(e) => {
                expand_attrs(&mut e.attrs, defs, subject, diags);
                if let Some(w) = &mut e.when {
                    expand_slot(w, defs, subject, diags);
                }
                expand_nodes(&mut e.body, defs, subject, diags);
            }
            // Fact args are ground (no `@ref`/`@fn`/`$`, no `{{…}}`) — nothing
            // to expand (0.3.0 T2).
            Node::Assert(_) | Node::Retract(_) => {}
        }
        i += 1;
    }
}

/// dsl 0.26.0 §4: when `nodes[i]` is the begin sentinel of a guarded `::use`
/// expansion, the index of its matching end sentinel.
fn guarded_use_end(nodes: &[Node], i: usize) -> Option<usize> {
    use crate::normalize::{COMPONENT_BEGIN, COMPONENT_END};
    let Node::Directive(d) = &nodes[i] else {
        return None;
    };
    if d.tag != COMPONENT_BEGIN || d.when.is_none() {
        return None;
    }
    let mut depth = 0usize;
    for (j, node) in nodes.iter().enumerate().skip(i) {
        match node {
            Node::Directive(d) if d.tag == COMPONENT_BEGIN => depth += 1,
            Node::Directive(d) if d.tag == COMPONENT_END => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            _ => {}
        }
    }
    None
}

/// dsl 0.26.0 §4: `body` under its guard — the one-arm match of a guarded
/// `::set` ([`crate::normalize::guard_match`]). `$` is out of scope in the
/// guard (the checker's D9 rule), so it expands with no subject; the arm's
/// `$` test then expands against the guard.
fn guarded(
    mut guard: CelSlot,
    body: Vec<Node>,
    span: lute_core_span::Span,
    defs: &DefTable<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Node {
    expand_slot(&mut guard, defs, None, diags);
    let inner = guard.raw.clone();
    let mut wrapped = crate::normalize::guard_match(guard, body, span);
    if let Node::Match(m) = &mut wrapped {
        for arm in &mut m.arms {
            if let Arm::When { test, .. } = arm {
                expand_slot(test, defs, Some(&inner), diags);
            }
        }
    }
    wrapped
}

/// A throwaway node standing in while a leaf moves under its guard.
fn placeholder(span: lute_core_span::Span) -> lute_syntax::ast::Directive {
    lute_syntax::ast::Directive {
        tag: String::new(),
        attrs: Vec::new(),
        when: None,
        span,
    }
}

fn expand_attrs(
    attrs: &mut [Attr],
    defs: &DefTable<'_>,
    subject: Option<&str>,
    diags: &mut Vec<Diagnostic>,
) {
    for a in attrs {
        if let AttrValue::Ref(slot) = &mut a.value {
            expand_slot(slot, defs, subject, diags);
        }
    }
}

fn expand_slot(
    slot: &mut CelSlot,
    defs: &DefTable<'_>,
    subject: Option<&str>,
    diags: &mut Vec<Diagnostic>,
) {
    match expand_cel(&slot.raw, defs, subject, &mut Vec::new()) {
        // T3-12: keep the author's text beside its expansion (tools show it).
        Ok(s) if s != slot.raw => {
            let authored = std::mem::replace(&mut slot.raw, s);
            slot.authored.get_or_insert(authored);
        }
        Ok(_) => {}
        Err(error) => diags.push(Diagnostic {
            code: "E-COMPILE-EXPAND".to_string(),
            severity: Severity::Error,
            message: error.to_string(),
            evidence: None,
            span: slot.span,
            layer: Layer::Cel,
            fixits: Vec::new(),
            provenance: None,
            covered: Vec::new(),
            related: Vec::new(),
        }),
    }
}

/// 0.21.1 T1-4: every `@ref`-valued attribute left after [`expand_document`]
/// becomes the literal it provably folds to, so the lowerer reads a plain
/// value (`duration=@closeUp` → `duration: 1.3`) instead of dropping the unparsable
/// `"(1.3)"` or shipping it as a string. A slot that does not fold is
/// `E-ATTR-DEF-DYNAMIC` — checker-gated (`lute_check::def_inline`), kept here
/// as the backstop so a value is never lost. Compile-only: `lute-trace` walks
/// the expanded tree without it.
pub fn fold_attr_refs(doc: &mut Document, schema: &lute_check::StateView) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for shot in &mut doc.sections {
        fold_nodes(&mut shot.body, schema, &mut diags);
    }
    for quest in &mut doc.quests {
        fold_attrs(&mut quest.attrs, schema, &mut diags);
        fold_nodes(&mut quest.body, schema, &mut diags);
    }
    for entry in &mut doc.entries {
        fold_attrs(&mut entry.attrs, schema, &mut diags);
        fold_nodes(&mut entry.body, schema, &mut diags);
    }
    for beat in &mut doc.beats {
        fold_attrs(&mut beat.attrs, schema, &mut diags);
        fold_nodes(&mut beat.body, schema, &mut diags);
    }
    diags
}

fn fold_nodes(nodes: &mut [Node], schema: &lute_check::StateView, diags: &mut Vec<Diagnostic>) {
    for node in nodes {
        match node {
            Node::Line(l) => fold_attrs(&mut l.attrs, schema, diags),
            Node::Directive(d) => fold_attrs(&mut d.attrs, schema, diags),
            Node::Branch(b) => {
                fold_attrs(&mut b.attrs, schema, diags);
                for c in &mut b.choices {
                    fold_choice_attrs(&mut c.attrs, schema, diags);
                    fold_nodes(&mut c.body, schema, diags);
                }
            }
            Node::Hub(h) => {
                fold_attrs(&mut h.attrs, schema, diags);
                for c in &mut h.choices {
                    fold_choice_attrs(&mut c.attrs, schema, diags);
                    fold_nodes(&mut c.body, schema, diags);
                }
                if let Some(r) = &mut h.on_return {
                    fold_nodes(&mut r.body, schema, diags);
                }
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            fold_nodes(body, schema, diags);
                        }
                    }
                }
            }
            Node::Timeline(t) => {
                for track in &mut t.tracks {
                    for clip in &mut track.clips {
                        if let ClipNode::Directive(d) = &mut clip.node {
                            fold_attrs(&mut d.attrs, schema, diags);
                        }
                    }
                }
            }
            Node::On(on) => {
                fold_attrs(&mut on.attrs, schema, diags);
                fold_nodes(&mut on.body, schema, diags);
            }
            Node::Objective(o) => {
                fold_attrs(&mut o.attrs, schema, diags);
                fold_nodes(&mut o.body, schema, diags);
            }
            Node::Element(e) => {
                fold_attrs(&mut e.attrs, schema, diags);
                fold_nodes(&mut e.body, schema, diags);
            }
            Node::Set(_) | Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

fn fold_choice_attrs(
    attrs: &mut [Attr],
    schema: &lute_check::StateView,
    diags: &mut Vec<Diagnostic>,
) {
    for a in attrs {
        if !lute_check::choice_attr_owned_elsewhere(&a.key) {
            fold_attr(a, schema, diags);
        }
    }
}

fn fold_attrs(attrs: &mut [Attr], schema: &lute_check::StateView, diags: &mut Vec<Diagnostic>) {
    for a in attrs {
        fold_attr(a, schema, diags);
    }
}

fn fold_attr(a: &mut Attr, schema: &lute_check::StateView, diags: &mut Vec<Diagnostic>) {
    let AttrValue::Ref(slot) = &a.value else {
        return;
    };
    // Already expanded: no def is left to resolve.
    let (bodies, params) = (Default::default(), Default::default());
    let defs = DefTable {
        bodies: &bodies,
        params: &params,
    };
    match lute_check::fold_attr_ref(&slot.raw, &defs, schema) {
        Some(d) => a.value = AttrValue::Str(lute_check::decided_literal(&d)),
        None => diags.push(lute_check::attr_def_dynamic_diag(
            &a.key, &slot.raw, slot.span,
        )),
    }
}

/// 0.21.1 T1-3: give every `{{@def}}` placeholder its inlined def body as
/// `expr` — the artifact has no defs table, so without it an engine could
/// only print the marker. A referent that does not inline is `E-INTERP-DEF`
/// (checker-gated; the backstop keeps the artifact from shipping a bare ref).
///
/// Records carry no source span, so a backstop diagnostic anchors at `at`
/// (the document's frontmatter).
pub fn inline_ref_placeholders(
    commands: &mut [Command],
    defs: &DefTable<'_>,
    at: Span,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut fill = |phs: &mut [Placeholder]| {
        for ph in phs {
            // A member-indexed family read already carries its CEL.
            if let Placeholder::Ref {
                reference,
                expr: expr @ None,
                ..
            } = ph
            {
                match lute_check::inline_interp_ref(reference, defs) {
                    Ok(body) => {
                        let slot = lute_syntax::ast::CelSlot::raw(
                            lute_syntax::ast::CelKind::AttrValue,
                            body,
                            at,
                        );
                        *expr = Some(CelPair::from_slot(&slot));
                    }
                    Err(reason) => diags.push(lute_check::interp_def_diag(
                        reference,
                        &reason.to_string(),
                        at,
                    )),
                }
            }
        }
    };
    for cmd in commands {
        match cmd {
            Command::Line(l) => fill(&mut l.placeholders),
            // 0.52.0 §6.2: a prompt's placeholders, as a label's.
            Command::Choice(c) => {
                fill(&mut c.prompt_placeholders);
                for o in &mut c.options {
                    fill(&mut o.placeholders);
                }
            }
            Command::Hub(h) => {
                fill(&mut h.prompt_placeholders);
                for o in &mut h.options {
                    fill(&mut o.placeholders);
                }
            }
            // 0.51.0 §5.4: a `text` attribute's placeholders, as a label's.
            Command::Plugin(p) => {
                for text in p.localized.values_mut() {
                    fill(&mut text.placeholders);
                }
            }
            _ => {}
        }
    }
    diags
}

/// dsl 0.26.0 §5 (prerelease N8): a `{{occasion.target}}` placeholder in a
/// kind beat carries the kind (`{"kind":"occasionTarget","entityKind":K}`),
/// so an engine can render the member's display name rather than its raw
/// id. `scene_kind` is a scene document's own kind beat; in a lore document
/// each entry / bundle beat head sets the kind for the body records that
/// follow it (the checker admits the read only inside a kind beat).
pub fn type_occasion_target_placeholders(commands: &mut [Command], scene_kind: Option<&str>) {
    let mut kind = scene_kind.map(str::to_string);
    let fix = |phs: &mut [Placeholder], kind: &Option<String>| {
        let Some(kind) = kind else { return };
        for ph in phs {
            if let Placeholder::Path { path, format, .. } = ph {
                if path == lute_manifest::semantics::beats::OCCASION_TARGET {
                    *ph = Placeholder::OccasionTarget {
                        entity_kind: kind.clone(),
                        format: format.take(),
                    };
                }
            }
        }
    };
    for cmd in commands {
        match cmd {
            Command::Entry(e) => {
                kind = e
                    .target_kind
                    .as_ref()
                    .map(|k| k.kind.clone())
                    .or_else(|| e.for_kind.as_ref().map(|k| k.kind.clone()));
            }
            Command::Beat(b) => {
                kind = b
                    .target_kind
                    .as_ref()
                    .map(|k| k.kind.clone())
                    .or_else(|| b.for_kind.as_ref().map(|k| k.kind.clone()));
            }
            Command::Line(l) => fix(&mut l.placeholders, &kind),
            Command::Choice(c) => {
                fix(&mut c.prompt_placeholders, &kind);
                for o in &mut c.options {
                    fix(&mut o.placeholders, &kind);
                }
            }
            Command::Hub(h) => {
                fix(&mut h.prompt_placeholders, &kind);
                for o in &mut h.options {
                    fix(&mut o.placeholders, &kind);
                }
            }
            // 0.51.0 §5.4: a `text` attribute's placeholders, as a label's.
            Command::Plugin(p) => {
                for text in p.localized.values_mut() {
                    fix(&mut text.placeholders, &kind);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use lute_manifest::types::Type;

    use super::*;

    type Tables = (
        BTreeMap<String, String>,
        BTreeMap<String, Vec<(String, Type)>>,
    );

    fn tables(bodies: &[(&str, &str)], params: &[(&str, &[&str])]) -> Tables {
        let b = bodies
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let p = params
            .iter()
            .map(|(k, ps)| {
                (
                    k.to_string(),
                    ps.iter().map(|n| (n.to_string(), Type::Int)).collect(),
                )
            })
            .collect();
        (b, p)
    }

    #[test]
    fn expand_document_rewrites_slots_with_match_subject_scope() {
        let src = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\nstate:\n  scene.affect.marina: { type: number, default: 0 }\ndefs:\n  fond: { type: bool, cel: \"scene.affect.marina >= 1\" }\n---\n\n## Shot 1.\n\n<match subject=\"scene.choices.number\">\n  <when test=\"@fond\">\n    @fixer{mono}: a\n  </when>\n  <when test=\"$ == 'blunt'\">\n    @fixer{mono}: b\n  </when>\n  <otherwise>\n    @fixer{mono}: c\n  </otherwise>\n</match>\n";
        let (mut doc, diags) = lute_syntax::parse(src);
        assert!(diags
            .iter()
            .all(|d| d.severity != lute_core_span::Severity::Error));
        let t = tables(&[("fond", "scene.affect.marina >= 1")], &[]);
        let defs = DefTable {
            bodies: &t.0,
            params: &t.1,
        };
        let ediags = expand_document(&mut doc, &defs);
        assert!(ediags.is_empty(), "{ediags:#?}");
        let lute_syntax::ast::Node::Match(m) = &doc.sections[0].body[0] else {
            panic!("first node is the match");
        };
        let tests: Vec<&str> = m
            .arms
            .iter()
            .filter_map(|a| match a {
                lute_syntax::ast::Arm::When { test, .. } => Some(test.raw.as_str()),
                lute_syntax::ast::Arm::Otherwise { .. } => None,
            })
            .collect();
        assert_eq!(
            tests,
            vec![
                "(scene.affect.marina >= 1)",
                "scene.choices.number == 'blunt'"
            ]
        );
    }

    // Plan D review (Important finding 1): `expand_document` walked only
    // `doc.shots` and `Node::On`/`Node::Objective` were a no-op, so a
    // checker-clean quest using a declared `@def` in an objective's `done`
    // (or `$` in a `<match>` nested in a quest body, or `@def` in an `<on
    // when>`) reached `stage::walk_quest` UN-expanded — `@`/`$` leaked into
    // the artifact instead of `@`/`$`-free CEL.
    #[test]
    fn expand_document_traverses_quest_bodies_and_expands_on_objective_slots() {
        let src = "---\nkind: quest\nstate:\n  run.region: { type: string, default: \"\" }\n  run.act: { type: number, default: 0 }\n---\n\n<quest id=\"q1\" title=\"Q1\">\n<objective id=\"o1\" title=\"O1\" done=\"@inGrove\"/>\n\n<match subject=\"run.region\">\n  <when test=\"$ == 'grove'\">\n  ::set{run.act = 1}\n  </when>\n  <otherwise>\n  ::set{run.act = 0}\n  </otherwise>\n</match>\n\n<on event=\"questComplete\" when=\"@inGrove\">\n@narrator: done\n</on>\n</quest>\n";
        let (mut doc, diags) = lute_syntax::parse(src);
        assert!(
            diags
                .iter()
                .all(|d| d.severity != lute_core_span::Severity::Error),
            "{diags:#?}"
        );
        assert_eq!(doc.quests.len(), 1, "fixture must parse one <quest>");

        let t = tables(&[("inGrove", "run.region == 'grove'")], &[]);
        let defs = DefTable {
            bodies: &t.0,
            params: &t.1,
        };
        let ediags = expand_document(&mut doc, &defs);
        assert!(ediags.is_empty(), "{ediags:#?}");

        let quest = &doc.quests[0];
        let Node::Objective(o) = &quest.body[0] else {
            panic!("expected objective, got {:?}", quest.body.first());
        };
        assert_eq!(o.done.raw, "(run.region == 'grove')");
        assert!(!o.done.raw.contains('@'));

        let Node::Match(m) = &quest.body[1] else {
            panic!("expected match, got {:?}", quest.body.get(1));
        };
        let tests: Vec<&str> = m
            .arms
            .iter()
            .filter_map(|a| match a {
                Arm::When { test, .. } => Some(test.raw.as_str()),
                Arm::Otherwise { .. } => None,
            })
            .collect();
        assert_eq!(tests, vec!["run.region == 'grove'"]);

        let Node::On(on) = &quest.body[2] else {
            panic!("expected on, got {:?}", quest.body.get(2));
        };
        let when = on.when.as_ref().expect("on.when");
        assert_eq!(when.raw, "(run.region == 'grove')");
        assert!(!when.raw.contains('@'));
    }
}
