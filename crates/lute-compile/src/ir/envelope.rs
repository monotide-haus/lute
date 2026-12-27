//! The artifact envelope: `ExecutionIr` and its section table.

use serde::Serialize;

use lute_ir::{
    CelPair, DocKind, EntityKindEntry, EnumEntry, GateEntry, PrereqEdgeEntry, RelationEntry,
    RuleEntry, SeasonEntry, SeedFactEntry,
};

use super::{ArtifactMeta, CelEnv, Command, StateTable};

/// Envelope (§4.1 + A9): language-version pin + IR schema version + capability
/// snapshot stamp + meta + folded state schema + flat command array. Field
/// DECLARATION ORDER is the serialized order (byte-stability contract).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionIr {
    /// Document kind discriminator (dsl 0.2.0 §2/§3.1) — FIRST field, the
    /// byte-stability contract (IR addendum §1): most fundamental
    /// discriminator, read before anything else to know `meta`'s shape.
    pub kind: DocKind,
    /// Language-version pin (DSL 0.1.0), serialized as `lute`.
    pub lute: String,
    /// IR schema version (A9), independent of `lute`; engines gate parsing on it.
    pub ir_version: String,
    /// Plugin-system §13 capability snapshot stamp (A9): `snapshot.version`,
    /// serialized as `capabilitySnapshot` (dsl 0.37.0 §5.3).
    pub capability_snapshot: String,
    /// Resolved authored rename ledger relevant to this artifact. Empty
    /// ledgers are omitted from the wire shape.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub identity_renames: Vec<lute_manifest::project::IdentityRename>,
    /// Exact engine semantic capabilities required by this lowered artifact.
    /// Compiler-derived, sorted, and duplicate-free; serialized immediately
    /// after the plugin capability snapshot.
    pub required_semantics: Vec<String>,
    pub meta: ArtifactMeta,
    pub state: StateTable,
    /// Merged relational entity kinds (dsl 0.3.0 §3.1), name-sorted
    /// (`RelVocab.kinds` is a `BTreeMap` — deterministic order). Omitted
    /// entirely for a document with no relational declarations (D15 — byte-
    /// identical to 0.2.0 minus the version strings).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<EntityKindEntry>,
    /// Merged relational `enums:` (dsl 0.3.0 §3), name-sorted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub enums: Vec<EnumEntry>,
    /// Merged relation declarations (dsl 0.3.0 §4), name-sorted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<RelationEntry>,
    /// Merged seed `facts:` (dsl 0.3.0 §4), in vocabulary (import-then-
    /// inline) order.
    #[serde(rename = "seedFacts", skip_serializing_if = "Vec::is_empty")]
    pub seed_facts: Vec<SeedFactEntry>,
    /// Merged Datalog `rules:` (dsl 0.3.0 §7.1), in vocabulary order. Emitted
    /// as DATA for the engine's fixpoint — Lute performs NO evaluation (D1).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<RuleEntry>,
    pub commands: Vec<Command>,
    /// Advisory connectivity graph (connectivity spec §2.6, A-hybrid, T13):
    /// this document's OWN raw declared `after` prerequisite formula(s) —
    /// unresolved, unvalidated, single-document-scoped (`compile` has no
    /// project root to resolve `visited`/`completed` targets against or to
    /// assemble a project-wide graph). Never a project-assembled graph,
    /// flattened/validated edge set, or cycle/reachability/envelope data —
    /// those stay entirely in whole-project `check`/`lute scenario`. An engine
    /// reconstructs the whole graph by unioning `prereqEdges` across every
    /// document's artifact, exactly as it already unions `relations`/`rules`.
    /// Name-sorted by `node` (determinism). APPENDED LAST — after `commands`,
    /// the prior last field — so this is a true append-only change; nothing
    /// above moved (byte-stability contract, file header).
    #[serde(rename = "prereqEdges", skip_serializing_if = "Vec::is_empty")]
    pub prereq_edges: Vec<PrereqEdgeEntry>,
    /// Authored document sections (dsl 0.37.0 §5.3): the 1-based document-
    /// position `section` number, its verbatim `## ` heading text, and its
    /// optional stable `{#id}`. Purely descriptive — control flow never
    /// references it; a `position`'s first segment is the join. Emitted only
    /// for sections with a non-empty heading or an id; omitted entirely when
    /// none qualifies.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionEntry>,
    /// dsl 0.24.0 §1: the project's declared clock, verbatim — the `day` /
    /// `slot` paths, the slot order, the occasion raised after an advance,
    /// the week. An engine derives `clock.index` / `clock.weekday` /
    /// `clock.weekdayLabel` from it and spends `once: day|slot` by it.
    /// Omitted without a clock. APPENDED LAST — after `shots`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock: Option<lute_manifest::clock::ClockDecl>,
    /// dsl 0.27.0 §4 (T2-3): every occasion's declared `raisedWhen` gate,
    /// occasion-sorted, after `@def` expansion — the engine raises the
    /// occasion only while its gate holds (`occasion.target` reads the
    /// member it is raised for). Omitted when no occasion declares one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<GateEntry>,
    /// dsl 0.27.0 §4 (T2-4): the project's `terminal:` condition after
    /// `@def` expansion (several declarations joined by `||`) — once it
    /// holds the engine raises no occasion. Omitted without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<CelPair>,
    /// Every `terminal:` declaration says `persists: true`: the ending
    /// outlives runs on purpose — a new run does not reopen the game.
    /// Omitted when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub terminal_persists: bool,
    /// dsl 0.27.0 §5: the project's declared seasons, name-sorted — each
    /// season's `live` condition after `@def` expansion. An engine opens a
    /// season when `live` goes false→true: `season.<name>.*` back to the
    /// declared defaults (the old values to `prev.season.<name>.*`), its
    /// `once: season:<name>` beats and `tier="season:<name>"` quests reset.
    /// Omitted without seasons. After `clock`, `gates`, `terminal`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seasons: Vec<SeasonEntry>,
    /// dsl 0.28.0 (T2-9): the occasions declared `outsideRun: true`,
    /// name-sorted — the engine raises these even after `terminal` holds (a
    /// title screen, a gallery). Omitted when none. After `seasons`.
    pub outside_run: Vec<String>,
    pub cel_env: CelEnv,
}

/// One authored document section (dsl 0.37.0 §5.3): the 1-based document-
/// position section number, its verbatim `## ` heading text (the `{#id}`
/// suffix excluded), and the optional stable section id. Purely descriptive —
/// control flow never references it; a `position`'s first segment is the join.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionEntry {
    pub section: i64,
    pub heading: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}
