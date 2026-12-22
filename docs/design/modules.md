---
status: Implemented
---

# Domain modules and evaluation contract

This map turns the four phase-2
inventories into the official internal modules. A construct occurs in exactly
one row in the generated tables; a semicolon-separated list is still one row
whose constructs are owned together. The inventories are research input, not
authority: the normative sources and implementation citations in this document
and its structured data win.

Structured source data lives in [`docs/modules/modules.json`](../modules/modules.json),
and the generated tables and dependency graph live in
[`docs/modules/modules.gen.md`](../modules/modules.gen.md).

These modules sit inside one bounded context, the scenario language. The
boundaries between the repository's contexts (language, kernel, runtime,
player, tooling) are declared in the
[context map](../context-map/lute/context-map.gen.md).

## Module registry

See the generated [Module registry](../modules/modules.gen.md#module-core) table:

- [`core`](../modules/modules.gen.md#module-core)
- [`narrative`](../modules/modules.gen.md#module-narrative)
- [`staging`](../modules/modules.gen.md#module-staging)
- [`timeline`](../modules/modules.gen.md#module-timeline)
- [`quest`](../modules/modules.gen.md#module-quest)
- [`time`](../modules/modules.gen.md#module-time)
- [`occasions`](../modules/modules.gen.md#module-occasions)
- [`knowledge`](../modules/modules.gen.md#module-knowledge)
- [`lore`](../modules/modules.gen.md#module-lore)

Semantic IDs are behavior IDs, not command-kind IDs. `requiredSemantics` is
compiler-derived, sorted, and cannot be authored (architecture-direction.md:133-153).
Plugins remain declarative vocabulary and typed bridges; `kind: "plugin"` is
capability-version gated and does not add a semantic ID.

### Module dependencies

See the generated [Module dependencies](../modules/modules.gen.md#dep-core) table
and dependency graph:

- [`core`](../modules/modules.gen.md#dep-core)
- [`narrative`](../modules/modules.gen.md#dep-narrative)
- [`staging`](../modules/modules.gen.md#dep-staging)
- [`timeline`](../modules/modules.gen.md#dep-timeline)
- [`quest`](../modules/modules.gen.md#dep-quest)
- [`time`](../modules/modules.gen.md#dep-time)
- [`occasions`](../modules/modules.gen.md#dep-occasions)
- [`knowledge`](../modules/modules.gen.md#dep-knowledge)
- [`lore`](../modules/modules.gen.md#dep-lore)

## Construct ownership and lowering

The columns in [`modules.gen.md`](../modules/modules.gen.md) are normative:
**reads/writes** describe engine-visible state; **evaluation** names the
instant at which the owner evaluates; **guarantees** are static guarantees
only; **obligation** is what a conforming engine must do. `IR` names the
execution-IR record or the absence of one.

### `core`

- [execution IR/envelope and baseline state/CEL contract](../modules/modules.gen.md#construct-core-execution-ir-envelope-and-baseline-state-cel-con)
- [addressing and stable line identity](../modules/modules.gen.md#construct-core-addressing-and-stable-line-identity)
- [bounded backward jump](../modules/modules.gen.md#construct-core-bounded-backward-jump)
- [jump that leaves a hub](../modules/modules.gen.md#construct-core-jump-that-leaves-a-hub)

### `time`

- [project clock; derived clock paths](../modules/modules.gen.md#construct-time-project-clock-derived-clock-paths)
- [clock advance/calendar movement](../modules/modules.gen.md#construct-time-clock-advance-calendar-movement)
- [calendar/schedule analysis](../modules/modules.gen.md#construct-time-calendar-schedule-analysis)
- [run boundary/prior mirrors/state tiers](../modules/modules.gen.md#construct-time-run-boundary-prior-mirrors-state-tiers)
- [season declaration/opening and quest rearm observation](../modules/modules.gen.md#construct-time-season-declaration-opening-and-quest-rearm-obser)
- [cadence (`once`, `share`, `spentBy`)](../modules/modules.gen.md#construct-time-cadence-once-share-spentby)

### `occasions`

- [occasion declaration/raise](../modules/modules.gen.md#construct-occasions-occasion-declaration-raise)
- [raisedWhen, terminal/outside-run](../modules/modules.gen.md#construct-occasions-raisedwhen-terminal-outside-run)
- [beat/entry/bundle eligibility and selection](../modules/modules.gen.md#construct-occasions-beat-entry-bundle-eligibility-and-selection)

### `quest`

- [quest document/root and declaration](../modules/modules.gen.md#construct-quest-quest-document-root-and-declaration)
- [objective declaration/completion/visibility](../modules/modules.gen.md#construct-quest-objective-declaration-completion-visibility)
- [occasion objectives/target and deadlines](../modules/modules.gen.md#construct-quest-occasion-objectives-target-and-deadlines)
- [subquests](../modules/modules.gen.md#construct-quest-subquests)
- [accept/start timing](../modules/modules.gen.md#construct-quest-accept-start-timing)
- [lifecycle state/failure reason](../modules/modules.gen.md#construct-quest-lifecycle-state-failure-reason)
- [rewards/grants](../modules/modules.gen.md#construct-quest-rewards-grants)
- [reward effects](../modules/modules.gen.md#construct-quest-reward-effects)
- [quest handlers/occasions](../modules/modules.gen.md#construct-quest-quest-handlers-occasions)
- [quest graph/chapter/season metadata](../modules/modules.gen.md#construct-quest-quest-graph-chapter-season-metadata)

### `knowledge`

- [entity domains/enums](../modules/modules.gen.md#construct-knowledge-entity-domains-enums)
- [relations/tiers/seeds/reserved/exclusive](../modules/modules.gen.md#construct-knowledge-relations-tiers-seeds-reserved-exclusive)
- [assert/retract and validity intervals](../modules/modules.gen.md#construct-knowledge-assert-retract-and-validity-intervals)
- [CEL fact queries](../modules/modules.gen.md#construct-knowledge-cel-fact-queries)
- [temporal queries](../modules/modules.gen.md#construct-knowledge-temporal-queries)
- [derived relations/rules/recursion/negation/guards](../modules/modules.gen.md#construct-knowledge-derived-relations-rules-recursion-negation-guard)
- [fact verdicts](../modules/modules.gen.md#construct-knowledge-fact-verdicts)
- [cast presence/epistemics](../modules/modules.gen.md#construct-knowledge-cast-presence-epistemics)

### `lore`

- [lore disclosure/read state](../modules/modules.gen.md#construct-lore-lore-disclosure-read-state)

### `narrative`

- [scene document/beat and section](../modules/modules.gen.md#construct-narrative-scene-document-beat-and-section)
- [line/speaker and lineId/voiceKey](../modules/modules.gen.md#construct-narrative-line-speaker-and-lineid-voicekey)
- [branch/choice and hub](../modules/modules.gen.md#construct-narrative-branch-choice-and-hub)
- [match/when/otherwise](../modules/modules.gen.md#construct-narrative-match-when-otherwise)
- [bounded backward jump](../modules/modules.gen.md#construct-narrative-bounded-backward-jump)
- [jump that leaves a hub](../modules/modules.gen.md#construct-narrative-jump-that-leaves-a-hub)
- [interpolation/localization](../modules/modules.gen.md#construct-narrative-interpolation-localization)

### `staging`

- [components/templates and `::use`](../modules/modules.gen.md#construct-staging-components-templates-and-use)
- [background/music/sfx/vfx](../modules/modules.gen.md#construct-staging-background-music-sfx-vfx)
- [actor/stage lifetime](../modules/modules.gen.md#construct-staging-actor-stage-lifetime)
- [camera/cg/video](../modules/modules.gen.md#construct-staging-camera-cg-video)

### `timeline`

- [timeline/track/clip/barrier](../modules/modules.gen.md#construct-timeline-timeline-track-clip-barrier)

### `core` (plugin wire)

- [plugin directive/capability snapshot](../modules/modules.gen.md#construct-core-plugin-wire-plugin-directive-capability-snapshot)
- [bridge replay/effects](../modules/modules.gen.md#construct-core-plugin-wire-bridge-replay-effects)

## Global evaluation order

The following is the single cross-module order. “Instant” means one engine
observation point: load, a clock stop, a raised occasion, a presentation, or a
lifecycle re-settle. Edges are normative only where both citations exist;
otherwise the gap rule below applies.

1. **Capability snapshot/load → IR gate → execution: GAP.** The normative
   requirement is architecture-direction.md:133-153 and
   scenario-dsl/0.32.0.md:195-203, but no reference-executor capability
   loader path exists in `crates/lute-trace/src/exec/`. **Proposed:** add a
   load-phase gate before any walk and refuse unsupported required IDs.
2. **Clock advance → derived clock refresh → clock-trigger observation →
   quest settle → occasions raise.** The normative advance stops and
   settle-before-raise rule is `docs/proposals/scenario-dsl/0.33.0.md:31-32`;
   implementation is `crates/lute-trace/src/exec/session/advance.rs:145-150`
   and `crates/lute-trace/src/exec/session/step.rs:164-180`.
3. **Season/run reset → prior snapshot/queued accepts → lifecycle settle.**
   Normative reset order is runtime/quest-lifecycle.md:173-180 and
   `docs/proposals/scenario-dsl/0.33.0.md:31-32`; implementation is
   `crates/lute-trace/src/exec/session/step.rs:378-385` and
   `crates/lute-trace/src/exec/session/lifecycle.rs:21-44`.
4. **Terminal/gate check → one raise eligibility snapshot → selection.**
   `docs/proposals/scenario-dsl/0.33.0.md:32-34`;
   selection is runtime/beats-and-occasions.md:249-298. Implementation is
   `crates/lute-trace/src/exec/session/step.rs:164-180` and
   `crates/lute-trace/src/exec/machine/quest.rs:720-783`.
5. **Raise phase differs by `judge`.** For default `judge: after`, selection
   and presentation → world handlers → objective judgment → grants and
   lifecycle handlers. For `judge: before`, objective judgment → beat
   selection/presentation → deferred world handlers → grants and lifecycle
   handlers. The normative phase table is
   `docs/proposals/scenario-dsl/0.33.0.md:36-41`; implementation is
   `crates/lute-trace/src/exec/session/step.rs:191-195,330-334`,
   `crates/lute-trace/src/exec/session/lifecycle.rs:101-111,245-257`, and
   `crates/lute-trace/src/exec/machine/quest.rs:293-295`.
6. **Presentation → knowledge delta/closure → quest re-settle → next
   presentation.** Normative phase and fact-delta order are
   `docs/proposals/scenario-dsl/0.33.0.md:36-41` and
   `docs/proposals/scenario-dsl/0.32.0.md:110-133`; implementation is
   `crates/lute-trace/src/exec/session/lifecycle.rs:21-44` and
   `crates/lute-trace/src/exec/machine/quest.rs:430-610`.
7. **Quest objective grant → quest grant → lifecycle handler → cascade.**
   Normative grant order is runtime/quest-lifecycle.md:560-645 and
   implementation is `crates/lute-trace/src/exec/machine/quest.rs:580-720`.
8. **Beat presentation → beat `advances` → recursive clock movement.**
   Normative rule is `docs/proposals/scenario-dsl/0.33.0.md:31-32`; implementation is
   `crates/lute-trace/src/exec/session/advance.rs:145-150`.
9. **Timeline expansion/flattening → stamped ordering → barrier → next
   command: GAP.** The normative flattening rule is
   `docs/proposals/scenario-dsl/0.33.0.md:29-30`; the reference executor explicitly
   records a non-executing barrier at
   `crates/lute-trace/src/exec/machine/commands.rs:333-340` and says no real
   timeline clock exists in `crates/lute-trace/src/exec/machine/mod.rs:56-60`.
   **Proposed:** implement local-clock sorting and make the barrier wait for
   all clips before the next command (including the documented failure policy).

### Explicit gaps and proposed rules

The following orderings are not currently specified; the proposal is explicit
so an engine cannot silently choose a different meaning.

- **Target binding → `raisedWhen`** is implied but not universal
  (`docs/proposals/scenario-dsl/0.33.0.md:32-34`). **Proposed:** bind target/payload first,
  then evaluate gate, terminal, and beat guards against that binding.
- **Intermediate clock engine writes → settle** is ambiguous
  (`docs/proposals/scenario-dsl/0.33.0.md:31-32`). **Proposed:** apply writes at each stop,
  refresh derived paths, settle, then raise.
- **Terminal re-check between nested/intermediate raises** is unspecified
  (`docs/proposals/scenario-dsl/0.33.0.md:32-34`). **Proposed:** re-check terminal before
  every raise, including each intermediate and nested `advances` stop.
- **Beat body/`::end` → `advances`** is unspecified
  (`docs/proposals/scenario-dsl/0.33.0.md:31-32`). **Proposed:** execute the complete presented
  body and its end segment, settle, then perform `advances`.
 - **Same-time timeline clips** lack observation semantics
   (`docs/proposals/scenario-dsl/0.33.0.md:29-30`). **Proposed:** sort by
   `(at, track index, source index)` and apply state writes in that order; each
   later clip observes earlier writes.
- **Plugin nonblocking completion → barrier** lacks failure/timeout semantics
  (runtime/bridge-protocol.md:69-99). **Proposed:** a barrier waits for all
  clips; timeout/error aborts the barrier and emits no later clip effects.
 - **Fact delta batching → condition snapshot** lacks one universal boundary
   (`docs/proposals/scenario-dsl/0.33.0.md:33-34`). **Proposed:** each
   command/event is one token; apply all writes in command order, close
   derived facts, then expose the resulting snapshot to the next condition.
- **Overlapping season openings** have no order
  (`docs/proposals/scenario-dsl/0.33.0.md:31-32`). **Proposed:** sort season IDs by canonical
  project order and open/reset in that order; all opens complete before settle.

Every proposed rule above MUST become a cited normative spec rule and a
reference-executor conformance case before it is treated as settled.
