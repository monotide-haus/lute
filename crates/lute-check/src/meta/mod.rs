use std::collections::{BTreeMap, BTreeSet};

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::schema::DefParam;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::{Literal, Type, lit_str, type_accepts, type_str};
use lute_syntax::ast::Meta;

use crate::cel_paths::E_PATH_IDENT;
use lute_manifest::semantics::cel_paths::is_reserved_quest_path;

mod datalog;
mod decl_table;
mod diagnostic_helpers;
mod diagnostics;
mod frontmatter;
mod frontmatter_state;
mod kind;
mod state;
#[cfg(test)]
mod tests;
mod types;

// Shared helpers the sibling submodules reach through `use super::*`.
use diagnostic_helpers::{err_at, scalar_span};
use diagnostics::{
    PerFamilySpec, StateDeclRaw, map_prefix, meta_line, per_family, per_fault, per_members,
    sanitize_dup_block_keys, scalar_default, scan_block_dup_names, sorted_members,
    state_decl_message, unknown_state_row_keys, yaml_parse_error,
};
use kind::{COMPONENT_ONLY_KEYS, REQUIRED_KEYS, UNIVERSAL_KEYS, kind_keys, unknown_key_hint};
use state::{get_i64, get_params, get_ref_list, get_str, get_sub_map};

pub use decl_table::{Entries as DeclEntries, Precedence, StateDecls, StateFamily};
pub use diagnostics::{
    PendingPer, ident_from_name, infer_meta_kind_from_shape, meta_key_span, meta_path_span,
};
pub use frontmatter::{
    frontmatter_parses, parse_meta, parse_meta_kind, parse_meta_kind_with_defaults,
};
pub use kind::{
    DocKind, E_KIND_MISSING, E_STATE_COLLECTION, E_UNKNOWN_KIND, MetaKind, SCENE_KEYS,
    apply_quest_tier_default, authored_doc_kind, canonical_episode_id, canonical_episode_key,
    canonical_scene_key, default_key_legal_on, resolve_doc_kind, resolve_doc_kind_with_defaults,
};
pub use types::{FactDecl, Namespace, RuleDecl, StateDecl, StateSchema, TypedMeta};

pub(crate) use diagnostic_helpers::yaml_key;
pub(crate) use diagnostics::{expand_per_pending, raw_yaml_first_line, yaml_shape};
pub(crate) use frontmatter::check_frontmatter_refs;
pub(crate) use state::{engine_namespace, namespace_of};
pub(crate) use types::{FrontmatterPath, FrontmatterRef, FrontmatterStep};
