//! The resolved result of a document's composition imports.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use lute_core_span::{Diagnostic, Span};
use lute_manifest::relations::{EntityKindDecl, RelationDecl};
use lute_manifest::snapshot::Domain;

use crate::meta::{FactDecl, RuleDecl, StateSchema};
#[cfg(doc)]
use crate::schema_import::merge_domains;

/// An import-reachable schema's `terminal:` ([`crate::gates::TerminalDecl`]
/// as its importers see it).
#[derive(Clone, Debug)]
pub struct ImportedTerminal {
    /// The schema file (canonical).
    pub file: PathBuf,
    /// The condition, raw.
    pub when: String,
    /// Its value's positioned span in [`Self::file`].
    pub span: Span,
    /// Its `persists` (`Yes` at the value's positioned span in [`Self::file`]).
    pub persists: crate::gates::Persists,
}

/// The resolved result of a scene's composition imports (dsl §9.2): the merged
/// imported state schema, the merged imported `defs` (untyped YAML values, like
/// inline defs), the resolution diagnostics, and the state paths the importing
/// scene may inline-refine.
#[derive(Clone, Debug, Default)]
pub struct SchemaImports {
    pub state: StateSchema,
    pub defs: BTreeMap<String, yaml_serde::Value>,
    /// def name -> the file whose declaration won (the resolved `defs` entry's
    /// origin), for a diagnostic about an imported def that is raised in the
    /// IMPORTER — `E-DEF-DECL` when its type cannot be inferred there
    /// (dsl 0.21.0 §7b).
    pub def_origins: BTreeMap<String, PathBuf>,
    /// Project-authored `enums:`/`entities:` domains, PROJECTED from the
    /// depth-resolved [`RelImports::kinds`]/[`RelImports::enums`] (below) via
    /// `kinds_to_domains` plus a closed `Domain` per resolved enum — so the
    /// 0.2.2 attr layer (`Type::Domain` resolution) sees the identical merged
    /// shape it always has. Cross-source collisions and `extends`-base growth
    /// are now resolved per-namespace on [`Self::rel`] (a `uses`-peer
    /// `entities:` dup is `E-KIND-NAME-CLASH`, a peer `relations:`/`enums:`
    /// dup is `E-USES-DUP-RELATION`, a non-superset/mismatched `extends`
    /// re-declaration is `E-EXTENDS-RELATION-SIG` — decisions D2/D5); this
    /// projection carries no dup diagnostics of its own. [`merge_domains`]
    /// unions it with the plugin/core baseline (`CapabilitySnapshot.domains`)
    /// — THAT is the actual merged vocabulary the checker consults for
    /// `Type::Domain` resolution.
    pub domains: BTreeMap<String, Domain>,
    /// Every canonical file reached by this import graph, including files
    /// whose declarations do not contribute a named origin.
    pub files: BTreeSet<PathBuf>,
    pub diags: Vec<Diagnostic>,
    /// State paths whose resolved winner came from an `extends` base (composition
    /// depth >= 1). The importing scene's inline `state:` MAY refine such a path
    /// (override its default; a type change is `E-EXTENDS-STATE-TYPE`), whereas a
    /// path resolved from a `uses` peer (depth 0) stays `E-STATE-REDECLARE` if the
    /// scene redeclares it.
    pub state_overridable: BTreeSet<String>,
    /// The `per:` families of [`Self::state`] whose winner came from an
    /// `extends` base, by family path: each member is overridable as a path
    /// of [`Self::state_overridable`] is (spec 0.49.0 §9.3).
    pub family_overridable: BTreeSet<String>,
    /// Every `<quest id>` reachable via the import graph (dsl 0.2.0 §6.3: a quest
    /// id is unique PROJECT-WIDE — "like a named `run.*` fact ... not an
    /// implementation leak" — not merely per document), keyed by id -> one
    /// declaring file (byte-sorted-first on a same-id collision, for messaging).
    /// A collision BETWEEN two import-reachable docs (neither the document under
    /// check) is reported directly (`resolve_imports`, `E-QUEST-ID-DUP`), since
    /// the importing document's own `<quest>` fold (`check_quest`) only ever
    /// walks ITS OWN `<quest>`s; that fold instead seeds its `seen_quests` set
    /// from these keys, so redeclaring an import-reachable id is
    /// `E-QUEST-ID-DUP` too.
    pub imported_quest_ids: BTreeMap<String, PathBuf>,
    /// Every `<entry id>` reachable via the import graph (dsl 0.19.0 §3: entry
    /// ids are unique across the project) — the lore mirror of
    /// [`Self::imported_quest_ids`]: a collision between two import-reachable
    /// docs is `E-ENTRY-ID-DUP` here, and the importing document's own entry
    /// fold seeds its seen set from these keys.
    pub imported_entry_ids: BTreeMap<String, PathBuf>,
    /// dsl 0.23.0 §7: every `cast:` member declared by an import-reachable
    /// schema, keyed by speaker id (a union — the same id in two schemas
    /// keeps the byte-sorted-first file's entry).
    pub cast: BTreeMap<String, lute_manifest::schema::CastMember>,
    /// dsl 0.24.0 §1: every `clock:` an import-reachable schema declares,
    /// by file (canonical path order), with the positioned span of its
    /// `clock:` key there — where a problem with it is reported. A project
    /// declares at most one.
    pub clock: Vec<(PathBuf, lute_manifest::clock::ClockDecl, Span)>,
    /// dsl 0.27.0 §4: every `terminal:` an import-reachable schema declares,
    /// by file (canonical path order). The game is over when any of them
    /// holds.
    pub terminal: Vec<ImportedTerminal>,
    /// dsl 0.27.0 §5: every `seasons:` an import-reachable schema declares,
    /// by file (canonical path order), with the positioned span of its
    /// `seasons:` key there.
    pub seasons: Vec<(PathBuf, crate::season::Seasons, Span)>,
    /// Where each season of [`Self::seasons`] writes its condition, by file
    /// and season name: the positioned span of its `live:` key (of its name,
    /// in the short form) — where a problem with the condition is reported.
    pub season_lives: BTreeMap<PathBuf, BTreeMap<String, Span>>,
    pub rel: RelImports,
}

impl SchemaImports {
    /// Whether the importing document may refine the imported `path`
    /// ([`Self::state_overridable`], [`Self::family_overridable`]).
    pub fn is_overridable(&self, path: &str) -> bool {
        self.state_overridable.contains(path)
            || self
                .state
                .decls
                .family_of(path)
                .is_some_and(|(family, _)| self.family_overridable.contains(family))
    }
}

/// Relational vocabulary gathered across the uses/extends DAG (spec §4.1),
/// resolved with the SAME depth-aware machinery as `state`/`defs` above:
/// `kinds`/`relations`/`enums` are keyed by name from the MIN-depth
/// (shallowest) declaring file; a same-depth peer dup is `E-KIND-NAME-CLASH`
/// (kinds) or `E-USES-DUP-RELATION` (relations, `enums:`); a deeper
/// (`extends`-base) re-declaration that isn't a legal refinement is
/// `E-EXTENDS-RELATION-SIG` (decision D5). `facts`/`rules` always UNION,
/// never dup-checked (spec §4.1).
#[derive(Clone, Debug, Default)]
pub struct RelImports {
    pub kinds: BTreeMap<String, EntityKindDecl>,
    /// The names of [`Self::kinds`] in declaration order: file by file
    /// (shallowest import first, then path), each file's `entities:` top to
    /// bottom — the order a union kind lists its sub-kinds' members in.
    pub kind_order: Vec<String>,
    pub relations: BTreeMap<String, RelationDecl>,
    /// Project `enums:` per name (kept distinct from `domains` so relation-arg
    /// resolution can distinguish enum vs kind vs plugin domain).
    pub enums: BTreeMap<String, Vec<String>>,
    /// 0.41.0 §4.2: each resolved enum's long-form `labels:`, from the
    /// winning declaration (omitted when it declares none).
    pub enum_labels: BTreeMap<String, BTreeMap<String, String>>,
    /// Seed facts, deterministic order: (depth, file, list index).
    pub facts: Vec<FactDecl>,
    /// Rules, same deterministic order. ALWAYS union (spec §4.1).
    pub rules: Vec<RuleDecl>,
    /// dsl 0.24.0 §3: entity-indexed state families (`run.approval` →
    /// `companion`) across every reachable schema — a union.
    pub indexed_state: BTreeMap<String, String>,
    /// dsl 0.24 T3-6: each imported relation / kind / def / rule / fact's
    /// declaring file and span there (the winning file for a resolved name).
    pub origins: crate::rel_schema::DeclOrigins,
    /// dsl 0.24 T3-6: heads of imported `rules:` entries that failed to parse.
    pub unparsed_heads: BTreeSet<String>,
}
