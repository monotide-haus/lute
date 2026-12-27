//! The implicit recording decls of every `<branch>` and `<hub>`.

use crate::check::{Arm, Diagnostic, Document, Node, check_branch, check_hub};

/// Pre-pass: fold every `<branch>`'s and `<hub>`'s implicit recording decls
/// (`scene.choices.<id>`, plus a hub's per-choice `scene.visited.<id>.<choiceId>`)
/// into `schema` in document order, threading the episode-wide `seen` id set
/// (branch + hub ids share it) so `E-DUP-BRANCH` fires exactly once per duplicate.
/// Recurses into nested bodies (a branch/hub may live inside a match arm or
/// another choice body). A `<branch>` is ALSO admitted inside a quest's
/// `<on>`/`<objective>` bodies (dsl 0.2.0 §6.7; at the quest's top level it is
/// an admission error, dsl 0.52.0 §4) — `doc.quests` is folded here too so a
/// quest `<branch>` gets the SAME `E-CHOICE-DUP`/implicit-decl treatment a
/// scene one gets
/// (`<hub>` is never legal in a quest doc, dsl 0.2.0 §6.7 — grammar admission
/// rejects it separately, so it is never reached from a quest walk in
/// practice, but the recursion below tolerates it structurally regardless).
/// Entry bodies (dsl 0.19.0 §4) are folded too: a `<branch>`/`<hub>` there
/// is an admission error, and folding its decls keeps that the only report.
pub(crate) fn fold_branches(
    doc: &Document,
    schema: &mut crate::meta::StateSchema,
    seen: &mut std::collections::BTreeSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    for shot in &doc.sections {
        fold_branches_nodes(&shot.body, schema, seen, diags);
    }
    for quest in &doc.quests {
        fold_branches_nodes(&quest.body, schema, seen, diags);
    }
    for entry in &doc.entries {
        fold_branches_nodes(&entry.body, schema, seen, diags);
    }
    // dsl 0.23.0 §4: a bundle beat's `<branch>`/`<hub>` records its choice
    // under `scene.choices.<id>` exactly as a scene's does.
    for beat in &doc.beats {
        fold_branches_nodes(&beat.body, schema, seen, diags);
    }
}

fn fold_branches_nodes(
    nodes: &[Node],
    schema: &mut crate::meta::StateSchema,
    seen: &mut std::collections::BTreeSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    for node in nodes {
        match node {
            Node::Branch(b) => {
                let rec = check_branch(b, seen);
                schema.decls.insert(rec.path, rec.decl);
                diags.extend(rec.diags);
                for choice in &b.choices {
                    fold_branches_nodes(&choice.body, schema, seen, diags);
                }
            }
            Node::Hub(h) => {
                // Hub ids share the branch uniqueness domain (`seen`); fold the
                // implicit `scene.choices.<hubId>` + `scene.visited.<hubId>.*`
                // decls, then recurse into hub arms for any nested branch/hub/
                // match (dsl §7.3.2, §11.1.3).
                let rec = check_hub(h, seen);
                for (path, decl) in rec.decls {
                    schema.decls.insert(path, decl);
                }
                diags.extend(rec.diags);
                for b in h.bodies() {
                    fold_branches_nodes(b, schema, seen, diags);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            fold_branches_nodes(body, schema, seen, diags);
                        }
                    }
                }
            }
            // Quest-only arms (dsl 0.2.0 §4, §6.4): a `<branch>`/`<match>` may
            // live directly inside an `<on>` event arm or an `<objective>`
            // body (grammar admission's `Emittable` context), so the fold
            // recurses through them too.
            Node::On(o) => fold_branches_nodes(&o.body, schema, seen, diags),
            Node::Objective(o) => fold_branches_nodes(&o.body, schema, seen, diags),
            Node::Line(_) | Node::Directive(_) | Node::Set(_) | Node::Timeline(_) => {}
            Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}
