//! dsl 0.21.0 beats and occasions: authored beat attributes, target domains,
//! project collection, selection validation, and diagnostics.

mod collection;
mod diagnostics;
mod helpers;
mod ordering;
mod project;
mod validation;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::ident::is_name;
use lute_manifest::relations::{EntityKindDecl, KindShape};
use lute_manifest::schema::{OccasionDecl, OccasionSelect, OccasionTarget};
use lute_syntax::ast::{AttrValue, CelKind, CelSlot, Document, Entry, Meta, Node, Quest};

use crate::cel_expand::DefTable;
use crate::check::FoldedEnv;
use crate::decide::{DecideCtx, Decided, decide_slot};
use crate::fact_env::{FactEnv, FactScope};
use crate::lore::{is_beat_target, is_entry_target, kind_target};
use lute_ir::{AdvanceSpec, BeatOnce};

use collection::parse_advances_text;
use diagnostics::{
    after_premise, bare_span, describe, interior_base, once_guard, provably_exclusive,
    reads_only_user, shadowed_on_every_target, tie_warnings, top_key_line,
};
use helpers::{TARGET_SHAPE, beat_diag};
use ordering::{Beat, share_groups, well_formed_share};

pub use collection::{
    BEAT_KEYS, BeatMeta, E_BEAT_ATTR, E_BEAT_UNREACHABLE, E_OCCASION_UNKNOWN, ENTRY_ONCE_VALUES,
    ONCE_VALUES, W_BEAT_SHADOWED, advances_from_attr, parse_beat_priority,
};
pub(crate) use collection::{check_entry_beat_attrs, check_entry_occasions, lift_scene_beat};
pub(crate) use diagnostics::{ReadTier, UserTier, read_tiers, top_key_span};
pub use diagnostics::{always_eligible, presence_ladder, shadowers_at};
pub use helpers::{SPENDING_ONCE, coverers};
pub(crate) use helpers::{
    malformed_target, nested_value_span, occasion_malformed, share_malformed, share_with_spent_by,
    share_without_once, spent_by_once_false, top_value_span, top_value_text,
};
pub use ordering::{
    ReportedErrors, W_BEAT_ONCE_RUN_USER, W_BEAT_PRIORITY_TIE, check_project_beats,
};
pub use project::{
    BeatCells, BeatForKind, ProjectBeat, ProjectBeatKind, ResolvedForKind, in_selection_order,
    project_beats,
};
pub use validation::{
    BeatTargetError, KindOutside, OutsideDomain, kind_target_members, occasion_target_members,
    occasion_target_ok,
};
pub(crate) use validation::{
    also_fault, check_beat_target_domains, check_objective_occasions, check_occasion,
    check_occasion_target_scope, occasion_target_scope_message, scene_when_scene_reads,
};
pub(crate) use validation::{beat_unreachable_message, did_you_mean, scene_beat_name};
