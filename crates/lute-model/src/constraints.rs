use std::path::{Path, PathBuf};

use lute_core_span::{Diagnostic, Evidence, Layer, Severity, Span};
use lute_manifest::constraints::{ConstraintDecl, ConstraintKind};
use lute_manifest::project::ProjectConfig;
use lute_syntax::ast::{CelKind, CelSlot, Document};
pub const CONSTRAINT_SCOPE: &str = "declared clock windows; no path search";
pub const E_CONSTRAINT_VIOLATED: &str = "E-CONSTRAINT-VIOLATED";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConstraintVerdict {
    Holds,
    Violated,
    Unknown,
}

/// One evaluated constraint (dsl 0.49.0 §6.4). `counterexamples` and
/// `related` are non-empty only on [`ConstraintVerdict::Violated`]; `reason`
/// explains every verdict.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ConstraintResult {
    pub id: String,
    pub kind: String,
    /// What the constraint is about: `quest:first`, `speaker:mira`.
    pub subject: String,
    pub verdict: ConstraintVerdict,
    pub evidence: Evidence,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    pub declaration: Span,
    pub witnesses: Vec<String>,
    pub counterexamples: Vec<String>,
    pub related: Vec<Diagnostic>,
    #[serde(skip)]
    pub declaration_errors: Vec<Diagnostic>,
}

/// The `completable` reason when no script ran ([`ConstraintResult::reason`]).
pub const NO_SCRIPT_REASON: &str = "no play or test script was run (--all-scripts / --script)";

/// What one evaluator decides about a constraint.
struct Outcome {
    verdict: ConstraintVerdict,
    evidence: Evidence,
    reason: String,
    scope: Option<String>,
    counterexamples: Vec<String>,
    related: Vec<Diagnostic>,
}

impl Outcome {
    fn unknown(reason: impl Into<String>) -> Self {
        Outcome {
            verdict: ConstraintVerdict::Unknown,
            evidence: Evidence::Unknown,
            reason: reason.into(),
            scope: None,
            counterexamples: Vec::new(),
            related: Vec::new(),
        }
    }

    fn holds(evidence: Evidence, reason: impl Into<String>) -> Self {
        Outcome {
            verdict: ConstraintVerdict::Holds,
            evidence,
            ..Outcome::unknown(reason)
        }
    }

    fn violated(
        evidence: Evidence,
        reason: impl Into<String>,
        counterexamples: Vec<String>,
        related: Vec<Diagnostic>,
    ) -> Self {
        Outcome {
            verdict: ConstraintVerdict::Violated,
            evidence,
            counterexamples,
            related,
            ..Outcome::unknown(reason)
        }
    }
}

/// The subject of `c` ([`ConstraintResult::subject`]).
fn subject(c: &ConstraintDecl) -> String {
    match c.kind {
        ConstraintKind::Reachable => c.node.clone().unwrap_or_default(),
        ConstraintKind::Completable | ConstraintKind::NoSingleSlotProgress => c
            .quest
            .as_deref()
            .map(|q| format!("quest:{q}"))
            .unwrap_or_default(),
        ConstraintKind::SpeaksOnlyWhen => c
            .speaker
            .as_deref()
            .map(|s| format!("speaker:{s}"))
            .unwrap_or_default(),
    }
}

pub fn evaluate_constraints_with_foldeds(
    root: &Path,
    project: &ProjectConfig,
    docs: &[(PathBuf, Document)],
    foldeds: &[&lute_check::FoldedEnv],
    scenario: &crate::scenario::RootScenario,
    slots: &[lute_check::clock_positions::ObjectiveSlotResult],
) -> Vec<ConstraintResult> {
    let manifest_text = std::fs::read_to_string(root.join("lute.project.yaml")).unwrap_or_default();
    let index = lute_core_span::TextIndex::new(&manifest_text);
    project
        .constraints
        .iter()
        .map(|c| {
            let outcome = match c.kind {
                ConstraintKind::Reachable => reachable(c, docs, foldeds, scenario),
                ConstraintKind::Completable => completable(c, docs, scenario),
                ConstraintKind::SpeaksOnlyWhen => speaks(c, docs, foldeds),
                ConstraintKind::NoSingleSlotProgress => slot_verdict(c, slots),
            };
            let declaration = lute_core_span::Span::from_bytes(
                &index,
                c.span.start.min(manifest_text.len()),
                c.span.end.min(manifest_text.len()),
            );
            let declaration_errors = validate_when(c, &manifest_text, &index, foldeds);
            ConstraintResult {
                id: c.id.clone(),
                kind: c.kind.as_str().into(),
                subject: subject(c),
                verdict: outcome.verdict,
                evidence: outcome.evidence,
                reason: outcome.reason,
                scope: outcome.scope,
                declaration,
                witnesses: Vec::new(),
                counterexamples: outcome.counterexamples,
                related: outcome.related,
                declaration_errors,
            }
        })
        .collect()
}

fn validate_when(
    c: &ConstraintDecl,
    manifest_text: &str,
    index: &lute_core_span::TextIndex<'_>,
    foldeds: &[&lute_check::FoldedEnv],
) -> Vec<Diagnostic> {
    if c.kind != ConstraintKind::SpeaksOnlyWhen {
        return Vec::new();
    }
    let Some(raw) = c.when.as_deref() else {
        return Vec::new();
    };
    let Some(field) = c.field_spans.get("when") else {
        return Vec::new();
    };
    let span = Span::from_bytes(
        index,
        field.start.min(manifest_text.len()),
        field.end.min(manifest_text.len()),
    );
    let mut out = Vec::new();
    for folded in foldeds {
        let mut slot = CelSlot::raw(CelKind::Condition, raw.to_string(), span);
        let mut arena = lute_cel::CelArena::default();
        let Ok(handle) = lute_cel::parse_slot(&mut arena, raw, span.byte_start) else {
            out.push(declaration_error(
                span,
                "speaksOnlyWhen `when` is not valid CEL",
            ));
            continue;
        };
        slot.ast = Some(handle);
        let ctx = lute_check::ctx::Ctx {
            env: &folded.env,
            in_match: false,
            match_subject: None,
        };
        for diagnostic in lute_check::cel_resolve::check_cel_slot(
            &slot,
            &arena,
            &ctx,
            Some(&lute_check::ctx::ExpectedType::Bool),
        ) {
            if matches!(
                diagnostic.code.as_str(),
                "E-FACT-DOMAIN" | "E-RELATION-UNKNOWN" | "E-RELATION-ARITY"
            ) {
                out.push(declaration_error(span, &diagnostic.message));
            }
        }
    }
    out.dedup_by(|a, b| a.message == b.message);
    out
}

fn declaration_error(span: Span, message: &str) -> Diagnostic {
    Diagnostic {
        code: "E-CONSTRAINT-DECL".into(),
        severity: Severity::Error,
        message: message.into(),
        evidence: None,
        span,
        layer: Layer::Cel,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// dsl 0.49.0 §6.3: `reachable` reports [`crate::scenario::reach_claim`] —
/// the claim `scenario reach` prints — so the two never disagree.
fn reachable(
    c: &ConstraintDecl,
    docs: &[(PathBuf, Document)],
    foldeds: &[&lute_check::FoldedEnv],
    scenario: &crate::scenario::RootScenario,
) -> Outcome {
    use crate::scenario::ReachVerdict;
    let Some(node) = c.node.as_deref() else {
        return Outcome::unknown("the constraint names no `node`");
    };
    let Some((kind, id)) = node.split_once(':') else {
        return Outcome::unknown(format!("`{node}` is not a `<kind>:<id>` node"));
    };
    let key = match kind {
        "scene" => lute_check::connectivity::NodeId::Scene(id.into()),
        "quest" => lute_check::connectivity::NodeId::Quest(id.into()),
        "beat" => lute_check::connectivity::NodeId::Beat(id.into()),
        "entry" => lute_check::connectivity::NodeId::Entry(id.into()),
        _ => {
            return Outcome::unknown(format!(
                "connectivity decides no `{kind}` node; it decides scenes, quests, beats and \
                 entries"
            ))
        }
    };
    let Some((path, span)) = docs
        .iter()
        .enumerate()
        .find_map(|(i, (path, doc))| find_node(node, path, doc, foldeds.get(i).map(|f| &f.typed)))
    else {
        return Outcome::unknown(format!("`{node}` is declared nowhere in this project root"));
    };
    let claim = crate::scenario::reach_claim(scenario, &key);
    match claim.verdict {
        // dsl 0.53.0 §7.1: the claim's evidence; a `heuristic` one (a host
        // route with `follows`) keeps the claim's reason.
        ReachVerdict::Reachable if claim.evidence == Evidence::Proven => {
            Outcome::holds(Evidence::Proven, "connectivity proves reachable")
        }
        ReachVerdict::Reachable => Outcome::holds(claim.evidence, claim.reason),
        ReachVerdict::Unanchored => Outcome::holds(
            claim.evidence,
            "unanchored: available from the start of play",
        ),
        ReachVerdict::Unreachable => Outcome::violated(
            claim.evidence,
            claim.reason,
            vec![node.into()],
            vec![related(&path, span, "connectivity proves unreachable")],
        ),
        ReachVerdict::Unknown => Outcome::unknown(claim.reason),
    }
}

/// `completable` is decided by witnessed completions; without one it is
/// `unknown` with the reason ([`NO_SCRIPT_REASON`], or the reach claim of a
/// quest that can never start).
fn completable(
    c: &ConstraintDecl,
    docs: &[(PathBuf, Document)],
    scenario: &crate::scenario::RootScenario,
) -> Outcome {
    let Some(quest) = c.quest.as_deref() else {
        return Outcome::unknown("the constraint names no `quest`");
    };
    let Some((path, span)) = docs.iter().find_map(|(path, doc)| {
        doc.quests
            .iter()
            .find(|q| q.id == quest)
            .map(|q| (path, q.span))
    }) else {
        return Outcome::unknown(format!(
            "quest `{quest}` is declared nowhere in this project root"
        ));
    };
    if scenario.unreachable_quests.contains(quest)
        || scenario.dead_required_objective_quests.contains(quest)
    {
        return Outcome::violated(
            Evidence::Proven,
            "quest analysis proves incompletable",
            vec![quest.into()],
            vec![related(path, span, "quest analysis proves incompletable")],
        );
    }
    let node = lute_check::connectivity::NodeId::Quest(quest.into());
    if scenario.graph.start_blocked.contains_key(&node) {
        return Outcome::unknown(crate::scenario::reach_claim(scenario, &node).reason);
    }
    Outcome::unknown(NO_SCRIPT_REASON)
}

fn slot_verdict(
    c: &ConstraintDecl,
    slots: &[lute_check::clock_positions::ObjectiveSlotResult],
) -> Outcome {
    let mut related_diags = Vec::new();
    let mut violation = None;
    for slot in slots
        .iter()
        .filter(|s| c.quest.as_deref() == Some("*") || c.quest.as_deref() == Some(s.quest.as_str()))
    {
        // No candidate beat means this objective is outside the declared
        // progress projection; legacy stranded/contention checks skip it.
        if slot.candidate_beats.is_empty() {
            continue;
        }
        if slot.declared_windows.len() <= 1 && violation.is_none() {
            for (_, span) in &slot.candidate_beats {
                related_diags.push(related(
                    Path::new("<document>"),
                    *span,
                    "objective progress has one declared slot",
                ));
            }
            violation = Some(format!("{}.{}", slot.quest, slot.objective));
        }
    }
    let bounded = Evidence::Bounded {
        scope: CONSTRAINT_SCOPE.into(),
    };
    let outcome = match violation {
        Some(objective) => Outcome::violated(
            bounded,
            format!("the progress of objective `{objective}` has one declared slot"),
            vec![objective],
            related_diags,
        ),
        None => Outcome::holds(
            bounded,
            "every objective's progress has more than one declared slot",
        ),
    };
    Outcome {
        scope: Some(CONSTRAINT_SCOPE.to_string()),
        ..outcome
    }
}

fn speaks(
    c: &ConstraintDecl,
    docs: &[(PathBuf, Document)],
    foldeds: &[&lute_check::FoldedEnv],
) -> Outcome {
    let (Some(speaker), Some(target)) = (c.speaker.as_deref(), c.when.as_deref()) else {
        return Outcome::unknown("the constraint names no `speaker` or no `when`");
    };
    let mut lines = Vec::new();
    for ((path, doc), folded) in docs.iter().zip(foldeds) {
        let unit_guard = |on: &str, unit_target: Option<&str>, for_kind: Option<&str>| {
            target_guard(on, unit_target, for_kind, folded)
        };
        lines.extend(
            lute_check::cast::judge_speaker_lines(path, doc, folded, speaker, target, &unit_guard)
                .into_iter()
                .map(|(span, verdict)| (path, span, verdict)),
        );
    }
    let mut undecided = false;
    let mut violated = false;
    let mut counterexamples = Vec::new();
    let mut causes = Vec::new();
    for (path, span, verdict) in lines {
        let location = format!("{}:{}", path.display(), span.line);
        match verdict {
            Some(true) => causes.push(related(
                path,
                span,
                "speaker guard proves the constraint condition",
            )),
            Some(false) => {
                violated = true;
                counterexamples.push(location);
                causes.push(related(
                    path,
                    span,
                    "speaker guard proves the constraint condition false",
                ));
            }
            None => {
                undecided = true;
                counterexamples.push(location);
            }
        }
    }
    causes.sort_by_key(|d| {
        (
            d.provenance.clone().unwrap_or_default(),
            d.span.byte_start,
            d.span.byte_end,
        )
    });
    if violated {
        Outcome::violated(
            Evidence::Proven,
            format!("a guard of a `{speaker}` line proves the constraint condition false"),
            counterexamples,
            causes,
        )
    } else if undecided {
        Outcome::unknown(format!(
            "the analysis cannot decide whether the guards of these `{speaker}` lines imply the \
             constraint condition: {}",
            counterexamples.join(", ")
        ))
    } else {
        Outcome::holds(
            Evidence::Proven,
            format!("every `{speaker}` line's guard proves the constraint condition"),
        )
    }
}

/// Expand a kind target into the concrete `occasion.target` values used by
/// the checker. A literal `occasion.target == 'kind:K'` is never a valid
/// witness: kind targets bind one member at a time.
fn target_guard(
    on: &str,
    target: Option<&str>,
    for_kind: Option<&str>,
    folded: &lute_check::FoldedEnv,
) -> Option<String> {
    let (prefix, members) = if let Some(raw) = target.filter(|raw| raw.starts_with("kind:")) {
        let kind = raw.strip_prefix("kind:")?;
        lute_check::beats::kind_target_members(
            folded.occasions.get(on)?,
            kind,
            &folded.env.rel_vocab.kinds,
        )
        .ok()?
    } else if let Some(raw) = for_kind {
        let (_, members) = lute_check::occasion_bind::for_kind_members(
            on,
            raw,
            target.is_some(),
            &folded.occasions,
            &folded.env.rel_vocab.kinds,
        )
        .ok()?;
        (String::new(), members)
    } else if let Some(target) = target {
        return Some(format!("occasion.target == '{target}'"));
    } else {
        return None;
    };
    let values = members
        .iter()
        .map(|member| {
            let value = if prefix.is_empty() {
                member.clone()
            } else {
                format!("{prefix}.{member}")
            };
            format!("occasion.target == '{value}'")
        })
        .collect::<Vec<_>>();
    Some(match values.as_slice() {
        [] => "false".to_string(),
        [one] => one.clone(),
        _ => format!("({})", values.join(" || ")),
    })
}

fn find_node(
    node: &str,
    path: &Path,
    doc: &Document,
    meta: Option<&lute_check::meta::TypedMeta>,
) -> Option<(PathBuf, Span)> {
    let (kind, id) = node.split_once(':')?;
    match kind {
        "scene" => meta
            .and_then(lute_check::connectivity::scene_key)
            .filter(|key| key == id)
            .map(|_| (path.to_path_buf(), doc.meta.span)),
        "quest" => doc
            .quests
            .iter()
            .find(|q| q.id == id)
            .map(|q| (path.to_path_buf(), q.span)),
        "entry" => doc
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| (path.to_path_buf(), e.span)),
        "beat" => doc
            .beats
            .iter()
            .find(|b| b.id == id)
            .map(|b| (path.to_path_buf(), b.span)),
        _ => None,
    }
}

fn related(path: &Path, span: Span, reason: &str) -> Diagnostic {
    Diagnostic {
        code: E_CONSTRAINT_VIOLATED.into(),
        severity: Severity::Info,
        message: reason.into(),
        evidence: None,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: Some(path.display().to_string()),
        covered: Vec::new(),
        related: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::target_guard;
    use lute_check::check::FoldedEnv;
    use lute_check::ctx::Env;
    use lute_check::meta::{DocKind, TypedMeta};
    use lute_check::rel_schema::RelVocab;
    use lute_manifest::relations::{EntityKindDecl, KindShape};
    use lute_manifest::schema::{OccasionDecl, OccasionTarget};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    #[test]
    fn kind_target_guard_expands_checker_members() {
        let mut kinds = BTreeMap::new();
        kinds.insert(
            "heroes".into(),
            EntityKindDecl {
                shape: KindShape::Members(vec!["aria".into(), "bo".into()]),
                subset_of: None,
                labels: Default::default(),
            },
        );
        let mut occasions = BTreeMap::new();
        occasions.insert(
            "meet".into(),
            OccasionDecl {
                name: "meet".into(),
                target: OccasionTarget::Domain {
                    prefix: "npc".into(),
                    entity: "heroes".into(),
                    members: None,
                },
                ..Default::default()
            },
        );
        let env = Env {
            rel_vocab: Arc::new(RelVocab {
                kinds,
                ..Default::default()
            }),
            ..Default::default()
        };
        let folded = FoldedEnv {
            typed: TypedMeta::default(),
            env,
            def_bodies: Default::default(),
            host_defs: Default::default(),
            doc_kind: DocKind::Scene,
            domains: Default::default(),
            occasions,
            cast: Default::default(),
            use_lines: Default::default(),
            member_envs: vec![],
            snapshot: Default::default(),
            labels: Default::default(),
            components: Default::default(),
        };
        assert_eq!(
            target_guard("meet", Some("kind:heroes"), None, &folded).as_deref(),
            Some("(occasion.target == 'npc.aria' || occasion.target == 'npc.bo')")
        );
    }
}
