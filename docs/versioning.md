# Versioning policy

Lute is versioned along several **independent** axes. A single "version" number
would conflate things that move at different speeds: the grammar an author
writes against, the binary they install, and the artifact schema an engine
consumes are separate contracts. This document names each axis, says which
change bumps which, and states the pre-1.0 breaking-change policy.

## Axes

The full axes table is generated in [`docs/versioning/versioning.gen.md`](versioning/versioning.gen.md) (source: [`versioning.json`](versioning/versioning.json)):

- [Toolchain](versioning/versioning.gen.md#axis-toolchain)
- [Language](versioning/versioning.gen.md#axis-language)
- [IR](versioning/versioning.gen.md#axis-ir)
- [Event](versioning/versioning.gen.md#axis-event)
- [Capability](versioning/versioning.gen.md#axis-capability)
- [Plugin](versioning/versioning.gen.md#axis-plugin)
- [Player packages](versioning/versioning.gen.md#axis-player-packages)

The axes are **independent in meaning**: a toolchain release need not advance
the language (e.g. a new CLI subcommand or a bug fix), a language delta can
ship under any toolchain version, and the IR version answers a pure
artifact-shape question the grammar never asks. What each number *means* is
the [axes table](versioning/versioning.gen.md); what each number *reads* is the rule below.

The compiled artifact is consistently named the **execution IR** (not
“artifact” or “compiled artifact”) in schemas, CLI contracts, and runtime
documentation. Since 0.32, condition semantics are standard CEL under Lute's
closed profile; consumers MUST NOT implement the retired bespoke condition
semantics.

## Alignment

Aligned as of `0.7.0`, and on every release since: the axes had drifted to
different visible numbers (language/IR `0.6.1`, toolchain `0.2.0`), and the
`0.7.0` release re-aligned them so a single release presents a single number
and users stop reconciling three. That is now the standing rule, and it has no
exceptions:

> **Every release re-aligns every visible axis number to that release's
> number.**

An axis that did not substantively change still moves. If a release leaves the
artifact shape untouched, the IR number becomes the release number anyway and
the [changelog](../CHANGELOG.md) says so explicitly: naming the bump a
**no-op for consumers**, so the number moved but the contract did not. "This
axis did not really change" is a fact for the changelog to record. It is never
a reason to hold a number back, and the axes are not permitted to drift apart
again.

Alignment is a **presentation guarantee, not a merge of the axes.** Each axis
in the table still means exactly what it says, and each still bumps for its own
reason: `irVersion` remains the artifact-schema contract an engine gates on,
`luteVersion:` remains the grammar contract the checker enforces, and the
toolchain version remains the thing you pin in CI. Alignment guarantees only
that the numbers you *read* on a given release match, so "which `0.10.0`?" is
never a question. Read the changelog to learn which axes changed
substantively; read the numbers only to learn which release you are on.

`0.8.0` kept the alignment: it advanced the language (a new core directive, a
new `after:` primitive, a narrowed `state:` rule), the IR (a new `end` command
kind plus append-only fields), and the toolchain together.

**`0.10.0` aligns all three axes at `0.10.0`, and every one of them earned it.**
The language changes
([`proposals/scenario-dsl/0.10.0.md`](proposals/scenario-dsl/0.10.0.md)) restrict
what a document may be: thirteen of them, three able to redden a document that
checks clean under `0.9.0`. The toolchain release carries them plus thirteen
tooling fixes. And the IR shape **moves for the first time since `0.8.0`**:
`Provenance.reason` becomes `Provenance.explanation`
(`schemas/lute-ir-0.10.schema.json`), because the old name collided with
`end.reason` (an opaque author token a host dispatches on) while this field is
human-readable English the compiler wrote. `capabilityVersion` changes too:
`W-INJECT-CONFLICT` leaves the code set and eleven codes join it.

That has one real cost, and hiding it would be worse than paying it. The
[runtime contract](runtime/execution-model.md#version-negotiation) requires an
engine to **refuse** an artifact whose `irVersion` major.minor is newer than
the one it implements, so an engine built against IR `0.9` refuses every
`0.10.0` artifact until it widens that gate. Unlike the `0.9.0` bump, widening
is not the *entire* migration: an engine that reads the injection provenance
stamp must also rename `reason` to `explanation`. That rename is the only edit
beyond the gate.

Release `0.10.1` aligns all three axes at `0.10.1`, and none of them earned it. That
is the alignment rule working as written rather than a defect in it: the release
is two toolchain fixes (`lute test` gains the `--project` resolution its
sibling commands already had, and an `assetKind` segment declared with a `Type`
outside the closed segment production is rejected at plugin load instead of
enforcing nothing) and the language and IR numbers move because the rule says
they move. Language `0.10.1` is byte-for-byte `0.10.0` semantics
([`proposals/scenario-dsl/0.10.1.md`](proposals/scenario-dsl/0.10.1.md), written
for the same reason `0.7.0`'s was: a language version absent from the spec stack
cannot be told apart from one nobody recorded).

This release costs a consuming engine nothing. The runtime contract gates on
`irVersion` **major.minor**, and `0.10.1` shares `0.10` with `0.10.0`, so an
engine that accepts a `0.10.0` artifact accepts a `0.10.1` artifact with no
edit. For the same reason `schemas/lute-ir-0.10.schema.json` keeps its name and
its `$id`: the schema file tracks the gated `major.minor`, not the release
number, which is why `0.7.0` renamed its schema and this release does not.

Release `0.10.2` aligns all three axes at `0.10.2`, and this time the IR is the one
that earned it; the language did not. Inverse of `0.10.1`: the release adds
`meta.plugin` to the compiled artifact envelope (`SceneMeta`/`QuestMeta`), a
checker-validated, plugin-owned frontmatter key folded into the artifact
instead of discarded at compile time (`crates/lute-compile`, plugin-system
[`plugin-system/0.0.4.md`](proposals/plugin-system/0.0.4.md)). Language
`0.10.2` is byte-for-byte `0.10.1` (== `0.10.0`) semantics
([`proposals/scenario-dsl/0.10.2.md`](proposals/scenario-dsl/0.10.2.md)).

**Additive, so this one costs a consuming engine nothing either, but a
strict-schema validator gains an admitted field.** The runtime contract still
gates on `irVersion` **major.minor**, and `0.10.2` shares `0.10` with
`0.10.0`/`0.10.1`, so an engine that accepts a `0.10.0`/`0.10.1` artifact
accepts a `0.10.2` artifact with no edit: `plugin` is a new object key a
permissive JSON reader simply does not ask for.
`schemas/lute-ir-0.10.schema.json` keeps its name and its `$id` for the same
reason `0.10.1`'s did (the file tracks the gated `major.minor`, not the
release number), but its CONTENT does move this release: `sceneMeta` and
`questMeta` each gain a `plugin` property, so a consumer that validates
strictly against the published schema (rather than merely parsing
permissively) now admits the field instead of rejecting it under the schema's
`additionalProperties: false`.

**`0.11.0` aligns all three axes at `0.11.0`, and only the toolchain earns
it.** A new `schedule.yaml` project-file layer (clock, lanes, guarded
placements, static route-space checks) and a new `lute play` command that
chains a schedule into one reviewer-facing, whole-project transcript
(`--coverage` for corpus review-gap reporting), plus two bug fixes in the
shared reference runner (a compiled `<when is=…>` match arm now reads its
structured `expr` instead of always falling through to `otherwise`; a hub
whose scripted decisions run out with an eligible option remaining now halts
incomplete instead of silently converging): all toolchain, none of it
language or IR. Language `0.11.0` is byte-for-byte `0.10.2` (== `0.10.1` ==
`0.10.0`) semantics
([`proposals/scenario-dsl/0.11.0.md`](proposals/scenario-dsl/0.11.0.md)).

**Unlike `0.10.1`/`0.10.2`, this one is not free for a consuming engine: the
IR's `major.minor` itself moves, even though its content does not.** The IR
carries no shape change AND no content change: nothing about the compiled
artifact is different from `0.10.2`. But `0.10.1` and `0.10.2` both stayed
inside `0.10`, and `0.11.0` does not: the alignment rule moves every visible
axis on every release, and this time that move crosses the `major.minor`
boundary the runtime contract actually gates on. An engine implementing IR
`0.10` **must widen its gate to `0.11`** before it will accept a `0.11.0`
artifact at all, and that widening is the *entire* cost: there is no field
to add, rename, or start reading once it does. Per the `0.7.0` precedent (a
`major.minor` move renames the schema file even with no shape change, because
the file tracks the gated `major.minor` rather than the release number),
`schemas/lute-ir-0.10.schema.json` is renamed to
`lute-ir-0.11.schema.json`: later re-stamped along the same rule and now
published as `lute-ir-0.32.schema.json` in the 0.32 release
(`$id` updated to match; body otherwise byte-identical to `0.10.2`'s).
`schedule.yaml` itself stays deliberately outside every one of these axes (no `kind:`, no `luteVersion:`, no capability fold) so none of this release's
real, substantive work is what moved the IR number; the number moved because
alignment always moves it, and this file's `0.7.0`-set precedent decided long
ago that a `major.minor` move earns a rename regardless of why it happened.

**`0.13.0` aligns all three axes at `0.13.0`; the toolchain and the language
earn it, and the release retires the gate-widening tax the two previous
paragraphs kept paying.** The toolchain gains the lint layer (`lute lint`,
`lute.lint.yaml`, plugin `lints` exports in
[`plugin-system/0.0.5.md`](proposals/plugin-system/0.0.5.md), deliberately
excluded from the capability snapshot, so `capabilityVersion` does not move)
and `lute tag --force`. The language gains one universal frontmatter key,
`codesLocked:`
([`proposals/scenario-dsl/0.13.0.md`](proposals/scenario-dsl/0.13.0.md)).
The IR is a pure restamp again, and that recurrence is the point: `0.11.0`
and `0.12.0` each forced every consuming engine to widen a `major.minor`
gate to accept artifacts nothing in which had changed. As of `0.13.0` the
[runtime contract](runtime/execution-model.md#version-negotiation) gates on
**MAJOR only**: minor and patch are compatible-by-default (fields append-only
within a major line, unknown fields ignored), and the hard error that
actually protects an engine from a newer artifact is an unknown command
`kind`, not the version number. A pre-1.0 breaking IR change (the `0.10.0`
provenance rename remains the only one) is called out in the changelog and
the schema rather than fenced by the gate. The schema file keeps its
per-release rename (`lute-ir-0.12.schema.json` → `lute-ir-0.13.schema.json`)
with a revised rationale: it tracks the published release line for strict
validators, no longer the gated boundary.

**`0.14.0` aligns all three axes at `0.14.0`, and all three earn it: the
first time since the rule was written.** The language gains subquests: a
parent objective names a child quest (`<objective quest="childId"/>`) and
the child's completion IS that objective, with derived failure in both
directions and the activation refinement the reference implies
([`proposals/scenario-dsl/0.14.0.md`](proposals/scenario-dsl/0.14.0.md);
four new diagnostics, tree-not-DAG project shape). The IR moves additively:
`ObjectiveEntry` gains `quest`, omitted when unauthored, so non-subquest
artifacts stay byte-identical, and the `0.13.0` MAJOR-only gate means this
is the first minor IR move that costs a consuming engine **nothing**, the
exact case the gate change was made for. The toolchain carries both plus a
reference-runner fix (lifecycle handlers were fired by event name alone
across every quest in a multi-quest artifact; they now fire only for their
own enclosing quest, which is what quest-lifecycle.md always said).
`capabilityVersion` does not move (no `lute.core` export changes). The
schema file renames per release line
(`lute-ir-0.13.schema.json` → `lute-ir-0.14.schema.json`) and its content
gains the `quest` property on the objective entry.

**`0.15.0` aligns all three axes at `0.15.0`, and language and IR earn it:
the toolchain carries them plus a clippy-1.96 lint-debt cleanup.** The
language gains authored scene identity: one new scene frontmatter key
`id:` becomes the canonical scene key wherever the derived
`{character}.{episodeId}` join was consumed today (lineId prefix,
`visited()`/connectivity, `prereqEdges`, `project.index.json`, the runtime
visited-set), and with `id:` present the four legacy identity keys
(`character`/`season`/`episode`/`episodeId`) demote from required to
optional; a second new frontmatter key `extra:` lands on scene and quest
roots as a free descriptive block (open mapping of scalars or flat
scalar-lists, carried verbatim into `meta.extra`, read by no checker,
compiler, or runtime rule); three new diagnostics `E-META-ID` /
`E-META-VALUE` / `W-META-LEGACY`, `E-META-MISSING` narrowed to fire only
when the merged frontmatter lacks `id:`, and `E-CONN-EPISODE-ID-DUP`'s
message generalized to name the *canonical scene id*
([`proposals/scenario-dsl/0.15.0.md`](proposals/scenario-dsl/0.15.0.md)).
The IR moves additively under `0.13.0`'s MAJOR-only gate: `SceneMeta.id`
is required (always the resolved canonical key), the four legacy identity
fields become optional (emitted when the source supplies them), and both
`SceneMeta` and `QuestMeta` gain an optional `extra` block (omitted when
empty); an untouched pre-0.15 corpus's artifacts differ from their 0.14
equivalents only by the added `meta.id`, so a `0.14` engine parses a
`0.15.0` artifact unchanged and simply does not ask for the added key.
`capabilityVersion` does not move (no `lute.core` change, no grammar
production change). The schema file renames per release line
(`lute-ir-0.14.schema.json` → `lute-ir-0.15.schema.json`, since renamed
forward again and not a file in the repo today): its
content gains the `sceneMeta.id` requirement, demotes the four legacy
identity keys to optional, and adds the `extra` property on both
`sceneMeta` and `questMeta`.

**`0.15.1` aligns all three axes at `0.15.1`, and none of them earned it.**
That is the alignment rule working as written, exactly `0.10.1`'s pattern:
the release is toolchain, and the language and IR numbers move because the
rule says they move. Language `0.15.1` is byte-for-byte `0.15.0` semantics
([`proposals/scenario-dsl/0.15.1.md`](proposals/scenario-dsl/0.15.1.md)),
and the IR carries no shape or content change (no field added, renamed,
moved, or retyped).

**The toolchain change is packaging only: the LSP joins the npm
distribution.** `@lute-lang/lute` gains a second `bin` entry, `lute-lsp`
(a `lsp-bin.js` launcher that resolves the platform-specific core package
and dispatches to its `lute-lsp` executable, symmetric with the existing
`lute` launcher), and every per-platform `@lute-lang/lute-core-<platform>`
package now carries both binaries. Downstream editors can spawn the
language server through the same install the CLI already uses, via a
`bunx @lute-lang/lute-lsp` route symmetric with `bunx @lute-lang/lute`.

This release costs a consuming engine nothing. The runtime contract
has gated on IR MAJOR only since `0.13.0`, and `0.15.1` shares its
major with `0.15.0`, so an engine that accepts a `0.15.0` artifact
accepts a `0.15.1` artifact with no edit. For the same reason
`schemas/lute-ir-0.15.schema.json` keeps its name and its `$id` (the
file's `0.15.x` title already covers `0.15.1`, and the schema body is
byte-identical to `0.15.0`).

**`0.16.0` aligns all three axes at `0.16.0`, and language and IR earn it:
the toolchain carries them.** The language gains declarative rewards: one
new self-closing element, `<reward kind= target= amount= when= on=/>`,
legal only as a direct child of `<quest>` or `<objective>`, with
`amount` admitting an integer scalar (negatives real) or the new range
literal `N..M`. Two new diagnostics `E-REWARD-ATTR` (shape) and
`E-REWARD-KIND` (vocabulary, fires only when a plugin declares
`rewardKinds:`); `reward.when` joins the ordinary CEL-slot registry
(profile, `E-MAYBE-UNSET`, unset-sentinel guards, LSP hover / fill).
A plugin manifest MAY export `rewardKinds:`: a map of kind id →
contract (optional `target` provider domain, optional extra attr
schema); it folds into the capability snapshot as a guarded, sorted
section so a populated vocabulary moves `capabilityVersion` while the
empty core section hashes byte-identically. Engine rules land in
[`docs/runtime/quest-lifecycle.md`](runtime/quest-lifecycle.md), the
reference runner and `lute trace` emit deterministic `grant`
transcript events at each fresh transition (§3 D-D); the range is
data, not a roll, the reference runtime carries `N..M` verbatim and
the engine resolves it
([`proposals/scenario-dsl/0.16.0.md`](proposals/scenario-dsl/0.16.0.md)).
The IR moves additively under `0.13.0`'s MAJOR-only gate:
[`ir::QuestCmd`](../crates/lute-compile/src/ir/quest.rs) and
[`ir::ObjectiveEntry`](../crates/lute-compile/src/ir/quest.rs) each gain an
optional `rewards` array of the new [`ir::RewardEntry`](../crates/lute-compile/src/ir/reward.rs)
(both `skip_serializing_if = "Vec::is_empty"`, so a rewardless
document is byte-identical to its `0.15.1` artifact plus the version
strings; `RewardEntry` carries `kind`, optional `target`, exactly one
of `amount` / (`amountMin` + `amountMax`) after amount defaulting,
optional `when`, and `on: "failed"` only on a quest-level entry). A
`0.15` engine parses a `0.16.0` artifact unchanged and simply does
not ask for the added arrays. `capabilityVersion` does not move for
any project without a `rewardKinds:`-declaring plugin (guarded
snapshot section); the tree-sitter grammar gains the `reward`
production (a grammar regeneration, not a capability restamp). The
schema file renames per release line
(`lute-ir-0.15.schema.json` →
`lute-ir-0.16.schema.json`):
its content gains the `rewardEntry` definition and the two `rewards`
arrays.

**`0.17.0` aligns all three axes at `0.17.0`, and the toolchain earns it;
language and IR are alignment restamps.** The toolchain gains two related
author-time services. The checked continuation compiler accepts append-only
ordinary shot-body text against a frozen, checked scene template and emits
complete ordinary `Artifact` snapshots after each accepted unit; the
`compile-stream` CLI exposes that lifetime as flushed NDJSON
([`proposals/scenario-dsl/0.17.0.md`](proposals/scenario-dsl/0.17.0.md);
[`runtime/incremental-continuations.md`](runtime/incremental-continuations.md)).
Generic capability permissions let trusted project and host policy narrow
directives, scalar-state writes, fact writes, bridge operations, declarative
rewards, and quests; the layers compose conjunctively and the compiler rechecks
the effective ceiling before lowering
([`proposals/plugin-system/0.0.6.md`](proposals/plugin-system/0.0.6.md);
[`runtime/capability-permissions.md`](runtime/capability-permissions.md)).

Neither feature changes the ordinary source grammar or static semantics, and
neither changes the artifact shape. Continuation units pass through the
existing whole-document checker/compiler and emit ordinary artifacts;
permission policy only rejects capabilities that the already-resolved document
would otherwise use. Language `0.17.0` is therefore byte-for-byte `0.16.0`
grammar and semantics, and IR `0.17.0` adds, removes, renames, moves, and
retypes no field or command. The schema file still renames per release line
(`lute-ir-0.16.schema.json` →
`lute-ir-0.17.schema.json`); only `$id`
and title are restamped. Under the MAJOR-only runtime gate, a consumer needs no
schema migration. A restrictive effective permission policy participates in
`capabilityVersion`; an unrestricted project preserves its prior hash
byte-for-byte.

**`0.17.1` aligns all three axes at `0.17.1`, and none of them earned it.**
`0.10.1`'s and `0.15.1`'s pattern again: the release is toolchain (a
repository-hygiene rewrite that renames example cast/project identifiers to
neutral, same-length names and drops a non-normative adoption assessment) and
the language and IR numbers move because the rule says they move. Language
`0.17.1` is byte-for-byte `0.17.0` semantics
([`proposals/scenario-dsl/0.17.1.md`](proposals/scenario-dsl/0.17.1.md)); the
IR carries no shape or content change, and
`schemas/lute-ir-0.17.schema.json` keeps its name and `$id`.

Release `0.17.2` aligns all three axes at `0.17.2`, and the IR earns the move. The
toolchain adds optional owner metadata to passthrough `kind: "plugin"` records.
The resolved plugin package id is emitted as `plugin`, alongside the authored
`tag`, so hosts can dispatch extension records by `(plugin, tag)`. Declarative
presentation directives continue to lower to stable core record kinds such as
`background` and `sprite`. The source grammar and static semantics are unchanged
([`proposals/scenario-dsl/0.17.2.md`](proposals/scenario-dsl/0.17.2.md));
the plugin contract is normative in
[`proposals/plugin-system/0.0.7.md`](proposals/plugin-system/0.0.7.md).
The field is append-only within the `0.17` IR line, and `capabilityVersion`
does not move because active plugin ids and versions already identify the owner
set.

**`0.18.0` aligns all three axes at `0.18.0`; the language earns the move.**
`<when is="…">` gains inclusive numeric range literals (`N..M`, `N..`, `..M`,
signed decimal bounds, freely mixed with other literals in one alternation) and
a subject declared `number` becomes a coverage-checkable domain: interval union
over the reals, so `E-NONEXHAUSTIVE` names the first uncovered gap and
`E-ARM-DEAD` / `W-OVERLAP-ARMS` / `W-OTHERWISE-DEAD` become interval-aware.
Two new diagnostics join the code set: `E-WHEN-RANGE` (a malformed or empty
range literal) and `W-WHEN-TEST-LITERAL` (a `test` guard that is only a literal
comparison `is=` can express), whose `migrate` fixit `lute fix` applies
unprompted because the rewrite provably preserves meaning
([`proposals/scenario-dsl/0.18.0.md`](proposals/scenario-dsl/0.18.0.md)).
The IR carries no shape change: a range arm lowers to the existing `>=` / `<=`
/ `&&` comparison operators in `MatchArm.expr`, so no field, operator, or
record kind moves, and a document without ranges compiles byte-identically
apart from the version strings. The IR restamps per the alignment rule, and
the schema file renames per release line (`lute-ir-0.17.schema.json` →
`lute-ir-0.18.schema.json`); only `$id`
and title are restamped. Engines gate on MAJOR, so nothing widens.
`capabilityVersion` does not move; the tree-sitter `when_literal` token widens
to lex every range shape: a grammar regeneration, not a capability restamp.

**`0.19.0` aligns all three axes at `0.19.0`; the language and the IR both earn the move.**
The language gains a third document kind, `kind: lore`, whose top level is a
set of `<entry>` declarations: content the engine looks up (an item
description, a found note, an inscription, a codex page, a bark) rather than
plays in sequence. Entry bodies admit content lines, `<match>`, `::set`,
`::assert`, and `::retract`; knowledge is revealed with the ordinary
`::assert`; every entry has the reserved, engine-written `entry.<id>.read`
path; and effects apply on the first read only. Quest and lore documents may
name their bundle with a document `id:`, and a lore document may declare a
`series:` ordered by position in the file. New diagnostics are
`E-ENTRY-ATTR`, `E-ENTRY-ID-DUP`, `E-ENTRY-SERIES-ORDER`, and
`W-ENTRY-REF-UNKNOWN`; `E-META-ID` and `E-CONN-EPISODE-ID-DUP` extend to the
new document ids
([`proposals/scenario-dsl/0.19.0.md`](proposals/scenario-dsl/0.19.0.md);
engine contract [`runtime/lore-entries.md`](runtime/lore-entries.md)). The IR
change is additive: a new artifact `kind: "lore"` with `LoreMeta`, a new
`entry` command record carrying the resolved `series` / `order`, optional
`QuestMeta.id`, and `ProjectIndex.entries`. Scene artifacts, and quest
artifacts without an authored `id:`, compile byte-identically apart from the
version strings. The schema file renames per release line
(`lute-ir-0.18.schema.json` →
`lute-ir-0.19.schema.json`) and gains
`loreMeta`, `entryCmd`, `questMeta.id`, and the index rows. Engines gate on
MAJOR, so nothing widens: a scene/quest consumer is unaffected, and one without
lore support rejects `kind: "lore"` as it rejects any unknown artifact kind.
`capabilityVersion` does not move (no core vocabulary is added); the
tree-sitter grammar gains a top-level `entry` production: a regeneration, not
a capability restamp.

**`0.20.0` aligns all three axes at `0.20.0`; the language earns the move.**
`check-project` gains fact envelopes: every relational query (`holds(…)`,
`count(…)`) in a guard slot is decided **impossible**, **guaranteed**, or
**possible** from a project-wide, argument-level *may* set (every ground fact
any seed, live assert, rule, or reserved relation can produce) and a
path-sensitive *must* set (the monotone facts true on every route to the slot,
within a document and across the `after:` graph). The verdict feeds the
existing decision procedure, so a dead relational guard reports through the
code its slot already owns (`E-ARM-DEAD`, `E-OBJECTIVE-UNSATISFIABLE`,
`E-QUEST-UNREACHABLE`, `W-OBJECTIVE-HIDDEN`) plus the new
`E-ENTRY-UNREACHABLE` for a lore entry `when` that can never hold; a guaranteed
query inside a guard is the new `W-FACT-GUARANTEED`. `W-UNPROVEN-RELATIONAL`
is removed, and naming it in `--deny` is a usage error, the `W-INJECT-CONFLICT`
(`0.10.0`) precedent
([`proposals/scenario-dsl/0.20.0.md`](proposals/scenario-dsl/0.20.0.md)).
No grammar changes. The IR carries no shape change (the analysis is static
semantics only) so every document compiles byte-identically apart from the
version strings; the IR restamps per the alignment rule, and the schema file
renames per release line (`lute-ir-0.19.schema.json` →
`lute-ir-0.20.schema.json`); only `$id`
and title are restamped. Engines gate on MAJOR, so nothing widens.
`capabilityVersion` does not move, and the tree-sitter grammar is unchanged.

**`0.21.0` aligns all three axes at `0.21.0`; the language and the IR both
earn the move.** A project names **occasions**, engine moments at which a
story beat may be chosen (a hub visit, entering a room, talking to an NPC),
and a scene or lore entry becomes a **beat** by answering one: scene
frontmatter `on:` / `target:` / `when:` / `priority:` / `once:`, entry
attributes `on=` / `priority=` beside the existing `when` / `target`. A plugin
manifest may export `occasions:` (`select: first | all`, `target: true`); once
any resolved plugin declares them, occasion names are checked. New codes:
`E-BEAT-ATTR`, `E-OCCASION-UNKNOWN`, `E-BEAT-UNREACHABLE`, and the
`check-project` warning `W-BEAT-SHADOWED`. `schedule.yaml` (the `0.11.0`
clock / lane / placement layer) is removed with every `E-SCHED-*` /
`W-SCHED-*` code, and `lute play` is rebuilt on raised occasions, driving
quest lifecycles. Quests meet scenes and occasions: `visited('<scene id>')`
becomes legal in every condition slot, `<objective on="<occasion>">` judges an
objective only when its occasion is raised, and `::accept{quest}` accepts an
accept-driven quest from a scene (new code `E-ACCEPT-TARGET`)
([`proposals/scenario-dsl/0.21.0.md`](proposals/scenario-dsl/0.21.0.md)). The
IR change is additive: `SceneMeta.beat`, `EntryCmd.on` / `priority`,
`ProjectIndex.beats`, and `ObjectiveEntry.on`, each omitted when absent, plus
a new `accept` record; a `visited()` slot carries `raw` only, like
`holds()`. Scene, quest, and lore artifacts that use none of it compile
byte-identically apart from the version strings. The
schema file renames per release line (`lute-ir-0.20.schema.json` →
`lute-ir-0.21.schema.json`, since renamed) and gains
`sceneBeat`, the entry fields, the `indexBeat` row, `objectiveEntry.on`, and
`cmdAccept`. Engines gate on MAJOR, so nothing widens: an engine without beat
support ignores the new fields, and one that predates `accept` rejects that
record as any unknown kind.
`capabilityVersion` moves only for a project that installs an
`occasions:`-declaring plugin (a guarded, sorted snapshot section, the
`rewardKinds` precedent); the tree-sitter grammar is unchanged.

**`0.21.1` aligns all three axes at `0.21.1`, a patch on the `0.21` line; the
toolchain earns it, and the language and IR each carry a small, compatible
move.** The release closes a class of silent wrong answers: checks that
accepted a defect and then shipped the wrong thing now report it. The
language adds no syntax, but its static semantics tighten:
`quest.<id>.state` reads as an always-assigned lifecycle enum (new warning
`W-QUEST-STATE-ISSET`); a def body passes the CEL profile gate; a def in a
directive attribute folds to its literal or is the new `E-ATTR-DEF-DYNAMIC`;
a `{{@def}}` that cannot be inlined is the new `E-INTERP-DEF`; `<quest>`,
`<objective>`, and `<on>` close their attributes (`E-UNKNOWN-ATTR`); a
single-quoted attribute value is the new `E-ATTR-QUOTE`; a `<when is=… test=…>`
arm covers only what both prove; and a line whose whole text is `@name` draws
the new `W-TEXT-LOOKS-LIKE-REF`. At project scope, `check-project` now runs
the compile and the single-snapshot gate (`E-CAPABILITY-MISMATCH`), expanded
component lines are checked for duplicate `lineId`s (`E-DUP-LINE-CODE`), and
the new `E-DUP-VOICEKEY` refuses a `voiceKey` carried by lines with different
text. Because the default template `{speaker}-{code}` has no `{prefix}`,
**every multi-scene project on the default voice-key template fails
`E-DUP-VOICEKEY` until it pins `identity.voiceKey:
"{prefix}.{speaker}-{code}"`**; the default itself is unchanged until
`0.22.0`. `lute test` fails an incomplete trace unless the test expects
`exit: incomplete`. The IR change is additive: a `ref` placeholder gains
`expr`, the referenced def body inlined as a `{raw, expr}` CEL pair so an
engine can render `{{@def}}` without a defs table. The field is optional in
the schema, so `0.21.0` artifacts stay valid, and
`schemas/lute-ir-0.21.schema.json`
keeps its name and `$id` (the `0.17.1` / `0.17.2` precedent for a patch on
one line). Some artifacts change content without changing shape: a
`<when is="unset">` arm compiles to `== "unset"`, a `\"` in an attribute value
is stored as `"`, a constant def in an attribute is written as its literal.
Engines gate on MAJOR, so nothing widens. `capabilityVersion` does not move,
and the tree-sitter grammar is unchanged.

**`0.22.0` aligns all three axes at `0.22.0`; the language and the IR both
earn the move, and the release is breaking for compiled identity.** The
play/test harness can now stand in for the engine
([`proposals/scenario-dsl/0.22.0.md`](proposals/scenario-dsl/0.22.0.md)): a
`lute play` script writes engine-owned state and facts with `engine:` steps,
starts from a save (`visited:`, `presented:`, `quests:`, `entriesRead:`),
varies decisions per step, fires world events, and asserts with `expect:`;
`lute test` runs every play that carries an `expect:`; and `lute trace`,
`lute test` and `lute play` apply the project's seed facts and Datalog rules
by default (`derive: false` / `--no-derive` restores the `0.21` answer). The
language gains run boundaries (`<quest tier="run">`, entry-beat
`once="run" | "user"`, and the reserved user-tier `entry.<id>.everRead`), a
`state:` declaration's `owner: engine` (new `E-ENGINE-OWNED-WRITE`), occasion
target domains (`target: { prefix, entity }`, checked through `E-BEAT-ATTR`),
path-sensitive `W-STAGE-ABSENT`, and the new warnings `W-QUEST-HANDLER-DEAD`,
`W-BEAT-PRIORITY-TIE`, and `W-BEAT-ONCE-RUN-USER`. The IR change is additive
in shape, `QuestCmd.tier` (omitted for the default `user`) and
`EntryCmd.once`, also on the `ProjectIndex.beats` entry rows, and the schema
file renames per release line (`lute-ir-0.21.schema.json` →
`lute-ir-0.22.schema.json`, since renamed), gaining
`cmdQuest.tier` and `entryCmd.once`. **Two identity changes alter compiled
content:** the default `voiceKey` template becomes `{prefix}.{speaker}-{code}`
(the `0.21` default collided across documents), and a line expanded from a
component is addressed `{prefix}.{component}#{n}.{speaker}_{code}`, `n` being
the host's 1-based `::use` ordinal of that component. A project that
recorded audio against the old keys pins `identity: { voiceKey:
"{speaker}-{code}" }`; one that already pinned the prefixed template is
unchanged; localization and voice manifests of documents that `::use`
components must be re-exported. No `lute fix` migration applies: the pin is
the migration. The quest `tier` default (`user`) keeps every existing quest's
persistence. Engines gate on MAJOR, so nothing widens. `capabilityVersion`
moves only for a project whose occasions declare a target domain (`target:
true` keeps its `0.21` stamp), and the tree-sitter grammar is unchanged.

**`0.23.0` aligns all three axes at `0.23.0`; the language and the IR both
earn the move, the IR additively.** Once a story is selected by occasions, a
writer needs overviews
([`proposals/scenario-dsl/0.23.0.md`](proposals/scenario-dsl/0.23.0.md)):
`lute beats` prints each occasion's beat ladder with the `check-project`
verdicts, `lute calendar` evaluates play's own eligibility over a grid of
state values from a save, and `lute scenario knowledge` traces every
fact-guarded condition to its producers. The language gains objective
deadlines (`<objective by>`) and targets (`<objective on target>`), occasion
`select: sequence` and the `also: true` side beat, scene-like `<beat>` blocks
in lore documents (canonical id `<document id>.<beat id>`), `<hub prompt>`,
interpolated component `string` params, the reserved read-only
`prev.run.<path>`, a checked cast (new `E-CAST-UNKNOWN`), reward kinds that
credit a state path (new `W-REWARD-DOUBLE-CREDIT`), and `check-project
--wip`. The condition decider now reasons per path across conjunctions and
disjunctions, so contradictions that used to pass are reported
(`E-BEAT-UNREACHABLE`, `E-ENTRY-UNREACHABLE`, `E-ARM-DEAD`,
`E-OBJECTIVE-UNSATISFIABLE`): the one way a 0.22-clean project can redden.
The IR change is additive: a new `beat` command heads each bundle beat's
addressing unit in a lore artifact, and `BeatIr.also`, `ObjectiveEntry.by` /
`target`, `HubCmd.prompt`, `RewardEntry.credits`, and the index beat row's
kind `bundle`, `when`, and `title` are optional. The schema file renames per
release line (`lute-ir-0.22.schema.json` →
`lute-ir-0.23.schema.json`, since renamed), gaining
`cmdBeat` and those fields. Artifacts that use none of it compile
byte-identically apart from the version strings; `prev.run.*` is not an IR
state row. Engines gate on MAJOR, so nothing widens; an engine without
bundle beats rejects a lore artifact that carries a `beat` record (unknown
`kind`). `capabilityVersion` moves only for a project that declares
`select: sequence`, a plugin cast, or a crediting reward kind, and the
tree-sitter grammar gains `<beat>`.

**`0.23.1` aligns all three axes at `0.23.1`, a patch on the `0.23` line; the
toolchain earns it, the language carries a small compatible move, and the IR
moves no shape.** A second dogfood round over three games found `lute trace`,
`lute test` and `lute play` answering one question three ways; they now agree
with each other and with the runtime contract. The runtime contract itself
settles two orders: raising an occasion first fires a same-named declared
world event (every active quest's `<on event>` handlers, once) and then judges
its `on=` objectives, and an `on=` objective's `by` deadline is judged only
there, right after its `done`. `lute play` ends only the presentation a
`::end` runs in (a step `end: true` ends the play), and trace and test apply
reward `credits:` and objective bodies as play does. The language adds no
syntax, but its static semantics tighten and sharpen: a subquest whose `tier`
differs from its parent's is the new `E-QUEST-TIER-MIX`; a match arm narrows
its subject, so reads after an arm that takes every unset value are no longer
`E-MAYBE-UNSET`; a negation over a stably derived fact is decided; mis-nested
`<entry>` / `<beat>` / `<quest>` blocks report one `E-UNCLOSED-TAG`; and
`W-BEAT-ONCE-RUN-USER` fires only on a defaulted `once`. An occasion target
domain may narrow to a member subset (`members:`), which moves
`capabilityVersion` only for a snapshot that declares one. The IR shape does
not move, so
`schemas/lute-ir-0.23.schema.json`
keeps its name and `$id` (the `0.21.1` precedent). One content change: an
untagged component line takes the code `lute tag` would write before a
param-scoped `<match>` folds, so a line in a non-first arm gets a new
`lineId` / `voiceKey` once; the one `lute tag` persists. Engines gate on
MAJOR, so nothing widens, and the tree-sitter grammar is unchanged.

**`0.24.0` aligns all three axes at `0.24.0`; the language and the IR both
earn the move, the IR additively.** A third dogfood round over four games (a
mystery, a roguelike, a day-clock VN, a party RPG) asked for time, quest
structure and parties
([`proposals/scenario-dsl/0.24.0.md`](proposals/scenario-dsl/0.24.0.md)). A
schema may declare one `clock:` over two `owner: engine` paths: content reads
the reserved `clock.index` / `clock.weekday` / `clock.weekdayLabel`, beats
take `once: day` / `once: slot`, and `lute play` gains `advance:` and
`include:` steps. Quests gain `activate="accept"` subquests, `complete="any"`
alternatives that fail the rest as `superseded`, a place-bound `until=`
beside a `by=` that is now judged at every settle (new
`W-DEADLINE-BEFORE-DONE` for content written for the old rule), the
read-only `quest.<id>.failedBy` / `objectives.<o>.failed`, `<on target>`,
`::accept{at="nextRun"}` and occasion `judge: before`. Entities gain
sub-kinds and entity-indexed `per:` state; a cast entry may declare
`present:` (new `W-CAST-ABSENT`) and `emotions:`; components may write state
(`effects: true`) and take `speaker` params; and `::clear`, integer `%`, a
guarded `::set{… when}`, `{{x:ordinal}}`, enum display labels, `_` in rule
bodies and `countDistinct` join the core. A plugin call's result is answered
by `bridges:` in play, test and trace, no longer by a `scene.*` seed. Guards
now narrow consistently (a beat's `when:` holds throughout its body, so an
arm it rules out is `E-ARM-DEAD` and exhaustiveness reads the same narrowed
domain) the way a 0.23-clean project can redden. The IR change is additive:
an optional `clock` on the artifact and project index, beat and entry `once`
`day` / `slot`, `ObjectiveEntry.until`, `QuestCmd.activate` / `complete`,
`OnCmd.target`, `AcceptCmd.applies`, placeholder `format`,
`StateEntry.labels`, and the CEL op `%`. The schema file renames per release
line (`lute-ir-0.23.schema.json` →
`lute-ir-0.24.schema.json`, since renamed).
Artifacts that use none of it compile byte-identically apart from the version
strings and the capability stamp, which moves for every document because
`lute.core` gains `::clear`. Engines gate on MAJOR, so nothing widens, and
the tree-sitter grammar is unchanged.

**`0.25.0` aligns all three axes at `0.25.0`; the language and the IR both
earn the move, the IR additively.** The items the 0.24.0 pre-release review
left open, each closing a workaround a round-3 author still carried
([`proposals/scenario-dsl/0.25.0.md`](proposals/scenario-dsl/0.25.0.md)). A
relation may declare `excludes:`: the relations it never holds together with
on the same arguments: `check-project` reads a guard that needs both as dead
and a negation as following, an `::assert` that provably breaks one is the new
`E-FACT-EXCLUSIVE`, a rule that derives one from the other is the new
`E-RULE-EXCLUSIVE`, and `lute play` / `lute trace` / `lute test` halt at a
write that makes both hold. Beats with one `share` key are spent together; a
bundle `<beat after=…>` is an eligibility conjunct and a scenario edge; and
`lute scenario` draws `[subquest]` and `[start]` anchors, so a
`start`-driven quest no longer needs a copied `after=`. `<quest
accept="external">` is the only acceptance outside content: a test or trace
`accepts:` mock no longer silences `W-QUEST-NEVER-ACCEPTED`. A reserved
relation's `changedOn:` narrows cast `assume: true` after the occasions that
change it (a malformed one is `E-RELATION-DECL`, as is an `excludes:` partner
with other argument kinds). A bridge answer may omit result fields no content
reads, and `{{x:ordinalWord}}` joins `:ordinal`. What moves for a 0.24-clean
project: an exclusive violation now halts play and trace, a project whose
rules contradict a declared exclusion is `E-RULE-EXCLUSIVE`, a quest only a
mock accepts warns again, and `W-LUTE-VERSION-STALE` for a stamp inherited
from the manifest is reported once, at the manifest. The IR change is
additive: an optional `RelationEntry.excludes`, `share` on beats, entries,
bundle beats and index beat rows, a bundle `BeatCmd.after` with its
`prereqEdges` row, `QuestCmd.accept` (`"external"`), and the placeholder
format `ordinalWord`. The schema file renames per release line
(`lute-ir-0.24.schema.json` →
`lute-ir-0.25.schema.json`, since renamed).
Artifacts that use none of it compile byte-identically apart from the version
strings; `lute.core` does not move, so neither does `capabilityVersion`.
Engines gate on MAJOR, so nothing widens, and the tree-sitter grammar is
unchanged.

**`0.25.1` aligns all three axes at `0.25.1`, a patch on the `0.25` line; the
toolchain earns it, and the language and the IR are content no-ops (the
`0.10.1` shape).** A performance release: project commands (`check-project`,
`lore`, `scenario`, `beats`, `test`, `play`, `doctor`, `loc`,
`compile --all`) load each project's manifest, catalog and capability
snapshot once per run, parse each document once, and check documents in
parallel; a span's UTF-16 offsets come from a per-line prefix table instead
of a rescan of the file. Output, diagnostics and exit codes are
byte-identical. The language adds no syntax and no static semantics. The IR
shape does not move, so
`schemas/lute-ir-0.25.schema.json` (since renamed)
kept its name and `$id` (the `0.21.1` / `0.23.1` precedent), and artifacts
differ only in the version strings; `capabilityVersion` does not move.
Engines gate on MAJOR, so nothing widens, and the tree-sitter grammar is
unchanged.

**`0.26.0` aligns all three axes at `0.26.0`; the language and the IR both
earn the move, the IR additively.** Scale and many authors: what a lead and
four area writers asked for while writing one monster-collecting RPG in
parallel ([`proposals/scenario-dsl/0.26.0.md`](proposals/scenario-dsl/0.26.0.md)).
The fact analysis computes the seed closure once per project and `lute test`
loads a project once and runs its tests in parallel. Frontmatter `state:`
declarations of one path must agree (the new `E-STATE-DECL-CONFLICT`), a
member listed twice is `E-ENTITY-KIND-SHAPE`, a schema may `add:` members to
a kind another schema declares (a `subsetOf:` child's members count for the
parent), and `defaults.uses` entries may be globs, with `defaults.questTier`
beside them. A directive attribute may be typed by an entity kind (checked at
the `::use` a component passes it through), a reward kind's `target:`
contract is checked (the new `E-REWARD-TARGET`), and `lute refs --attr` /
`--reward` lists who gives what. Components reach parity with direct text:
their plugin result slots are declared in the host, an untyped bridge answer
is refused, `@@who:` speaks as a `speaker` param, a param may declare a
`default:`, and a component reads its own result slots. `::use`, `::accept`,
`::assert`, `::retract`, `::give` and plugin passthrough directives take
`when=` (so `when` is reserved on directives); a beat or entry may
`target="kind:<kind>"` and read the raised member as `occasion.target`; and a
rule body may `count(…)` / `countDistinct(…)` a relation its head does not
depend on (else the new `E-RULE-AGGREGATE-CYCLE`). `lute trace` and `lute test`
follow a taken `::next`, apply a handler `::accept` as play does, and fail a
test that walks an ineligible beat unless it asserts `eligible:`;
`W-DISPLAY-NAME-DUP` and `W-ENTRY-WRITE-REREAD` are new advisories, and a
compared string outside its subject's closed domain is `E-WHEN-LITERAL-DOMAIN`
on `!=` / `in` too. What moves for a 0.25-clean project: a test that walks an
ineligible beat, or expects the walk to stop at a `::next`, fails; a path
declared twice with different shapes, or a duplicate member, is an error; an
untyped bridge answer is refused; a plugin attribute named `when` is rejected
at load; and a non-member literal reports `E-WHEN-LITERAL-DOMAIN` where it
used to report `E-ARM-DEAD`. The IR change is additive: an optional
`targetKind` on beats, entries, bundle beats and index beat rows, the
placeholder kind `occasionTarget` (with its `entityKind`), and the rule-body
literal `count`; a directive's `when=` lowers to a one-arm match and a param
`default:` to its value, so neither adds a field. The schema file renames per
release line (`lute-ir-0.25.schema.json` →
`lute-ir-0.26.schema.json`, since renamed).
Artifacts that use none of it compile byte-identically apart from the version
strings; `lute.core` does not move, so neither does `capabilityVersion`.
Engines gate on MAJOR, so nothing widens, and the tree-sitter grammar is
unchanged.

**`0.27.0` aligns all three axes at `0.27.0`; the language and the IR both
earn the move, the IR additively.** One runtime, seasons, templates: what the
fifth dogfood round asked for
([`proposals/scenario-dsl/0.27.0.md`](proposals/scenario-dsl/0.27.0.md)).
`lute play`, `lute run`, `lute trace`, `lute test` and the playground's
`trace_source` execute the compiled IR on one walker (`lute-trace`'s
`exec::Machine`, driven per tool), and a differential test holds every example,
conformance fixture and test fixture to one transcript, state and fact set
under both drivers; directive effects, exclusivity after every write, bridge
unknowns, hub `once` and quest settling now follow one rule in every tool.
`occasion.target` is a ground term in fact queries and `per:` indexes, a
`for="kind:<kind>"` beat of a `select: sequence` occasion is presented once
per member, and an occasion may declare a typed `payload:`. The engine seam
gains an occasion's `raisedWhen:` gate and a schema's `terminal:` condition
(both judged by the checker and refused by `lute play` with the new
`E-OCCASION-GATE`), a finite clock (`last:` / `days:`, the new
`E-CLOCK-END`), and plugin directive `effects: { asserts, retracts }`; a
`lute play` occasion step may carry `engine:` writes. Cadence gains
`once: week`, quest `rearm=`, `seasons:` (the new `E-SEASON-DECL`) and
`spentBy:`. A component may declare a `beat:` header and be used as a beat
template (`<beat use=…>`, the new `E-TEMPLATE`), and the manifest's
`sequence:` chains scenes into chapters (the new `E-SEQUENCE`,
`W-SEQUENCE-ORDER`, `W-SEQUENCE-STALL`). Kinds may carry display `labels:`,
and `{{n:plural(lamp|lamps)}}` joins the format hints. Diagnostics drop their
spec citations from the message: the sections move to a `--json` `spec`
array and `lute --explain <CODE>`, backed by one code registry and the new
diagnostics reference. What moves for a 0.26-clean project: `::set` without an
assignment operator is `E-SET-SHAPE` (it used to compile as `= 1`); a
`{ domain: K }` / `{ entity: K }` path is member-checked wherever a literal
meets it, and a `<match>` over it must cover K; a `<match on="@def">` whose
def is a fact query is `E-MATCH-RELATION-SUBJECT`; curly-quoted attribute
values are `E-ATTR-QUOTE`; a run-reading quest with no `tier=` warns
`W-QUEST-TIER-IMPLICIT`; `lute test` gates on the project's verdict and judges
`raisedWhen` / `terminal:`; transcript needles judge their attribute blocks;
play and test scripts are validated before they run; `lute trace`, `compile`
and `context` resolve a file against the nearest `lute.project.yaml`; and the
diagnostics JSON `message` no longer carries citations. The IR change is
additive: optional `gates`, `terminal` and `seasons` on the artifact and
index, `clock.last` / `clock.days`, `forKind` and `spentBy` on beats, entries,
bundle beats and index beat rows, the `once` values `week` and
`season:<name>`, `QuestCmd.rearm` and the quest tier `season:<name>`, a
`plugin` record's resolved `asserts` / `retracts`, `labels` on `entities[]`
and `state[]` entries, and the placeholder format `plural` with its `forms`;
a beat template, `sequence:` and `occasion.target` as a ground term lower to
plain beats and conditions, so none adds a field. A `<match>` arm's `test` now
carries the whole arm condition as CEL (an `is` arm over a subject with no
portable `expr` used to lower to an empty or partial `test`). The schema file
renames per release line (`lute-ir-0.26.schema.json` →
`lute-ir-0.27.schema.json`, since renamed).
Artifacts that use none of it compile byte-identically apart from the version
strings; `lute.core` does not move, so neither does `capabilityVersion`.
Engines gate on MAJOR, so nothing widens. The tree-sitter grammar admits a
self-closing template use (`<beat use="trainer" id="r3"/>`) and treats
`rearm` / `spentBy` values as CEL.

**`0.28.0` aligns all three axes at `0.28.0`; the language and the IR both
earn the move.** One rule per slot, one name per idea: what the sixth dogfood
round asked for; a whole-language review of eleven games plus four new
personas ([`proposals/scenario-dsl/0.28.0.md`](proposals/scenario-dsl/0.28.0.md)).
Every accepting place checks the same way: every condition slot (`when`,
`after`, `rearm`, `spentBy`, a season's `live`, `raisedWhen`, `terminal`, a
rule `cel()`, a def body) resolves declared paths, literal domains, members
and types (`E-CEL-TYPE`); `lute.project.yaml`, `plugin.yaml` and its export
files, `state:` rows and `enums:` long forms refuse unknown keys with a
located did-you-mean (the new `E-MANIFEST-KEY`, `E-MANIFEST`, `E-PLUGIN-KEY`);
reserved words are refused where they are declared (the new
`E-RESERVED-NAME`, which absorbs `E-CHOICE-ID-RESERVED` and
`E-RELATION-RESERVED-NAME`); and flag attributes are written bare (the new
`E-FLAG-VALUE`). Renames land as clean cutovers whose old spelling is an
error naming the new one: the manifest's `sequence: { occasion, scenes }` is
`chapters: [{ on, scenes }]` (`E-CHAPTERS`, `W-CHAPTER-ORDER`,
`W-CHAPTER-STALL` replace `E-SEQUENCE`, `W-SEQUENCE-ORDER`,
`W-SEQUENCE-STALL`), `<quest after=>` / `<reward on=>` / `<objective when=>`
are `follows=` / `outcome=` / `visibleWhen=`, a test's `expect.offered` is
`expect.options` and its `accept:` is `accepts:`, play and test
`expect.exit` is `expect.end`, `::camera{move-x move-y}` is `moveX` /
`moveY`, plugin exports are `rewardKinds` / `assetKinds` / `stampAttrs`, and
`lute new --on` is `--occasion`. `spentBy` latches: once its condition has
held the beat stays spent for its `once` period, which may now be written
beside it. `occasion.target` can be written (`::set`, `::assert` /
`::retract`, directive and component arguments), `select: sequence`
re-judges each beat at its turn, a `for` beat spends `once` per member, and
the seam is decided when the occasion is raised. The language fills its gaps:
the read-only `clock.day` / `clock.slot` / `clock.ended`, a clock's
`raiseAtStart: true`, relation tiers and `defaults.questTier` of
`season:<name>`, an occasion's `outsideRun: true`, a hub's `<return>` block,
`failedBy: subquest`, a type naming the clock's enums, kind label forms
(`{ text, start, indefinite }`) with the `:start`, `:indefinite`,
`:capitalize` and `:cardinalWord` hints, and kind labels winning over cast
names in text (`W-LABEL-CAST-SHADOWED` retired). New errors `E-BEAT-ID-DUP`,
`E-DOMAIN-NAME-CLASH`, `E-MATCH-NO-SUBJECT`, `E-PLURAL-FORM` and
`E-SUBQUEST-REARM`, and new advisories (`W-TEXT-SINGLE-BRACE`,
`W-TEXT-COMMENT-LIKE`, `W-TEXT-BRACKET-LABEL` and `W-TEXT-GLUE` for another
language's markup, `W-RELATION-TIER-IMPLICIT`, `W-SEASON-UNGATED`,
`W-BRANCH-ID-SHARED`, `W-QUEST-REARM-CONSTANT`, `W-SPENT-BY-REVERSIBLE`,
`W-TERMINAL-PERSISTENT`, `W-BEAT-UNRAISED`, `W-DEADLINE-BEFORE-WINDOW`,
`W-TEMPLATE-OVERRIDE`, `W-TEMPLATE-DOT-PARAM` and `check-project --wip`'s
`W-WIP`) can appear on a 0.27-clean project; the rest of what moves is
listed under the changelog's Compatibility heading. Diagnostic columns
count characters, not bytes. The IR renames three quest-layer fields with
their attributes (`ObjectiveEntry.when` is `visibleWhen`, `RewardEntry.on`
is `outcome`, and a quest's `prereqEdges` row carries `follows` instead of
`after`) and is otherwise additive: optional `outsideRun` on the artifact
and index, `HubCmd.return`, `clock.raiseAtStart`, `labelForms` on
`entities[]` and `state[]` entries, `authored` on a seam condition, the
placeholder formats `cardinalWord`, `capitalize`, `start` and `indefinite`
(also on `reserved` and `occasionTarget` placeholders), and the relation
tier `season:<name>`; an `occasion.target` write keeps `F[occasion.target]`
/ `occasion.target` for the engine to bind, and a `spentBy` beat's `once` is
its period (`run` unless written), not `none`. The schema file renames per
release line (`lute-ir-0.27.schema.json` →
`lute-ir-0.28.schema.json`, since renamed).
Artifacts that use none of it compile byte-identically apart from the version
strings. `lute.core` moves (`::camera` takes `moveX` / `moveY`) so
`capabilityVersion` moves with it. Engines gate on MAJOR, so nothing widens;
an engine reading the renamed fields reads them under their new names. The
tree-sitter grammar admits a hub's `<return>` block and treats
`visibleWhen` values as CEL.

**`0.28.1` aligns all three axes at `0.28.1`, a patch on the `0.28` line; the
toolchain earns it, and the language and the IR are content no-ops (the
`0.10.1` shape).** A bug-fix release from what the sixth dogfood round left
behind: a mistake the checker reported as several diagnostics is one naming
its cause (a `-` in a state path or id, a misspelt `done=` or `teir:`, a
refused `::set`, Yarn's `$oil`, a choice named `true`), a rule guard
comparing a variable with an enum-typed path holds for the shared members as
a beat's `when` already did, a gated line a finite clock can never reach says
why, and `lute play`, `lute lore`, `lute beats` and `lute trace --occasion`
answer as the language says. The language adds no syntax and no static
semantics. The IR shape does not move, so `schemas/lute-ir-0.28.schema.json`
(since renamed) kept its name and `$id` (the `0.21.1` / `0.23.1` / `0.25.1`
precedent), and artifacts differ only in the version strings;
`capabilityVersion` does not move. Engines gate on MAJOR, so nothing widens,
and the tree-sitter grammar is unchanged.

**`0.29.0` aligns all three axes at `0.29.0`; the language and the IR both
earn the move.** One identifier rule, intent you can state, games as
examples ([`proposals/scenario-dsl/0.29.0.md`](proposals/scenario-dsl/0.29.0.md)).
Every name an author writes: scene, beat, entry, quest, objective, branch,
hub, choice and mark ids, document id segments, `share` keys, seasons,
relations, defs and def params, enum and entity kinds and members, component
params, and the occasions, events, enums and defs a plugin declares: is one
identifier: a letter, then letters, digits or `_`, a dotted id joining them
with `.`. A `-` or any other character is an error at the name under that
slot's existing code (`E-META-ID`, `E-BEAT-ATTR`, `E-ENTRY-ATTR`,
`E-PATH-IDENT`, `E-SEASON-DECL`, `E-COMPONENT-PARSE`, `E-PLUGIN-PARSE`),
naming the camelCase spelling; 0.28 refused it only where CEL reads the name.
A warning that can describe an intended design has a spelling that states
the intent, and there is still no generic suppression: `terminal:` gains the
long form `{ when: "<condition>", persists: true }` for an ending that
outlives runs on purpose, which silences `W-TERMINAL-PERSISTENT` and makes
`lute play` say the game is over for good (`persists: true` over run state
only is `E-META-VALUE`). `W-CHAPTER-STALL` stays specific to `chapters:`: a
hand-written `after:` never warns. `lute check-project` prints causes first
(`lute.project.yaml`, plugins, schemas, documents in path order, then the
project-wide rows), and `lute new scene --occasion O` always writes `on: O`.
The fourteen dogfood games ship under
[`examples/games/`](examples/games/), each with a README, and CI holds them
to `check-project --deny-warnings`. The IR is additive: the optional
`terminalPersists` on the artifact and `project.index.json`, `true` when every
`terminal:` declaration says `persists: true`. The schema file renames per
release line (`lute-ir-0.28.schema.json` → `lute-ir-0.29.schema.json`, since
renamed).
Artifacts that use none of it compile byte-identically apart from the version
strings; `lute.core` does not move, so neither does `capabilityVersion` (the
renamed `action` / `musicAction` members are the scaffolded and example
vocabularies', which a project declares). Engines gate on MAJOR, so nothing
widens, and the tree-sitter grammar is unchanged.

**`0.29.1` aligns all three axes at `0.29.1`, a patch on the `0.29` line; the
toolchain earns it, and the IR is a content no-op.** A bug-fix release: the
`0.29.0` identifier rule reached ids the engine owns, which 0.19.0 made
shape-only on purpose (D-E, D-F). A name Lute declares stays an identifier;
a `target` on an `<entry>`, `<beat>`, `<objective>`, `<on>` or scene
`target:` whose members no `entities:` kind lists, and an entry's
`category`, are written as the engine spells them and accept `-` again, as in
`0.28.1`. A target on a kind that lists its `members:` still names a declared
member. The language adds no syntax; the fix only returns those two slots to
the scope `0.28.1` checked. The IR shape does not move, so
`schemas/lute-ir-0.29.schema.json` (since renamed)
kept its name and `$id` (the `0.21.1` / `0.23.1` / `0.25.1` / `0.28.1`
precedent), and artifacts differ only in the version strings;
`capabilityVersion` does not move. Engines gate on MAJOR, so nothing widens,
and the tree-sitter grammar is unchanged.

**`0.30.0` aligns all three axes at `0.30.0`; the language and the IR both
earn the move.** Names as written, paths like JavaScript
([`proposals/scenario-dsl/0.30.0.md`](proposals/scenario-dsl/0.30.0.md)).
Every name a condition reaches by path, index or fact argument (scene, beat,
entry, quest, objective, branch, hub, choice and mark ids, document id
segments, `share` keys, seasons, relations, enum and entity kinds and
members, the occasions and events a plugin declares, targets and categories)
is one or more letters, digits, `_` or `-`, not starting with `-`, a dotted id
joining names with `.`. A name read bare as `@name` (a def, a def's param, a
component or template param) stays an identifier. `0.29.1`'s split between
Lute-declared names and engine-owned ids is gone. A name that is an
identifier may be written bare in a condition; any name may be written as a
quoted index or a quoted fact argument (`quest["zero-coke-001"].state`,
`run.visits['lab-b2']`, `holds('at', ["lab-b2"])`), the two spellings being one
name: in a guard, a `::set` / `::assert` / `::retract` target, a `{{…}}`,
a Datalog rule, and play / test / trace inputs. A non-identifier name after a
`.` is one `E-PATH-IDENT` naming the bracket spelling. Nothing `0.29.1`
accepted is refused. The IR adds no field: path fields carry the canonical
dotted path, whose segments may now contain `-` or start with a digit and
never contain `.`, and a condition's `raw` ships as written, which CEL over
nested maps already reads. The schema file renames per release line
(`lute-ir-0.29.schema.json` →
`lute-ir-0.30.schema.json`), its name
patterns widened to the name rule. Artifacts whose names `0.29.1` accepted
compile byte-identically apart from the version strings; `lute.core` does not
move, so neither does `capabilityVersion`. Engines gate on MAJOR, so nothing
widens, and the tree-sitter grammar is unchanged.

**`0.36.1` aligns all three axes at `0.36.1`, a patch on the `0.36` line; the
toolchain earns it, and language and IR are content no-ops.** This quality
release changes implementation and performance only: outputs remain
byte-identical to `0.36.1`. The language spec stack has no `0.36.1` delta,
and the execution IR shape is unchanged; only the aligned presentation stamps
move. The `lute-ir-0.36.schema.json` filename and `$id` therefore remain
unchanged, following the patch precedent.

**`0.36.2` aligns all three axes at `0.36.2`, a patch on the `0.36` line; the
toolchain earns it, and language and IR are content no-ops.** This quality
release changes implementation and performance only: outputs remain
byte-identical to `0.36.1` apart from version stamps. The language spec stack
has no `0.36.2` delta, and the execution IR shape is unchanged; only the
aligned presentation stamps move. The `lute-ir-0.36.schema.json` filename and
`$id` therefore remain unchanged, following the patch precedent.

**`0.36.3` aligns all three axes at `0.36.3`, a patch on the `0.36` line; the
toolchain earns it, and language and IR are content no-ops.** It restores one
stderr line `0.36.2` changed by mistake: without `--project`, `lute trace`,
`lute context` and `lute compile-stream` again name the nearest project
relative to the working directory, as `0.36.1` did. Every other output is
byte-identical to `0.36.1` apart from version stamps. The
`lute-ir-0.36.schema.json` filename and `$id` remain unchanged.

**`0.36.4` aligns all three axes at `0.36.4`, a patch on the `0.36` line; the
toolchain earns it, and language and IR are content no-ops.** A performance
release: outputs are byte-identical to `0.36.3` apart from version stamps.
The `lute-ir-0.36.schema.json` filename and `$id` remain unchanged.

**`0.36.5` aligns all three axes at `0.36.5`, a patch on the `0.36` line; the
toolchain earns it, and language and IR are content no-ops.** A performance
release: outputs are byte-identical to `0.36.4` apart from version stamps.
The `lute-ir-0.36.schema.json` filename and `$id` remain unchanged.

**`0.36.6` aligns all three axes at `0.36.6`, a patch on the `0.36` line; the
toolchain earns it, and language and IR are content no-ops.** A performance
release: outputs are byte-identical to `0.36.5` apart from version stamps.
The `lute-ir-0.36.schema.json` filename and `$id` remain unchanged.

## Which bump when

- Fix a checker/compiler/LSP bug, add a CLI flag, ship a new prebuilt target →
  **toolchain** only.
- Add or change grammar or static semantics → **language** (a new spec-stack
  delta), and usually **toolchain** (the release that carries it).
- Change the compiled artifact's shape → **IR**, and **toolchain**.
- Change the built-in core capability surface → **capability** (and whatever
  language/IR follows from it).
- Change a plugin's declared surface → that **plugin**'s version.

## Breaking-change policy (pre-1.0)

The language is **draft** (see below), so while it is pre-1.0:

- Breaking grammar or semantic changes **may** land in a minor language version
  (e.g. `0.5.x` → `0.6.0`); we do not promise grammar stability before `1.0`.
- Every breaking change ships a **migration path** via `lute fix` wherever the
  rewrite is mechanical (`lute fix` migrates a document in place: see its
  entry in `lute --help`). A change that cannot be migrated mechanically is
  called out in the spec delta and the changelog.
- The checker emits `W-LUTE-VERSION-STALE` when a document's `luteVersion:`
  stamp lags the checker's language version, so drift is visible, never silent.

## What "draft" means

The language being **draft** is a statement about the *grammar contract*, not
about implementation maturity:

- **Grammar may break.** New minor language versions may change or remove
  syntax, subject to the migration policy above.
- **The compiler is real and tested.** The checker, compiler, provider/plugin
  resolver, LSP, and CLI are implemented Rust crates with test suites, not a
  prototype or a stub.
- **Production stability is not yet guaranteed.** Because the grammar and
  artifact schema may still move before `1.0`, we do not yet promise a stable
  contract for production pipelines. Pin the toolchain version and validate
  compiled artifacts against the `irVersion` you target.

## Supported platforms

Prebuilt native binaries are distributed via the [`@lute-lang/lute`](https://www.npmjs.com/package/@lute-lang/lute)
npm launcher for:

- `darwin-arm64` (macOS, Apple Silicon)
- `linux-x64`
- `win32-x64` (Windows, x86-64)

Any other platform can build from source with `cargo install --path crates/lute-cli`.

**`0.37.0` aligns all three axes at `0.37.0`, a minor on a new `0.37` line;
language and IR both earn it with breaking changes.** A clean pre-1.0 surface
cutover ([`0.37.0.md`](proposals/scenario-dsl/0.37.0.md)): staging, control and
role spellings are renamed with no alias (`::auto` → `::actor`, `::cut` →
`::cg`, `::next` → `::jump`, `::mark{id}` → `::label{name}`, `##` shots →
sections with optional `{#id}`, IR `addr` → `position`, `capabilityVersion` →
`capabilitySnapshot`, `recordKey` → `selectionKey`), inline text modifiers and
`::sequence` are new, and every command carries `family` and a nested `timing`
object. Old spellings are diagnosed, and `lute fix` rewrites the lossless ones.
The schema file renames to `lute-ir-0.37.schema.json`; engines gate on the
exact minor, so a `0.36` engine refuses `0.37` artifacts. The core capability
version does not move; only its IR key is renamed. The tree-sitter grammar is
regenerated, but its package version stays independent.

**`0.38.0` aligns toolchain, language, IR and the new Event axis at `0.38.0`;
the language is a no-op for authors.** Runtime R1 introduces the pure resumable
step function and its input, output and snapshot contract
([`0.38.0.md`](proposals/scenario-dsl/0.38.0.md)). The IR adds the runtime
unions (occasions, world events, bridge results, cast, state domains) and
each `after:` prerequisite's parsed `formula` to `project.index.json`;
document artifacts are unchanged apart from stamps. The schema file advances
to `lute-ir-0.38.schema.json`, and `lute-events-0.38.schema.json` and
`lute-snapshot-0.38.schema.json` publish the first event contract. Engines
and hosts gate on the exact minor line: `0.37` artifacts require a widened
IR gate, while the Event axis begins at `0.38`. Existing CLI outputs remain
byte-identical apart from stamps; `lute play --events` is new.

**`0.39.0` aligns every visible axis at `0.39.0`; the toolchain and Event
contract earn the release, while language and IR are no-ops for authors and
artifact consumers.** The runtime keeps the 0.38 wire shapes, but the Event
and snapshot schemas are now generated from the Rust contract types, and the
read-only query result shapes become contract surface. The IR schema is
restamped and renamed only; no execution-IR field or meaning changes. The new
`@lute-lang/runtime` npm package (Effect 4, Bun and browser layers) is
published in lockstep with the toolchain. See the
[`0.39.0` runtime proposal](proposals/scenario-dsl/0.39.0.md) and
[`docs/runtime/typescript-runtime.md`](runtime/typescript-runtime.md).
 
**`0.40.0` aligns every visible axis at `0.40.0`; language, IR, Event, and
toolchain all earn the release.** Timed branches now carry an author-declared
`default` and the runtime accepts an explicit `timeout` input. The runtime
stage (background, music, actors, CG and video) is serialized in
`world.stage`; suspended continuations preserve `continuation.stage`. The
release adds checked `player.bindings.yaml` project data and the
`@lute-lang/player` and `@lute-lang/player-web` packages. Engines consuming
0.39 artifacts must widen their IR and Event/snapshot gates to 0.40, and
timed branches need a `default` paired with every `timeout`. See
[`docs/player/architecture.md`](player/architecture.md) and the
[`0.40.0` proposal](proposals/scenario-dsl/0.40.0.md).

**`0.41.0` aligns every visible axis at `0.41.0`; language, IR, Event,
the bindings file and the npm packages all earn the release**: the dogfood
fixes from moving a game onto `@lute-lang/runtime` and `@lute-lang/player`.
The language reports `type: number` as `E-TYPE-NUMBER`, stops cascading from
an invalid declaration, admits `host: true` defs and narrows
`W-OBJECTIVE-STRANDED`. The IR index types bridge results, carries enum
labels and `defs` rows with parameters (the `param` expression node), and its
`$defs` are generated from Rust. The Event contract adds the `evaluate`,
`def` and `gate` queries, rejects a closed `raiseOccasion` as
`E-OCCASION-GATE`, accepts `bridgeResult.writes`, fixes clock ordering, and
carries `awaitBridge.attrs` / `results` and plugin records' `attrs`.
`player.bindings.yaml` is `bindingsVersion: "0.41"` and admits custom `vfx`
effects. `@lute-lang/player` now declares `@lute-lang/runtime` and `effect` as
peer dependencies, so a host lists them itself. Engines and hosts consuming
0.40 must widen their IR, Event/snapshot and bindings gates to 0.41; the
migration table is in the
[`0.41.0` proposal](proposals/scenario-dsl/0.41.0.md) §10.

**`0.41.1` aligns every visible axis at `0.41.1`, a patch on the `0.41` line;
the toolchain and the language earn it, and IR, Event, snapshot and bindings
are stamp-only no-ops for consumers.** The checker resolves an
`enumFromOption` attribute against the plugin option's declared default when
the profile leaves it unset, reports a `layer: bridge` directive with no
bridge-result write (`E-BRIDGE-NO-RESULT-WRITE`), and names `host: true` in
`W-DEF-UNUSED`; `lute fix` no longer panics on UTF-8 YAML and raises old
`luteVersion` stamps; `lute play` takes long-form bridge answers with writes
and shows beat-declared clock movement. Artifacts, events and snapshots carry
`irVersion` / `eventVersion` / `snapshotVersion` `0.41.1` with no field or
meaning change. Following the patch precedent the schema files keep their
`0.41` names and their bodies are byte-identical (`schemas/lute-ir-0.41.schema.json`, the Event, snapshot and player-bindings
schemas, and the TypeScript generated from them) so no contract generator
runs and `bindingsVersion` stays `"0.41"`. Engines and hosts gated on the
`0.41` line need no change. See the
[`0.41.1` proposal](proposals/scenario-dsl/0.41.1.md).

**`0.42.0` aligns every visible axis at `0.42.0`; language, Event,
bindings, player packages and toolchain earn the release, and the IR moves for
alignment only (no shape change; its schema file is renamed to the 0.42
line).** The language
and bindings replace the documented volume scale with absolute
`[silent, quiet, normal, loud, full]` levels and add checked `volumes` gain
bindings; `lute fix` migrates only the exact old scale. Runtime media and
staging records now carry resolved `attrs`, and the player gains the
`cueFactory` seam, a linearizable `snapshot` handle, host-plugin wiring and
`voiceKey` replay. The IR, Event and snapshot schema lines advance to `0.42`,
and `bindingsVersion` becomes `"0.42"`. Engines and hosts consuming 0.41
must widen their IR, Event/snapshot and bindings gates to 0.42. See the
[`0.42.0` proposal](proposals/scenario-dsl/0.42.0.md).

**`0.42.1` aligns every visible axis at `0.42.1`, a patch on the `0.42` line;
only the toolchain earns it.** It formats the Rust workspace with rustfmt and
gates it in CI, shortens the `lute --help` command summaries, and removes the
0.42.0-only Bun/`tsc` diagnostic comparison. Language, IR, Event, snapshot and
bindings are stamp-only: `luteVersion`, `irVersion`, `eventVersion` and
`snapshotVersion` read `0.42.1` with no field or rule change,
`bindingsVersion` stays `"0.42"`, and the `-0.42` schema files are unchanged.
Consumers gated on `0.42` need no change. See the
[`0.42.1` proposal](proposals/scenario-dsl/0.42.1.md).

**`0.43.0` aligns every visible axis at `0.43.0`; the toolchain earns it.**
The CLI gains its agent-facing contract (one envelope for every `--json`
report, a JSON error envelope with the codes `E-CLI-USAGE`, `E-CLI-IO` and
`E-CLI-INPUT`, the `lute schema` command, and local, opt-out telemetry) and
replaces `serde_yaml` with `yaml_serde`. (`0.54.0` replaces that envelope and
its codes.) Language, IR, Event, snapshot and
bindings are stamp-only: no grammar, checker, artifact, event, snapshot or
bindings field changes, but as a minor release the schema files move to the
`0.43` line (`schemas/lute-ir-0.43.schema.json` and its siblings, bodies
unchanged apart from `$id` and title) and `bindingsVersion` becomes `"0.43"`.
Engines and hosts gated on `0.42` must widen their gates to `0.43`. See the
[`0.43.0` proposal](proposals/scenario-dsl/0.43.0.md).

**`0.44.0` aligns every visible axis at `0.44.0`; the player packages and
the runtime's documentation earn it.** It documents how a host composes the
player (`Director.make` with `bundle`, `host.plugin` and a `cueFactory`
wrapper; `LutePlayer.make` over an external runtime session; runtime snapshot
versus player save and checkpoint/restore), states the rule that a write
belonging to an ending rides on the input that ends the run, and sharpens the
`E-RUNTIME-BUSY` message of a `hostWrite` at `ended`. Language, IR, Event,
snapshot and bindings are stamp-only: no field or rule changes, but as a minor
release the schema files move to the `0.44` line (bodies unchanged apart from
`$id` and title), `bindingsVersion` becomes `"0.44"` and player saves and
profiles read `"0.44"`. Engines and hosts gated on `0.43` must widen their
gates to `0.44`. See the [`0.44.0` proposal](proposals/scenario-dsl/0.44.0.md).

**`0.45.0` aligns every visible axis at `0.45.0`; the language earns it.**
Implicit staging (the hides, anchors, preloads and pose resets the toolchain
injects, and the stage diagnostics) now keys on the staging record a
directive lowers to, so plugin directives lowered to `bg` or `actor` behave
like `::bg` and `::actor`; documents that use only core directives compile
byte-identically. An `actor` lowering must bind `character` to a required
attribute or a literal. IR, Event, snapshot and bindings are stamp-only: no
field changes, but as a minor release the schema files move to the `0.45`
line, `bindingsVersion` becomes `"0.45"` and player saves and profiles read
`"0.45"`. Engines and hosts gated on `0.44` must widen their gates to `0.45`.
See the [`0.45.0` proposal](proposals/scenario-dsl/0.45.0.md).

**`0.46.0` aligns every visible axis at `0.46.0`; the bindings and the player
packages earn it.** Bindings gain an optional `ui.ended` table that names the
ending screen by a closed-domain state path, and `ui` asset references resolve
through `assets:` keys like the player; player-web mounts with
`LutePlayer.make`'s start and options, exposes the loaded bundle (and, on the
Promise facade, `send`/`snapshot`/`restore` and the handle's
`session`/`program`/`bundle`), uses a private Pixi asset manager, fixes the
name plate and renders named ending screens. The checker refuses a component
param named like a `::use` key (`at`, `instance` join `component`, `when`);
`lute test --coverage` counts play arms and plays can expect a refused raise.
IR, Event and snapshot are stamp-only: the schema files move to the `0.46`
line (the bindings schema also gains `ui.ended`), `bindingsVersion` becomes
`"0.46"` and player saves and profiles read `"0.46"`. Engines and hosts gated
on `0.45` must widen their gates to `0.46`. See the
[`0.46.0` proposal](proposals/scenario-dsl/0.46.0.md).

**`0.47.0` aligns every visible axis at `0.47.0`; the player packages, the
IR and the bindings earn it.** The IR moves additively: a branch (`choice`)
or hub command with a prompt gains `promptLineId` and, when a locale bundle
translates it, `promptTexts`, and the project index gains optional
`contentLang`; documents without a prompt and projects without
`defaults.contentLang` compile byte-identically apart from stamps. A
`<choice id="prompt">` under a prompted branch or hub is `E-CHOICE-DUP`.
Event and snapshot shapes are stamp-only, but `line` records now also carry
the line's `texts`/`localeSegments` with their `{{…}}` markers rendered
(records are open objects, so no schema change). Bindings gain
`ui.title.text` (title `background`/`music` become optional) and the
`bindingsVersion` rule of `luteVersion`: a stale value is
`W-BINDINGS-VERSION-STALE` (`lute fix` raises it), a section newer than the
declared line is `E-BINDINGS-VERSION`. The player follows `settings.locale`
for every text surface and keeps a run's lineage across reloads. The schema
files move to the `0.47` line, `bindingsVersion` becomes `"0.47"` and player
saves and profiles read `"0.47"` (older profiles still decode, without a
lineage). Engines and hosts gated on `0.46` must widen their gates to `0.47`.
See the [`0.47.0` proposal](proposals/scenario-dsl/0.47.0.md).

**`0.47.1` aligns every visible axis at `0.47.1`, a fix patch on the `0.47`
line; the toolchain, the language, the bindings checker and player-web earn
it.** Camera transitions in player-web end with the actors visible, bindings
`flow.*.target` values are checked in the prefixed form the runtime raises
(`place.square`; a bare member is `E-BINDING-KEY`), and `\{{` in a line is
literal text under one escape rule. Unlike 0.41.1 and 0.42.1 the IR is **not**
a consumer no-op: no field changes, but a literal `{{` in a line's `text`,
segment runs and merged translations is now written `\{{` (backslashes
directly before a `{{` doubled), so an engine that substitutes placeholders
itself must read the escape. `luteVersion`, `irVersion`, `eventVersion` and
`snapshotVersion` read `0.47.1`; the `-0.47` schema files keep their names and
bodies, `bindingsVersion` stays `"0.47"`, and player saves and profiles stay
`"0.47"`. Engines and hosts gated on `0.47` need no gate change. See the
[`0.47.1` proposal](proposals/scenario-dsl/0.47.1.md).

**`0.47.2` aligns every visible axis at `0.47.2`, a fix patch on the `0.47`
line; the player packages earn it.** Every cue of a batch starts, whatever
the autosave mode (a camera, vfx or sfx cue that was the last before a
choice or an idle await was dropped), and a load completes while audio is
still locked, the loaded stage's music starting once audio unlocks. The IR,
Event and snapshot are stamp-only, as in 0.41.1 and 0.42.1: no field or
meaning change. `luteVersion`, `irVersion`, `eventVersion` and
`snapshotVersion` read `0.47.2`; the `-0.47` schema files keep their names and
bodies, `bindingsVersion` stays `"0.47"`, and player saves and profiles stay
`"0.47"`. Engines and hosts gated on `0.47` need no gate change. See the
[`0.47.2` proposal](proposals/scenario-dsl/0.47.2.md).

**`0.48.0` aligns every visible axis at `0.48.0`; the toolchain earns it.**
The command line moves to one grammar: the project is `--project <DIR>` with
upward discovery, `check`/`check-project` and `compile`/`compile-stream` fold
into one command each, one option name per concept, `--json` on every
reporting command, `tag --renumber` previews, and each removed spelling answers
`E-CLI-USAGE` (until `0.54.0`) naming its replacement for one minor. Without `--project` a file
command now uses the nearest project, so three corpus documents that a
single-file check refused now compile. The `check` report is `0.48.0.check`
and `schema` is `0.48.0.schema`. The language, IR, Event and snapshot shapes
and the bindings are unchanged: the `-0.48` schema files differ from the `-0.47` files
by stamp and `$id` only, `bindingsVersion` becomes `"0.48"` and player saves
and profiles read `"0.48"`. Engines and hosts gated on `0.47` must widen their
gates to `0.48`; there is nothing new to read. See the
[`0.48.0` proposal](proposals/scenario-dsl/0.48.0.md).

**`0.48.1` aligns every visible axis at `0.48.1`, a fix patch on the `0.48`
line; the toolchain and the player packages earn it.** A play that completes a
quest is now a `constraints` / `context` witness, and a host-driven batch never
hangs on locked audio: while audio is locked every `play` returns at once and
the sound starts when audio unlocks. The language, IR, Event and snapshot are
stamp-only: no field or meaning change. `luteVersion`, `irVersion`,
`eventVersion` and `snapshotVersion` read `0.48.1`; the `-0.48` schema files
keep their names and bodies, `bindingsVersion` stays `"0.48"`, and player saves
and profiles stay `"0.48"`. Engines and hosts gated on `0.48` need no gate
change. See the [`0.48.1` proposal](proposals/scenario-dsl/0.48.1.md).

**`0.49.0` aligns every visible axis at `0.49.0`; the IR, the Event and
snapshot shapes, the language's static semantics and the toolchain all earn
it.** Plugin stamps move from top-level record keys to one nested `stamps`
object in the IR, and plugin event records and the bridge await carry
`stamps` beside `attrs` (omitted when empty). A `<choice into=…>` arm records
its `set` first, and a content line may carry `timing.wait`. The checker
refuses stamps on `::jump`/`::label`/`::clear`, `list`/`map`/`record` plugin
attribute types, unchecked entity/provider frontmatter values, `start` cycles
and self-reads, and accepts bridge results and `'m' in family` guards it used
to reject. `constraints` reports `0.49.0.constraints`; every other report
keeps its id. The project vocabulary is built once per project, so
whole-project cost no longer grows with documents × vocabulary size. The
schema files move to the `0.49` line, `bindingsVersion` becomes `"0.49"` and
player saves and profiles read `"0.49"`. Engines and hosts gated on `0.48`
must widen their gates to `0.49` and read plugin stamps from `stamps`. See
the [`0.49.0` proposal](proposals/scenario-dsl/0.49.0.md).

**`0.49.1` aligns every visible axis at `0.49.1`, a patch on the `0.49`
line; the toolchain earns it.** The release is a behaviour-preserving Rust
coding-rules sweep: workspace lint tables and `clippy.toml`, the `mod.rs`
module layout, `pub(crate)` in place of `pub(super)`, and typed Rust error
types; every CLI output is identical to 0.49.0 apart from stamps. The
language, IR, Event and snapshot are stamp-only: no field or meaning change.
`luteVersion`, `irVersion`, `eventVersion` and `snapshotVersion` read
`0.49.1`; the `-0.49` schema files keep their names and bodies,
`bindingsVersion` and saves stay `"0.49"`, and engines and hosts gated on
`0.49` need no gate change. See the
[`0.49.1` proposal](proposals/scenario-dsl/0.49.1.md).

**`0.50.0` aligns every visible axis at `0.50.0`; the IR, the language's
static semantics, the plugin and project manifests, lint, the runtime and the
player all earn it.** The release adds authoring surface without new control
flow. A plugin `stampAttrs` entry may name its surfaces with `on:` (lines,
directives, `<branch>`, `<hub>`, `<choice>`), and a scoped `required: true`
stamp is enforced there; the IR gains option `stamps` and element stamps on
`choice`/`hub` records. A plugin `hostTokens` export makes `{{name}}` a valid
interpolation. A reward kind's `effects` (`retracts`, `asserts`, `accepts`)
resolve onto `RewardEntry`, run at the grant (`lute.quest.rewardEffects/1`) and
feed every analysis. The project manifest's `diagnostics:` sets per-code,
per-path levels, and lint gains `target: node` and the string members
`startsWith`, `endsWith` and `contains`. Every report id is unchanged, and
`capabilitySnapshot` moves only for a manifest that uses a new key. The Event
and snapshot shapes are unchanged; the schema files move to the `0.50` line,
`bindingsVersion` becomes `"0.50"` and player saves and profiles read
`"0.50"`. Engines and hosts gated on `0.49` must widen their gates to `0.50`;
an engine that does not implement `lute.quest.rewardEffects/1` refuses an
artifact that needs it. See the
[`0.50.0` proposal](proposals/scenario-dsl/0.50.0.md).

**`0.51.0` aligns every visible axis at `0.51.0`; the language, its static
semantics, the IR, the plugin manifests, lint, the runtime and the player all
earn it.** The release adds flow and text without a new keyword or element.
`::jump{to max}` may target an earlier `::label` at most `max` times (1 to
99): a bounded loop inside one body, entered only at its head, nested without
crossing. Every flow analysis joins the states of all jumps at a label and
iterates a loop head to a fixed point, which also closes two forward-jump gaps
(a read after a label a skipping jump reaches is `E-MAYBE-UNSET`, a line there
can be `W-STAGE-ABSENT`); the IR gains `jump.max` and the semantic id
`lute.core.boundedJump/1`. A directive or reward kind may declare
`effects.raises` and an occasion `raisedBy: declared`, which `lute scenario`
draws as `[raises]` edges; `plugin` and `grant` records carry the resolved
`raises`, and the reference player performs them when idle and keeps the
pending ones in saves and rollback points. A directive attribute typed `text`
is localizable (`code=`, `{prefix}~{tag}~{code}~{attr}` ids, `lute loc`), and
the runtime renders it into `attrs` and `localized`. Lint gains `target: pair`.
Every report id is unchanged. Because the core `jump` declares `max`, every
artifact's `capabilitySnapshot` moves once. The Event and snapshot shapes are
unchanged; the schema files move to the `0.51` line, `bindingsVersion` becomes
`"0.51"`, and player saves (now carrying `pendingRaises`) and profiles read
`"0.51"`. Engines and hosts gated on `0.50` must widen their gates to `0.51`;
an engine that does not implement `lute.core.boundedJump/1` refuses an
artifact that needs it, and a custom host performs declared raises itself. See
the [`0.51.0` proposal](proposals/scenario-dsl/0.51.0.md).

**`0.52.0` aligns every visible axis at `0.52.0`; the language, its static
semantics, the IR, the Event contract, the plugin manifests, the CLI, the
runtime and the player all earn it.** The release closes the gaps between
what the checker accepts and what runs, without a new keyword or element. A
literal `{` directly before a `{{…}}` marker is `E-INTERP-BRACE`, and `\{{`
writes a literal `{{` in every value that takes the label grammar; a quest's
top level admits only `<on>` and `<objective>`; a jump stays in its range body
or leaves hubs (`E-JUMP-INTO-BODY`), and a forward jump out of hub option or
`<return>` bodies ends those hub visits (IR `jump.leaves`, semantic id
`lute.core.hubLeave/1`); the hub stage state is a fixed point over the hub
loop, and the stage join keeps a character on stage on every route; prompts
take the label grammar and are checked, the runtime renders option labels and
prompts onto the `awaitChoice` menu (`text`/`texts`, `prompt`/`promptTexts`,
IR `promptPlaceholders`), and the reference player shows that text; a `{{` in
an `<objective title>` is `E-OBJECTIVE-TITLE-INTERP`; reward kinds' `attrs:`
are validated at load, authored on `<reward>`, read by reward effects as
`@<attr>` and carried as `RewardEntry.attrs` and the `grant` record's
`reward.attrs`; `lute scenario envelope`, `lute impact`, `loc export` and
`lute test --project` are corrected; 32-bit casts agree with native. Every
report id and every `capabilitySnapshot` is unchanged. The IR changes are
additive; the Event and snapshot shapes change (the menu text). The schema
files move to the `0.52` line, `bindingsVersion` becomes `"0.52"`, and player
saves and profiles read `"0.52"`. Engines and hosts gated on `0.51` must widen
their gates to `0.52`; an engine that does not implement
`lute.core.hubLeave/1` refuses an artifact that needs it, and a custom host
shows the menu's rendered text. See the
[`0.52.0` proposal](proposals/scenario-dsl/0.52.0.md).

**`0.53.0` aligns every visible axis at `0.53.0`; the language, its static
semantics, lint, the CLI and the LSP earn it.** The release resolves the third
dogfood round without a new keyword or element and without an IR change. A
bounded loop may span the top-level `##` sections of a document, which run as
one range; a reference inside a structured plugin frontmatter value is
checked, and plugin frontmatter types read a domain for `W-DOMAIN-UNREAD`; an
in-script accept activates an accept-driven quest whatever its `follows`, an
`accept="external"` quest has a host route (open, or once its `follows` holds
as host policy, read as `heuristic`), reach repeats over undrawn accept edges,
and an in-script accept deadlock is `E-QUEST-START-CYCLE`; a marker that opens
on a literal brace is `E-INTERP-BRACE`, and a translation whose `{{…}}` markers
are not its source's is `E-L10N-MARKERS` and is not merged. `pair` lints take
`scope: document`. Every multi-document command and the LSP build the project
input layer once (per command, or per root across requests); `lute lint`
reads only its operands; `lute fix` keeps plugin stamps, names the rules it
applied and the sites it kept (report `0.53.0.fix`) and, as before, applies
every migration of every older release: see
[What `lute fix` runs](https://lute-lang.vercel.app/tooling/cli/#what-lute-fix-runs).
Every other report id and every `capabilitySnapshot` is unchanged, and the
IR, Event and snapshot shapes are unchanged; the schema files move to the
`0.53` line, `bindingsVersion` becomes `"0.53"`, and player saves and profiles
read `"0.53"`. Engines and hosts gated on `0.52` must widen their gates to
`0.53`; no semantic id is added. See the
[`0.53.0` proposal](proposals/scenario-dsl/0.53.0.md).

**`0.53.1` aligns every visible axis at `0.53.1`, a patch on the `0.53`
line; the toolchain earns it.** The npm launcher (`lute`, `lute-lsp`)
replaces its own process with the native binary through `process.execve` on
macOS and Linux under Node 26.1 or newer (or Bun), so no Node process stays
resident beside a long-running `lute-lsp`; Windows and older Node keep the
child-process path. The native binaries' outputs are identical to 0.53.0
apart from stamps. The language, IR, Event and snapshot are stamp-only: no
field or meaning change. `luteVersion`, `irVersion`, `eventVersion` and
`snapshotVersion` read `0.53.1`; the `-0.53` schema files keep their names
and bodies, `bindingsVersion` and saves stay `"0.53"`, and engines and hosts
gated on `0.53` need no gate change. See the
[`0.53.1` proposal](proposals/scenario-dsl/0.53.1.md).

**`0.53.2` aligns every visible axis at `0.53.2`, a patch on the `0.53`
line; the toolchain earns it.** The checker enforces the existing spec more
completely: `<choice into=>` on an engine-owned path is
`E-ENGINE-OWNED-WRITE` (dsl 0.6.0 §2 makes `into=` a `::set`), and a path
typed `{ domain: K }` is read by the exclusivity proof, so complementary
`when`s no longer raise `W-BEAT-PRIORITY-TIE`. `lute impact` reports a state
path's writers, follows scene-beat `when` and def nesting and rejects an
undeclared `state:` target; `lute play` marks a `select: first` winner picked
by file order (`tiedWith`). The website and the web player stop showing and
hiding anything in a single frame. The language has no spec text change
(its enforcement is corrected), and the IR, Event and snapshot are
stamp-only: no field or meaning change. `luteVersion`, `irVersion`,
`eventVersion` and `snapshotVersion` read `0.53.2`; the `-0.53` schema files
keep their names and bodies, `bindingsVersion` and saves stay `"0.53"`, and
engines and hosts gated on `0.53` need no gate change. See the
[`0.53.2` proposal](proposals/scenario-dsl/0.53.2.md).

**`0.54.0` aligns every visible axis at `0.54.0`; the toolchain earns it.**
Every `lute … --json` answer moves to the public `atip/2` contract at level L0
(`ATIP 2.0 CLI L0`): one compact line `{ok, data | error, meta}` with the
former report under `data`, registered error codes in place of `E-CLI-USAGE`,
`E-CLI-IO` and `E-CLI-INPUT`, and the exit statuses `0`, `1` and `2` only (an
incomplete walk exits `1`, not `3`). Report versions leave the
`<release>.<name>` form: each output has its own `<major>.<minor>` in
`meta.schemaVersion`, `1.0` for all of them in this release, and it moves only
when that output's shape does. It is not an axis and is not aligned. The check
report schema is `schemas/lute-check-report-1.0.schema.json`. The language, IR,
Event and snapshot are stamp-only: no field or meaning change. As a minor
release the schema files move to the `0.54` line
(`schemas/lute-ir-0.54.schema.json` and its siblings, bodies unchanged apart
from `$id`, title and stamps), `bindingsVersion` becomes `"0.54"`, and player
saves and profiles read `"0.54"`. Engines and hosts gated on `0.53` must widen
their gates to `0.54`; there is nothing new to read. Callers of the CLI's JSON
follow the migration in the [changelog](../CHANGELOG.md). See the
[`0.54.0` proposal](proposals/scenario-dsl/0.54.0.md).

**`0.54.1` aligns every visible axis at `0.54.1`, a patch on the `0.54` line;
the toolchain earns it.** The checker, the commands, the language server and
the web player now do what the proposals already said, so a project that passed
`0.54.0` can fail `lute check`. The language gains no syntax. The IR, Event and
snapshot are stamp-only, except that a `retract` record may carry
`superseded: true`. `luteVersion`, `irVersion`, `eventVersion` and
`snapshotVersion` read `0.54.1`; the `-0.54` schema files keep their names,
`bindingsVersion` and saves stay `"0.54"`, and engines and hosts gated on `0.54`
need no gate change. The output of `fmt --json` is `1.1`; every other output
keeps its version. See the
[`0.54.1` proposal](proposals/scenario-dsl/0.54.1.md).

**`0.55.0` aligns every visible axis at `0.55.0`; the runtime and the checker
earn it.** Facts of `tier: scene` and `tier: quest` relations are cleared at run
time, so a `quest`-tier write outside a quest body and ownerless host writes and
starting facts of both tiers are refused: breaking. The language gains no syntax
and the IR is stamp-only. The world view, the seed's `save` and the snapshot gain
`questFacts`, and each entry of the snapshot's `world.deferredHandlers` gains the
quest instance. The schema files move to the `0.55` line, `bindingsVersion`
becomes `"0.55"`, and player saves and profiles read `"0.55"`. Engines and hosts
gated on `0.54` must widen their gates to `0.55`. See the
[`0.55.0` proposal](proposals/scenario-dsl/0.55.0.md).
