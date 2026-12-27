//! What an `E-MAYBE-UNSET` message adds about other scenes and menus.

use super::menus::hub_id;
use lute_core_span::{Diagnostic, Span};
use lute_syntax::ast::{Arm, Node};

/// dsl 0.27.0 (round-5 T3-21): an `E-MAYBE-UNSET` on a `user.*` path (a
/// `run.*` one a new run clears behind `visited()`, 0.50.0 §5.4)
/// `nodes` never writes, in a scene another scene may precede, says
/// that a single file cannot see those scenes and whole-project `lute check`
/// decides it. `reads[i]` is the path of the i-th `E-MAYBE-UNSET` in
/// `diags` ([`check_read`](super::reads::check_read) pushes both together). The hint is part of the
/// message both `check()` and whole-project `check`'s envelope pass derive, so
/// the project pass still recognises the per-file diagnostic it replaces.
pub(crate) fn hint_other_scenes(
    nodes: &[Node],
    reads: &[(String, Span)],
    diags: &mut [Diagnostic],
) {
    let written = crate::envelope::possible_writes(nodes);
    let overlaps = |p: &str, w: &str| {
        p == w || p.starts_with(&format!("{w}.")) || w.starts_with(&format!("{p}."))
    };
    let maybe_unset = diags.iter_mut().filter(|d| d.code == "E-MAYBE-UNSET");
    for (d, (path, _)) in maybe_unset.zip(reads) {
        if crate::envelope::in_envelope_scope(path)
            && crate::envelope::survives(path, None)
            && !written.iter().any(|w| overlaps(path, w))
        {
            d.message.push_str(
                "; this file never sets it, and a single file cannot see the scenes that \
                 run before it — run whole-project `lute check`, which decides reads ordered by `after:`",
            );
        }
    }
}

/// dsl 0.28.0 (T3-61): an `E-MAYBE-UNSET` on a pick record
/// `scene.choices.<id>` names the menu that can leave it unset and why.
/// `reads[i]` is the path of the i-th `E-MAYBE-UNSET` in `diags`.
pub(crate) fn hint_choice_records(
    nodes: &[Node],
    reads: &[(String, Span)],
    diags: &mut [Diagnostic],
) {
    fn find<'n>(nodes: &'n [Node], id: &str) -> Option<&'n Node> {
        nodes.iter().find_map(|n| {
            let inner: Vec<&[Node]> = match n {
                Node::Branch(b) if b.id == id => return Some(n),
                Node::Hub(h) if hub_id(h) == Some(id) => return Some(n),
                Node::Branch(b) => b.choices.iter().map(|c| c.body.as_slice()).collect(),
                Node::Hub(h) => h.bodies().map(Vec::as_slice).collect(),
                Node::Match(m) => m
                    .arms
                    .iter()
                    .map(|a| match a {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => body.as_slice(),
                    })
                    .collect(),
                Node::On(o) => vec![o.body.as_slice()],
                Node::Objective(o) => vec![o.body.as_slice()],
                _ => Vec::new(),
            };
            inner.into_iter().find_map(|b| find(b, id))
        })
    }
    let maybe_unset = diags.iter_mut().filter(|d| d.code == "E-MAYBE-UNSET");
    for (d, (path, _)) in maybe_unset.zip(reads) {
        let Some(id) = path.strip_prefix("scene.choices.") else {
            continue;
        };
        let why = match find(nodes, id) {
            Some(Node::Branch(b)) if b.attrs.iter().any(|a| a.key == "timeout") => format!(
                "`<branch id=\"{id}\">` has a `timeout`, and its expiry can end it without a pick"
            ),
            Some(Node::Branch(b)) if b.choices.iter().all(|c| c.when.is_some()) => format!(
                "every choice of `<branch id=\"{id}\">` is guarded, so it can end without a pick"
            ),
            Some(Node::Branch(_)) => format!(
                "`<branch id=\"{id}\">` records its pick when a choice is picked, and this read \
                 can run where that branch has not"
            ),
            Some(Node::Hub(_)) => format!(
                "`<hub id=\"{id}\">` records a pick inside its options only; after the hub it may \
                 have picked nothing"
            ),
            _ => continue,
        };
        d.message.push_str(&format!("; {why}"));
    }
}
