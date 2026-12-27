<!-- Generated from modules.json by scripts/render-docs-tables.py. Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->

# Lute domain modules and construct ownership

## Module registry

| module | owns | semantic ids (all version 1) |
| --- | --- | --- |
| <a id="module-core"></a>core | execution-IR envelope, baseline state ownership, CEL profile, capability gate, identity/addressing, bounded backward jumps, jumps that leave hubs | lute.core/1<br>lute.core.boundedJump/1<br>lute.core.hubLeave/1 |
| <a id="module-narrative"></a>narrative | documents, lines, choices, match, hubs, control flow and components | lute.core/1 |
| <a id="module-staging"></a>staging | background/music/sfx/vfx, actors, camera, CGs and video | lute.staging/1 |
| <a id="module-timeline"></a>timeline | timing stamps and barriers | lute.timeline/1 |
| <a id="module-quest"></a>quest | quest/objective lifecycle, handlers, accepts, deadlines and rewards | lute.quest.lifecycle/1<br>lute.quest.rewards/1<br>lute.quest.rewardEffects/1 |
| <a id="module-time"></a>time | clock, calendar, cadence, seasons and resets | lute.time.clock/1<br>lute.time.cadence/1<br>lute.time.seasons/1 |
| <a id="module-occasions"></a>occasions | gates, terminal state, occasion raises and beat eligibility/selection | lute.occasions.selection/1<br>lute.occasions.gates/1 |
| <a id="module-knowledge"></a>knowledge | vocabulary, facts, Datalog, CEL fact queries and temporal queries | lute.knowledge.facts/1<br>lute.knowledge.rules/1<br>lute.knowledge.temporal/1 |
| <a id="module-lore"></a>lore | lore entries, disclosure and read state | lute.lore/1 |

## Module dependencies

| module | dependencies (reads/ordering) |
| --- | --- |
| <a id="dep-core"></a>[core](#module-core) | none; baseline state/CEL and command walk |
| <a id="dep-narrative"></a>[narrative](#module-narrative) | `core`; source organization lowers to baseline records |
| <a id="dep-staging"></a>[staging](#module-staging) | `core`, `timeline`; presentation records consume assets and stamps |
| <a id="dep-timeline"></a>[timeline](#module-timeline) | `core`; stamps and barriers wrap command execution |
| <a id="dep-quest"></a>[quest](#module-quest) | `core`, `time`, `occasions`, `knowledge`; lifecycle reads clock/raises/facts and emits grants |
| <a id="dep-time"></a>[time](#module-time) | `core`; clock/reset observations invoke `quest` and hand raise to `occasions` |
| <a id="dep-occasions"></a>[occasions](#module-occasions) | `core`, `time`, `knowledge`; gates and candidate selection read current state/facts |
| <a id="dep-knowledge"></a>[knowledge](#module-knowledge) | `core`, `time`; fact validity reads narrative time and state |
| <a id="dep-lore"></a>[lore](#module-lore) | `core`, `knowledge`, `occasions`, `time`; disclosure effects use facts, selection, and cadence |

## Constructs: core

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-core-execution-ir-envelope-and-baseline-state-cel-con"></a>execution IR/envelope and baseline state/CEL contract | compiled artifact, project/profile declarations | envelope `irVersion`, `celEnv`, `requiredSemantics`, `owner:engine` state | artifact declarations and capability matrix | none | load, before playback | CEL profile, format, required IDs and owned-write records are validated (scenario-dsl/0.32.0.md:135-203) | refuse before playback if any required ID is unsupported; refuse engine-owned writes | `lute.core/1` |
| <a id="construct-core-addressing-and-stable-line-identity"></a>addressing and stable line identity | `meta.id`, `code`, identity templates; generated `position` | `position`, `lineId`, `voiceKey`, source-map metadata | document/component prefixes and speaker/code | tagging may backfill source `code`; playback writes none | compile normalization, before execution | `position` is positional; line/voice keys are stable joins (docs/runtime/execution-model.md:148-158) | execute array order and treat stable keys as opaque | `lute.core/1` |
| <a id="construct-core-bounded-backward-jump"></a>bounded backward jump | `::jump{to="L" max="N"}` to an earlier `::label`; `when=` combines with `max` | `jump` command with `max` (an integer in 1..99); its target is the position of the first record after the label | `max`; the jump's per-walk take counter | the counter, local to one walk and rebuilt by replay (no snapshot field) | at the jump: if the counter is below `max` it is incremented and control moves to the head, otherwise control falls through; the counter returns to 0 whenever control reaches the head from outside the jump's region | literal `max`; loop regions stay in one body, are entered only at the head label and nest without crossing; every flow analysis joins at labels and iterates a loop head to a fixed point (scenario-dsl/0.51.0.md §3.2-§3.4) | keep one counter per bounded jump per walk and reset it by position as specified; an engine that ignores `max` either loops without bound or never loops, so refuse an artifact whose `requiredSemantics` has the id when it is unsupported (collected only by an artifact that has a bounded jump, scenario-dsl/0.51.0.md §3.6) | `lute.core.boundedJump/1` |
| <a id="construct-core-jump-that-leaves-a-hub"></a>jump that leaves a hub | a forward `::jump{to="L"}` from a `<hub>` option or `<return>` body to a label after the hub (`when=` allowed, never `max`) | `jump` command with `leaves` (an integer ≥ 1: the hub option or `<return>` bodies between the jump and its label's body) | `leaves` | none (walk-local; no snapshot field) | at the jump: the range ends, each of the `leaves` hub visits it leaves ends (no `<return>` body runs, no presentation again), control continues at the target | a jump enters no body that runs as its own range (`E-JUMP-INTO-BODY`); `leaves` counts the hub bodies left (scenario-dsl/0.52.0.md §5.1-§5.2) | end exactly `leaves` hub visits; refuse at load a count that does not reach the target from the hub ranges around the jump, and `leaves` with `max`; an engine that ignores `leaves` presents the hub again, so refuse an artifact whose `requiredSemantics` has the id when it is unsupported (collected only by an artifact with such a jump, scenario-dsl/0.52.0.md §5.2-§5.3) | `lute.core.hubLeave/1` |

## Constructs: time

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-time-project-clock-derived-clock-paths"></a>project clock; derived clock paths | schema `clock`; reserved `clock.index`, `weekday`, `weekdayLabel`, `ended` | `clock` envelope; derived paths | day/slot/week and endpoint | engine clock paths only | after each movement, before settle/raise | finite domains and read-only derived paths (`docs/proposals/scenario-dsl/0.33.0.md:31-32`) | derive exact index/weekday/end and never permit content writes | `lute.time.clock/1` |
| <a id="construct-time-clock-advance-calendar-movement"></a>clock advance/calendar movement | play `advance`; beat/entry `advances` | `advances` fields; advance is driver input | current clock, bounds, raises | engine day/slot | each intermediate stop and final stop | monotone movement and declared stopping points (`docs/proposals/scenario-dsl/0.33.0.md:31-32`) | settle and raise at every specified stop; nested advances recurse | `lute.time.clock/1` |
| <a id="construct-time-calendar-schedule-analysis"></a>calendar/schedule analysis | `lute calendar` axes and declarations | analysis output, no command | bounded axes, beats, quests, clock | none | analysis only | bounded grid is not proof outside its axes | report bounded evidence, never claim unbounded absence | `lute.time.clock/1` |
| <a id="construct-time-run-boundary-prior-mirrors-state-tiers"></a>run boundary/prior mirrors/state tiers | `newRun`, `prev.*`, `state:` tiers | tier/state entries; no boundary command | run/user/app/season and prior snapshots | reset scoped tiers; write `prev` snapshots | boundary before first new-run settle | ownership and tier reset checks | reset exact tiers, preserve quest instance counters, expose prior snapshot | `lute.time.seasons/1` |
| <a id="construct-time-season-declaration-opening-and-quest-rearm-obser"></a>season declaration/opening and quest rearm observation | schema `seasons`, quest `tier`, `rearm` | `seasons`, quest tier/rearm fields | live edge, prior value, cadence records | season state/cadence and season-tier scratch | false→true opening; rearm at settle start | typed live/rearm conditions | reset before same-window evaluation; no reset handler | `lute.time.seasons/1` |
| <a id="construct-time-cadence-once-share-spentby"></a>cadence (`once`, `share`, `spentBy`) | beat/entry `once`, `share`, `spentBy` | fields on beat/entry records | spend records, clock window, latch | spend records atomically | admission/presentation | legal cadence domains | preserve shared atomicity and spentBy latch | `lute.time.cadence/1` |

## Constructs: occasions

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-occasions-occasion-declaration-raise"></a>occasion declaration/raise | manifest `occasions`, clock `raise`, host raise | capability/beat `on` fields; no occasion command | target, payload, gate, terminal | raise binding and presentation records | after clock-trigger observation and lifecycle settle | known occasion/target vocabulary | bind target, evaluate gate/terminal, and raise once with one eligibility snapshot | `lute.occasions.selection/1` |
| <a id="construct-occasions-raisedwhen-terminal-outside-run"></a>raisedWhen, terminal/outside-run | manifest gate/terminal declarations | `gates`, `terminal`, `outsideRun` | gate, terminal and persistence state | terminal record | immediately before ordinary raise | gate/terminal type and reachability checks | suppress ordinary raises when terminal; allow only declared outside-run raises | `lute.occasions.gates/1` |
| <a id="construct-occasions-beat-entry-bundle-eligibility-and-selection"></a>beat/entry/bundle eligibility and selection | scene/lore `on`, `when`, `priority`, `after`, `also` | beat/entry records | gates, target, facts, cadence, prerequisites | presentation/spend/read state | one snapshot at raise; priority then project order | typed guards and deterministic ties | select once; sequence/also settle between presentations | `lute.occasions.selection/1` |

## Constructs: quest

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-quest-quest-document-root-and-declaration"></a>quest document/root and declaration | `kind: quest`; `<quest ...>` | `Command::Quest`/`QuestCmd` | CEL, parent/child and quest state | declaration plus reserved lifecycle state | lifecycle fixpoint | admissible quest body/attributes (docs/records/phase2-inventory/quest.md:26-28) | instantiate declarations and settle in deterministic project order to fixpoint | `lute.quest.lifecycle/1` |
| <a id="construct-quest-objective-declaration-completion-visibility"></a>objective declaration/completion/visibility | `<objective done visibleWhen optional>` | `ObjectiveEntry` | done/visibility/facts/state | objective done and body-once state | continuous settle; visibility at presentation query | Bool profile; visibility never gates done | monotone done, evaluate visibility without lifecycle mutation | `lute.quest.lifecycle/1` |
| <a id="construct-quest-occasion-objectives-target-and-deadlines"></a>occasion objectives/target and deadlines | objective `on`, `target`, `by`, `until` | fields on `ObjectiveEntry` | raise target, done, deadline | objective done/failed | raise judgment then settle (`done` before failure) | shape and target checks | filter active/target-compatible objectives; defer `by` as specified | `lute.quest.lifecycle/1` |
| <a id="construct-quest-subquests"></a>subquests | objective `quest=` and child quest | `ObjectiveEntry.quest` | child state, parent mode | parent derived done; child cascade/supersede | child activation before objective/fail/completion fixpoint | tier/reference compatibility | synthesize child-complete done; cascade terminal children | `lute.quest.lifecycle/1` |
| <a id="construct-quest-accept-start-timing"></a>accept/start timing | `start`, `<accept>`, `at=nextRun`, `activate=accept` | `QuestCmd.start/accept`, `Command::Accept` | queue, run boundary, parent state | active state and activation stamp | next settle (queued next-run after reset) | acceptance syntax and references | consume once at defined settle; do not activate immediately | `lute.quest.lifecycle/1` |
| <a id="construct-quest-lifecycle-state-failure-reason"></a>lifecycle state/failure reason | reserved `quest.*.state`, `.failedBy`, objective flags | reserved state entries | all legal CEL reads | engine-only lifecycle state | activation → objective/deadline → fail → completion → cascade | reserved paths and state domain | persist state, reason, activated time, and instance | `lute.quest.lifecycle/1` |
| <a id="construct-quest-rewards-grants"></a>rewards/grants | nested/direct `<reward>` | `QuestCmd.rewards`, `ObjectiveEntry.rewards`; grant transcript | transition, `when`, instance/index | host settlement and grant ledger | objective grant, then quest grant, before lifecycle handler | owner-relative declaration order and CEL | emit `(quest,instance,objective,index)` and deduplicate | `lute.quest.rewards/1` |
| <a id="construct-quest-reward-effects"></a>reward effects | a reward kind's `effects: { retracts, asserts, accepts }` | `RewardEntry.retracts`, `.asserts`, `.accepts` (`@target` bound at compile) | the granted reward | facts; accepted quests | at the grant, after its `grant` record: retracts, asserts, then accepts, before the next reward and the lifecycle handler | judged as the `::retract`/`::assert`/`::accept` they stand for | apply through the assert/retract and accept paths; record each with the grant's identity (`grant`) | `lute.quest.rewardEffects/1` |
| <a id="construct-quest-quest-handlers-occasions"></a>quest handlers/occasions | `<on event when target>` | `Command::On`/`OnCmd` | one pre-event snapshot | body commands/facts/accepts | default `judge: after`: after candidate selection/presentation, before objective judgment; `judge: before`: deferred until after beats | event/target checks | execute document order; sibling handlers do not see sibling writes | `lute.quest.lifecycle/1` |
| <a id="construct-quest-quest-graph-chapter-season-metadata"></a>quest graph/chapter/season metadata | `follows`, `chapters`, season metadata | `prereqEdges`, index metadata | graph and selection state | metadata only | candidate selection/indexing, not lifecycle gate | references and graph shape | keep graph selection separate from activation/settlement | — |

## Constructs: knowledge

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-knowledge-entity-domains-enums"></a>entity domains/enums | schema `entities`, `enums` | `entities[]`, `enums[]` | schema vocabulary | engine open-member ids | project resolution | closed-domain, type and membership checks | expose stable open IDs | `lute.knowledge.facts/1` |
| <a id="construct-knowledge-relations-tiers-seeds-reserved-exclusive"></a>relations/tiers/seeds/reserved/exclusive | schema `relations`, `facts`, `reserved`, `excludes`, `tier` | `relations[]`, `seedFacts[]` | domains and tier policy | seed/engine/content fact stores | load/reset before commands | arity/domain/ownership/exclusion checks | enforce ownership, keyed replacement, tier reset and seed materialization | `lute.knowledge.facts/1` |
| <a id="construct-knowledge-assert-retract-and-validity-intervals"></a>assert/retract and validity intervals | `::assert`, `::retract`; implicit history | `AssertCmd`, `RetractCmd`; fact history | live facts and `validAt` time | current facts/tombstones/history | sequential command order; one token per delta | ground assert, wildcard retract, half-open intervals | apply in order, preserve history, recompute closure | `lute.knowledge.facts/1` |
| <a id="construct-knowledge-cel-fact-queries"></a>CEL fact queries | `holds`, `count`, `countDistinct` | CEL/`expr` calls | current fact store | none | each condition against current snapshot | arity and domain checks | exact matching/cardinality | `lute.knowledge.facts/1` |
| <a id="construct-knowledge-temporal-queries"></a>temporal queries | `validAt`, `now` | CEL/`expr` calls | fact history and clock | none | each condition against current snapshot | temporal argument checks | exact narrative ticks and half-open intervals | `lute.knowledge.temporal/1` |
| <a id="construct-knowledge-derived-relations-rules-recursion-negation-guard"></a>derived relations/rules/recursion/negation/guards | schema `derive`, `rules`, `not`, `cel(...)` | `RelationEntry`, `RuleEntry`, `BodyEntry` | lower strata and scalar state | derived tuples only | stratified least-fixpoint after deltas | safety, finite terms, stratification, aggregate-cycle rejection | deterministic minimal model; unknown guards derive nothing | `lute.knowledge.rules/1` |
| <a id="construct-knowledge-fact-verdicts"></a>fact verdicts | checker analysis of guards/scenario | diagnostics, no runtime field | May/Must flow and paths | none | check/analysis | impossible/guaranteed/possible are sound and bounded | runtime remains authoritative | `lute.knowledge.facts/1` |
| <a id="construct-knowledge-cast-presence-epistemics"></a>cast presence/epistemics | schema `cast`; ordinary truth/belief relations/rules | line/context plus ordinary relation/rule records | presence, reserved facts, truth/testimony/belief | observations/testimony facts; derived beliefs | checker assumptions and normal fixpoint | presence implication and separated truth/knowledge | preserve holder-first tuples; enforce engine presence facts | `lute.knowledge.facts/1` |

## Constructs: lore

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-lore-lore-disclosure-read-state"></a>lore disclosure/read state | `kind: lore`, `<entry>`, lore beat, body asserts | lore artifact, `EntryCmd`/`BeatCmd`, ordinary assert commands | eligibility, facts, `entry.*.read` | facts and engine read flags | eligibility, then body, then read flags | first-read effects only; entry body admission | maintain read/reread flags and apply disclosures in command order | `lute.lore/1` |

## Constructs: narrative

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-narrative-scene-document-beat-and-section"></a>scene document/beat and section | scene frontmatter, `##` headings with optional `{#id}` | `meta.beat`, `sections` table, addressed commands | occasion, target, state, after/visited | scene scratch and body effects | eligibility at raise; commands at PC | beat attributes, section admission | reset/present scene and walk command order | `lute.core/1` |
| <a id="construct-narrative-line-speaker-and-lineid-voicekey"></a>line/speaker and lineId/voiceKey | `@speaker{code}: text`; identity templates | `kind: line` fields | state/defs/interpolation | none at runtime | PC presentation | speaker, uniqueness and placeholder checks | present opaque stable IDs and text | `lute.core/1` |
| <a id="construct-narrative-branch-choice-and-hub"></a>branch/choice and hub | `<branch>`, `<choice>`, `<hub>`, `<return>` | `kind: choice`/`hub` | option guards, selection, visits | `scene.choices`, `scene.visited` | record admission and each hub revisit | IDs, guards, target/convergence checks | offer eligible options; route and persist visits | `lute.core/1` |
| <a id="construct-narrative-match-when-otherwise"></a>match/when/otherwise | `<match>`, `<when>`, `<otherwise>` | `kind: match` | subject and arm tests | selected body effects | PC, top-to-bottom first match | CEL, exhaustiveness and unset semantics | choose one arm and route converge | `lute.core/1` |
| <a id="construct-narrative-bounded-backward-jump"></a>bounded backward jump | `::jump{to max}` back to an earlier `::label` | `kind: jump` with `max` | the jump's per-walk counter | none | at the jump: taken while takes remain, else fall through; the counter resets when control reaches the head from outside the loop | `E-JUMP-MAX`, loop scope, entry and nesting rules (dsl 0.51.0 §3.2) | count takes per jump index, reset by position, rebuild on replay (no snapshot field) | `lute.core.boundedJump/1` |
| <a id="construct-narrative-jump-that-leaves-a-hub"></a>jump that leaves a hub | `::jump{to}` from a hub option or `<return>` body to a label after the hub | `kind: jump` with `leaves` | none | none | at the jump: end `leaves` hub visits, continue at the target | `E-JUMP-INTO-BODY`; `leaves` counted by the label pass (dsl 0.52.0 §5.1-§5.2) | end exactly that many hub visits; validate the count at load (no snapshot field) | `lute.core.hubLeave/1` |
| <a id="construct-narrative-interpolation-localization"></a>interpolation/localization | `{{...}}`, locale bundles | placeholders; `texts`, option labels | live state/target and stable IDs | locale maps only | locale selection then interpolation at render | ref/type/locale key checks | deterministic fallback policy and current-value rendering | `lute.core/1` |

## Constructs: staging

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-staging-components-templates-and-use"></a>components/templates and `::use` | component declarations and `::use` | compile-time expansion/source map; no runtime use | params/caller state | effect-enabled component writes | expansion before lowering | cycle, arity/type and atomic guard checks | never expose `::use`; execute expanded records | none (compile-time) |
| <a id="construct-staging-background-music-sfx-vfx"></a>background/music/sfx/vfx | `::bg`, `::music`, `::sfx`, `::vfx` | corresponding command kinds | assets/timing | presentation state | command order/timeline local time | closed attrs/assets | render and honor blocking/timing | `lute.staging/1` |
| <a id="construct-staging-actor-stage-lifetime"></a>actor/stage lifetime | `::actor` and compiler injections | `kind: actor` | cast/stage model | stage membership/pose | authored order plus deterministic injections | cast/action checks | execute show/reposition/reset/auto-hide | `lute.staging/1` |
| <a id="construct-staging-camera-cg-video"></a>camera/cg/video | `::camera`, `::cg`, `::video` directives | command kinds | transforms/assets | camera/media state | sequential or timeline time | attr/media domains | execute and honor wait | `lute.staging/1` |

## Constructs: timeline

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-timeline-timeline-track-clip-barrier"></a>timeline/track/clip/barrier | `<timeline>`, `<track>`, `at`; `::set` | stamped flattened commands and `kind: barrier` | `Stamp.timeline`, `Stamp.at`, barrier timeline/at | clip placement and barrier join | sort clips by timeline placement; barrier joins before walk continuation | timeline placement/track overlap and barrier shape checks | preserve ordering and joins independently of payload; per-command `wait`/`duration`/`delay` stay with owning command | `lute.timeline/1` |

## Constructs: core (plugin wire)

| construct | syntax | IR | reads | writes | evaluation point | static guarantees | engine obligation | semantic id |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="construct-core-plugin-wire-plugin-directive-capability-snapshot"></a>plugin directive/capability snapshot | plugin manifest, `::pluginTag`, bridge YAML | `kind: plugin`, `capabilitySnapshot` | typed fields and snapshot | declared effects only | command position; capability gate before playback | schema, permission and exact snapshot checks | dispatch only declared plugin; reject incompatible snapshot | `lute.core/1` |
| <a id="construct-core-plugin-wire-bridge-replay-effects"></a>bridge replay/effects | `replay: recorded\|deterministic\|none` | plugin record effects metadata | bridge result and replay ledger | listed effects after return, declaration order | after bridge return; `wait` may block | typed result/effect paths and replay declaration | apply effects, record/replay deterministically, define host errors | `lute.core/1` |

## Module dependency graph

```mermaid
flowchart LR
  core["core"]
  narrative["narrative"]
  staging["staging"]
  timeline["timeline"]
  quest["quest"]
  time["time"]
  occasions["occasions"]
  knowledge["knowledge"]
  lore["lore"]
  narrative --> core
  staging --> core
  staging --> timeline
  timeline --> core
  quest --> core
  quest --> time
  quest --> occasions
  quest --> knowledge
  time --> core
  occasions --> core
  occasions --> time
  occasions --> knowledge
  knowledge --> core
  knowledge --> time
  lore --> core
  lore --> knowledge
  lore --> occasions
  lore --> time
```
