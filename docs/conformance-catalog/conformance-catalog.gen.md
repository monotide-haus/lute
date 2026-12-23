<!-- Generated from conformance-catalog.json by scripts/render-docs-tables.py. Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->

# Lute conformance suite catalog

## Fixture layout

| file | role |
| --- | --- |
| <a id="file-source-lute"></a>`source.lute` | the authored document (for provenance — an engine never reads it) |
| <a id="file-schema-yaml"></a>`schema.yaml` | the `uses:`-imported state / relational schema (present only when the source needs one) |
| <a id="file-artifact-json"></a>`artifact.json` | the **compiled artifact** — `lute compile source.lute -o artifact.json`, checked in verbatim; this is the engine's only input |
| <a id="file-mock-yaml"></a>`mock.yaml` | the mock playthrough (the same `state:`/`facts:`/`choose:`/`events:`/`accepts:` surfaces `lute trace --mock` reads) |
| <a id="file-expected-json"></a>`expected.json` | the machine transcript the runtime contract requires: the `data` of the `lute run --json` answer, pretty-printed with sorted keys |
| <a id="file-entry-txt"></a>`entry.txt` | lore fixtures only (dsl 0.19.0): the one entry id the run presents, passed as `--entry <id>` — a lore artifact has no sequence to play, so `lute run` refuses it without one. The Rust harness (`crates/lute-cli/tests/conformance.rs`) does the same: when a fixture directory holds `entry.txt`, it appends `--entry` and the file's trimmed contents to the `lute run` arguments |
| <a id="file-beat-txt"></a>`beat.txt` | bundle-beat fixtures only (dsl 0.23.0 §4): the one beat id the run presents, passed as `--beat <id>`; the Rust harness appends it the same way |
| <a id="file-loc-locale-json-locales-json"></a>`loc/<locale>.json`, `locales.json` | translated fixtures only: authored `lute loc export`-shaped translations, and the bundle `lute loc import` builds from them, merged by `lute compile --locale-bundle locales.json` |

## Exit codes

| code | meaning |
| --- | --- |
| <a id="exit-exit-0"></a>`0` | a complete walk |
| <a id="exit-exit-1"></a>`1` | an incomplete walk (`RUN_INCOMPLETE`): a `choice`/`hub` was reached with no mock decision; or an artifact that writes a path it does not own (`RUN_FAILED`, `E-RUN-OWNED-WRITE`) |
| <a id="exit-exit-2"></a>`2` | a refused call: unreadable/malformed artifact or mock, an artifact carrying a removed 0.36 field or a command without `position` (`E-IR-REMOVED-FIELD`), an `irVersion` outside the engine's major.minor line, an unknown command `kind`, or invalid arguments |

## Conformance fixtures

| fixture | contract surface exercised |
| --- | --- |
| <a id="fixture-choice-basic"></a>`choice-basic` | `choice` control flow — the mock forces one branch option; the chosen id lands in the `selectionKey` slot and the option body runs to the converge |
| <a id="fixture-choice-into-jump"></a>`choice-into-jump` | `<choice into=… value=…>` writes its record first (dsl 0.49.0 §5.1) — the forced `left` arm ends in a `::jump`, and its `set run.dir` precedes the arm's line, so the jump cannot skip it; `run.dir` is `left` at the end |
| <a id="fixture-match-otherwise"></a>`match-otherwise` | `match` precedence — the seeded subject matches no arm, so the `otherwise` target is taken (execution-model.md `arm ?? otherwise ?? converge`) |
| <a id="fixture-match-range"></a>`match-range` | `match` over a numeric subject with range arms (dsl 0.18.0) — `..0`, `1..3`, `4..` lower to `>=`/`<=`/`&&` comparisons in `expr`; the seeded score `3` sits on the inclusive upper bound of `1..3`, so arm 2 is taken |
| <a id="fixture-hub-once-exit"></a>`hub-once-exit` | `hub` re-presentation — the mock forces `[probe, probe, leave]`; `probe` is `once` (the second force is refused) and `leave` is the `exit` option that leaves the hub |
| <a id="fixture-facts-datalog-rule"></a>`facts-datalog-rule` | the **Datalog least-fixpoint** — an `assert` delta plus a seeded fact drive the derived relation `suspected` (cel-and-facts.md); a `holds(...)` guard over the derived relation returns a definite answer |
| <a id="fixture-quest-complete"></a>`quest-complete` | the **quest lifecycle** — `start=true` activation, monotone objective completion, derived quest completion, and the `questComplete` `<on>` handler body (quest-lifecycle.md) |
| <a id="fixture-quest-subquest"></a>`quest-subquest` | the **subquest fail cascade** — the seeded `run.giveUp` fires `parentQ`'s authored `fail`, and its `quest=`-linked child `findKey` fails with it; each failing `quest` record carries `failedBy` (`fail` for the parent, `cascade` for the child, dsl 0.24.0 §2) and the final state holds the read-only `quest.<id>.failedBy` paths beside each `outcome="failed"` grant |
| <a id="fixture-end-reason"></a>`end-reason` | the **`::end` walk terminator** (dsl 0.8.0) — the forced arm's `end` record stops the walk with its `reason` surfaced; the shared converge one record later is never reached, and the run is still `complete` |
| <a id="fixture-lore-entry"></a>`lore-entry` | a **lore entry, first read** (dsl 0.19.0, lore-entries.md) — `entry.txt` names `scientistLog1`, so the run presents that one `entry` record: the `entry` event carries `firstRead: true` and `eligible`, the body segment runs to the next `entry` record (its `match` picks arm 1 from the seeded `run.labBurned: true`), the first-read `assert`/`set` apply, and the engine then sets `entry.scientistLog1.read` — the sibling `scientistLog2` is never presented and its `read` path stays `false` |
| <a id="fixture-lore-entry-reread"></a>`lore-entry-reread` | the same entry **re-read** — the mock seeds `entry.scientistLog1.read: true`, so the text presents (the `otherwise` arm) and the `assert`/`set` records are recorded as `skipped` events (`effect` + the record's `path`/`fact`/`pattern`) without changing state or facts |
| <a id="fixture-command-staging"></a>`command-staging` | staging/timeline command records: `bg` (`::bg`), `music` (`playback`), `sfx`, `vfx` (`type`), `actor` (`::actor`), `camera` (`focus`/`framing`/`move`/`transition`), `cg` (`display`), `video` (`display`), plus the timeline `barrier`; all are compiled and replayed in one linear scene |
| <a id="fixture-command-lifecycle"></a>`command-lifecycle` | lore beat presentation (`beat`), quest acceptance (`accept`), and fact retraction (`retract`) in a beat selected by `beat.txt` |
| <a id="fixture-command-plugin"></a>`command-plugin` | a local capability plugin's mock bridge (`plugin`) with an unanswered bridge result; the runner records the external call without host invocation, and the record carries the call's typed `attrs` (dsl 0.41.0 §5.5) |
| <a id="fixture-cel-numbers"></a>`cel-numbers` | typed `int`/`double` CEL literals and arithmetic, including truncating division, modulo, conversions, and numeric rendering |
| <a id="fixture-cel-facts"></a>`cel-facts` | list-form `holds`, `count` and `countDistinct` with `_` wildcards over a seeded fact and an asserted one |
| <a id="fixture-cel-presence"></a>`cel-presence` | `has()` and quoted-key `in` presence checks plus indexed state reads |
| <a id="fixture-cel-errors"></a>`cel-errors` | condition-error-as-not-satisfied and `::set` evaluation errors that halt without a partial write |
| <a id="fixture-grant-instance"></a>`grant-instance` | a single-walk `lute run` fixture pinning `instance` and `index` field presence on objective and quest rewards; multi-run identity is pinned by `crates/lute-cli/tests/grant_identity.rs` |
| <a id="fixture-grant-replay"></a>`grant-replay` | a single-walk `lute run` fixture pinning stable grant identity fields and objective/index coordinates; replay and multi-run identity are pinned by `crates/lute-cli/tests/grant_identity.rs` |
| <a id="fixture-reward-effects"></a>`reward-effects` | 0.50.0 §5.6 reward kind `effects` (a local plugin's `rewardKinds`): each effect record follows its `grant` record and carries the grant's identity (`grant: { quest, instance, index, objective?, kind }`, no `position`) — an objective-level assert (`BADGE` on `first.greet`), then on completion a retract (`REVOKE`), an assert (`BADGE`), a `when=` false reward with no grant and no effect (`SCAR`), an accept of the already-active `helper` (`ignored`), and an accept of the accept-driven `second`, which activates on the next lifecycle round; the `questComplete` handler reads `met(mira)` true and `met(theo)` false (grants precede the handler); `doomed`'s `outcome="failed"` reward asserts `rival(mira)` before its `questFailed` handler reads it |
| <a id="fixture-bounded-jump"></a>`bounded-jump` | 0.51.0 §3.7 bounded backward jumps (`jump` with `max`): a retry loop taken `max` times then left by fall-through; a loop its `when=` guard leaves early; nested loops whose inner counter resets on each outer iteration; two jumps sharing a head (the inner take keeps the outer count, the outer take resets the inner); a `<branch>` in a loop driven by a three-decision script (`retry: [yes, yes, no]`); a `<hub>` in a loop, each visit from presentation 0 with its list replayed per visit; a loop inside a hub option body, starting over on each visit. The mid-loop save is the session case `session/bounded-jump` |
| <a id="fixture-hub-leave"></a>`hub-leave` | 0.52.0 §5.3 (#216) jumps that leave hubs (`jump` with `leaves`): the issue scene, where `take` jumps past the hub and the visit ends (the scripted `leave` is never used); a jump out of two nested hubs (`leaves: 2`) that continues after both; a jump out of the inner hub only, after which the outer hub presents again; a jump from the `<return>` body, which ends the visit; a guarded leaving jump whose guard is false, so it falls through and the hub presents again. The save after a leave is the session case `session/hub-leave` |
| <a id="fixture-identity-explicit-component"></a>`identity/explicit-component` | explicit `instance="use-001"`/`use-002` component scopes; nested component joins remain stable under insertion |
| <a id="fixture-identity-insertion-before-repeat"></a>`identity/insertion-before-repeat` | inserting before a repeated component preserves authored instance identities |
| <a id="fixture-identity-rename-ledger"></a>`identity/rename-ledger` | a project manifest's quest rename expands to objective/state pairs in `identityRenames`; `requiredSemantics` includes `lute.identity.renames/1` |
| <a id="fixture-identity-save-collision"></a>`identity/save-collision` | the real rename ledger is paired with `save-before.json` and `migration-report.json`; engines MUST reproduce the report's refusal/coalescing outcomes before mutating saves |
| <a id="fixture-section-ids"></a>`section-ids` | dsl 0.37.0 §3.1 sections: `## Heading {#id}` lands in `sections[]` as `{section, heading, id}`; the middle section has no id and keeps only its positional fallback; each command `position` starts with its one-based section number |
| <a id="fixture-staging-sequence-camera"></a>`staging-sequence-camera` | every 0.37 staging kind with `family: "staging"`, each runtime record carrying its resolved `attrs` (0.42): `bg`, `music` (`playback`), `sfx`, `vfx` (`type`), `sequence` (`wait` defaults to `true`; `wait="false"` emits `timing.wait: false`), authored `actor` with `emotion`/`costume`, an `actor` emotion update with no line, the injected anchor and pose-reset `actor` records (`provenance`), `camera` domain members `focus`/`framing`/`move`/`transition`, `cg` with its resolved default `display: "show"` and a `layout`, `video` with its resolved default `display`, an actor exit from `action.exits`, and a `<timeline>` whose clips carry nested `timing` (`at`, zero-based `timeline` ordinal) joined by a `barrier` with direct `timeline`/`at` |
| <a id="fixture-choice-timed-default"></a>`choice-timed-default` | a timed `<branch>` carries `timeout` and `default`; timeout input takes the named direct option |
| <a id="fixture-music-stops"></a>`music-stops` | `musicPlayback.stops` marks only the listed playback member with `stop: true` in the music IR; the `volume` members `quiet` and `loud` of the 0.42 absolute scale ride in each music record's `attrs` |
| <a id="fixture-line-roles-voicekey"></a>`line-roles-voicekey` | every line `role` — `narration`, `dialogue`, `mono` (the POV speaker and a `monoSpeakers` speaker), `os`, `vo` — and a `voiceKey` on every line, narration and mono included |
| <a id="fixture-inline-modifiers"></a>`inline-modifiers` | dsl 0.37.0 §3.6 inline modifiers: `pause`, `speed`, nested `textStyle` spans, escaped punctuation, and `{{…}}` interpolation inside a span; `text` is the plain derivation and `segments` the coalesced runs (innermost rate wins). `loc/ja-JP.json` is imported to `locales.json` and merged with `lute compile --locale-bundle`, so each line carries `texts["ja-JP"]` and modified lines `localeSegments["ja-JP"]` |
| <a id="fixture-jump-label"></a>`jump-label` | `::label{name}` emits no record; a guarded forward `::jump{to}` is taken from the seeded `run.hasKey`; a branch option carries `text`; `<match subject=…>` reads the seeded subject |
| <a id="fixture-reward-id"></a>`reward-id` | `<reward id=…>` reaches the IR `rewards[].id` on quest and objective rewards beside an untagged reward; the grants fire in declaration order |
| <a id="fixture-invalid-owned-write"></a>`invalid/owned-write` | a hand-built artifact whose `set` writes an engine-owned path; `lute run` refuses it with `E-RUN-OWNED-WRITE`, exit 1 |
| <a id="fixture-invalid-removed-field-addr-invalid-removed-field"></a>`invalid/removed-field-addr`, `invalid/removed-field-timing`, `invalid/removed-field-envelope`, `invalid/removed-field-injected`, `invalid/removed-field-kind` | the compiled source with one removed 0.36 field put back (`addr`, flattened `wait`/`duration`, envelope `capabilityVersion`, `provenance.injected`, a per-kind `cg.action`) by `invalid/derive.py`; `lute run` refuses each with `E-IR-REMOVED-FIELD`, exit 2 |
| <a id="fixture-invalid-removed-kind-sprite"></a>`invalid/removed-kind-sprite` | the compiled source with the `actor` kind renamed to the removed `sprite`; `lute run` refuses the unknown kind, exit 2 |

## Diagnostic fixtures

| fixture | diagnostics |
| --- | --- |
| <a id="diag-fixture-diagnostics-section-dup"></a>`diagnostics/section-dup` | `E-SECTION-DUP` — a second section reuses `{#dock}` |
| <a id="diag-fixture-diagnostics-inert-title"></a>`diagnostics/inert-title` | `E-INERT-TITLE` — a body `# ` heading |
| <a id="diag-fixture-diagnostics-removed-scene-tag"></a>`diagnostics/removed-scene-tag` | `E-REMOVED-TAG` — the removed `<scene>` tag |
| <a id="diag-fixture-diagnostics-removed-project-key"></a>`diagnostics/removed-project-key` | `E-REMOVED-PROJECT-KEY` — project `sequence:` |
| <a id="diag-fixture-diagnostics-old-surface"></a>`diagnostics/old-surface` | `E-RENAMED-DIRECTIVE` (`::auto`, `::cut`, `::mark`, `::next`), `E-RENAMED-ATTR` (music/video `action`), `E-RENAMED-TAG-ATTR` (choice `label`, match `on`), `E-REMOVED-ATTR` (music `track`, sfx `name`), `E-CG-LAYOUT` (`full`), `E-CAMERA-REMOVED` (`zoom`), `E-CAMERA-EMPTY` |
| <a id="diag-fixture-diagnostics-mono-pov"></a>`diagnostics/mono-pov` | `E-MONO-POV` — a `mono` speaker that is neither the POV nor in `monoSpeakers` |
| <a id="diag-fixture-diagnostics-mono-no-pov"></a>`diagnostics/mono-no-pov` | `E-MONO-NO-POV` — a `mono` line with no resolved POV |
| <a id="diag-fixture-diagnostics-mono-component-caller"></a>`diagnostics/mono-component-caller` | `E-MONO-POV` judged at the `::use` site with the caller's POV, naming the component line and carrying it as `related` |
| <a id="diag-fixture-diagnostics-text-modifier"></a>`diagnostics/text-modifier` | `E-TEXT-MODIFIER` — an unterminated span, a non-positive `speed` rate, attrs on a text style |
| <a id="diag-fixture-diagnostics-text-escape"></a>`diagnostics/text-escape` | `E-TEXT-ESCAPE` — an unknown escape inside a span |
| <a id="diag-fixture-diagnostics-l10n-modifiers"></a>`diagnostics/l10n-modifiers` | `E-L10N-MODIFIERS` — a translation whose modifier multiset differs from the source |
| <a id="diag-fixture-diagnostics-dup-voicekey"></a>`diagnostics/dup-voicekey` | `E-DUP-VOICEKEY` across two documents under a `{speaker}-{code}` template; the pair differing only in modifier markup is not a collision |
| <a id="diag-fixture-diagnostics-reward-dup"></a>`diagnostics/reward-dup` | `E-REWARD-DUP` — a quest and its objective reuse a reward id |

## Semantic fixture inventory

| fixture | collected semantic ids (compiled source) |
| --- | --- |
| <a id="sem-fixture-staging-all-directives-staging-video-blocking"></a>staging-all-directives-staging-video-blocking | `lute.core/1`, `lute.staging/1` |
| <a id="sem-fixture-timeline-stamps-barrier"></a>timeline-stamps-barrier | `lute.core/1`, `lute.staging/1`, `lute.timeline/1` |
| <a id="sem-fixture-quest-handler-snapshot"></a>quest-handler-snapshot | `lute.core/1`, `lute.knowledge.facts/1`, `lute.quest.lifecycle/1` |
| <a id="sem-fixture-session-clock-advance-settle"></a>session/clock-advance-settle | `lute.core/1`, `lute.lore/1`, `lute.occasions.selection/1`, `lute.quest.lifecycle/1`, `lute.time.cadence/1`, `lute.time.clock/1` |
| <a id="sem-fixture-session-cadence-share-spentby"></a>session/cadence-share-spentBy | `lute.core/1`, `lute.lore/1`, `lute.occasions.selection/1`, `lute.time.cadence/1` |
| <a id="sem-fixture-session-season-opening-reset"></a>session/season-opening-reset | `lute.core/1`, `lute.knowledge.facts/1`, `lute.lore/1`, `lute.occasions.selection/1`, `lute.quest.lifecycle/1`, `lute.time.cadence/1`, `lute.time.seasons/1` |
| <a id="sem-fixture-session-rearm-instance-preserved"></a>session/rearm-instance-preserved | `lute.core/1`, `lute.quest.lifecycle/1`, `lute.quest.rewards/1`, `lute.time.seasons/1` |
| <a id="sem-fixture-session-beat-after-index-order"></a>session/beat-after-index-order | `lute.core/1`, `lute.occasions.selection/1`, `lute.time.cadence/1` |
| <a id="sem-fixture-session-occasion-priority-targets"></a>session/occasion-priority-targets | `lute.core/1`, `lute.knowledge.facts/1`, `lute.lore/1`, `lute.occasions.selection/1`, `lute.time.cadence/1` |
| <a id="sem-fixture-session-occasion-also-for-kind"></a>session/occasion-also-for-kind | `lute.core/1`, `lute.knowledge.facts/1`, `lute.lore/1`, `lute.occasions.selection/1`, `lute.time.cadence/1` |
| <a id="sem-fixture-session-occasion-raisedwhen-terminal"></a>session/occasion-raisedWhen-terminal | `lute.core/1`, `lute.occasions.gates/1`, `lute.occasions.selection/1`, `lute.time.cadence/1`, `lute.time.clock/1` |
| <a id="sem-fixture-session-occasion-outside-run"></a>session/occasion-outside-run | `lute.core/1`, `lute.occasions.gates/1`, `lute.occasions.selection/1`, `lute.time.cadence/1` |
| <a id="sem-fixture-knowledge-keyed-retract"></a>knowledge-keyed-retract | `lute.core/1`, `lute.knowledge.facts/1` |
| <a id="sem-fixture-knowledge-negation-aggregate-recursion"></a>knowledge-negation-aggregate-recursion | `lute.core/1`, `lute.knowledge.facts/1`, `lute.knowledge.rules/1` |
| <a id="sem-fixture-lore-first-read-disclosure"></a>lore-first-read-disclosure | `lute.core/1`, `lute.knowledge.facts/1`, `lute.knowledge.rules/1`, `lute.lore/1` |
| <a id="sem-fixture-session-lore-reread-state"></a>session/lore-reread-state | `lute.core/1`, `lute.knowledge.facts/1`, `lute.lore/1`, `lute.occasions.selection/1`, `lute.time.cadence/1` |
| <a id="sem-fixture-lore-bundle-beat"></a>lore-bundle-beat | `lute.core/1`, `lute.knowledge.facts/1`, `lute.lore/1`, `lute.occasions.selection/1`, `lute.time.cadence/1` |
| <a id="sem-fixture-reward-effects"></a>reward-effects | `lute.core/1`, `lute.knowledge.facts/1`, `lute.quest.lifecycle/1`, `lute.quest.rewardEffects/1`, `lute.quest.rewards/1` |
| <a id="sem-fixture-bounded-jump"></a>bounded-jump | `lute.core.boundedJump/1`, `lute.core/1` |
| <a id="sem-fixture-hub-leave"></a>hub-leave | `lute.core.hubLeave/1`, `lute.core/1` |
