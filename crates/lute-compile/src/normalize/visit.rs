//! Mutable walks over every content line or directive call of a node list.

use lute_syntax::ast::{Arm, ClipNode, Directive, Line, Node};

/// Every directive call of `nodes`, at any depth and in timeline clips.
pub(crate) fn visit_directives(nodes: &mut [Node], f: &mut dyn FnMut(&mut Directive)) {
    for node in nodes {
        match node {
            Node::Directive(d) => f(d),
            Node::Timeline(t) => {
                for track in &mut t.tracks {
                    for clip in &mut track.clips {
                        if let ClipNode::Directive(d) = &mut clip.node {
                            f(d);
                        }
                    }
                }
            }
            Node::Branch(b) => {
                for c in &mut b.choices {
                    visit_directives(&mut c.body, f);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies_mut() {
                    visit_directives(b, f);
                }
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    visit_directives(body, f);
                }
            }
            Node::Objective(o) => visit_directives(&mut o.body, f),
            Node::On(o) => visit_directives(&mut o.body, f),
            Node::Line(_) | Node::Set(_) | Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// Every content line of `nodes`, at any depth, in source order.
pub(crate) fn visit_lines(nodes: &mut [Node], f: &mut dyn FnMut(&mut Line)) {
    for node in nodes {
        match node {
            Node::Line(l) => f(l),
            Node::Branch(b) => {
                for c in &mut b.choices {
                    visit_lines(&mut c.body, f);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies_mut() {
                    visit_lines(b, f);
                }
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            visit_lines(body, f);
                        }
                    }
                }
            }
            Node::Objective(o) => visit_lines(&mut o.body, f),
            Node::On(o) => visit_lines(&mut o.body, f),
            Node::Directive(_)
            | Node::Set(_)
            | Node::Timeline(_)
            | Node::Assert(_)
            | Node::Retract(_) => {}
        }
    }
}
