//! The one compile pipeline: check gate, per-kind walks, envelope assembly.

use std::collections::BTreeMap;

use lute_cel::CelArena;
use lute_check::{CheckInput, CheckResult, DefTable, FoldedEnv, StageState, fold_env};
use lute_core_span::{Diagnostic, Severity};
use lute_ir::SeasonEntry;
use lute_manifest::project::IdentityTemplates;
use lute_syntax::ast::{Document, Node};

use crate::cel_env::collect_cel_env;
use crate::envelope_tables::{prereq_edge_entries, seam_cel, seam_gates, section_entries};
use crate::meta::{artifact_meta, lore_meta, quest_meta, scene_beat};
use crate::rel_vocab::rel_entries;
use crate::source_map::{self, SourceMap};
use crate::state_table::{
    collect_branch_paths, collect_entry_reserved_paths, collect_quest_reserved_paths, state_table,
};
use crate::{
    ArtifactMeta, Command, ExecutionIr, LUTE_IR_VERSION, LUTE_LANG_VERSION, address, cfg, expand,
    ir, normalize, semantics, stage,
};

/// The one compile pipeline; `map` is filled when given. When `parts` is
/// supplied, it contains the already parsed/desugared document and folded
/// environment from the checker, avoiding a second parse on the model path.
pub(crate) fn compile_inner(
    input: &CheckInput,
    result: CheckResult,
    identity: &IdentityTemplates,
    mut map: Option<&mut SourceMap>,
    parts: Option<(lute_syntax::ast::Document, FoldedEnv)>,
) -> Result<ExecutionIr, Vec<Diagnostic>> {
    // D6 gate: codegen runs only on a clean check, so every pass below may
    // RELY on checker-proven invariants (declared paths, exhaustiveness,
    // acyclic components, @ref arity, unique choice ids via E-CHOICE-DUP).
    if !result.ok {
        return Err(result.diagnostics);
    }

    // A caller-supplied CheckResult may have been produced under a different,
    // less restrictive capability policy. Re-run only the shared permission
    // pass against this exact input before any normalization or lowering.
    let permission_diagnostics = lute_check::check_permissions(input);
    if !permission_diagnostics.is_empty() {
        return Err(permission_diagnostics);
    }

    // Reuse the parsed, CEL-filled document and folded environment when the
    // model has already assembled them; standalone callers retain the original
    // parse path and its diagnostics/order.
    let (mut doc, folded) = match parts {
        Some((doc, folded)) => (doc, folded),
        None => {
            let (mut doc, _) = lute_syntax::parse(&input.text);
            lute_check::desugar_document(&mut doc, input);
            let mut arena = CelArena::default();
            let _ = lute_cel::fill_document(&mut arena, &mut doc);
            let (folded, _, _) = fold_env(&doc, input);
            (doc, folded)
        }
    };

    // §5 pass 2 — AST normalization (D8): components + persist.
    let cast = lute_check::declared_cast(input.snapshot(), input.imports(), &folded.typed.cast);
    let mut diags = normalize::normalize_document(
        &mut doc,
        &input.components,
        &cast,
        &folded.env.domains,
        input.snapshot(),
        &folded.env.state,
        &folded.env.occasion_scopes,
    );
    // A plugin directive lowered by a core builtin hook runs as that core
    // directive (`lower: { kind: builtin, name: clearStage }` is `::clear`).
    lute_check::builtin_lowering::canonicalize_builtin_directives(&mut doc, input.snapshot());

    // §5 pass 3 — CEL expansion (D4).
    let table = DefTable {
        bodies: &folded.def_bodies,
        params: &folded.env.def_params,
    };
    diags.extend(expand::expand_document(&mut doc, &table));
    // 0.21.1 T1-4: attribute `@ref`s fold to the literal the record ships.
    diags.extend(expand::fold_attr_refs(&mut doc, &folded.env.state));

    // §5 passes 4–5 — flatten + CFG-aware stage resolution + inline timelines,
    // kind-dispatched (IR addendum §6): scene = the existing shot loop
    // (byte-identical aside from `kind`/version); quest = a parallel loop
    // over `doc.quests`, one addressing unit per `<quest>` declaration.
    let mut cx = stage::WalkCx::new(
        input.snapshot(),
        &folded.env,
        &folded.labels,
        lute_check::SubjectScope::of(&folded),
        Some(&input.components),
    );
    let (meta, mut commands, addr_diags) = match folded.doc_kind {
        lute_check::DocKind::Scene => {
            let mut state = StageState::default();
            // `meta` is computed BEFORE the shot loop so every
            // `ShotRecords.prefix` (the lineId identity prefix, §4/§5.6, D7)
            // can be set inline — scene is ONE document-wide identity scope,
            // so every shot gets the SAME prefix (byte-identical to 0.1.0's
            // single continuous back-fill counter). Since dsl 0.15.0 §2 the
            // scene identity IS `meta.id` — an authored `id:` verbatim, else
            // the derived `{character}.{episodeId}` join — computed once in
            // `artifact_meta` via `canonical_scene_key` and stamped into
            // every lineId here (byte-identical to 0.14.0 for a doc that has
            // not migrated to `id:`).
            let beat = scene_beat(&folded, &table, &mut diags);
            let meta = artifact_meta(&doc, &folded, input.snapshot(), beat);
            let prefix = meta.id.clone();
            let mut shots = Vec::new();
            // dsl 0.53.0 §9.3: the sections are one loop scope, so a loop
            // head's region runs on into the sections after its own.
            cx.stage.top_level(&doc.sections);
            for (i, shot) in doc.sections.iter().enumerate() {
                let mut em = cfg::Emitter::new(map.is_some());
                // Top-level per-shot walk: no CFG continuation past the shot end.
                state = stage::walk_seq(&mut em, &shot.body, state, &mut cx, &[], &mut diags);
                // dsl 0.6.0 §3.2: a shot's number is its 1-based document
                // position. Authored numbers and the monotone guard are removed
                // (the quest path was already positional).
                let shot_no = i64::try_from(i).expect("a position is at most isize::MAX") + 1;
                shots.push(address::ShotRecords::new(
                    shot_no,
                    prefix.clone(),
                    em.finish(),
                ));
            }
            // `check()` is the diagnostic surface, the artifact is ours (plan
            // note 8): whatever this walk re-derives on `StageState::diags` is
            // dropped rather than reported a second time. Since dsl 0.9.0 D-D
            // that channel is no longer warning-only — `auto-anchor-on-show`
            // pushes `E-DOMAIN-UNKNOWN` (an Error) for an `::actor` that relies
            // on an undeclared `anchor` domain's `default:`. So the drop needs
            // an argument that covers an Error, not the old one about warnings
            // never gating. (dsl 0.10.0 §12.3 removed `W-INJECT-CONFLICT`;
            // §11.2 added `W-EXIT-INERT` and `W-STAGE-ABSENT`, so the channel
            // now carries one Error and two warnings.)
            //
            // The argument: the D6 gate at the top of this function already
            // returned `Err(result.diagnostics)` unless `check()` was clean, so
            // reaching this line PROVES `check()` derived no Error. The drop is
            // lossless exactly insofar as `check()` derives every Error this
            // walk can — and it does, because both sides run the one
            // `lute_check::inject` reducer over one threaded `StageState`,
            // folded in document position:
            //
            //   * `E-DOMAIN-UNKNOWN` turns on attribute-KEY presence (a
            //     `character` attr, no `anchor` attr) plus one document-wide
            //     fact (nothing declares an `anchor` domain).
            //     `normalize_document` and `expand_document` rewrite attr
            //     VALUES and inline component bodies; neither invents an
            //     `::actor` nor adds or removes an attr key, so the trigger is
            //     invariant under everything separating this tree from the one
            //     `check()` folds.
            //   * The component-body divergence Task 7g closed is structural,
            //     not code-specific: until then `check()`'s `fold_injections`
            //     treated a `::use` as an opaque leaf while THIS walk runs
            //     after `normalize_document` has inlined the body, so a body
            //     diagnostic was derived only here and discarded here, i.e.
            //     reported by no tool at all. `check()` now folds THROUGH the
            //     `::use` with the stage state inherited at that site (see
            //     `lute_check`'s `fold_use`), which is exactly the context this
            //     walk folds the inlined body in, so both sides agree by
            //     construction.
            //
            // Residual, deliberate, and warning-only: this walk folds the
            // EXPANDED tree, so a §11.2 warning can turn on a value a `@param`
            // only acquires at the `::use` site — `is_declared_exit` compares
            // the resolved `action` against declared `exits:`, and an `action`
            // written `@ref` in a component body is a raw CEL path pre-expansion
            // and a literal member after. `check()` is a pre-expansion surface
            // and is blind to that shape — identically so whether the component
            // is reached through a `::use` or checked STANDALONE, so no route
            // disagrees with another; it is a precision boundary, not the
            // divergence Task 7g closed.
            state.diags.clear();
            let (commands, addr_diags) =
                address::assign_addresses_into(shots, identity, map.as_deref_mut());
            (ArtifactMeta::Scene(Box::new(meta)), commands, addr_diags)
        }
        lute_check::DocKind::Quest => {
            // One addressing unit per `<quest>` declaration, 1-based in
            // document order (IR addendum §4); identity prefix = `{questId}`
            // (§4, D7) — a FRESH identity scope per quest (Task 2's
            // per-segment code-counter reset).
            let mut shots = Vec::new();
            for (i, quest) in doc.quests.iter().enumerate() {
                let mut em = cfg::Emitter::new(map.is_some());
                stage::walk_quest(&mut em, quest, &mut cx, &mut diags);
                shots.push(address::ShotRecords::new(
                    i64::try_from(i).expect("a position is at most isize::MAX") + 1,
                    quest.id.clone(),
                    em.finish(),
                ));
            }
            let (commands, addr_diags) =
                address::assign_addresses_into(shots, identity, map.as_deref_mut());
            (
                ArtifactMeta::Quest(quest_meta(&doc, &folded, input.snapshot())),
                commands,
                addr_diags,
            )
        }
        lute_check::DocKind::Lore => {
            // dsl 0.19.0 §4/§7: one addressing unit per `<entry>`, identity
            // prefix = `{entryId}` — a FRESH identity scope per entry, exactly
            // the per-quest rule above. Each entry record carries its RESOLVED
            // series position (§2.1: a document-level `series:` orders entries
            // by place in file). dsl 0.23.0 §4: one unit per bundle `<beat>`
            // too, identity prefix = its canonical `<document id>.<beat id>`.
            // Units are 1-based in SOURCE order, entries and beats
            // interleaved as authored — the declaration order
            // `ProjectIndex.beats` (and whole-project `check`) break ties by.
            let resolved =
                lute_check::resolve_entry_series(folded.typed.series.as_deref(), &doc.entries);
            enum Unit<'d> {
                Entry(&'d lute_syntax::ast::Entry, &'d lute_check::EntrySeries<'d>),
                Beat(&'d lute_syntax::ast::BundleBeat),
            }
            let mut units: Vec<(usize, Unit<'_>)> = doc
                .entries
                .iter()
                .zip(&resolved)
                .map(|(e, s)| (e.span.byte_start, Unit::Entry(e, s)))
                .chain(doc.beats.iter().map(|b| (b.span.byte_start, Unit::Beat(b))))
                .collect();
            units.sort_by_key(|(at, _)| *at);
            // The check gate proved a document bundling beats has an `id:`.
            let doc_id = folded.typed.id.clone().unwrap_or_default();
            let mut shots = Vec::new();
            for (i, (_, unit)) in units.iter().enumerate() {
                let mut em = cfg::Emitter::new(map.is_some());
                let prefix = match unit {
                    Unit::Entry(entry, series) => {
                        stage::walk_entry(&mut em, entry, series, &mut cx, &mut diags);
                        entry.id.clone()
                    }
                    Unit::Beat(beat) => {
                        let key = lute_check::bundle_beat_key(&doc_id, &beat.id);
                        stage::walk_bundle_beat(&mut em, beat, &key, &mut cx, &mut diags);
                        key
                    }
                };
                shots.push(address::ShotRecords::new(
                    i64::try_from(i).expect("a position is at most isize::MAX") + 1,
                    prefix,
                    em.finish(),
                ));
            }
            let (commands, addr_diags) =
                address::assign_addresses_into(shots, identity, map.as_deref_mut());
            (
                ArtifactMeta::Lore(lore_meta(&doc, &folded, input.snapshot())),
                commands,
                addr_diags,
            )
        }
    };
    diags.extend(addr_diags);
    // 0.21.1 T1-3: `{{@def}}` placeholders carry their inlined def body.
    diags.extend(expand::inline_ref_placeholders(
        &mut commands,
        &table,
        doc.meta.span,
    ));
    // dsl 0.26.0 §5 (prerelease N8): `{{occasion.target}}` names its kind.
    let scene_kind = match &meta {
        ArtifactMeta::Scene(m) => m.beat.as_ref().and_then(|b| {
            b.target_kind
                .as_ref()
                .map(|k| k.kind.as_str())
                .or_else(|| b.for_kind.as_ref().map(|k| k.kind.as_str()))
        }),
        _ => None,
    };
    expand::type_occasion_target_placeholders(&mut commands, scene_kind);

    if diags.iter().any(|d| d.severity == Severity::Error) {
        return Err(diags);
    }
    if let Some(map) = map {
        source_side_tables(map, &doc, folded.typed.id.as_deref(), &commands);
    }
    let branch_paths = collect_branch_paths(&doc);
    let mut reserved = collect_quest_reserved_paths(&doc);
    reserved.extend(collect_entry_reserved_paths(&doc));
    let (entities, enums, relations, seed_facts, rules) = rel_entries(&folded.env.rel_vocab);
    let mut artifact = ExecutionIr {
        kind: folded.doc_kind.into(),
        lute: LUTE_LANG_VERSION.to_string(),
        ir_version: LUTE_IR_VERSION.to_string(),
        capability_snapshot: input.snapshot().version.clone(),
        identity_renames: Vec::new(),
        required_semantics: Vec::new(),
        meta,
        state: state_table(input, &folded, &branch_paths, &reserved),
        entities,
        enums,
        relations,
        seed_facts,
        rules,
        commands,
        prereq_edges: prereq_edge_entries(&doc, &folded),
        sections: section_entries(&doc),
        clock: folded.env.clock.clone(),
        gates: seam_gates(&folded, &table),
        terminal: folded.env.terminal.as_deref().map(|t| seam_cel(t, &table)),
        terminal_persists: folded.env.terminal_persists,
        seasons: folded
            .env
            .seasons
            .iter()
            .map(|(name, decl)| SeasonEntry {
                name: name.clone(),
                live: seam_cel(&decl.live, &table),
            })
            .collect(),
        outside_run: folded
            .occasions
            .iter()
            .filter(|(_, d)| d.outside_run)
            .map(|(name, _)| name.clone())
            .collect(),
        cel_env: ir::CelEnv::default(),
    };
    artifact.cel_env = collect_cel_env(&mut artifact);
    artifact.required_semantics = semantics::collect(&artifact)
        .ids
        .into_iter()
        .map(str::to_string)
        .collect();
    Ok(artifact)
}

/// The [`SourceMap`] tables keyed by construct id rather than `addr`: every
/// `<quest>` (its objectives, and its `<on>` handlers by record `addr`),
/// `<entry>` and bundle `<beat>` of the lowered document.
fn source_side_tables(
    map: &mut SourceMap,
    doc: &Document,
    doc_id: Option<&str>,
    commands: &[Command],
) {
    use source_map::{ObjectiveSource, QuestSource, RewardSource, trimmed};
    let text = |slot: Option<&lute_syntax::ast::CelSlot>| trimmed(slot.map(|s| s.raw.as_str()));
    for quest in &doc.quests {
        let objectives = quest
            .body
            .iter()
            .filter_map(|n| match n {
                Node::Objective(o) => Some((
                    o.id.clone(),
                    ObjectiveSource {
                        span: o.span,
                        done: text(Some(&o.done)),
                        by: text(o.by.as_ref()),
                        until: text(o.until.as_ref()),
                    },
                )),
                _ => None,
            })
            .collect();
        map.quests.insert(
            quest.id.clone(),
            QuestSource {
                span: quest.span,
                start: text(quest.start.as_ref()),
                fail: text(quest.fail.as_ref()),
                objectives,
                handlers: BTreeMap::new(),
            },
        );
    }
    let mut quest: Option<&str> = None;
    for cmd in commands {
        match cmd {
            Command::Quest(q) => quest = Some(&q.id),
            Command::On(on) => {
                let span = map.by_addr.get(&on.position).map(|i| i.span);
                if let (Some(q), Some(span)) = (quest.and_then(|q| map.quests.get_mut(q)), span) {
                    q.handlers.insert(on.position.clone(), span);
                }
            }
            _ => {}
        }
    }
    for entry in &doc.entries {
        map.entries.insert(entry.id.clone(), entry.span);
    }
    let doc_id = doc_id.unwrap_or_default();
    for beat in &doc.beats {
        map.beats
            .insert(lute_check::bundle_beat_key(doc_id, &beat.id), beat.span);
    }

    for quest in &doc.quests {
        for (index, reward) in quest.rewards.iter().enumerate() {
            let owner = format!("quest:{}", quest.id);
            map.rewards.insert(
                format!("{owner}#{}", reward.key_segment(index)),
                RewardSource {
                    owner,
                    declaration_index: index,
                    span: reward.span,
                },
            );
        }
        for objective in quest.body.iter().filter_map(|node| match node {
            Node::Objective(objective) => Some(objective),
            _ => None,
        }) {
            for (index, reward) in objective.rewards.iter().enumerate() {
                let owner = format!("{}.{}", quest.id, objective.id);
                map.rewards.insert(
                    format!("{owner}#{}", reward.key_segment(index)),
                    RewardSource {
                        owner,
                        declaration_index: index,
                        span: reward.span,
                    },
                );
            }
        }
    }
}
