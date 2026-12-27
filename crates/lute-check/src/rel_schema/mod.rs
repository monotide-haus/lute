//! Merged relational vocabulary (`RelVocab`) + schema validation (dsl 0.3.0
//! §3/§4). Builds the ONE per-document merged vocabulary — schema imports
//! (`SchemaImports.rel`, Task 6) unioned with this document's own inline
//! `entities:`/`relations:`/`enums:`/`facts:`/`rules:` (Task 5) — validates
//! every declaration, checks every seed `facts:` entry, and exposes
//! [`check_atom`]: the ONE atom/pattern closure checker shared by seeds
//! (here), rule atoms (Task 8), `::assert`/`::retract` writes (Task 10), and
//! CEL fact queries (Task 11). Every rule atoms/writes/queries diagnostic
//! that reduces to "is this a legal use of a declared relation" MUST go
//! through [`check_atom`] rather than re-implementing the closure.
//!
//! D1 applies throughout: every check here is a syntactic/graph property of
//! the DECLARED schema — no evaluation, no fixpoint.

mod atom;
mod build;
mod codes;
mod decls;
mod kinds;
mod origins;
mod spans;

use std::collections::{BTreeMap, BTreeSet};

use lute_manifest::relations::{EntityKindDecl, RelationDecl};

use crate::meta::{FactDecl, RuleDecl};

pub use atom::{check_atom, member_hint};
pub use build::build_rel_vocab;
pub use codes::{
    E_DERIVE_TIER, E_DOMAIN_NAME_CLASH, E_ENTITY_KIND_CLASH, E_ENTITY_KIND_SHAPE,
    E_EXTENDS_RELATION_SIG, E_FACT_DOMAIN, E_FACT_KEY_CONFLICT, E_KIND_NAME_CLASH,
    E_RELATION_ARITY, E_RELATION_DECL, E_RELATION_DOMAIN, E_RELATION_DUP, E_RELATION_EMPTY,
    E_RELATION_RESERVED_WRITE, E_RELATION_UNKNOWN, E_RETRACT_WILDCARD_ASSERT, E_RULE_EXCLUSIVE,
    W_RELATION_TIER_IMPLICIT,
};
pub(crate) use codes::{diag, domain_clash_message};
pub use decls::{check_changed_on, check_member_dups, validate_rel_decls};
pub use kinds::KindAdd;
pub(crate) use kinds::{apply_kind_adds, kind_home};
pub use origins::{
    DeclOrigin, DeclOrigins, PluginOrigins, at_manifest_origin, at_origin, at_plugin_origin,
    effect_origin_key, kind_key_origin, member_origin_key,
};
pub(crate) use origins::{origin_display, positioned_by};
pub(crate) use spans::{add_member_spans, cast_entry_span, kind_key_span, meta_position};
pub use spans::{
    cast_entry_offset, kind_list_spans, map_entry_offset, state_key_span, state_key_span_count,
};

/// The document's merged, validated relational vocabulary (spec §3/§4):
/// schema imports (`SchemaImports.rel`) unioned with this document's own
/// inline decls, via [`build_rel_vocab`].
#[derive(Clone, Debug, Default)]
pub struct RelVocab {
    pub kinds: BTreeMap<String, EntityKindDecl>,
    pub enums: BTreeMap<String, Vec<String>>,
    /// 0.41.0 §4.2: the long-form `labels:` (member → display text) of each
    /// [`Self::enums`] entry that declares any, from the same declaration
    /// the members come from — what the compiler carries as `enumEntry.labels`.
    pub enum_labels: BTreeMap<String, BTreeMap<String, String>>,
    pub relations: BTreeMap<String, RelationDecl>,
    pub facts: Vec<FactDecl>,
    pub rules: Vec<RuleDecl>,
    /// `derive:true` relations whose rule closure contains a CEL guard in ANY
    /// feeding stratum (spec §6) — filled by `datalog_check` (Task 9); empty
    /// until then.
    pub guard_tainted: BTreeSet<String>,
    /// dsl 0.24.0 §3: entity-indexed state families (`run.approval` → its
    /// `per:` kind `companion`), imports ∪ this document. A rule `cel()`
    /// guard reads `run.approval[P]` for a rule variable `P` only through
    /// one of these ([`crate::rule_index`]).
    pub indexed_state: BTreeMap<String, String>,
    /// dsl 0.24 T3-6: where each IMPORTED declaration lives (a name declared
    /// or redeclared inline by this document is absent), so a diagnostic
    /// about it is reported once, at the schema's own line
    /// ([`at_origin`]), instead of at `1:1` of every importer.
    pub origins: DeclOrigins,
    /// dsl 0.24 T3-6: relations heading a `rules:` entry that failed to
    /// parse (`E-DATALOG-PARSE`/`-FUNCTION`). Their derivation is unknown, so
    /// they draw no `W-DERIVE-NO-RULES` and are unbounded in the fact
    /// envelope (no emptiness verdict cascades from the parse error).
    pub unparsed_heads: BTreeSet<String>,
    /// dsl 0.27.0 §4: the plugin directives declaring fact effects
    /// (`effects.asserts` / `retracts`), by tag — what resolves a call such
    /// as `::give{item="brassKey"}` to the facts it writes
    /// ([`crate::directive_facts`]). Folded from the snapshot in `fold_env`.
    pub effect_directives: BTreeMap<String, lute_manifest::schema::DirectiveDecl>,
    /// dsl 0.27.0 §4: where each of those directives' fact effects is
    /// written in its plugin file ([`PluginOrigins::effect_facts`]) — a
    /// fault a call does not bind is reported there, once. Folded from the
    /// imports in `fold_env`.
    pub effect_origins: BTreeMap<String, DeclOrigin>,
}

impl RelVocab {
    /// Effective tier of a base relation (default `run`, spec §4). `None` for
    /// `derive:true` (a derived relation has no write tier). The output
    /// lifetime ties to `rel`, not `self` — a caller may hold this past a
    /// `RelVocab` borrow as long as it holds the `RelationDecl` borrow.
    pub fn tier_of<'a>(&self, rel: &'a RelationDecl) -> Option<&'a str> {
        if rel.derive {
            None
        } else {
            Some(rel.tier.as_deref().unwrap_or("run"))
        }
    }

    /// dsl 0.25.0 §1: relations `a` and `b` can never hold together on the
    /// same arguments (`excludes:`, closed symmetrically).
    pub fn excludes(&self, a: &str, b: &str) -> bool {
        lute_manifest::relations::relations_exclude(&self.relations, a, b)
    }
}
