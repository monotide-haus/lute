//! Kind and `for=` beats: the members a `when` never holds for.

use std::collections::BTreeMap;
use std::path::Path;

use super::{Guards, SlotVerdict};
use crate::check::FoldedEnv;
use crate::decide::Decided;
use crate::fact_env::FactEnv;
use crate::match_check::{CoverItem, DomainValue, subject_path};
use lute_core_span::{Diagnostic, Span};
use lute_syntax::ast::{Arm, CelSlot, Document, Node};

/// dsl 0.28.0: in a kind or `for=` beat, a `<match subject="occasion.target">`
/// needs an arm only for the members the beat's `when` can hold for. With
/// the fact envelope in scope, members the per-file check could not rule
/// out may be: the match's `E-NONEXHAUSTIVE` in `diags` (the document's
/// per-file report) is dropped once every member still uncovered is one of
/// them, and names only the rest otherwise.
pub fn reconcile_member_matches(
    diags: &mut Vec<Diagnostic>,
    path: &Path,
    doc: &Document,
    folded: &FoldedEnv,
    env: &FactEnv,
) {
    type BeatGuard<'a> = (Option<&'a CelSlot>, Span, Vec<&'a [Node]>);
    const E_NONEXHAUSTIVE: &str = "E-NONEXHAUSTIVE";
    if !diags.iter().any(|d| d.code == E_NONEXHAUSTIVE) {
        return;
    }
    let params = BTreeMap::new();
    let base = Guards::new(path, folded, env, &params);
    // Each beat's `when`, element span and bodies.
    let mut beats: Vec<BeatGuard<'_>> = Vec::new();
    if let Some(b) = &folded.typed.beat {
        let shots = doc.sections.iter().map(|s| s.body.as_slice()).collect();
        beats.push((
            b.when.as_ref(),
            crate::beats::top_value_span(&doc.meta, "on"),
            shots,
        ));
    }
    beats.extend(
        doc.entries
            .iter()
            .map(|e| (e.when.as_ref(), e.span, vec![e.body.as_slice()])),
    );
    beats.extend(
        doc.beats
            .iter()
            .map(|b| (b.when.as_ref(), b.span, vec![b.body.as_slice()])),
    );
    for (when, at, bodies) in beats {
        let Some(when) = when else {
            continue;
        };
        let members = folded
            .env
            .occasion_scopes
            .members_at(at.byte_start, at.byte_end);
        let own = folded.env_at(at);
        let g = base.over(&own.state);
        let never = never_members(g.eval_when(when, members).as_ref());
        if never.is_empty() {
            continue;
        }
        let mut matches = Vec::new();
        for body in bodies {
            target_matches(body, &mut matches);
        }
        let ctx = crate::ctx::Ctx {
            env: own,
            in_match: false,
            match_subject: None,
        };
        let ruled_out = |item: &CoverItem| matches!(item, CoverItem::Value(DomainValue::Str(s)) if never.contains(s));
        for m in matches {
            let at_match = |d: &Diagnostic| {
                d.code == E_NONEXHAUSTIVE
                    && (d.span.byte_start, d.span.byte_end) == (m.span.byte_start, m.span.byte_end)
            };
            let Some(i) = diags.iter().position(at_match) else {
                continue;
            };
            let (subject, info) =
                crate::match_check::resolve_subject(m, &g.defs, &own.def_types, &own.state);
            let now = crate::match_check::check_match_with_domain(
                m,
                subject.as_deref(),
                info,
                &ctx,
                &ruled_out,
            )
            .into_iter()
            .find(|d| d.code == E_NONEXHAUSTIVE);
            match now {
                Some(d) => diags[i].message = d.message,
                None => {
                    diags.remove(i);
                }
            }
        }
    }
}

/// dsl 0.28.0: the targets a kind or `for=` beat never plays for — its
/// `when` decided once per member, `occasion.target` bound to it and the
/// root's fact envelope in scope: the per-member verdicts
/// `E-BEAT-UNREACHABLE` reports a beat dead by once they cover every member.
/// A kind beat's are its `<prefix>.<member>` targets
/// ([`crate::ProjectBeat::kind_targets`]), a `for=` beat's its bare members,
/// in member order. Empty for any other beat, or a `when` that does not read
/// `occasion.target`.
pub fn beat_never_for(beat: &crate::ProjectBeat<'_>, env: &FactEnv) -> Vec<String> {
    let Some(when) = beat.when_slot else {
        return Vec::new();
    };
    let folded = beat.folded;
    let at = (when.span.byte_start, when.span.byte_end);
    let members = folded.env.occasion_scopes.members_at(at.0, at.1);
    let params = BTreeMap::new();
    let g = Guards::new(beat.path, folded, env, &params);
    let verdict = g
        .over(&folded.env_at(when.span).state)
        .eval_when(when, members);
    let never = never_members(verdict.as_ref());
    match &beat.kind_targets {
        None => never,
        Some(targets) => never
            .iter()
            .filter_map(|m| {
                targets
                    .iter()
                    .find(|t| t.strip_suffix(m.as_str()).is_some_and(|p| p.ends_with('.')))
                    .cloned()
            })
            .collect(),
    }
}

/// Every `<match subject="occasion.target">` in `nodes`, nested ones included.
fn target_matches<'n>(nodes: &'n [Node], out: &mut Vec<&'n lute_syntax::ast::Match>) {
    for node in nodes {
        match node {
            Node::Match(m) => {
                if subject_path(m).as_deref()
                    == Some(lute_manifest::semantics::beats::OCCASION_TARGET)
                {
                    out.push(m);
                }
                for arm in &m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    target_matches(body, out);
                }
            }
            Node::Branch(b) => {
                for c in &b.choices {
                    target_matches(&c.body, out);
                }
            }
            Node::Hub(h) => {
                for body in h.bodies() {
                    target_matches(body, out);
                }
            }
            Node::On(o) => target_matches(&o.body, out),
            Node::Objective(o) => target_matches(&o.body, out),
            Node::Line(_)
            | Node::Directive(_)
            | Node::Set(_)
            | Node::Timeline(_)
            | Node::Assert(_)
            | Node::Retract(_) => {}
        }
    }
}

/// The members a `when` never holds for.
fn never_members(verdict: Option<&SlotVerdict>) -> Vec<String> {
    verdict.map_or_else(Vec::new, |v| {
        v.members
            .iter()
            .filter(|(_, v)| v.with == Some(Decided::Bool(false)))
            .map(|(m, _)| m.clone())
            .collect()
    })
}

impl<'a> Guards<'a> {
    /// dsl 0.28.0: the arms of `body` (a kind or `for=` beat's, guarded by
    /// `when`) that can match only members `when` never holds for.
    pub(crate) fn member_arms(
        &self,
        doc: &Document,
        body: &[Node],
        when: &CelSlot,
        verdict: &SlotVerdict,
    ) -> Vec<Diagnostic> {
        let never = never_members(Some(verdict));
        let members: Vec<String> = verdict.members.iter().map(|(m, _)| m.clone()).collect();
        if never.is_empty() || never.len() == members.len() {
            return Vec::new();
        }
        crate::reachability::member_arm_verdicts(
            &crate::reachability::MemberArmQuery {
                doc,
                body,
                raw: &when.raw,
                members: &members,
                dead: &never,
            },
            &self.defs,
            self.def_types,
            self.schema,
        )
    }
}
