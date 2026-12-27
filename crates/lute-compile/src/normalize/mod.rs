//! D8: AST normalization BEFORE lowering — (a) `::use` → the component body
//! inlined as real `Node`s with each `@param` bound (recursive; acyclic per
//! the checker's E-COMPONENT-CYCLE); (b) `<choice into="run.<path>" …>` → a
//! synthesized trailing `::set` node (dsl 0.6.0 §2.1: the record sugar IS
//! exactly a `::set{run.<path> = <value>}` appended to the arm).
//!
//! Component-sourced regions are wrapped in `__component-begin`/`-end`
//! sentinel directives (reserved `__` prefix — the parser can never produce
//! them from source). The stage walker (Task 8) consumes them into
//! source { component } stamps; they emit no records. The begin sentinel
//! also carries the expansion's identity segment `{component}#{instance}` for
//! authored uses (or a warning-bearing transition fallback).

use std::collections::BTreeMap;

use lute_check::ComponentSet;
use lute_check::occasion_bind::OccasionScopes;
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::schema::CastMember;
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_syntax::ast::{Arm, ClipNode, Document, Node};

mod body_marker;
mod component_codes;
mod guard;
mod into_record;
mod sentinel;
mod subquest;
mod target_use;
mod text_bind;
mod use_expand;
mod visit;

pub(crate) use guard::{guard_match, synth_when_set_match};
pub(crate) use sentinel::{AUTHORED_ATTR, TARGET_USE_ATTR};
pub use sentinel::{
    COMPONENT_BEGIN, COMPONENT_CODE_ATTR, COMPONENT_END, component_scope, component_stable,
    is_body_split,
};

use body_marker::{body_marker_for, body_split, is_body_marker, marker_component};
use guard::{synth_when_match, synth_when_next_match};
use into_record::synth_into;
use subquest::synthesize_subquests;
use target_use::expand_target_uses;
use use_expand::expand_use;

/// What a `::use` expands against: the imported components, the host's
/// declared cast (dsl 0.24.0 §4: a `speaker` param renders the member's name)
/// and its domains (dsl 0.27.0 §7: a kind-typed param renders its label),
/// and its capability snapshot (0.51.0 §5: which directives take `text`).
struct Components<'a> {
    set: &'a ComponentSet,
    cast: &'a BTreeMap<String, CastMember>,
    domains: &'a BTreeMap<String, Domain>,
    snapshot: &'a CapabilitySnapshot,
    /// The outermost `::use` being expanded (`None` outside an expansion):
    /// a fault of the text an expansion splices is reported there, the
    /// component-body anchoring (0.52.0 §3.1).
    site: Option<Span>,
}

/// Per-owner component instance allocation. Explicit keys are independent of
/// positional fallback counters, so inserting a keyed use never renumbers a
/// keyed sibling.
#[derive(Default)]
struct UseIdentityState {
    fallback_ordinals: BTreeMap<String, u32>,
    explicit: std::collections::BTreeSet<(String, String)>,
}

/// Normalize the tree in place: no `::use` survives; persists are real `Set`s.
/// Total; failures (gate-proven unreachable) degrade to `E-COMPILE-COMPONENT`.
///
/// `pub` for the `lute-trace` consumer (dsl 0.4 §4.4: trace walks the
/// document exactly as compile expansion binds it — D14). `lute-trace`
/// calls this BEFORE [`crate::expand::expand_document`] so component
/// binding (§13.2), the §6.4 folds, and the `when=`/`into=` desugars are
/// inherited by construction, with zero duplicated logic. `targets`: the
/// members `occasion.target` names in each kind or `for=` beat of the
/// document ([`expand_target_uses`]); `snapshot`: the host's, under which
/// every expanded component body is read.
pub fn normalize_document(
    doc: &mut Document,
    components: &ComponentSet,
    cast: &BTreeMap<String, CastMember>,
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
    schema: &lute_check::StateView,
    targets: &OccasionScopes,
) -> Vec<Diagnostic> {
    let components = &Components {
        set: components,
        cast,
        domains,
        snapshot,
        site: None,
    };
    let mut diags = Vec::new();
    // One ordinal counter per identity scope (see `COMPONENT_SCOPE_ATTR`):
    // shots share one, each quest and each entry gets its own.
    let mut shot_uses = UseIdentityState::default();
    for shot in &mut doc.sections {
        expand_target_uses(&mut shot.body, targets);
        normalize_nodes(
            &mut shot.body,
            components,
            schema,
            &mut shot_uses,
            &mut diags,
        );
    }
    for quest in &mut doc.quests {
        normalize_nodes(
            &mut quest.body,
            components,
            schema,
            &mut UseIdentityState::default(),
            &mut diags,
        );
    }
    // dsl 0.19.0 §4: entry bodies admit content lines (incl. `when=` guards)
    // and `<match>` — the same desugars a quest body gets.
    for entry in &mut doc.entries {
        expand_target_uses(&mut entry.body, targets);
        normalize_nodes(
            &mut entry.body,
            components,
            schema,
            &mut UseIdentityState::default(),
            &mut diags,
        );
    }
    // dsl 0.23.0 §4: a bundle beat body is a scene body, its own identity
    // scope (like an entry's).
    for beat in &mut doc.beats {
        expand_target_uses(&mut beat.body, targets);
        normalize_nodes(
            &mut beat.body,
            components,
            schema,
            &mut UseIdentityState::default(),
            &mut diags,
        );
    }
    // Subquest synthesis (2026-08-31 design §2.1/§2.2) — MUST run here (not
    // in `stage::walk_quest`) so `lute-trace` inherits the derived
    // predicates verbatim: trace calls `normalize_document` before its own
    // walk, so upward semantics need zero engine code. `stage.rs` then
    // reads the already-synthesized `done.raw`/`fail.raw` through the
    // ordinary `CelPair::from_raw` path — no subquest-aware branch in the
    // lowerer.
    synthesize_subquests(&mut doc.quests);
    diags
}

fn normalize_nodes(
    nodes: &mut Vec<Node>,
    components: &Components<'_>,
    schema: &lute_check::StateView,
    uses: &mut UseIdentityState,
    diags: &mut Vec<Diagnostic>,
) {
    // dsl 0.27.0 §6: the tail (after `::body`) of a template expanded
    // earlier in `nodes`, waiting for the host's `::body{component}` marker.
    let mut pending: Vec<(String, Vec<Node>)> = Vec::new();
    let mut i = 0;
    while i < nodes.len() {
        let is_use = matches!(&nodes[i], Node::Directive(d) if d.tag == "use");
        if is_use {
            let d = match nodes.remove(i) {
                Node::Directive(d) => d,
                other => {
                    // Structurally impossible (guarded above); stay total.
                    nodes.insert(i, other);
                    i += 1;
                    continue;
                }
            };
            let mut spliced = expand_use(&d, components, schema, uses, diags);
            // dsl 0.27.0 §6: a template body's top-level `::body` splits the
            // expansion. With the host's `::body{component}` marker later in
            // `nodes` (a `<beat use>`), the tail waits there in its own
            // begin/end pair of the same scope; otherwise (a plain `::use`)
            // the marker places nothing.
            if let Some(k) = spliced.iter().position(is_body_marker) {
                let mut tail = spliced.split_off(k);
                tail.remove(0);
                let name = marker_component(&d).unwrap_or_default().to_string();
                let hosted = nodes[i..]
                    .iter()
                    .any(|n| is_body_marker(n) && body_marker_for(n) == Some(name.as_str()));
                match (hosted, spliced.first().cloned(), tail.last().cloned()) {
                    (true, Some(begin), Some(end)) => {
                        spliced.push(body_split(end));
                        tail.insert(0, body_split(begin));
                        pending.push((name, tail));
                    }
                    _ => spliced.append(&mut tail),
                }
            }
            let n = spliced.len();
            nodes.splice(i..i, spliced);
            i += n; // bodies were normalized recursively — skip past them
            continue;
        }
        if is_body_marker(&nodes[i]) {
            let at = body_marker_for(&nodes[i])
                .and_then(|name| pending.iter().position(|(n, _)| n == name));
            if let Some(at) = at {
                let (_, tail) = pending.remove(at);
                nodes.remove(i);
                let n = tail.len();
                nodes.splice(i..i, tail);
                i += n;
                continue;
            }
        }
        // §7.2/§7.4 (D8): a gated content line desugars to a one-arm
        // `<match>` BEFORE expand/stage/address — same identity-preserving
        // idiom as the `is_use` splice above (remove, rebuild, reinsert at
        // the SAME index so the outer loop's `i += 1` below still lands
        // past it). Recursion into `Node::Branch`/`Node::Hub`/`Node::Match`/
        // `Node::On`/`Node::Objective` bodies below already re-enters this
        // function, so a gated line nested in any of those is caught on
        // that recursive call — no extra wiring needed here.
        let is_gated_line = matches!(&nodes[i], Node::Line(l) if l.when.is_some());
        if is_gated_line {
            let line = match nodes.remove(i) {
                Node::Line(l) => l,
                other => {
                    // Structurally impossible (guarded above); stay total.
                    nodes.insert(i, other);
                    i += 1;
                    continue;
                }
            };
            nodes.insert(i, synth_when_match(line));
            i += 1;
            continue;
        }
        // dsl 0.12.0: a GUARDED `::jump{to when}` desugars to a one-arm
        // `<match>` the SAME way a gated line does (`synth_when_next_match`
        // mirrors `synth_when_match` exactly, wrapping the directive
        // instead of the line) — so `stage::walk_match`'s existing two-arm
        // lowering handles both fall-through cases with zero new code.
        let is_gated_next = matches!(
            &nodes[i],
            Node::Directive(d) if d.tag == lute_manifest::core::JUMP_DIRECTIVE && d.when.is_some()
        );
        if is_gated_next {
            let d = match nodes.remove(i) {
                Node::Directive(d) => d,
                other => {
                    // Structurally impossible (guarded above); stay total.
                    nodes.insert(i, other);
                    i += 1;
                    continue;
                }
            };
            nodes.insert(i, synth_when_next_match(d));
            i += 1;
            continue;
        }
        match &mut nodes[i] {
            Node::Branch(b) => {
                for c in &mut b.choices {
                    synth_into(c, schema);
                    normalize_nodes(&mut c.body, components, schema, uses, diags);
                }
            }
            Node::Hub(h) => {
                for c in &mut h.choices {
                    synth_into(c, schema);
                    normalize_nodes(&mut c.body, components, schema, uses, diags);
                }
                if let Some(r) = &mut h.on_return {
                    normalize_nodes(&mut r.body, components, schema, uses, diags);
                }
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            normalize_nodes(body, components, schema, uses, diags);
                        }
                    }
                }
            }
            Node::Timeline(t) => {
                // A `ClipNode` is `Directive|Set` (§13/AST), so a `::use` inside a
                // timeline clip cannot be inline-expanded. Fail loud here (before the
                // stage walk) rather than let it reach lowering and be dropped
                // silently (spec-gap note 9). Requires `use lute_syntax::ast::ClipNode;`.
                for track in &t.tracks {
                    for clip in &track.clips {
                        if let ClipNode::Directive(cd) = &clip.node
                            && cd.tag == "use"
                        {
                            diags.push(Diagnostic {
                                code: "E-COMPILE-COMPONENT".to_string(),
                                severity: Severity::Error,
                                message: "`::use` is not allowed inside a <timeline> clip"
                                    .to_string(),
                                evidence: None,
                                span: cd.span,
                                layer: Layer::Content,
                                fixits: Vec::new(),
                                provenance: None,
                                covered: Vec::new(),
                                related: Vec::new(),
                            });
                        }
                    }
                }
            }
            Node::On(on) => normalize_nodes(&mut on.body, components, schema, uses, diags),
            Node::Objective(o) => normalize_nodes(&mut o.body, components, schema, uses, diags),
            _ => {}
        }
        i += 1;
    }
}

#[cfg(test)]
fn parse_clean(src: &str) -> lute_syntax::ast::Document {
    let (doc, diags) = lute_syntax::parse(src);
    assert!(
        diags.iter().all(|d| d.severity != Severity::Error),
        "{diags:#?}"
    );
    doc
}
