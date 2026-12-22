pub mod project_doc;

pub mod accept;
pub mod admission;
pub mod beats;
pub mod builtin_lowering;
pub mod bundles;
pub mod cast;
pub mod cel_expand;
pub mod cel_message;
pub mod cel_paths;
pub mod cel_resolve;
pub(crate) mod cel_types;
pub mod chapters;
pub mod check;
pub mod clock;
pub mod clock_positions;
pub mod component_effects;
pub mod component_import;
pub mod connectivity;
pub mod content_line;
pub mod ctx;
pub mod datalog_check;
pub mod decide;
pub mod def_decl;
pub mod def_inline;
pub mod defassign;
pub(crate) mod defaults_note;
pub mod depends;
pub mod deps;
pub mod diagnostics_config;
pub mod directive_facts;
pub mod directives;
pub mod display_names;
pub mod envelope;
pub mod evidence;
pub mod fact_check;
pub mod fact_edges;
pub mod fact_env;
pub mod fact_must;
pub mod fact_write;
pub mod fix;
pub mod gates;
pub mod inject;
pub(crate) mod label_grammar;
pub mod logic_attrs;
pub mod loop_walk;
pub mod lore;
pub mod match_check;
pub mod meta;
pub mod next_labels;
pub mod occasion_bind;
pub mod on;
pub mod permissions;
pub mod prereq;
pub mod producible;
pub mod project_check;
pub mod raises;
pub mod reachability;
pub mod rel_schema;
pub mod renames;
pub(crate) mod reserved_names;
pub mod reward_effects;
pub mod rule_index;
pub mod schema_import;
pub mod screen;
pub mod season;
pub mod set_op;
pub mod set_type;
pub(crate) mod solution;
pub mod spent_by;
pub mod state_decls;
pub mod state_origins;
pub mod tag;
pub mod target_writes;
pub mod templates;
pub mod temporal;
pub mod time;
pub mod timeline;
pub mod usage;
pub mod vocab;
pub mod when_test_literal;

/// The canonical Lute language-version string (dsl 0.6.1 §3, Appendix B).
/// `lute-compile` stamps it into the artifact envelope's `lute` field (and
/// re-exports it as `LUTE_LANG_VERSION`); `check()` compares it against a
/// document's frontmatter `luteVersion` stamp for the `W-LUTE-VERSION-STALE`
/// freshness signal (spec §3). Defined HERE, not in `lute-compile`, so the
/// checker can read it WITHOUT depending on the compiler — the crate
/// dependency runs the other way (`lute-compile` → `lute-check`).
pub const LUTE_LANG_VERSION: &str = "0.53.2";

/// The parse-time desugar every surface applies to a document it parsed
/// from `input.text`, before reading it: the manifest's `questTier`
/// default, its `chapters:`'s derived scene keys (dsl 0.28.0 §4), and every
/// `<beat use="…">` template use (dsl 0.27.0 §6). Idempotent; returns the
/// template diagnostics of the first expansion (`check` reports them).
pub fn desugar_document(
    doc: &mut lute_syntax::ast::Document,
    input: &CheckInput,
) -> Vec<lute_core_span::Diagnostic> {
    meta::apply_quest_tier_default(doc, input.defaults());
    chapters::apply_chapters(doc, input.defaults(), &input.snapshot().occasions);
    if !doc
        .beats
        .iter()
        .any(|b| b.template.as_ref().is_some_and(|t| !t.expanded))
    {
        return Vec::new();
    }
    // The def names `@name` resolves against in this document: plugin,
    // imported and inline `defs:`. `desugar_document` runs before the
    // checker has a TypedMeta, so this is the one intentional entrance parse.
    let inline = yaml_serde::from_str::<yaml_serde::Value>(&doc.meta.raw_yaml).ok();
    let mut host_defs: std::collections::BTreeSet<String> =
        input.snapshot().defs.keys().cloned().collect();
    host_defs.extend(input.imports().defs.keys().cloned());
    if let Some(defs) = inline.as_ref().and_then(|v| v.get("defs")?.as_mapping()) {
        host_defs.extend(defs.keys().filter_map(|k| k.as_str().map(str::to_string)));
    }
    // What the host's cast and kinds say about each argument (a header key
    // reading a refused one is not derived). A document that declares its
    // own kinds or enums leaves membership to the checks.
    let mut host = templates::HostArgs::default();
    for c in cast::declared_cast(input.snapshot(), input.imports(), &[]).into_values() {
        host.cast.insert(c.id.clone(), c.name.unwrap_or(c.id));
    }
    if let Some(cast) = inline.as_ref().and_then(|v| v.get("cast")?.as_mapping()) {
        for (id, v) in cast {
            let Some(id) = id.as_str() else { continue };
            let name = v.get("name").and_then(|n| n.as_str()).unwrap_or(id);
            host.cast.insert(id.to_string(), name.to_string());
        }
    }
    let own_vocab = inline
        .as_ref()
        .is_some_and(|v| v.get("entities").is_some() || v.get("enums").is_some());
    if !own_vocab {
        host.domains = Some(std::sync::Arc::clone(&input.vocab.fold.template_domains));
    }
    // A component only the manifest's `defaults.components` imports, when
    // this document's own `components:` replaced that list: the use names it.
    let replaced = defaults_note::replaced(inline.as_ref(), input, "components");
    let at = doc.meta.span;
    let defaults_set = std::cell::OnceCell::new();
    let replaced_hint = |name: &str| {
        let paths = replaced.as_ref()?;
        let set = defaults_set.get_or_init(|| {
            component_import::resolve_components(std::path::Path::new("."), paths, at)
        });
        Some(defaults_note::component_hint(&set.table.get(name)?.src))
    };
    templates::expand_beat_templates(
        doc,
        &input.components,
        &input.snapshot().occasions,
        &host_defs,
        &host,
        &replaced_hint,
    )
}

pub use accept::{
    check_accept_directive, check_project_accepts, check_project_never_accepted, E_ACCEPT_TARGET,
    W_QUEST_NEVER_ACCEPTED,
};
pub use admission::{check_admission, node_kind, NodeKind};
pub use beats::{
    advances_from_attr, check_project_beats, occasion_target_ok, parse_beat_priority,
    project_beats, BeatMeta, BeatTargetError, ProjectBeat, ProjectBeatKind, BEAT_KEYS, E_BEAT_ATTR,
    E_BEAT_UNREACHABLE, E_OCCASION_UNKNOWN, W_BEAT_ONCE_RUN_USER, W_BEAT_PRIORITY_TIE,
    W_BEAT_SHADOWED,
};
pub use bundles::{
    bundle_beat_also, bundle_beat_key, bundle_beat_once, bundle_beat_priority, check_bundle_beats,
    BUNDLE_BEAT_ATTRS,
};
pub use cast::{check_speakers, decide_guard_implication, declared_cast, E_CAST_UNKNOWN};
pub use cel_expand::{expand_cel, DefTable, ExpandError};
pub use cel_message::{translate_cel_parse, Translation};
pub use cel_paths::{is_entry_ever_read, E_PATH_IDENT};
pub use cel_resolve::{
    check_cel_slot, check_rule_guards, visited_call_target, visited_targets, E_CEL_PROFILE,
    E_DATALOG_GUARD_FACT, E_MATCH_RELATION_SUBJECT, E_VALIDAT_DERIVED, VISITED_FN,
};
pub use check::{
    check, check_host_condition, check_parsed, diagnostic_order, fold_env, fold_env_full_merge,
    order_diagnostics, params_from_yaml, CheckInput, CheckResult, DomainUse, FoldedEnv,
    HostCondition, Resolved, E_MONO_NO_POV, E_MONO_POV, E_SECTION_DUP, INHERITED_LUTE_VERSION,
    W_LUTE_VERSION_STALE,
};
pub use component_effects::{display_args, splice_component_effects};
pub use component_import::{resolve_components, ComponentDef, ComponentSet};
pub use ctx::{Ctx, Mode};
pub use datalog_check::{
    check_rules, check_stratification, E_DATALOG_UNSAFE, E_DATALOG_UNSTRATIFIED,
    E_DERIVE_UNDECLARED, W_DERIVE_NO_RULES,
};
pub use decide::{apply_op, decide, decide_slot, DecideCtx, Decided, DollarBinding};
pub use def_decl::E_DEF_DECL;
pub use def_inline::{
    attr_def_dynamic_diag, choice_attr_owned_elsewhere, decided_literal, fold_attr_ref,
    inline_interp_ref, interp_def_diag, InterpRefError, E_ATTR_DEF_DYNAMIC, E_INTERP_DEF,
};
pub use defassign::{check_definite_assignment, check_quest_guard_defassign};
pub use directives::E_AT_CONTEXT;
pub use fact_check::{check_fact_guards, E_ENTRY_UNREACHABLE, W_FACT_GUARANTEED};
pub use fact_env::{FactEnv, FactScope, GroundFact, MaySet, MustMap, QueryPattern, RootVocab};
pub use fact_must::{compute_must, stable_seeds, unproduced_relations, FactMust};
pub use fact_write::{check_assert, check_retract, E_DERIVED_WRITE, E_FACT_TIER_WRITE};
pub use fix::{fix_document, FixKept, FixResult, FixRule, KeptReason, RuleCounts};
pub use inject::{
    classify_node, is_declared_exit, lower_node, lower_node_with_snapshot, record_stage_labels,
    resolve_record_fields, take_stage_labels, Departure, InjectKind, InjectedCommand, Provenance,
    ResolvedRecordField, ResolvedRecordFields, SpriteState, StageFlow, StageKind, StageLabel,
    StageState,
};
pub use loop_walk::{loop_walk_stats, reset_loop_walk_stats, LoopWalkStats, WalkKind};
pub use lore::{
    check_entries, document_series, entry_read_decl, entry_read_path, is_beat_target,
    is_entry_target, kind_target, parse_entry_order, resolve_entry_series, EntryRecord,
    EntrySeries, E_ENTRY_ATTR, E_ENTRY_ID_DUP, E_ENTRY_SERIES_ORDER, W_ENTRY_REF_UNKNOWN,
};
pub use match_check::{
    check_branch, check_hub, check_line_codes, check_match, check_quest, check_quest_rewards,
    is_exhaustive, is_pattern_literals, BranchRecord, DomainInfo, HubRecord, QuestRecord,
    SubjectScope, E_REWARD_ATTR, E_REWARD_DUP, E_REWARD_KIND, E_WHEN_RANGE,
};
pub use meta::{
    ident_from_name, parse_meta, parse_meta_kind, resolve_doc_kind, DocKind, MetaKind, Namespace,
    StateDecl, StateSchema, TypedMeta, E_KIND_MISSING, E_STATE_COLLECTION, E_UNKNOWN_KIND,
};
pub use project_doc::{ProjectDoc, ProjectDocs, EMPTY_SNAPSHOT};

pub use clock_positions::{
    check_project_advance_cascades, check_project_objective_clock_windows,
    project_objective_slot_results, ObjectiveSlotResult, E_ADVANCE_CASCADE, W_OBJECTIVE_STRANDED,
    W_SLOT_CONTENTION,
};
pub use on::{check_on_event, E_ON_NO_EVENT, E_UNKNOWN_EVENT};
pub use permissions::{
    check_permissions, E_PERMISSION_BRIDGE, E_PERMISSION_DIRECTIVE, E_PERMISSION_FACT,
    E_PERMISSION_QUEST, E_PERMISSION_REWARD, E_PERMISSION_STATE,
};
pub use prereq::{parse_prereq, E_CONN_PROFILE};
pub use project_check::{
    check_project_branch_ids, check_project_domain_reads, check_project_entry_ids,
    check_project_entry_refs, check_project_quest_handlers, check_project_quest_ids,
    check_project_quest_refs, check_project_quest_tree, check_project_subquest_unsatisfiable,
    colliding_entry_occurrences, colliding_occurrences, component_unverified_diag,
    domain_reading_set, project_check_skipped, ComponentScope, E_QUEST_MULTI_PARENT,
    E_QUEST_REF_UNKNOWN, E_QUEST_TIER_MIX, E_QUEST_TREE_CYCLE, W_BRANCH_ID_SHARED,
    W_COMPONENT_UNVERIFIED, W_DOMAIN_UNREAD, W_PROJECT_CHECK_SKIPPED, W_QUEST_HANDLER_DEAD,
    W_QUEST_REF_UNKNOWN, W_QUEST_TIER_IMPLICIT,
};
pub use rel_schema::{build_rel_vocab, check_atom, validate_rel_decls, RelVocab};
pub use rule_index::evaluable_rules;
pub use schema_import::{
    resolve_imports, ComponentKey, ImportCache, ImportCounts, ImportKey, ImportNode, Memo,
    RelImports, SchemaImports, VocabKey,
};
pub use screen::{
    resolve_screen, DataPath, FormatPart, ScreenAction, ScreenArm, ScreenCall, ScreenCheck,
    ScreenComponent, ScreenNode, ScreenTree, ScreenValue, E_ACTION_SHAPE, E_SCREEN_CHILD,
    E_SCREEN_CONTENT, E_SCREEN_ID_DUP, E_SCREEN_ROOT, E_UNKNOWN_COMPONENT,
};
pub use set_op::{check_set, WriteOwner, E_ENGINE_OWNED_WRITE};
pub use tag::{
    codes_locked, retag_document, tag_document, text_directive_calls, LineRenumber, RetagOutcome,
    TagOutcome,
};
pub use temporal::{check_temporal, E_TEMPORAL_ARG};
pub use time::{fmt_seconds, ms_to_seconds, parse_time_ms, TimeParse, TIME_MAX_FRACTIONAL_DIGITS};
pub use timeline::{
    resolve_timeline, time_resolution_diag, ResolvedRow, ResolvedTimeline, E_CLIP_TIMING,
    E_TIMELINE_DURATION, E_TIME_RESOLUTION,
};
pub use usage::{
    check_project_usage, document_read_view, number_row_values, schema_sources, yaml_read_view,
    UsageDoc, W_DEF_UNUSED, W_RELATION_UNREAD,
};
pub use vocab::{InputSources, ProjectBase, ProjectVocab, StateSummary, StateUnion, StateView};
pub use when_test_literal::{check_when_test_literals, test_as_is_pattern, W_WHEN_TEST_LITERAL};
