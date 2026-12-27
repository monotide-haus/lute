//! Structural pre-walk validation: facts, choices, events and accepts.

use std::collections::{BTreeMap, BTreeSet};

use lute_check::{FoldedEnv, check_atom};
use lute_core_span::Diagnostic;
use lute_manifest::fact::parse_fact;
use lute_syntax::ast::{Arm, AttrValue, Document, Hub, Node};

use super::MockSet;
use super::diagnostics::{
    E_TRACE_ACCEPT, E_TRACE_CHOICE, E_TRACE_EVENT, E_TRACE_MOCK_FACT, diag, mock_diag,
    synthetic_span,
};
use super::state::validate_state;

/// `--fact` validation (§4.3): parse via [`lute_manifest::fact::parse_fact`],
/// then D18's [`lute_check::check_atom`] reuse for unknown-relation/arity/
/// foreign-arg — every hit re-coded [`E_TRACE_MOCK_FACT`]. `check_atom`
/// alone (never the write-policy layer `::assert`/`::retract` go through)
/// is why a `derive:true`/`reserved:true` relation validates clean here — a
/// mock is a supplied answer, not a content write.
fn validate_facts(mocks: &MockSet, folded: &FoldedEnv) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let span = synthetic_span();
    for raw in &mocks.facts {
        match parse_fact(raw) {
            Err(e) => out.push(diag(
                E_TRACE_MOCK_FACT,
                format!("`--fact \"{raw}\"` does not parse as a ground fact pattern: {e}"),
                span,
            )),
            Ok(pattern) => {
                let hits = check_atom(
                    &folded.env.rel_vocab,
                    &folded.env.domains,
                    &pattern.relation,
                    &pattern.args,
                    /* wildcard_ok = */ false,
                    span,
                );
                for h in hits {
                    out.push(diag(
                        E_TRACE_MOCK_FACT,
                        format!("`--fact \"{raw}\"`: {}", h.message),
                        span,
                    ));
                }
            }
        }
    }
    out
}

/// The literal string `id` attr of a `<hub>` (mirrors
/// `lute-check/src/match_check.rs`'s private `attr_str` — not reusable
/// across the D1 quarantine boundary, so this carries its own copy).
pub(crate) fn hub_id(h: &Hub) -> Option<String> {
    h.attrs
        .iter()
        .find(|a| a.key == "id")
        .and_then(|a| match &a.value {
            AttrValue::Str(s) => Some(s.clone()),
            _ => None,
        })
}

/// branch/hub id -> its choice ids, in document order — collected by walking
/// `doc` directly (mirrors `lute-check/src/check.rs`'s `fold_branches_nodes`
/// recursion: a `<branch>`/`<hub>` may nest inside a `<match>` arm, an
/// `<on>`/`<objective>` quest arm, or another choice's body).
fn collect_choice_ids(doc: &Document) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for shot in &doc.sections {
        collect_choice_ids_nodes(&shot.body, &mut out);
    }
    for quest in &doc.quests {
        collect_choice_ids_nodes(&quest.body, &mut out);
    }
    for beat in &doc.beats {
        collect_choice_ids_nodes(&beat.body, &mut out);
    }
    out
}

fn collect_choice_ids_nodes(nodes: &[Node], out: &mut BTreeMap<String, Vec<String>>) {
    for node in nodes {
        match node {
            Node::Branch(b) => {
                out.insert(
                    b.id.clone(),
                    b.choices.iter().map(|c| c.id.clone()).collect(),
                );
                for choice in &b.choices {
                    collect_choice_ids_nodes(&choice.body, out);
                }
            }
            Node::Hub(h) => {
                if let Some(id) = hub_id(h) {
                    out.insert(id, h.choices.iter().map(|c| c.id.clone()).collect());
                }
                for b in h.bodies() {
                    collect_choice_ids_nodes(b, out);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            collect_choice_ids_nodes(body, out);
                        }
                    }
                }
            }
            Node::On(o) => collect_choice_ids_nodes(&o.body, out),
            Node::Objective(o) => collect_choice_ids_nodes(&o.body, out),
            Node::Line(_)
            | Node::Directive(_)
            | Node::Set(_)
            | Node::Timeline(_)
            | Node::Assert(_)
            | Node::Retract(_) => {}
        }
    }
}

/// `--choice` structural validation (§4.3): ids only — an id or choice id
/// absent from the walked document is [`E_TRACE_CHOICE`]. The choice's
/// `when=` guard is NEVER consulted here (see the module doc); Task 19's
/// walk re-emits this SAME code when a forced choice's guard decides false
/// AT ITS PRESENTATION POINT (§4.4) — a walk-time property this pre-walk
/// pass cannot see.
fn validate_choose(mocks: &MockSet, doc: &Document) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let known = collect_choice_ids(doc);
    // Round-5 T3-13: the nearest known id, else the ids there are.
    let hint = |needle: &str, among: &[&str], what: &str| match lute_manifest::suggest::nearest(
        needle,
        among.iter().copied(),
        2,
    ) {
        Some(near) => format!(" — did you mean `{near}`?"),
        None if among.is_empty() => format!(" (the document declares no {what})"),
        None => format!(" ({what}: {})", among.join(", ")),
    };
    for (id, choice_ids) in &mocks.choose {
        let Some(valid_choices) = known.get(id) else {
            let ids: Vec<&str> = known.keys().map(String::as_str).collect();
            out.push(mock_diag(
                E_TRACE_CHOICE,
                format!(
                    "`--choice {id}=…` names an unknown branch/hub id `{id}`{}",
                    hint(id, &ids, "branch/hub ids")
                ),
                mocks.choose_spans.key(id),
            ));
            continue;
        };
        let choices: Vec<&str> = valid_choices.iter().map(String::as_str).collect();
        for (i, cid) in choice_ids.iter().enumerate() {
            if !valid_choices.iter().any(|c| c == cid) {
                out.push(mock_diag(
                    E_TRACE_CHOICE,
                    format!(
                        "`--choice {id}={cid}` names an unknown choice id `{cid}` for \
                         `<branch/hub id=\"{id}\">`{}",
                        hint(cid, &choices, "its choices")
                    ),
                    mocks.choose_spans.choice(id, i),
                ));
            }
        }
    }
    out
}

/// `--event`/`events:` validation (§4.3/§4.4): a name matching one of the
/// engine's built-in lifecycle events (`questActive`/`questComplete`/
/// `questFailed`) is [`E_TRACE_EVENT`] — those transitions are
/// engine-derived (a `start`-having quest activates declaratively, a
/// `start`-less one via `--accepted-quest`), never a writer-fired impulse.
fn validate_events(mocks: &MockSet) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let span = synthetic_span();
    for name in &mocks.events {
        if lute_manifest::snapshot::BUILTIN_LIFECYCLE_EVENTS.contains(&name.as_str()) {
            out.push(diag(
                E_TRACE_EVENT,
                format!(
                    "`--event {name}` names a built-in lifecycle event — `{name}` is \
                     engine-derived (a `start`-having quest activates declaratively, a \
                     `start`-less one via `--accepted-quest`), never user-fired via `--event` \
                    "
                ),
                span,
            ));
        }
    }
    out
}

/// `--accepted-quest`/`accepts:` validation (§4.3/§4.4, extended by the
/// subquest design 2026-08-31 §2.4): an id absent from `doc.quests`,
/// naming a quest that carries a `start` predicate (declarative — it
/// activates on its own and needs no accept), or naming a REFERENCED
/// no-start child (activation is derived from its parent's activation,
/// not accept-driven), is [`E_TRACE_ACCEPT`]. The referenced-child guard
/// uses only same-doc `<objective quest=…>` refs — cross-file parents
/// are the CLI's project-aware concern (spec §2.3's own union note); an
/// unref'd cross-file child still admits `--accepted-quest` here.
fn validate_accept(mocks: &MockSet, doc: &Document) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let span = synthetic_span();
    let referenced_children = referenced_child_ids(doc);
    for id in &mocks.accepts {
        let Some(quest) = doc.quests.iter().find(|q| &q.id == id) else {
            // dsl 0.26.0 §7 (T3-5): a quest another document of the project
            // declares — accepted by the player before this walk (a lore
            // beat that reads it, a scene that follows it up).
            if mocks
                .project_quests
                .as_ref()
                .is_some_and(|p| p.contains(id))
            {
                continue;
            }
            let scope = if mocks.project_quests.is_some() {
                "the project"
            } else {
                "this document (no project resolved)"
            };
            out.push(diag(
                E_TRACE_ACCEPT,
                format!(
                    "`--accepted-quest {id}` names an unknown quest id `{id}` — no quest of {scope} \
                     declares it"
                ),
                span,
            ));
            continue;
        };
        if quest.start.is_some() {
            out.push(diag(
                E_TRACE_ACCEPT,
                format!(
                    "`--accepted-quest {id}` names quest `{id}`, which carries a `start` predicate — \
                     it activates declaratively and needs no accept"
                ),
                span,
            ));
            continue;
        }
        // dsl 0.24.0 §2: an `activate="accept"` child IS accept-driven.
        if referenced_children.contains(id.as_str()) && !quest.activates_on_accept() {
            out.push(diag(
                E_TRACE_ACCEPT,
                format!(
                    "`--accepted-quest {id}` names quest `{id}`, which is referenced by a parent \
                     quest's `<objective quest=\"{id}\"/>` — a referenced no-start child \
                     activates when its parent activates and does not accept"
                ),
                span,
            ));
        }
    }
    out
}

/// Same-doc set of quest ids named by any `<objective quest=…>` — the
/// mock validator's own view of the subquest child→parent edges (spec
/// §2.4): a tiny AST scan, kept local so `mock` depends on no walker.
fn referenced_child_ids(doc: &Document) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    for q in &doc.quests {
        for node in &q.body {
            let Node::Objective(o) = node else { continue };
            let Some(child) = &o.quest else { continue };
            if !child.is_empty() {
                out.insert(child.as_str());
            }
        }
    }
    out
}

/// STRUCTURAL pre-walk validation (dsl 0.4.0 §4.3): ids/arity/types/
/// declaredness, plus the two lifecycle guards (§4.3/§4.4): a lifecycle
/// name in `--event` ([`validate_events`]) and an unknown/`start`-having
/// quest id in `--accepted-quest` ([`validate_accept`]). Forced-choice GUARDS are
/// deliberately NOT evaluated here — eligibility is a presentation-point
/// property (§4.4) that depends on in-flow writes the walk has not applied
/// yet; Task 19 owns it. Runs every surface independently (a document with
/// a bad state path AND a bad fact reports both) and returns every
/// diagnostic, unsorted — the caller (Task 19's pipeline / the CLI's
/// Refused path) owns presentation order.
pub fn validate(mocks: &MockSet, folded: &FoldedEnv, doc: &Document) -> Vec<Diagnostic> {
    let mut diags = validate_state(mocks, folded, doc);
    diags.extend(validate_facts(mocks, folded));
    diags.extend(validate_choose(mocks, doc));
    diags.extend(validate_events(mocks));
    diags.extend(validate_accept(mocks, doc));
    diags
}
