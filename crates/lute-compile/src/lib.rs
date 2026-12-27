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

mod cel_env;
mod envelope_tables;
mod meta;
mod pipeline;
mod rel_vocab;
mod state_table;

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
pub use state_table::collect_branch_paths;
pub(crate) use state_table::literal_json;

use lute_check::{CheckInput, CheckResult, FoldedEnv, check};
use lute_core_span::Diagnostic;
use lute_manifest::project::IdentityTemplates;
use pipeline::compile_inner;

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
pub const LUTE_IR_VERSION: &str = "0.55.0";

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
        assert_eq!(super::LUTE_IR_VERSION, "0.55.0");
    }

    #[test]
    fn artifact_emits_relational_schema() {
        let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nentities:\n  c: { members: [ana] }\n  npc: { open: engine }\nenums:\n  trust: [low, high]\nrelations:\n  inParty: { args: [c] }\n  vibe: { args: [c, trust], derive: true }\nfacts:\n  - \"inParty(ana)\"\nrules:\n  - \"vibe(X, low) :- inParty(X)\"\n---\n## Shot 1.\n@narrator: hi\n::assert{ inParty(ana) }\n";
        let input = test_input(text);
        let art = super::compile(&input).expect("compiles");
        let v = serde_json::to_value(&art).unwrap();
        assert_eq!(v["lute"], "0.55.0");
        assert_eq!(v["irVersion"], "0.55.0");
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
        test_input(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n",
        )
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
    fn plugin_frontmatter_excludes_a_key_no_active_plugin_declares_even_if_the_check_gate_is_bypassed()
     {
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
