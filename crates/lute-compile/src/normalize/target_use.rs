//! Playing a `::use{… who=occasion.target}` once per member of the beat.

use lute_check::occasion_bind::OccasionScopes;
use lute_syntax::ast::{Arm, Attr, AttrValue, CelKind, CelSlot, Directive, Match, Node};

use super::TARGET_USE_ATTR;
use super::body_marker::{body_marker_for, is_body_marker, marker_component};

/// dsl 0.28.0 §3: a `::use` passing `occasion.target` as an argument, in a
/// beat or entry that targets a kind or runs for each member of one, plays
/// the component for the member the beat runs for: it becomes a
/// `<match subject="occasion.target">` with one `<when is="<member>">` arm per
/// member of `targets`' enclosing scope, each holding the `::use` with that
/// member as the argument. So a `speaker` param speaks as the member, a
/// kind-typed one renders its label, and the body's writes name it — every
/// arm is an ordinary literal `::use`. A `<beat use>` host whose template
/// body splits (`::body`) takes its host body into each arm with it. The
/// checker has judged the argument for every member; outside such a beat
/// (already an error) the `::use` is left as written.
pub(crate) fn expand_target_uses(nodes: &mut Vec<Node>, targets: &OccasionScopes) {
    let mut i = 0;
    while i < nodes.len() {
        let members = match &nodes[i] {
            Node::Directive(d) if d.tag == "use" && target_arg(d).is_some() => targets
                .members_at(d.span.byte_start, d.span.byte_end)
                .filter(|ms| !ms.is_empty())
                .map(<[String]>::to_vec),
            _ => None,
        };
        let Some(members) = members else {
            match &mut nodes[i] {
                Node::Branch(b) => {
                    for c in &mut b.choices {
                        expand_target_uses(&mut c.body, targets);
                    }
                }
                Node::Hub(h) => {
                    for c in &mut h.choices {
                        expand_target_uses(&mut c.body, targets);
                    }
                    if let Some(r) = &mut h.on_return {
                        expand_target_uses(&mut r.body, targets);
                    }
                }
                Node::Match(m) => {
                    for arm in &mut m.arms {
                        match arm {
                            Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                                expand_target_uses(body, targets);
                            }
                        }
                    }
                }
                Node::On(on) => expand_target_uses(&mut on.body, targets),
                Node::Objective(o) => expand_target_uses(&mut o.body, targets),
                _ => {}
            }
            i += 1;
            continue;
        };
        // A `<beat use>` template whose body splits closes at the host's
        // `::body{component}` marker: the run up to it plays per member.
        let Node::Directive(d) = &nodes[i] else {
            unreachable!("matched a `::use` directive above")
        };
        let span = d.span;
        let end = marker_component(d)
            .and_then(|name| {
                nodes[i + 1..]
                    .iter()
                    .position(|n| is_body_marker(n) && body_marker_for(n) == Some(name))
            })
            .map_or(i, |k| i + 1 + k);
        let run: Vec<Node> = nodes.drain(i..=end).collect();
        let arms = members
            .iter()
            .map(|m| {
                let mut body = run.clone();
                if let Some(Node::Directive(u)) = body.first_mut() {
                    for a in u
                        .attrs
                        .iter_mut()
                        .filter(|a| a.key != "component" && is_target_arg(&a.value))
                    {
                        a.value = AttrValue::Str(m.clone());
                    }
                }
                expand_target_uses(&mut body, targets);
                Arm::When {
                    is: Some(lute_syntax::ast::IsPattern {
                        raw: m.clone(),
                        span,
                    }),
                    test: CelSlot::raw(CelKind::Condition, String::new(), span),
                    attrs: Vec::new(),
                    body,
                    span,
                }
            })
            .collect();
        nodes.insert(
            i,
            Node::Match(Match {
                subject: CelSlot::raw(
                    CelKind::MatchSubject,
                    lute_manifest::semantics::beats::OCCASION_TARGET.to_string(),
                    span,
                ),
                // Synthesized, not authored: only the marker.
                attrs: vec![Attr {
                    key: TARGET_USE_ATTR.to_string(),
                    value: AttrValue::Str(String::new()),
                    value_span: span,
                    span,
                }],
                arms,
                span,
            }),
        );
        i += 1;
    }
}

/// An argument that is `occasion.target` ([`expand_target_uses`]).
fn is_target_arg(value: &AttrValue) -> bool {
    lute_check::target_writes::is_target_value(value)
}

/// The first argument of a `::use` that passes `occasion.target`.
fn target_arg(d: &Directive) -> Option<&Attr> {
    d.attrs
        .iter()
        .find(|a| a.key != "component" && is_target_arg(&a.value))
}
