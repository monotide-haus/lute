//! `lute-compile` — lowers a checked `.lute` document to the typed JSON
//! command-record artifact (design spec
//! `docs/superpowers/specs/2026-07-04-lute-compile-json-ir-design.md`).
//!
//! Pipeline (§5): check gate (D6) -> normalize (D8) -> expand (D4) ->
//! flatten + CFG-aware stage resolution incl. inline timelines (D9) ->
//! addressing + identity -> deterministic serialization.
//!
//! `normalize::normalize_document` and `expand::expand_document` are `pub`
//! (dsl 0.4 §4.4, D14): `lute-trace`'s scene walk (Task 19) calls both in
//! this SAME order so it walks the tree exactly as compile expansion binds
//! it — component binding, the `when=`/`persist=` desugars, and the §6.4
//! folds — with zero duplicated logic. Purely a visibility grant; neither
//! function's behavior changed for THIS crate's own [`compile`] pipeline.

pub mod a2ui;
pub mod address;
pub mod cfg;
pub mod expand;
pub mod expr;
pub mod index;
pub mod ir;
pub mod locale;
pub mod lower;
pub mod normalize;
pub mod schedule;
pub mod semantics;
pub mod source_map;
pub mod stage;
pub mod streaming;

pub use ir::*;
pub use semantics::*;
pub use source_map::SourceMap;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use lute_cel::CelArena;
use lute_check::meta::{canonical_episode_id, canonical_scene_key};
use lute_check::{check, fold_env, CheckInput, CheckResult, DefTable, FoldedEnv, StageState};
use lute_core_span::{Diagnostic, Severity};
use lute_ir::{
    AtomEntry, BodyEntry, CelPair, EntityKindEntry, EnumEntry, ForKind, GateEntry, PrereqEdge,
    PrereqEdgeEntry, RelationEntry, RuleEntry, SeasonEntry, SeedFactEntry, TargetKind, TermEntry,
};
use lute_manifest::project::IdentityTemplates;
use lute_manifest::relations::KindShape;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::{type_accepts, Literal, Type};
use lute_syntax::ast::{Arm, Document, Node};
/// Attach the expanded project identity ledger to one artifact and refresh its
/// derived semantic capability list. Every artifact-producing path uses this
/// same operation so the ledger cannot drift from `required_semantics`.
pub fn stamp_identity_renames(
    artifact: &mut ExecutionIr,
    renames: &[lute_manifest::project::IdentityRename],
) {
    artifact.identity_renames = renames.to_vec();
    artifact.required_semantics = semantics::collect(artifact)
        .ids
        .into_iter()
        .map(str::to_string)
        .collect();
}

/// Language-version pin stamped into the artifact envelope's `lute` field (DSL
/// 0.7.0). Distinct from [`LUTE_IR_VERSION`], the IR schema version.
/// Re-exported from `lute-check` (its canonical [`lute_check::LUTE_LANG_VERSION`]),
/// which owns the string so the checker can read it for `W-LUTE-VERSION-STALE`
/// without a dependency on this crate (the dependency runs the other way).
pub use lute_check::LUTE_LANG_VERSION;

/// IR schema version stamped into the envelope's `irVersion` field (spec §4.1,
/// A9). Tracked as its own axis from [`LUTE_LANG_VERSION`] — the two are
/// separate pins (T13) — but per `docs/versioning.md` a release RE-ALIGNS every
/// visible number to that release's number, so 0.10.0 stamps 0.10.0 here.
///
/// IR 0.10.0 is a REAL shape change, not a restamp: `Provenance.reason` is
/// renamed to `Provenance.explanation` (#36, Appendix B), and
/// `schemas/lute-ir-0.10.schema.json` is the published contract. Because
/// engines gate by major.minor and MUST refuse a newer one
/// (`docs/runtime/execution-model.md`), a 0.9 engine will refuse a 0.10.0
/// artifact until it widens its gate — and the provenance rename is the only
/// other edit it needs. `schemas/lute-ir-0.9.schema.json` is kept for engines
/// still on 0.9.
///
/// IR 0.10.2 is ALSO a real shape change, additive only:
/// [`SceneMeta`]/[`QuestMeta`] gain `plugin` — a checker-validated,
/// plugin-owned frontmatter key → JSON value map, skipped when empty
/// (plugin-system `0.0.4` §2). Because `0.10.2` shares major.minor `0.10`
/// with `0.10.0`/`0.10.1`, no engine's version gate widens — an engine that
/// already accepts a `0.10.x` artifact accepts this one unchanged, and
/// `schemas/lute-ir-0.10.schema.json` keeps its name (`plugin` is added as a
/// property of `sceneMeta`/`questMeta`, not a new schema file). `0.10.1` was
/// shape-identical to `0.10.0`; `0.10.2` is the first widening since.
///
/// IR `0.11.0` is a PURE RESTAMP of `0.10.2` — no field added, renamed,
/// moved, or retyped. The `0.11.0` toolchain release is language/IR-inert
/// (`lute play` + the schedule layer, coverage, and runner fixes only), so
/// neither axis earned a content change; `docs/versioning.md`'s alignment
/// rule moves the number anyway. Unlike `0.10.1`/`0.10.2`, which shared
/// major.minor `0.10` and left every engine gate untouched, this release
/// crosses the gated major.minor line (`0.10` -> `0.11`), so
/// `schemas/lute-ir-0.10.schema.json` is renamed to
/// `schemas/lute-ir-0.12.schema.json` (the `0.7.0` precedent for a
/// major.minor move) and an engine implementing IR `0.10` MUST widen its
/// gate before it accepts a `0.11.0` artifact — reading no new field,
/// because there is none.
///
/// IR `0.11.1` is ADDITIVE-ONLY over `0.11.0`: the choice record gains two
/// optional fields, `prompt` and `timeoutSec` (`<branch prompt=… timeout=…>`,
/// language 0.11.1), both omitted entirely when unauthored so prompt-less
/// artifacts stay byte-stable. The gated major.minor does not move, so
/// `schemas/lute-ir-0.12.schema.json` keeps its name and engines already on
/// IR `0.11` parse `0.11.1` artifacts unchanged.
///
/// IR `0.13.0` is a PURE RESTAMP of `0.12.0` — no field added, renamed,
/// moved, or retyped. The `0.13.0` toolchain release earns it (lint system:
/// `lute lint`, `lute.lint.yaml`, plugin lints export; and `lute tag --force`
/// — a clean renumber for drafts guarded by the new `codesLocked` publish
/// gate) alongside a language change (the universal frontmatter key
/// `codesLocked`, a document-level publish latch checked and echoed but
/// never consumed by the IR). `docs/versioning.md`'s alignment rule moves
/// the IR number anyway; because the release crosses the gated major.minor
/// line (`0.12` -> `0.13`), `schemas/lute-ir-0.12.schema.json` is renamed to
/// `schemas/lute-ir-0.13.schema.json` (the `0.7.0` precedent for a
/// major.minor move) and an engine implementing IR `0.12` MUST widen its
/// gate before it accepts a `0.13.0` artifact — reading no new field,
/// because there is none.
///
/// IR `0.14.0` is ADDITIVE-ONLY over `0.13.0`: [`ir::ObjectiveEntry`] gains
/// one optional field, `quest` — the referenced child quest id of a subquest
/// objective (`<objective quest=…>`, language 0.14.0, subquest design
/// 2026-08-31 §3) — omitted entirely when unauthored so artifacts from
/// documents without the feature stay byte-stable. Since `0.13.0` the runtime
/// contract gates on MAJOR only (minor/patch are compatible-by-default,
/// fields append-only within a major line), so no engine gate widens; a
/// `0.13` engine parses a `0.14.0` artifact unchanged and simply does not
/// ask for the new key. `schemas/lute-ir-0.13.schema.json` is renamed to
/// `schemas/lute-ir-0.14.schema.json` per the per-release rename rule (the
/// file tracks the published release line for strict validators), and its
/// content gains the `quest` property on the objective entry.
///
/// IR `0.15.0` reshapes [`ir::SceneMeta`] (dsl 0.15.0 §2/§3, authored scene
/// identity): the always-present `id` field is added as the FIRST envelope
/// meta field — the resolved canonical scene key
/// ([`lute_check::meta::canonical_scene_key`]: authored `id:` verbatim, else
/// the derived `{character}.{episodeId}` join) — the four legacy identity
/// keys (`character`/`season`/`episode`/`episodeId`) demote to optional
/// (`skip_serializing_if = "Option::is_none"`), and BOTH `SceneMeta` and
/// `QuestMeta` gain the descriptive `extra` block (a JSON-ready open mapping
/// key-sorted via `BTreeMap`, `skip_serializing_if = "BTreeMap::is_empty"`
/// so a document without the block stays byte-identical to 0.14.0). The
/// derived-key path still emits all four legacy fields with `episodeId`
/// resolved exactly as 0.14.0 did (dsl 0.15.0 §7 compatibility): a
/// pre-0.15 document's 0.15 artifact differs from its 0.14 artifact ONLY
/// by the new `id` line and the version strings. `schemas/lute-ir-0.14.schema.json`
/// is renamed to `schemas/lute-ir-0.15.schema.json` per the per-release
/// rename rule (the file tracks the published release line for strict
/// validators); its content gains the `sceneMeta.id` requirement, demotes
/// the four legacy identity keys to optional, and adds the `extra` property
/// on both `sceneMeta` and `questMeta`. No engine gate widens: the runtime
/// contract has gated on IR MAJOR only since `0.13.0`, so a `0.14` engine
/// parses a `0.15.0` artifact unchanged and simply does not ask for the
/// added key.
///
/// IR `0.15.1` is a PURE RESTAMP of `0.15.0` — no field added, renamed,
/// moved, or retyped. The release is toolchain-only: the npm distribution
/// now ships `lute-lsp` alongside `lute` (a second launcher `bin` entry
/// and both binaries carried in every per-platform core package), so
/// downstream editors can spawn the LSP through the same `@lute-lang/lute`
/// install the CLI already uses. Neither the language nor the IR earns the
/// move; `docs/versioning.md`'s alignment rule moves both numbers anyway.
/// The gated MAJOR does not move, so no engine gate widens and
/// `schemas/lute-ir-0.15.schema.json` keeps its name and `$id` (the file's
/// `0.15.x` title already covers `0.15.1`; the schema is byte-identical to
/// `0.15.0`).
///
/// IR `0.16.0` is ADDITIVE-ONLY over `0.15.1`: [`ir::QuestCmd`] and
/// [`ir::ObjectiveEntry`] each gain an optional `rewards` array of the new
/// [`ir::RewardEntry`] declaration record (dsl 0.16.0 §2/§3, declarative
/// rewards). Both arrays are `skip_serializing_if = "Vec::is_empty"`, so a
/// rewardless artifact stays byte-identical to `0.15.1` output. `RewardEntry`
/// serializes `kind`, optional `target`, exactly one of `amount` XOR
/// (`amountMin` + `amountMax`) after amount defaulting (spec Global
/// Constraints: unauthored → `amount: 1`), an optional `when` CEL pair, and
/// `on: "failed"` only on a quest-level entry (spec §2). Range amounts are
/// carried verbatim on the wire (spec D-C: never pre-rolled) — the reference
/// runner and `lute trace` emit deterministic `grant` transcript events at
/// each fresh transition (spec §3 D-D), passing `amountMin`/`amountMax`
/// through unchanged. `schemas/lute-ir-0.15.schema.json` is renamed to
/// `schemas/lute-ir-0.16.schema.json` per the per-release rename rule; its
/// content gains the `rewardEntry` definition and the two `rewards` arrays.
/// The gated MAJOR does not move under `0.13.0`'s MAJOR-only runtime
/// contract, so a `0.15` engine parses a `0.16.0` artifact unchanged and
/// simply does not ask for the added arrays.
///
/// IR `0.17.0` is a PURE RESTAMP of `0.16.0`: the checked streaming
/// continuation compiler emits complete ordinary [`ExecutionIr`] snapshots
/// through this same compiler path, and generic capability permissions reject
/// forbidden authored effects before lowering. Neither feature adds, removes,
/// renames, moves, or retypes an IR field. `docs/versioning.md`'s alignment
/// rule moves the IR number with the toolchain and language axes anyway.
/// `schemas/lute-ir-0.16.schema.json` is renamed to
/// `schemas/lute-ir-0.17.schema.json` per the release-line rule, with only its
/// `$id` and title restamped. The MAJOR-only runtime gate does not move, so
/// consumers have no schema migration beyond accepting the aligned version
/// stamp.
///
/// IR `0.18.0` is a PURE RESTAMP of `0.17.2`: the language gains inclusive
/// numeric range literals in `<when is="…">` (`N..M`, `N..`, `..M`; dsl
/// 0.18.0 §2), and a range arm lowers to the EXISTING comparison operators —
/// `>=`, `<=`, `&&` — in [`ir::MatchArm`]'s `expr`, so no field, operator, or
/// record kind is added, removed, renamed, moved, or retyped. Documents
/// without ranges compile byte-identically apart from the version strings.
/// `docs/versioning.md`'s alignment rule moves the IR number with the
/// language and toolchain axes; `schemas/lute-ir-0.17.schema.json` is renamed
/// to `schemas/lute-ir-0.18.schema.json` per the release-line rule, with only
/// its `$id` and title restamped. The MAJOR-only runtime gate does not move,
/// so no engine gate widens.
///
/// IR `0.19.0` is ADDITIVE over `0.18.0` (dsl 0.19.0 §7, lore entries):
/// [`lute_ir::DocKind`] gains `"lore"` with its own [`ir::LoreMeta`] envelope
/// (`id?`, `title?`, `series?`, `contentLang?`, `extra?`, `plugin?`);
/// [`ir::Command`] gains the `entry` record ([`ir::EntryCmd`]: `addr`, `id`,
/// `target?`, `category?`, `title?`, `titleLineId?`, the RESOLVED `series?` /
/// `order?`, `when?`, and `body`, the address of its body segment — the
/// `OnCmd.body` convention); [`ir::QuestMeta`] gains the optional authored
/// document `id` (dsl 0.19.0 §2.1); and [`lute_ir::ProjectIndex`] gains `entries`,
/// keying a quest or lore document by its authored `id:` when present. Every
/// new field is skipped when absent, so scene and quest artifacts without
/// `id:` compile byte-identically apart from the version strings.
/// `schemas/lute-ir-0.18.schema.json` is renamed to
/// `schemas/lute-ir-0.19.schema.json` per the release-line rule and gains
/// `loreMeta`, `entryCmd`, `questMeta.id`, and the index rows. The
/// MAJOR-only runtime gate does not move: a scene/quest engine is
/// unaffected, and one without lore support rejects `kind: "lore"` as any
/// unknown artifact kind.
///
/// IR `0.20.0` is a PURE RESTAMP of `0.19.0`: the language gains the
/// project-level fact envelopes (dsl 0.20.0 — `check-project` decides
/// relational `holds`/`count` guards as impossible, guaranteed, or possible,
/// adds `E-ENTRY-UNREACHABLE` / `W-FACT-GUARANTEED`, and removes
/// `W-UNPROVEN-RELATIONAL`), which is static semantics only: no field,
/// operator, or record kind is added, removed, renamed, moved, or retyped, and
/// every document compiles byte-identically apart from the version strings.
/// `docs/versioning.md`'s alignment rule moves the IR number with the
/// language and toolchain axes; `schemas/lute-ir-0.19.schema.json` is renamed
/// to `schemas/lute-ir-0.20.schema.json` per the release-line rule, with only
/// its `$id` and title restamped. The MAJOR-only runtime gate does not move,
/// so no engine gate widens.
///
/// IR `0.21.0` is ADDITIVE over `0.20.0` (dsl 0.21.0 §8, beats and
/// occasions): [`ir::SceneMeta`] gains the optional `beat` (`on`, `target?`,
/// `when?`, the RESOLVED `priority`, and `once` — `"run"`, `"user"`, or
/// `"none"`); [`ir::EntryCmd`] gains the optional `on` / `priority`; and
/// [`lute_ir::ProjectIndex`] gains `beats`, every scene and entry beat in
/// selection-tiebreak order. Every new field is skipped when absent, so scene
/// and lore artifacts without beats compile byte-identically apart from the
/// version strings. `schemas/lute-ir-0.20.schema.json` is renamed to
/// `schemas/lute-ir-0.21.schema.json` per the release-line rule and gains
/// `sceneBeat`, the entry fields, and the `indexBeat` row. The MAJOR-only
/// runtime gate does not move: an engine without beat support ignores the
/// new fields and reaches every scene by explicit flow, as before. The same
/// release adds the quest–scene joins (dsl 0.21.0 §7a):
/// [`ir::ObjectiveEntry`] gains the optional `on` (the occasion at which the
/// objective is judged), a new `accept` record ([`ir::AcceptCmd`],
/// `::accept{quest}`) is appended to the command union, and `visited('<id>')`
/// becomes legal in every CEL slot — out of the portable `expr` profile like
/// `holds(…)`, so such a slot carries `raw` alone. An engine that does not
/// implement 0.21 rejects the `accept` kind as any unknown record kind.
///
/// IR `0.21.1` is a patch on the `0.21` line, ADDITIVE over `0.21.0`: a
/// `ref` placeholder ([`ir::Placeholder`]) gains `expr`, the referenced def
/// body inlined as a `{raw, expr}` CEL pair, so an engine can render
/// `{{@def}}` without a defs table. `schemas/lute-ir-0.21.schema.json` keeps
/// its name and `$id` and marks the field optional, so `0.21.0` artifacts stay
/// valid; every other document compiles byte-identically apart from the
/// version strings.
///
/// IR `0.22.0` is ADDITIVE over `0.21.1` (dsl 0.22.0 §7, run boundaries):
/// [`ir::QuestCmd`] gains the optional `tier` (`"run"` for a
/// `<quest tier="run">`, omitted for the default `user` — a quest document
/// may hold several quests, so the tier rides on each quest record) and
/// [`ir::EntryCmd`] the optional `once` (`"run"` / `"user"`, also carried by
/// the `ProjectIndex.beats` entry rows). The same release changes CONTENT
/// without changing shape (dsl 0.22.0 §11): the default `voiceKey` becomes
/// `{prefix}.{speaker}-{code}`, and a line expanded from a component is
/// addressed `{prefix}.{component}#{n}.{speaker}_{code}`, so documents that
/// rely on the default template or `::use` components compile to different
/// `lineId`/`voiceKey` strings. `schemas/lute-ir-0.21.schema.json` is renamed
/// to `schemas/lute-ir-0.22.schema.json` per the release-line rule and gains
/// `cmdQuest.tier` and `entryCmd.once`. The MAJOR-only runtime gate does not
/// move: an engine without run tiers ignores the new fields.
///
/// IR `0.23.0` is ADDITIVE over `0.22.0` (dsl 0.23.0): a lore artifact may
/// carry [`ir::BeatCmd`] records (a bundle beat heading its own addressing
/// unit), and the optional `BeatIr.also`, `ObjectiveEntry.by` / `target`,
/// `HubCmd.prompt` and `RewardEntry.credits` appear only when authored; the
/// `ProjectIndex.beats` rows gain kind `bundle`, `when`, and `title`.
/// Documents that use none of it compile byte-identically apart from the
/// version strings. `schemas/lute-ir-0.22.schema.json` is renamed to
/// `schemas/lute-ir-0.23.schema.json` and gains `cmdBeat` and those fields.
///
/// IR `0.23.1` is a patch on the `0.23` line with NO shape change: the
/// schema keeps its `schemas/lute-ir-0.23.schema.json` name and `$id`, and
/// documents compile byte-identically apart from the version strings, with
/// one content change: an untagged component line takes the code `lute tag`
/// would write into the component file (source order, per speaker) before a
/// param-scoped `<match>` folds, so a line in a non-first arm may get a new
/// `lineId` / `voiceKey` once — the one `lute tag` persists.
///
/// IR `0.24.0` is ADDITIVE over `0.23.1` (dsl 0.24.0): the artifact and
/// `ProjectIndex` carry an optional `clock` declaration, beat and entry
/// `once` gain `"day"` / `"slot"`, and the optional `ObjectiveEntry.until`,
/// `QuestCmd.activate` / `complete`, `OnCmd.target`, `AcceptCmd.applies`,
/// placeholder `format`, `StateEntry.labels` and the CEL binary op `%`
/// appear only when authored. Documents that use none of it compile
/// byte-identically apart from the version strings (and the capability
/// stamp, which moves with `lute.core`'s new `::clear`).
/// `schemas/lute-ir-0.23.schema.json` is renamed to
/// `schemas/lute-ir-0.24.schema.json` per the release-line rule.
///
/// IR `0.25.0` is ADDITIVE over `0.24.0` (dsl 0.25.0): the optional
/// `RelationEntry.excludes` (the symmetric closure of `excludes:`), `share`
/// on `BeatIr` / `EntryCmd` / `BeatCmd` / index beat rows, `BeatCmd.after`
/// (with its `prereqEdges` row), `QuestCmd.accept` (`"external"`) and the
/// placeholder format `"ordinalWord"` appear only when authored. Documents
/// that use none of it compile byte-identically apart from the version
/// strings. `schemas/lute-ir-0.24.schema.json` is renamed to
/// `schemas/lute-ir-0.25.schema.json` per the release-line rule.
///
/// IR `0.25.1` was a patch on the `0.25` line with NO shape or content
/// change (a toolchain performance release): the schema kept its
/// `schemas/lute-ir-0.25.schema.json` name and `$id`.
///
/// IR `0.26.0` is ADDITIVE over `0.25.1` (dsl 0.26.0): the optional
/// `targetKind` on `BeatIr` / `EntryCmd` / `BeatCmd` / index beat rows (a
/// `target="kind:<kind>"` beat), the placeholder kind `"occasionTarget"`
/// (`{{occasion.target}}` in such a beat) and the rule-body literal
/// `"count"` (`count(…)` / `countDistinct(…)`) appear only when authored. A
/// directive's `when=` lowers to a one-arm match and a component param's
/// `default:` to its value, so neither adds a field. Documents that use none
/// of it compile byte-identically apart from the version strings.
/// `schemas/lute-ir-0.25.schema.json` is renamed to
/// `schemas/lute-ir-0.26.schema.json` per the release-line rule.
///
/// IR `0.27.0` is ADDITIVE over `0.26.0` (dsl 0.27.0): the optional
/// artifact / index `gates` (occasion `raisedWhen:`), `terminal` and
/// `seasons`, `clock.last` / `clock.days`, `forKind` and `spentBy` on
/// `BeatIr` / `EntryCmd` / `BeatCmd` / index beat rows, the `once` values
/// `"week"` and `"season:<name>"`, `QuestCmd.rearm` and the quest tier
/// `"season:<name>"`, the `plugin` record's resolved `asserts` /
/// `retracts`, `labels` on `entities[]` and `state[]` entries, and the
/// placeholder format `"plural"` with its `forms` appear only when authored.
/// A beat template, the manifest's `chapters:` and `occasion.target` as a
/// ground term lower to plain beats and conditions, so none adds a field. A
/// `<match>` arm's `test` now carries the whole arm condition as CEL (an
/// `is` arm over a subject with no portable `expr` used to lower to an empty
/// or partial test). Documents that use none of it compile byte-identically
/// apart from the version strings. `schemas/lute-ir-0.26.schema.json` is
/// renamed to `schemas/lute-ir-0.27.schema.json` per the release-line rule.
///
/// IR `0.28.0` is ADDITIVE over `0.27.0` apart from three renamed quest-layer
/// fields (dsl 0.28.0 §6): `ObjectiveEntry.when` is `visibleWhen`,
/// `RewardEntry.on` is `outcome`, and a quest's `prereqEdges` row carries
/// `follows` instead of `after`. The optional artifact / index
/// `outsideRun`, `HubCmd.return` (a hub's `<return>` segment),
/// `clock.raiseAtStart`, `labelForms` on `entities[]` and `state[]`
/// entries, `authored` on a seam condition, the placeholder formats
/// `"cardinalWord"`, `"capitalize"`, `"start"` and `"indefinite"` (also on
/// `reserved` / `occasionTarget` placeholders) and the relation tier
/// `"season:<name>"` appear only when authored; an `occasion.target` write
/// keeps `F[occasion.target]` / `occasion.target` for the engine to bind, and
/// the `once` of a `spentBy` beat is its period (`run` unless written), not
/// `none`. Documents that use none of it compile byte-identically apart from
/// the version strings. `schemas/lute-ir-0.27.schema.json` is renamed to
/// `schemas/lute-ir-0.28.schema.json` per the release-line rule.
///
/// IR `0.28.1` was a patch on the `0.28` line with NO shape or content
/// change (a toolchain bug-fix release): the schema kept its
/// `schemas/lute-ir-0.28.schema.json` name and `$id`.
///
/// IR `0.29.0` is ADDITIVE over `0.28.1` (dsl 0.29.0 §5): the optional
/// `terminalPersists` on the artifact and `project.index.json` (`true` when
/// every `terminal:` declaration is the long form with `persists: true`)
/// appears only when authored. Documents that use none of it compile
/// byte-identically apart from the version strings.
/// `schemas/lute-ir-0.28.schema.json` is renamed to
/// `schemas/lute-ir-0.29.schema.json` per the release-line rule.
///
/// IR `0.29.1` is a patch on the `0.29` line with NO shape or content
/// change (a toolchain bug-fix release): the schema kept its
/// `schemas/lute-ir-0.29.schema.json` name and `$id`.
///
/// IR `0.30.0` adds NO field (dsl 0.30.0 §3): path fields (`set` targets,
/// `state` entries, an `expr` node's `path` / `isSet` / `has`, a placeholder's
/// `path`) carry the canonical dotted path, whose segments may now contain
/// `-` or start with a digit and never contain `.`; a condition's `raw`
/// ships as written, so it may reach a member with a quoted index. Documents
/// whose names 0.29 accepted compile byte-identically apart from the version
/// strings. `schemas/lute-ir-0.29.schema.json` is renamed to
/// `schemas/lute-ir-0.30.schema.json` per the release-line rule, its name
/// patterns widened to the name rule.
pub const LUTE_IR_VERSION: &str = "0.53.2";

/// Compile a checked document to its artifact. `Err` carries the gating
/// diagnostics: the full `check()` stream when any Error is present (D6), or
/// compile-stage errors (`E-COMPILE-*`). Never panics.
pub fn compile(input: &CheckInput) -> Result<ExecutionIr, Vec<Diagnostic>> {
    compile_with_check(input, check(input), &IdentityTemplates::default())
}

/// Like [`compile`] but gated on a CALLER-SUPPLIED [`CheckResult`] instead of
/// running `check(input)` itself — the seam the project-aware CLI gate
/// (connectivity design spec §5) uses to feed the target document's RECONCILED
/// whole-project `check` verdict: a `run.*`/`user.*` read the connectivity envelope
/// proves Guaranteed no longer blocks with a standalone `E-MAYBE-UNSET`, and a
/// read no route guarantees blocks with the project's error-grade
/// `E-STATE-MAYBE-UNAVAILABLE`. [`compile`] itself is the thin wrapper
/// `compile_with_check(input, check(input), &IdentityTemplates::default())`,
/// so every existing caller is byte-identical.
///
/// `identity` carries the project's `identity:` `lineId`/`voiceKey` templates
/// (0.8.0 §9, adoption G4) — [`IdentityTemplates::default`] IS 0.7.0's
/// hardcoded pair, so a project without the block compiles byte-identically.
/// Never panics.
pub fn compile_with_check(
    input: &CheckInput,
    result: CheckResult,
    identity: &IdentityTemplates,
) -> Result<ExecutionIr, Vec<Diagnostic>> {
    compile_inner(input, result, identity, None, None)
}

/// [`compile_with_check`], plus the document's [`SourceMap`]: where every
/// emitted record came from (runtime-unification design §3.5). The map is
/// never serialized; the artifact is byte-identical to [`compile_with_check`]'s.
pub fn compile_mapped(
    input: &CheckInput,
    result: CheckResult,
    identity: &IdentityTemplates,
) -> Result<(ExecutionIr, SourceMap), Vec<Diagnostic>> {
    let mut map = SourceMap::default();
    let artifact = compile_inner(input, result, identity, Some(&mut map), None)?;
    Ok((artifact, map))
}

/// Compile an already checked, desugared document using its existing folded
/// environment. The document MUST be at the same pre-component-splice
/// boundary as the ordinary compiler input. Code generation intentionally
/// reparses raw CEL fragments where it needs expression trees; `CelSlot::ast`
/// handles from the check arena are not part of this API's input contract.
///
/// Project assembly has already paid for parsing, desugaring, and folding
/// before its reconciled check gate is available. Keeping those parts alive
/// avoids repeating the same work during code generation; the document is
/// owned by this call because normalization mutates it.
pub fn compile_mapped_parsed(
    input: &CheckInput,
    result: CheckResult,
    identity: &IdentityTemplates,
    doc: lute_syntax::ast::Document,
    folded: FoldedEnv,
) -> Result<(ExecutionIr, SourceMap), Vec<Diagnostic>> {
    let mut map = SourceMap::default();
    let artifact = compile_inner(input, result, identity, Some(&mut map), Some((doc, folded)))?;
    Ok((artifact, map))
}

/// Whether `input` is a `kind: screen` document, which [`compile_screen`]
/// compiles.
pub fn is_screen(input: &CheckInput) -> bool {
    let (doc, _) = lute_syntax::parse(&input.text);
    lute_check::meta::resolve_doc_kind_with_defaults(&doc.meta, input.defaults()).0
        == Some(lute_check::DocKind::Screen)
}

/// Compile a checked screen document to its A2UI messages, gated as
/// [`compile_with_check`] is. `given` holds the host's data values, laid over
/// the declared defaults of `data.*`.
///
/// # Errors
/// Returns the gating diagnostics, those of [`a2ui::data_faults`], or those of
/// [`a2ui::messages`]: a condition the data does not decide.
pub fn compile_screen(
    input: &CheckInput,
    result: CheckResult,
    given: &serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<serde_json::Value>, Vec<Diagnostic>> {
    gate(input, result)?;
    let (doc, folded) = prepare(input);
    let (tree, diagnostics) = lute_check::resolve_screen(&doc, &folded, input);
    let Some(tree) = tree else {
        return Err(diagnostics);
    };
    let Some(catalog_id) = input.snapshot().catalog_id.as_deref() else {
        return Err(vec![a2ui::error(
            "E-SCREEN-CATALOG",
            doc.meta.span,
            "no active plugin declares a `catalogId`, which the screen's surface has to name — \
             add `catalogId:` to the `plugin.yaml` that declares the components"
                .to_string(),
        )]);
    };
    let faults = a2ui::data_faults(&folded.env.state, given);
    if !faults.is_empty() {
        let at = doc.meta.span;
        return Err(faults
            .into_iter()
            .map(|message| a2ui::error("E-SCREEN-DATA", at, message))
            .collect());
    }
    let data = a2ui::initial_data(&folded.env.state, given);
    a2ui::messages(&tree, catalog_id, &data)
}

/// D6 gate: codegen runs only on a clean check, so every later pass may RELY
/// on checker-proven invariants (declared paths, exhaustiveness, acyclic
/// components, @ref arity, unique choice ids via E-CHOICE-DUP).
fn gate(input: &CheckInput, result: CheckResult) -> Result<(), Vec<Diagnostic>> {
    if !result.ok {
        return Err(result.diagnostics);
    }
    // A caller-supplied CheckResult may have been produced under a different,
    // less restrictive capability policy. Re-run only the shared permission
    // pass against this exact input before any normalization or lowering.
    let permission_diagnostics = lute_check::check_permissions(input);
    if permission_diagnostics.is_empty() {
        Ok(())
    } else {
        Err(permission_diagnostics)
    }
}

/// The parsed, desugared and CEL-filled document with its folded environment.
fn prepare(input: &CheckInput) -> (Document, FoldedEnv) {
    let (mut doc, _) = lute_syntax::parse(&input.text);
    lute_check::desugar_document(&mut doc, input);
    let mut arena = CelArena::default();
    let _ = lute_cel::fill_document(&mut arena, &mut doc);
    let (folded, _, _) = fold_env(&doc, input);
    (doc, folded)
}

/// The one compile pipeline; `map` is filled when given. When `parts` is
/// supplied, it contains the already parsed/desugared document and folded
/// environment from the checker, avoiding a second parse on the model path.
fn compile_inner(
    input: &CheckInput,
    result: CheckResult,
    identity: &IdentityTemplates,
    mut map: Option<&mut SourceMap>,
    parts: Option<(lute_syntax::ast::Document, FoldedEnv)>,
) -> Result<ExecutionIr, Vec<Diagnostic>> {
    gate(input, result)?;

    // Reuse the parsed, CEL-filled document and folded environment when the
    // model has already assembled them; standalone callers retain the original
    // parse path and its diagnostics/order.
    let (mut doc, folded) = parts.unwrap_or_else(|| prepare(input));

    // A screen has no execution IR: [`compile_screen`] compiles it.
    if folded.doc_kind == lute_check::DocKind::Screen {
        return Err(vec![a2ui::error(
            "E-COMPILE-INTERNAL",
            doc.meta.span,
            "a `kind: screen` document compiles to A2UI messages, not to execution IR — compile \
             it on its own with `lute compile <screen.lute>`"
                .to_string(),
        )]);
    }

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
            (ArtifactMeta::Scene(meta), commands, addr_diags)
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
        lute_check::DocKind::Screen => {
            unreachable!("compile_inner returns for a screen document before lowering")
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

/// dsl 0.27.0 §4: every declared occasion gate, occasion-sorted, `@def`s
/// expanded exactly as a beat `when` is ([`expand::expand_beat_when`]);
/// expansion problems are the checker's to report.
fn seam_gates(folded: &FoldedEnv, defs: &DefTable<'_>) -> Vec<GateEntry> {
    folded
        .occasions
        .iter()
        .filter_map(|(name, decl)| {
            let gate = decl.raised_when.as_deref()?.trim();
            (!gate.is_empty()).then(|| GateEntry {
                occasion: name.clone(),
                raised_when: seam_cel(gate, defs),
            })
        })
        .collect()
}

/// A seam condition (a gate, `terminal:`) as the IR's `{cel, expr}` pair,
/// `@def`s expanded — with the author's text beside it when that changed.
fn seam_cel(raw: &str, defs: &DefTable<'_>) -> CelPair {
    let mut slot = lute_syntax::ast::CelSlot::raw(
        lute_syntax::ast::CelKind::Condition,
        raw.to_string(),
        lute_core_span::Span {
            byte_start: 0,
            byte_end: 0,
            line: 0,
            column: 0,
            utf16_range: (0, 0),
        },
    );
    let _ = expand::expand_beat_when(&mut slot, defs);
    CelPair::from_slot(&slot)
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
    use source_map::{trimmed, ObjectiveSource, QuestSource, RewardSource};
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

/// Collect the authored `## ` sections (dsl 0.37.0 §5.3) into the artifact's
/// descriptive `sections` table. The section number is the 1-based DOCUMENT
/// position, matching a `position`'s first segment. A section with neither a
/// heading nor an `{#id}` is skipped, so a document that titles none emits no
/// table at all. Quest documents have no sections (their addressing unit is
/// the `<quest>`), so this returns empty for them.
fn section_entries(doc: &lute_syntax::ast::Document) -> Vec<ir::SectionEntry> {
    doc.sections
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let heading = s.heading.trim();
            let id = s.id.as_ref().map(|(id, _)| id.clone());
            (!heading.is_empty() || id.is_some()).then(|| ir::SectionEntry {
                section: i64::try_from(i).expect("a position is at most isize::MAX") + 1,
                heading: heading.to_string(),
                id,
            })
        })
        .collect()
}

/// Lower the checker's merged relational vocabulary (0.3.0 T7's
/// `RelVocab`, threaded via `Env.rel_vocab`) to the artifact's DATA entry
/// types (D1 — declarations only, no evaluation). `vocab`'s maps are
/// `BTreeMap`s (name-sorted, deterministic); facts/rules keep vocabulary
/// (import-then-inline union) order. `KindShape::Invalid` kinds and
/// malformed-parse-sentinel facts/rules never reach this function — compile
/// only runs past the D6 check gate (`compile`, above) on a clean check, and
/// every such shape is an Error diagnostic that gate would have caught.
#[expect(
    clippy::type_complexity,
    reason = "each Vec is a distinct artifact axis the caller destructures by position; the declaration is the readable form and a `type` alias buys nothing"
)]
fn rel_entries(
    vocab: &lute_check::RelVocab,
) -> (
    Vec<EntityKindEntry>,
    Vec<EnumEntry>,
    Vec<RelationEntry>,
    Vec<SeedFactEntry>,
    Vec<RuleEntry>,
) {
    let entities = vocab
        .kinds
        .iter()
        .map(|(name, decl)| match &decl.shape {
            KindShape::Members(members) => EntityKindEntry {
                name: name.clone(),
                members: Some(members.clone()),
                open: false,
                labels: decl
                    .labels
                    .iter()
                    .map(|(m, l)| (m.clone(), l.text.clone()))
                    .collect(),
                label_forms: lute_ir::LabelForms::of(&decl.labels),
            },
            KindShape::Open => EntityKindEntry {
                name: name.clone(),
                members: None,
                open: true,
                labels: BTreeMap::new(),
                label_forms: BTreeMap::new(),
            },
            KindShape::Invalid => unreachable!(
                "dsl 0.3.0 §3.1: an invalid entity-kind shape is E-ENTITY-KIND-SHAPE, an \
                 Error diagnostic the D6 check gate rejects before compile ever runs"
            ),
        })
        .collect();
    let enums = vocab
        .enums
        .iter()
        .map(|(name, members)| EnumEntry {
            name: name.clone(),
            members: members.clone(),
            labels: vocab.enum_labels.get(name).cloned().unwrap_or_default(),
        })
        .collect();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an authored `key:` index (`lute check` refuses one outside the args with \
                  E-RELATION-DOMAIN); a negative one wraps, as before"
    )]
    let relations = vocab
        .relations
        .iter()
        .map(|(name, decl)| RelationEntry {
            name: name.clone(),
            args: decl.args.clone(),
            tier: vocab.tier_of(decl).map(str::to_string),
            derive: decl.derive,
            reserved: decl.reserved,
            key: decl.key.iter().map(|&k| k as usize).collect(),
            excludes: vocab
                .relations
                .keys()
                .filter(|other| vocab.excludes(name, other))
                .cloned()
                .collect(),
        })
        .collect();
    let seed_facts = vocab
        .facts
        .iter()
        .map(|f| SeedFactEntry {
            relation: f.fact.relation.clone(),
            args: f
                .fact
                .args
                .iter()
                .map(|a| fact_term_string(&a.term))
                .collect(),
        })
        .collect();
    // dsl 0.24.0 §3: a rule reading `run.approval[P]` is emitted grounded,
    // one instance per member, so every IR guard stays CEL over ground terms.
    let rules = lute_check::evaluable_rules(vocab)
        .iter()
        .map(|r| RuleEntry {
            head: atom_entry(&r.rule.head),
            body: r.rule.body.iter().map(body_entry).collect(),
            raw: r.raw.clone(),
        })
        .collect();
    (entities, enums, relations, seed_facts, rules)
}

/// `FactTerm -> String` (D15 seed-fact arg lowering): `Ident` verbatim,
/// `Bool` as `"true"`/`"false"`. `Wildcard` never occurs in a seed fact
/// (D12/`E-RETRACT-WILDCARD-ASSERT` — check-gated) but lowers to `"_"`
/// rather than panic, matching every other node here's total discipline.
fn fact_term_string(t: &lute_manifest::fact::FactTerm) -> String {
    use lute_manifest::fact::FactTerm;
    match t {
        FactTerm::Ident(s) => s.clone(),
        FactTerm::Bool(b) => b.to_string(),
        FactTerm::Wildcard => "_".to_string(),
        FactTerm::Param(p) => format!("@{p}"),
        FactTerm::Target => lute_manifest::semantics::beats::OCCASION_TARGET.to_string(),
    }
}

/// `RuleTerm -> TermEntry` (§7.1): `Var`/`Const` verbatim; `Bool` lowers to
/// `Const` with a `"true"`/`"false"` value (ir.rs `TermEntry` doc).
fn term_entry(t: &lute_syntax::datalog::RuleTerm) -> TermEntry {
    use lute_syntax::datalog::RuleTerm;
    match t {
        RuleTerm::Var(name) => TermEntry::Var { name: name.clone() },
        RuleTerm::Const(value) => TermEntry::Const {
            value: value.clone(),
        },
        RuleTerm::Bool(b) => TermEntry::Const {
            value: b.to_string(),
        },
    }
}

/// `RuleAtom -> AtomEntry` (§7.1).
fn atom_entry(a: &lute_syntax::datalog::RuleAtom) -> AtomEntry {
    AtomEntry {
        relation: a.relation.clone(),
        terms: a.terms.iter().map(term_entry).collect(),
    }
}

/// `BodyLiteral -> BodyEntry` (§7.1): `Pos`/`Neg` share `Atom{negated}`;
/// `Guard`/`Cmp` map field-for-field.
fn body_entry(l: &lute_syntax::datalog::BodyLiteral) -> BodyEntry {
    use lute_syntax::datalog::BodyLiteral;
    match l {
        BodyLiteral::Pos(a) => BodyEntry::Atom {
            atom: atom_entry(a),
            negated: false,
        },
        BodyLiteral::Neg(a) => BodyEntry::Atom {
            atom: atom_entry(a),
            negated: true,
        },
        BodyLiteral::Guard { cel, .. } => {
            let slot = lute_syntax::ast::CelSlot::raw(
                lute_syntax::ast::CelKind::Condition,
                cel.clone(),
                lute_core_span::Span {
                    byte_start: 0,
                    byte_end: 0,
                    line: 0,
                    column: 0,
                    utf16_range: (0, 0),
                },
            );
            BodyEntry::Guard {
                cel: CelPair::from_slot(&slot),
            }
        }
        BodyLiteral::Cmp {
            lhs, rhs, negated, ..
        } => BodyEntry::Cmp {
            lhs: term_entry(lhs),
            rhs: term_entry(rhs),
            negated: *negated,
        },
        BodyLiteral::Count {
            atom,
            distinct,
            op,
            n,
            ..
        } => BodyEntry::Count {
            atom: atom_entry(atom),
            distinct: distinct.clone(),
            op: op.as_str().into(),
            n: *n,
        },
    }
}

/// Envelope meta (§4.1 + A4; dsl 0.15.0 §2/§3; plugin-owned keys per
/// plugin-system 0.0.4 §2).
///
/// [`SceneMeta::id`] is the canonical scene key resolved via the shared
/// [`lute_check::meta::canonical_scene_key`] helper (authored `id:`
/// verbatim, else the derived `{character}.{episodeId}` join). `check()`
/// gates a document that yields `None` from this helper (missing `id:` AND
/// missing legacy triad), so an artifact that reaches lowering always has
/// a resolvable canonical key; `unwrap_or_default` is a totality guard
/// rather than a real branch.
///
/// The four legacy identity fields are emitted according to the dsl 0.15.0
/// §2 wire contract: on the AUTHORED-`id:` path (`TypedMeta.id` is
/// `Some`), only the legacy keys the author WROTE (raw frontmatter lookup)
/// carry through — a project-level `defaults:` fallback must not resurrect
/// a key the author dropped (dsl 0.15.0 §4). On the DERIVED-key path
/// (`TypedMeta.id` is `None`, canonical key = `{character}.{episodeId}`),
/// all four fields carry through with `episodeId` resolved exactly as
/// 0.14.0 did (via [`canonical_episode_id`]) so a legacy document's 0.15
/// artifact differs from its 0.14 artifact ONLY by the added `id` line
/// (dsl 0.15.0 §7 compatibility).
///
/// `title` and `episodeId` continue to live in the raw frontmatter (neither
/// is lifted into `TypedMeta` for its own sake, though `TypedMeta.episode_id`
/// backs `canonical_scene_key`), read from the mapping here. Plugin-owned
/// top-level keys route through [`plugin_frontmatter`] as before. The
/// authored descriptive `extra:` block (dsl 0.15.0 §3) is copied verbatim
/// from `TypedMeta.extra_block` — the checker already validated the shape
/// and stripped nested maps / mixed lists.
fn artifact_meta(
    doc: &Document,
    folded: &FoldedEnv,
    snapshot: &CapabilitySnapshot,
    beat: Option<BeatIr>,
) -> SceneMeta {
    let raw = yaml_serde::from_str::<yaml_serde::Mapping>(&doc.meta.raw_yaml).ok();
    let lookup_str = |key: &str| -> Option<String> {
        raw.as_ref()?
            .get(yaml_serde::Value::String(key.to_string()))?
            .as_str()
            .map(String::from)
    };
    let lookup_i64 = |key: &str| -> Option<i64> {
        raw.as_ref()?
            .get(yaml_serde::Value::String(key.to_string()))?
            .as_i64()
    };
    let title = lookup_str("title");
    let id = canonical_scene_key(&folded.typed).unwrap_or_default();
    let (character, season, episode, episode_id) = if folded.typed.id.is_some() {
        // Authored-id path: only the legacy keys the author WROTE carry
        // through, read straight from the raw frontmatter so a project-level
        // `defaults:` fallback can never resurrect a dropped key (dsl 0.15.0
        // §4). Each survives its own `skip_serializing_if = Option::is_none`
        // gate — a doc that authored only `id:` emits `id` alone from this
        // legacy block.
        (
            lookup_str("character"),
            lookup_i64("season"),
            lookup_i64("episode"),
            lookup_str("episodeId"),
        )
    } else {
        // Derived-key path: emit all four legacy fields resolved exactly as
        // 0.14.0 did (defaults-merged via `TypedMeta`, `episodeId` via
        // `canonical_episode_id`) so a pre-0.15 document's artifact differs
        // from its 0.14 shape ONLY by the added `id` line + version strings
        // (dsl 0.15.0 §7 compatibility, verified end-to-end by the compile
        // test suite's byte-diff assertion).
        let character = folded.typed.character.clone().unwrap_or_default();
        let season = folded.typed.season.unwrap_or(0);
        let episode = folded.typed.episode.unwrap_or(0);
        let episode_id = canonical_episode_id(season, episode, lookup_str("episodeId").as_deref());
        (
            Some(character),
            Some(season),
            Some(episode),
            Some(episode_id),
        )
    };
    let plugin = raw
        .as_ref()
        .map(|m| plugin_frontmatter(m, snapshot))
        .unwrap_or_default();
    SceneMeta {
        id,
        character,
        season,
        episode,
        episode_id,
        title,
        extra: folded.typed.extra_block.clone(),
        plugin,
        beat,
    }
}

/// dsl 0.21.0 §3.1/§8: the checker-validated scene beat (`TypedMeta.beat`,
/// `Some` only when `on:` names a valid occasion identifier) lowered to
/// [`BeatIr`] for `SceneMeta.beat`. Its `when` expands exactly as a quest
/// `start` does ([`expand::expand_beat_when`]) and lowers to the `{raw,
/// expr}` pair; `priority` / `once` arrive already defaulted (`0` / `run`).
fn scene_beat(
    folded: &FoldedEnv,
    defs: &DefTable<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<BeatIr> {
    let beat = folded.typed.beat.as_ref()?;
    let expand = |slot: &lute_syntax::ast::CelSlot, diags: &mut Vec<Diagnostic>| {
        let mut slot = slot.clone();
        diags.extend(expand::expand_beat_when(&mut slot, defs));
        CelPair::from_slot(&slot)
    };
    let when = beat.when.as_ref().map(|slot| expand(slot, diags));
    // dsl 0.27.0 §5: `spentBy` expands like `when`.
    let spent_by = beat.spent_by.as_ref().map(|slot| expand(slot, diags));
    Some(BeatIr {
        on: beat.on.clone(),
        target: beat.target.clone(),
        when,
        priority: beat.priority,
        once: beat.once.clone(),
        also: beat.also,
        share: beat.share.clone(),
        target_kind: TargetKind::resolve(
            &beat.on,
            beat.target.as_deref(),
            &folded.occasions,
            &folded.env.rel_vocab.kinds,
        ),
        for_kind: ForKind::resolve(
            &beat.on,
            beat.for_kind.as_ref().map(|(f, _)| f.as_str()),
            beat.target.is_some(),
            &folded.occasions,
            &folded.env.rel_vocab.kinds,
        ),
        spent_by,
        advances: beat.advances,
    })
}

/// plugin-system 0.0.4 §2: fold the raw frontmatter mapping's plugin-owned
/// top-level keys into the artifact envelope's `meta.plugin`. A key counts
/// only when it is BOTH declared by an active plugin (`snapshot.frontmatter`,
/// plugin-system 0.0.1 §6.8 — a key present there is, by construction of
/// snapshot resolution, owned by an active plugin) AND its authored value
/// passes that declaration's schema — the SAME `Literal::from_yaml` +
/// `type_accepts` predicate `lute_check::meta::parse_meta_kind_with_defaults`
/// gates `E-FRONTMATTER-SCHEMA` on (`crates/lute-check/src/meta.rs`).
///
/// `compile`/`compile_with_check` only reach this point past the D6 check
/// gate on the SAME `snapshot`, so on every ordinary call
/// (`compile(input)` = `compile_with_check(input, check(input), _)`) this
/// predicate already holds for every candidate key — the checker would have
/// refused the document otherwise. The re-check here is defense in depth for
/// the `compile_with_check` seam, where a caller supplies its OWN
/// `CheckResult` (the project-aware CLI gate, `compile_with_check`'s own
/// doc comment): a value the checker would reject can never leak into the
/// artifact by construction, never by trusting the caller's `ok`. A core key,
/// an unknown key, or a key with no active plugin owner is silently skipped
/// rather than asserted impossible, keeping this function total regardless of
/// which gate ran. `BTreeMap` key order is the serialized order
/// (deterministic, plugin §11.3 "first owner wins" does not apply here — this
/// reads the ALREADY-merged snapshot, never resolves ownership itself).
fn plugin_frontmatter(
    map: &yaml_serde::Mapping,
    snapshot: &CapabilitySnapshot,
) -> BTreeMap<String, serde_json::Value> {
    let mut out = BTreeMap::new();
    for (k, v) in map {
        let Some(key) = k.as_str() else { continue };
        let Some(ty) = snapshot.frontmatter.get(key) else {
            continue;
        };
        let Some(lit) = Literal::from_yaml(v) else {
            continue;
        };
        if !type_accepts(ty, &lit) {
            continue;
        }
        out.insert(key.to_string(), literal_json(&lit));
    }
    out
}

/// Advisory connectivity IR (connectivity spec §2.6, A-hybrid, T13): this
/// document's OWN raw declared `after` / `follows` edge formula(s), parallel to
/// [`rel_entries`]'s DATA-only lowering (D1 — declarations only, no
/// resolution/evaluation/interpretation). `compile` is single-document with
/// no resolved project root, so this NEVER validates a `visited`/
/// `completed` target, resolves it against any other document, or
/// assembles a project-wide graph — those stay entirely in
/// whole-project `check`/`lute scenario` (T3–T14).
///
/// **Raw means raw**: an entry is emitted whenever the edge slot is
/// AUTHORED (`Some(_)`), including an authored-but-empty `after: ""` /
/// `follows=""` — that entry's formula is then the empty string,
/// verbatim. Deciding an empty string "isn't a declared prerequisite"
/// (`PrereqState::Absent`, `check()`'s §6c gate) is itself an
/// interpretation step, not a raw-declaration fact — it stays entirely on
/// the checker/scenario side (T5/T12 already register attribute PRESENCE,
/// `Some("")` included, as their own node-existence signal). This lowering
/// mirrors ONLY presence, never emptiness-as-absence.
///
/// A scene doc contributes AT MOST ONE entry: its own frontmatter `after:`,
/// keyed by the shared canonical scene key
/// ([`lute_check::meta::canonical_scene_key`], dsl 0.15.0 §2) so authored
/// `id:` and derived legacy joins land on the same identity everywhere. A
/// quest-pack doc contributes ONE `follows` entry per `<quest>` that carries
/// a `follows` attribute (attribute present, any text), keyed by that quest's
/// id. dsl 0.25.0 §3: a lore doc contributes one per bundle `<beat after=…>`,
/// keyed by its canonical `<document id>.<beat id>`. Sorted by `node`
/// (byte-stable determinism).
fn prereq_edge_entries(doc: &Document, folded: &FoldedEnv) -> Vec<PrereqEdgeEntry> {
    let mut out = Vec::new();
    match folded.doc_kind {
        lute_check::DocKind::Scene => {
            if let Some(after) = folded.typed.after.as_deref() {
                // `canonical_scene_key` returns `Some` for every doc that
                // survives the D6 gate (`check()` bounces a missing `id:` AND
                // missing legacy triad); the `unwrap_or_default` is a totality
                // guard, not a real branch — the same string
                // `artifact_meta` stamps as `SceneMeta.id`.
                let node = canonical_scene_key(&folded.typed).unwrap_or_default();
                let span = lute_check::meta::meta_key_span(&doc.meta, "after");
                out.push(PrereqEdgeEntry {
                    node,
                    edge: PrereqEdge::After(after.to_string()),
                    formula: lute_check::parse_prereq(after, span).0,
                });
            }
        }
        lute_check::DocKind::Quest => {
            for quest in &doc.quests {
                if let Some(follows) = quest.follows.as_deref() {
                    out.push(PrereqEdgeEntry {
                        node: quest.id.clone(),
                        edge: PrereqEdge::Follows(follows.to_string()),
                        formula: None,
                    });
                }
            }
        }
        // dsl 0.19.0: an entry is looked up, never scheduled; dsl 0.25.0 §3:
        // a bundle beat's `after=` is a scene's `after:`.
        lute_check::DocKind::Lore => {
            if let Some(doc_id) = folded.typed.id.as_deref() {
                for beat in &doc.beats {
                    if let Some((after, span)) = &beat.after {
                        out.push(PrereqEdgeEntry {
                            node: lute_check::bundle_beat_key(doc_id, &beat.id),
                            edge: PrereqEdge::After(after.clone()),
                            formula: lute_check::parse_prereq(after, *span).0,
                        });
                    }
                }
            }
        }
        // A screen declares no prerequisite.
        lute_check::DocKind::Screen => {}
    }
    out.sort_by(|a, b| a.node.cmp(&b.node));
    out
}

/// Quest-kind envelope meta (dsl 0.2.0 §6.1, IR addendum §1; dsl 0.15.0 §3
/// adds the descriptive `extra:` block; plugin-owned keys per plugin-system
/// 0.0.4 §2; dsl 0.19.0 §2.1 the optional document `id`): `title`/
/// `contentLang` live only in the raw frontmatter (mirrors `artifact_meta`'s
/// `title` lookup); `id` is the checker-validated `TypedMeta.id`; `extra` is
/// the JSON-ready block the checker lifted into `TypedMeta.extra_block`. MAY
/// serialize as `{}` when none of id/title/contentLang/extra/plugin are
/// authored (all five carry `skip_serializing_if`).
fn quest_meta(doc: &Document, folded: &FoldedEnv, snapshot: &CapabilitySnapshot) -> QuestMeta {
    let raw = yaml_serde::from_str::<yaml_serde::Mapping>(&doc.meta.raw_yaml).ok();
    let lookup = |key: &str| -> Option<String> {
        raw.as_ref()?
            .get(yaml_serde::Value::String(key.to_string()))?
            .as_str()
            .map(String::from)
    };
    let plugin = raw
        .as_ref()
        .map(|m| plugin_frontmatter(m, snapshot))
        .unwrap_or_default();
    QuestMeta {
        id: folded.typed.id.clone(),
        title: lookup("title"),
        content_lang: lookup("contentLang"),
        extra: folded.typed.extra_block.clone(),
        plugin,
    }
}

/// Lore-kind envelope meta (dsl 0.19.0 §7): the [`quest_meta`] fields plus
/// the document-level `series:` (§2.1), the checker-validated
/// `TypedMeta.series`.
fn lore_meta(doc: &Document, folded: &FoldedEnv, snapshot: &CapabilitySnapshot) -> LoreMeta {
    let QuestMeta {
        id,
        title,
        content_lang,
        extra,
        plugin,
    } = quest_meta(doc, folded, snapshot);
    LoreMeta {
        id,
        title,
        series: folded.typed.series.clone(),
        content_lang,
        extra,
        plugin,
    }
}

/// The RESOLVED + FOLDED state table (§4.1): sorted by path (deterministic).
/// Implicit `scene.choices.*` entries append `unset` to
/// their domain and carry `branch:<id>` provenance (§11.1, plan note 10);
/// reserved quest entries (`quest.<id>.state`, `quest.<id>.activatedAt`,
/// `quest.<id>.objectives.<oid>.done`, IR addendum §1–2, dsl 0.8.0 §5) carry
/// `quest:<id>` provenance and reserved entry entries (`entry.<id>.read`,
/// dsl 0.19.0 §5) carry `entry:<id>` — a `quest.<id>.state` enum
/// ALSO appends `unset` to its domain (mirrors the branch convention) but is
/// NOT seeded a forced default (unlike a branch slot: the engine populates it,
/// maybe-unset, before the quest is known — addendum §3.1's "no default"). The
/// `.state` suffix gate on `append_unset` keeps the opaque `narrativeTime`
/// anchor out of that convention: it has no enumerable domain at all.
///
/// spec 0.49.0 §9.4: the rows of the project vocab's base state are
/// rendered once per vocab ([`ProjectVocab::derived`]) and shared; this
/// document renders only the paths it may render differently
/// ([`lute_check::StateView::own_paths`], its branch and reserved paths).
/// A document whose domains or kind labels differ from the vocab's — what
/// a base row renders — gets a table of its own rows only.
///
/// [`ProjectVocab::derived`]: lute_check::ProjectVocab::derived
fn state_table(
    input: &CheckInput,
    folded: &lute_check::FoldedEnv,
    branch_paths: &BTreeSet<String>,
    reserved: &BTreeMap<String, String>,
) -> StateTable {
    let view = &folded.env.state;
    let vocab = &input.vocab;
    let rows = RowInputs {
        view,
        branch_paths,
        reserved,
        domains: &folded.domains,
        kinds: &folded.env.rel_vocab.kinds,
    };
    let shared = view.shares_base(vocab.view())
        && std::sync::Arc::ptr_eq(&folded.domains, vocab.domains())
        && same_kind_labels(&folded.env.rel_vocab.kinds, &vocab.rel().kinds);
    if !shared {
        return StateTable::from(rows.render(view.iter()).collect::<Vec<_>>());
    }
    let base = vocab.derived(|vocab| {
        let none = BTreeMap::new();
        let base = RowInputs {
            view: vocab.view(),
            branch_paths: &BTreeSet::new(),
            reserved: &none,
            domains: vocab.domains(),
            kinds: &vocab.rel().kinds,
        };
        ir::BaseStateEntries::new(base.render(vocab.view().iter()).collect())
    });
    let mut own: BTreeSet<Cow<'_, str>> = view.own_paths();
    own.extend(
        branch_paths
            .iter()
            .chain(reserved.keys())
            .map(|p| Cow::Borrowed(p.as_str())),
    );
    let own = own
        .into_iter()
        .filter_map(|path| view.get(&path).map(|decl| (path, decl)));
    StateTable::new(base, rows.render(own).collect())
}

/// Whether two kind tables give every kind the same labels (all a state
/// row reads of a kind).
fn same_kind_labels(
    a: &BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
    b: &BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|((na, ka), (nb, kb))| na == nb && ka.labels == kb.labels)
}

/// What a state row is rendered from.
struct RowInputs<'a> {
    view: &'a lute_check::StateView,
    branch_paths: &'a BTreeSet<String>,
    reserved: &'a BTreeMap<String, String>,
    domains: &'a BTreeMap<String, lute_manifest::snapshot::Domain>,
    kinds: &'a BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
}

impl<'a> RowInputs<'a> {
    /// The rows of `decls` (in path order), without the paths the table
    /// leaves implied.
    fn render<'d>(
        &'d self,
        decls: impl Iterator<Item = (Cow<'d, str>, &'d lute_check::StateDecl)> + 'd,
    ) -> impl Iterator<Item = StateEntry> + 'd {
        decls
            // dsl 0.23.0 §6: the checker's `prev.run.*` mirror decls are
            // implied by the `run.*` entries (the engine snapshots them at
            // run end), and dsl 0.24.0 §1's `clock.*` decls by the
            // artifact's `clock` — so the table carries only what content
            // declares or quests reserve.
            .filter(|(path, _)| {
                !lute_manifest::semantics::cel_paths::is_prev_path(path)
                    && !lute_manifest::clock::is_clock_path(path)
            })
            .map(|(path, decl)| self.row(&path, decl))
    }

    fn row(&self, path: &str, decl: &lute_check::StateDecl) -> StateEntry {
        // An entry is an IMPLICIT branch-choice slot (§11.1) IFF its path is
        // one of the `scene.choices.<branchId>` paths folded in from an actual
        // `<branch>`/`<hub>` in the document. (`state:` cannot declare a
        // `scene.choices.*` path, `E-STATE-NAMESPACE`, dsl 0.28.0.)
        let is_implicit = self.branch_paths.contains(path);
        // Same membership discriminator for the reserved quest/entry
        // namespaces (NOT a `quest.`/`entry.` prefix guess): only a path
        // the checker actually folded from a real `<quest>`/`<objective>`/
        // `<entry>` counts. The map value IS the provenance stamp.
        let reserved_owner = self.reserved.get(path);
        let append_unset = is_implicit
            || (reserved_owner.is_some() && path.starts_with("quest.") && path.ends_with(".state"));
        let (ty, domain) = type_label(append_unset, &decl.ty);
        // §4.1 seeds implicit choice slots `default: "unset"` (their domain is
        // choice ids ∪ `unset`, no author default) so the runtime can init the
        // branch record key before any choice is taken. Every other entry —
        // a quest-reserved one included (keeps `lute-check`'s own
        // `None`/`Some(false)` default verbatim) — keeps its declared default;
        // the `or_else` fires only when `default` is absent AND the slot is a
        // real branch.
        let default = decl
            .default
            .as_ref()
            .map(literal_json)
            .or_else(|| is_implicit.then(|| serde_json::Value::String("unset".to_string())));
        let provenance = if is_implicit {
            // `branch:<id>` provenance is exclusive to real implicit slots.
            path.strip_prefix("scene.choices.")
                .map(|id| format!("branch:{id}"))
        } else {
            reserved_owner.cloned()
        };
        StateEntry {
            path: path.to_string(),
            ty,
            domain,
            default,
            owner: decl.owner,
            provenance,
            // dsl 0.24.0 §1: a path typed against a named enum or an
            // entity kind (`{ domain: K }` and `{ entity: K }` are one
            // type to the checker) carries that domain's member labels,
            // so an engine renders `{{path}}` from this one entry.
            labels: match &decl.ty {
                Type::Domain(name) | Type::Entity(name) => self
                    .domains
                    .get(name)
                    .map(|d| d.labels.clone())
                    .unwrap_or_default(),
                _ => BTreeMap::new(),
            },
            label_forms: match &decl.ty {
                Type::Domain(name) | Type::Entity(name) => self
                    .kinds
                    .get(name)
                    .map(|k| lute_ir::LabelForms::of(&k.labels))
                    .unwrap_or_default(),
                _ => BTreeMap::new(),
            },
            member_domain: self
                .view
                .domain_members(path)
                .map(|(kind, members)| (kind.clone(), members.as_slice().into())),
        }
    }
}

/// The set of ACTUAL implicit branch-choice slots (§11.1): one
/// `scene.choices.<branchId>` path per `<branch>` in the document, recursing
/// into choice / match-arm bodies (branches nest). This mirrors `lute_check`'s
/// `fold_branches` pre-pass exactly — a component body can never carry a
/// `<branch>` (`E-COMPONENT-BODY`) and normalize/expand preserve branches, so
/// the post-expand document yields the same set the folded schema was built
/// from. Membership here — NOT a `scene.choices.` prefix + `enum` guess — is the
/// discriminator for a real branch slot (folded with `default: None`, seeded
/// `"unset"` in the envelope).
///
/// `pub` so `lute context` (D4) can reuse the SAME discriminator: it appends
/// `unset` to exactly these implicit-slot enum domains, never to author enums —
/// no divergence from this table. The set is expansion-invariant (branches
/// survive normalize/expand, components can't carry them), so a caller may pass
/// the RAW parsed document and get the same paths the folded schema was built on.
pub fn collect_branch_paths(doc: &Document) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for shot in &doc.sections {
        collect_branch_paths_nodes(&shot.body, &mut paths);
    }
    for quest in &doc.quests {
        collect_branch_paths_nodes(&quest.body, &mut paths);
    }
    // dsl 0.23.0 §4: a bundle beat body is a scene body (`fold_branches`).
    for beat in &doc.beats {
        collect_branch_paths_nodes(&beat.body, &mut paths);
    }
    paths
}

fn collect_branch_paths_nodes(nodes: &[Node], paths: &mut BTreeSet<String>) {
    for node in nodes {
        match node {
            Node::Branch(b) => {
                paths.insert(format!("scene.choices.{}", b.id));
                for choice in &b.choices {
                    collect_branch_paths_nodes(&choice.body, paths);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            collect_branch_paths_nodes(body, paths);
                        }
                    }
                }
            }
            Node::Hub(h) => {
                // The hub folds an implicit `scene.choices.<hubId>` enum slot
                // (same shape/provenance as a `<branch>`, A2). The hub id is the
                // `id` attr (no dedicated AST field); read it via `lower::attr_string`,
                // matching the walker + the B6 schema fold.
                let id = crate::lower::attr_string(&h.attrs, "id").unwrap_or_default();
                paths.insert(format!("scene.choices.{id}"));
                for b in h.bodies() {
                    collect_branch_paths_nodes(b, paths);
                }
            }
            // Quest-only arms (dsl 0.2.0 §4, §6.4): a `<branch>`/`<match>`
            // may live directly in a quest body or inside an `<on>`/
            // `<objective>` arm — recurse through them too (mirrors
            // `lute_check::check::fold_branches_nodes`).
            Node::On(o) => collect_branch_paths_nodes(&o.body, paths),
            Node::Objective(o) => collect_branch_paths_nodes(&o.body, paths),
            Node::Element(e) => collect_branch_paths_nodes(&e.body, paths),
            // Lines/directives/sets carry no branches; timeline clips are
            // `Directive|Set` only (mirrors `fold_branches`, which skips them).
            _ => {}
        }
    }
}

/// The set of RESERVED quest state paths (dsl 0.2.0 §5.2, dsl 0.8.0 §5, IR
/// addendum §1–2): `quest.<id>.state` and `quest.<id>.activatedAt` (one each
/// per `<quest>`) and, per top-level `<objective>` (grammar admission
/// guarantees objectives appear only directly in a quest body, never nested —
/// mirrors `lute_check::match_check::check_quest`),
/// `quest.<id>.objectives.<oid>.done` — mapped to the owning quest's
/// `"quest:<id>"` provenance stamp. Membership here — NOT a `quest.`
/// prefix guess — is the reliable discriminator between a checker-folded
/// reserved decl and an author's own `quest.<id>.*` scratch declaration.
fn collect_quest_reserved_paths(doc: &Document) -> BTreeMap<String, String> {
    let mut paths = BTreeMap::new();
    for quest in &doc.quests {
        let owner = format!("quest:{}", quest.id);
        paths.insert(format!("quest.{}.state", quest.id), owner.clone());
        paths.insert(format!("quest.{}.activatedAt", quest.id), owner.clone());
        for node in &quest.body {
            if let Node::Objective(o) = node {
                paths.insert(
                    format!("quest.{}.objectives.{}.done", quest.id, o.id),
                    owner.clone(),
                );
            }
        }
    }
    paths
}

/// The RESERVED entry state paths (dsl 0.19.0 §5): one
/// `entry.<id>.read` per `<entry>`, mapped to its `"entry:<id>"` provenance
/// stamp — the [`collect_quest_reserved_paths`] discriminator for lore.
fn collect_entry_reserved_paths(doc: &Document) -> BTreeMap<String, String> {
    doc.entries
        .iter()
        .map(|e| (format!("entry.{}.read", e.id), format!("entry:{}", e.id)))
        .collect()
}

fn type_label(append_unset: bool, ty: &Type) -> (String, Option<Vec<String>>) {
    match ty {
        Type::Bool => ("bool".to_string(), None),
        Type::Int => ("int".to_string(), None),
        Type::Double => ("double".to_string(), None),
        // `text` (0.51.0 §5.1) is a string at the value level.
        Type::Str | Type::Text => ("string".to_string(), None),
        Type::Enum(members) => {
            let mut domain = members.clone();
            // Only a real implicit branch slot's (or quest state's) domain gains
            // `unset`; an author enum keeps its declared members.
            if append_unset {
                domain.push("unset".to_string());
            }
            ("enum".to_string(), Some(domain))
        }
        Type::List(_) => ("list".to_string(), None),
        Type::Record(_) => ("record".to_string(), None),
        Type::Map { .. } => ("map".to_string(), None),
        // Id-flavored types are strings at the value level (§7 plugin types).
        Type::EnumFromOption(_) => ("enum".to_string(), None),
        Type::ProviderRef(_)
        | Type::Domain(_)
        | Type::Entity(_)
        | Type::SlotId { .. }
        | Type::AssetKind(_) => ("string".to_string(), None),
        // dsl 0.3.0 §6: an engine-declared narrative-time anchor's wire label
        // matches the state-decl `type:` form. Never author-writable (D11);
        // only reachable here via a folded plugin capability anchor path.
        Type::NarrativeTime => ("narrativeTime".to_string(), None),
        // Attribute types of components only; no state slot has them.
        Type::Action => ("action".to_string(), None),
        Type::Component => ("component".to_string(), None),
        Type::Scalar => ("scalar".to_string(), None),
    }
}

/// Manifest literal -> JSON, preserving explicit int/double types.
pub(crate) fn literal_json(l: &Literal) -> serde_json::Value {
    match l {
        Literal::Bool(b) => serde_json::Value::Bool(*b),
        Literal::Int(n) => serde_json::Value::from(*n),
        Literal::Double(n) => serde_json::Value::from(*n),
        Literal::Str(s) => serde_json::Value::String(s.clone()),
        Literal::List(xs) => serde_json::Value::Array(xs.iter().map(literal_json).collect()),
        Literal::Map(m) => serde_json::Value::Object(
            m.iter()
                .map(|(k, v)| (k.clone(), literal_json(v)))
                .collect(),
        ),
    }
}

/// The CEL environment `ir` needs: every root an expression reads and every
/// function it calls. The state table is walked apart from the rest: its
/// shared rows once per vocab ([`BaseStateEntries`]), its own rows here
/// (spec 0.49.0 §9.4).
fn collect_cel_env(ir: &mut ExecutionIr) -> ir::CelEnv {
    let state = std::mem::take(&mut ir.state);
    let mut names = ir::CelNames::default();
    names.walk(&serde_json::to_value(&*ir).unwrap_or_default(), false);
    ir.state = state;
    names.extend(ir.state.base().cel_names());
    for row in ir.state.own() {
        names.walk(&serde_json::to_value(row).unwrap_or_default(), false);
    }
    let ir::CelNames { roots, funcs } = names;
    let variables = roots
        .into_iter()
        .map(|name| ir::CelVariable {
            name,
            ty: "map(string, dyn)",
        })
        .collect();
    let functions = funcs
        .into_iter()
        .filter_map(|name| {
            let (params, result) = match name.as_str() {
                "holds" => (vec!["string", "list(dyn)"], "bool"),
                "count" => (vec!["string", "list(dyn)"], "int"),
                "countDistinct" => (vec!["string", "list(dyn)", "int"], "int"),
                "validAt" => (vec!["string", "list(dyn)", "int"], "bool"),
                "now" => (vec![], "int"),
                "visited" => (vec!["string"], "bool"),
                _ => return None,
            };
            Some(ir::CelFunction {
                name,
                overloads: vec![ir::CelOverload { params, result }],
            })
        })
        .collect();
    ir::CelEnv {
        variables,
        functions,
    }
}

#[cfg(test)]
mod tests {
    use lute_check::{CheckInput, Mode};

    fn test_input(text: &str) -> CheckInput {
        CheckInput::new(
            text.to_string(),
            "test".into(),
            Mode::Ci,
            lute_check::InputSources::from_parts(
                lute_manifest::core::load_core_snapshot(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
            ),
        )
    }

    #[test]
    fn lang_and_ir_version_stamps() {
        // 0.41.0 axis alignment (docs/versioning.md): a breaking minor that
        // moves language and IR together with the toolchain.
        assert_eq!(super::LUTE_IR_VERSION, "0.53.2");
    }

    #[test]
    fn artifact_emits_relational_schema() {
        let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nentities:\n  c: { members: [ana] }\n  npc: { open: engine }\nenums:\n  trust: [low, high]\nrelations:\n  inParty: { args: [c] }\n  vibe: { args: [c, trust], derive: true }\nfacts:\n  - \"inParty(ana)\"\nrules:\n  - \"vibe(X, low) :- inParty(X)\"\n---\n## Shot 1.\n@narrator: hi\n::assert{ inParty(ana) }\n";
        let input = test_input(text);
        let art = super::compile(&input).expect("compiles");
        let v = serde_json::to_value(&art).unwrap();
        assert_eq!(v["lute"], "0.53.2");
        assert_eq!(v["irVersion"], "0.53.2");
        assert_eq!(v["entities"][0]["name"], "c");
        assert_eq!(v["entities"][1]["open"], true);
        assert_eq!(v["enums"][0]["name"], "trust");
        assert_eq!(v["relations"][0]["name"], "inParty");
        assert_eq!(v["relations"][0]["tier"], "run", "default tier applied");
        assert!(v["relations"][1]["tier"].is_null(), "derived: no tier (§4)");
        assert_eq!(v["seedFacts"][0]["relation"], "inParty");
        assert_eq!(v["rules"][0]["head"]["relation"], "vibe");
        assert_eq!(v["rules"][0]["body"][0]["kind"], "atom");
    }

    #[test]
    fn plain_document_emits_no_relational_fields() {
        let art = super::compile(&test_input(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n",
        ))
        .unwrap();
        let v = serde_json::to_value(&art).unwrap();
        for k in ["entities", "enums", "relations", "seedFacts", "rules"] {
            assert!(
                v.get(k).is_none(),
                "{k} must be skipped when empty (spec §2)"
            );
        }
    }

    /// Scene text with `character: x, season: 1, episode: 1` (canonical key
    /// `x.s01ep01`, no `episodeId` authored) plus `after_line` appended
    /// verbatim to the frontmatter (e.g. `after: 'visited("y.s01ep01")'`).
    fn raw_scene_with(after_line: &str) -> lute_check::CheckInput {
        test_input(&format!(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n{after_line}\n---\n## Shot 1.\n@narrator: hi\n"
        ))
    }

    fn raw_scene_no_after() -> lute_check::CheckInput {
        test_input("---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n")
    }

    /// A quest-pack doc with two `<quest>` declarations, only the first
    /// (`hasAfter`) carrying an `after` attribute.
    fn raw_quest_pack_with_one_after() -> lute_check::CheckInput {
        test_input(
            "---\nkind: quest\n---\n\n\
             <quest id=\"hasAfter\" follows=\"visited('y.s01ep01')\">\n\
             <objective id=\"o1\" done=\"true\"/>\n\
             </quest>\n\n\
             <quest id=\"noAfter\">\n\
             <objective id=\"o1\" done=\"true\"/>\n\
             </quest>\n",
        )
    }

    #[test]
    fn artifact_emits_prereq_edges_when_after_declared() {
        let input = raw_scene_with("after: 'visited(\"y.s01ep01\")'"); // this scene's key = x.s01ep01
        let art = super::compile(&input).unwrap();
        let v = serde_json::to_value(&art).unwrap();
        assert_eq!(v["prereqEdges"][0]["node"], serde_json::json!("x.s01ep01"));
        assert_eq!(
            v["prereqEdges"][0]["after"],
            serde_json::json!("visited(\"y.s01ep01\")")
        );
    }

    #[test]
    fn quest_pack_emits_one_edge_per_after_quest() {
        let art = super::compile(&raw_quest_pack_with_one_after()).unwrap();
        let v = serde_json::to_value(&art).unwrap();
        assert_eq!(v["prereqEdges"].as_array().unwrap().len(), 1);
        assert_eq!(v["prereqEdges"][0]["node"], serde_json::json!("hasAfter"));
        assert_eq!(
            v["prereqEdges"][0]["follows"],
            serde_json::json!("visited('y.s01ep01')")
        );
    }

    #[test]
    fn artifact_emits_prereq_edge_with_empty_after_verbatim_when_authored() {
        // An authored-but-empty `after: ''` is a PRESENT declaration — the
        // IR emits it verbatim (raw means raw); only `check()`'s own
        // Absent-vs-declared interpretation treats it as no prerequisite,
        // and that interpretation never crosses into this raw IR layer.
        let art = super::compile(&raw_scene_with("after: ''")).unwrap();
        let v = serde_json::to_value(&art).unwrap();
        assert_eq!(v["prereqEdges"].as_array().unwrap().len(), 1);
        assert_eq!(v["prereqEdges"][0]["node"], serde_json::json!("x.s01ep01"));
        assert_eq!(v["prereqEdges"][0]["after"], serde_json::json!(""));
    }

    #[test]
    fn quest_pack_emits_edge_for_empty_after_attribute_present() {
        let art = super::compile(&test_input(
            "---\nkind: quest\n---\n\n<quest id=\"q\" follows=\"\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n",
        ))
        .unwrap();
        let v = serde_json::to_value(&art).unwrap();
        assert_eq!(v["prereqEdges"].as_array().unwrap().len(), 1);
        assert_eq!(v["prereqEdges"][0]["node"], serde_json::json!("q"));
        assert_eq!(v["prereqEdges"][0]["follows"], serde_json::json!(""));
    }

    #[test]
    fn artifact_omits_prereq_edges_when_absent() {
        let art = super::compile(&raw_scene_no_after()).unwrap();
        let v = serde_json::to_value(&art).unwrap();
        assert!(v.get("prereqEdges").is_none()); // skip_serializing_if = Vec::is_empty
    }

    /// dsl 0.8.0 §5: the reserved narrative-time anchor rides the artifact
    /// `state` table exactly as `quest.<id>.state` does — same `quest:<id>`
    /// provenance, `default: null` (skipped), and `type: "narrativeTime"`.
    /// It does NOT append `unset` to a domain (there is none: narrative time
    /// is opaque), which is why `append_unset` stays gated on the `.state`
    /// suffix.
    #[test]
    fn quest_state_table_carries_the_activated_at_anchor() {
        let art = super::compile(&test_input(
            "---\nkind: quest\n---\n<quest id=\"q1\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n",
        ))
        .unwrap();
        let v = serde_json::to_value(&art).unwrap();
        let entry = v["state"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["path"] == serde_json::json!("quest.q1.activatedAt"))
            .expect("the anchor is in the state table");
        assert_eq!(entry["type"], serde_json::json!("narrativeTime"));
        assert_eq!(entry["provenance"], serde_json::json!("quest:q1"));
        assert!(entry.get("domain").is_none(), "opaque: no domain: {entry}");
        assert!(entry.get("default").is_none(), "engine-populated: {entry}");
    }

    /// plugin-system 0.0.1 §6.8 worked-example shape (a plugin-owned `cast`
    /// key, `map<string, record>`): a value that passes `E-FRONTMATTER-SCHEMA`
    /// reaches the compiled envelope verbatim as JSON (0.0.4 §2).
    #[test]
    fn plugin_frontmatter_passthrough_populates_meta_plugin_when_declared_and_active() {
        let mut snap = lute_manifest::core::load_core_snapshot();
        snap.frontmatter.insert(
            "cast".to_string(),
            lute_manifest::types::Type::Map {
                key: Box::new(lute_manifest::types::Type::Str),
                value: Box::new(lute_manifest::types::Type::Record(vec![
                    lute_manifest::types::Field {
                        name: "costume".to_string(),
                        ty: lute_manifest::types::Type::Str,
                        default: None,
                        required: false,
                        shape: None,
                    },
                ])),
            },
        );
        let input = CheckInput::new(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncast:\n  ana:\n    costume: school\n---\n## Shot 1.\n@narrator: hi\n".to_string(),
            "test".into(),
            Mode::Ci,
            lute_check::InputSources::from_parts(
                snap,
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
            ),
        );
        let art =
            super::compile(&input).expect("compiles: plugin-owned key passes E-FRONTMATTER-SCHEMA");
        let v = serde_json::to_value(&art).unwrap();
        assert_eq!(
            v["meta"]["plugin"]["cast"]["ana"]["costume"],
            serde_json::json!("school")
        );
    }

    /// A document that authors no plugin-owned top-level key emits no
    /// `meta.plugin` at all — byte-identical to pre-0.0.4 output.
    #[test]
    fn scene_meta_omits_plugin_when_no_plugin_owned_key_authored() {
        let art = super::compile(&test_input(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n",
        ))
        .unwrap();
        let v = serde_json::to_value(&art).unwrap();
        assert!(
            v["meta"].get("plugin").is_none(),
            "plugin must be skipped when empty: {}",
            v["meta"]
        );
    }

    /// Quest documents get the same treatment as scenes (0.0.4 §2 covers
    /// both kinds).
    #[test]
    fn quest_meta_carries_plugin_owned_keys_too() {
        let mut snap = lute_manifest::core::load_core_snapshot();
        snap.frontmatter
            .insert("questTier".to_string(), lute_manifest::types::Type::Int);
        let input = CheckInput::new(
            "---\nkind: quest\nquestTier: 2\n---\n<quest id=\"q1\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n".to_string(),
            "test".into(),
            Mode::Ci,
            lute_check::InputSources::from_parts(
                snap,
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
            ),
        );
        let art = super::compile(&input).unwrap();
        let v = serde_json::to_value(&art).unwrap();
        assert_eq!(v["meta"]["plugin"]["questTier"], serde_json::json!(2));
    }

    /// Defense in depth for the `compile_with_check` seam: a caller-supplied
    /// `CheckResult` could in principle claim `ok: true` over a document the
    /// real checker would refuse. `plugin_frontmatter` must never trust that
    /// claim — it re-derives ownership from `snapshot.frontmatter` itself, so
    /// a key no active plugin owns can never reach the artifact regardless of
    /// which gate ran.
    #[test]
    fn plugin_frontmatter_excludes_a_key_no_active_plugin_declares_even_if_the_check_gate_is_bypassed(
    ) {
        let input = test_input(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncast:\n  ana:\n    costume: school\n---\n## Shot 1.\n@narrator: hi\n",
        );
        let mut forced = super::check(&input);
        assert!(
            !forced.ok,
            "sanity: the real checker DOES refuse `cast` here (E-META-UNKNOWN-KEY)"
        );
        forced.ok = true;
        forced.diagnostics.clear();
        let art = super::compile_with_check(
            &input,
            forced,
            &lute_manifest::project::IdentityTemplates::default(),
        )
        .unwrap();
        let v = serde_json::to_value(&art).unwrap();
        assert!(
            v["meta"].get("plugin").is_none(),
            "an undeclared key must never leak through even with a forged ok=true result: {}",
            v["meta"]
        );
    }
}
