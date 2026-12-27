<!-- Generated from event-contract.json by `pack-docs render`. Do not edit by hand. -->

# Runtime event contract tables

## Runtime inputs

| Type | Accepted at | Effect |
| --- | --- | --- |
| <a id="input-raiseoccasion"></a>`raiseOccasion` | `idle`; `ended` only for an `outsideRun` occasion | Apply optional writes, bind payload, judge the seam and candidates, present selected beats, settle quests. |
| <a id="input-choose"></a>`choose` | Matching `awaitChoice` request | Resume with an open option. |
| <a id="input-timeout"></a>`timeout` | Matching timed `awaitChoice` request | Resume exactly as choosing that menu's `default` option. |
| <a id="input-bridgeresult"></a>`bridgeResult` | Matching `awaitBridge` request | Apply result-dependent effects, then the optional `writes` (`state`, `facts`, `retract`, `accept`, recorded `effectOf` the tag with `by: "host"`), and resume. |
| <a id="input-advanceclock"></a>`advanceClock` | `idle` | Apply optional writes and settle (if `terminal` then holds, stop: the clock stays, await `ended`), then move the clock, settling and raising the clock's occasions; optional `pick` controls the slot raise. The `clock` event follows every event of the move. |
| <a id="input-hostwrite"></a>`hostWrite` | `idle` | Apply engine-owned writes and settle. |
| <a id="input-worldevent"></a>`worldEvent` | `idle` | Raise a declared world event to quest handlers. |
| <a id="input-newrun"></a>`newRun` | `idle`, `ended` | Reset run-tier state and quests, apply queued `nextRun` accepts and optional writes, settle. |

## Output event types

| Type | Fields | Host interpretation |
| --- | --- | --- |
| <a id="output-record"></a>`record` | `document`, `record` | A machine execution record: lines, staging with resolved timing, state/fact effects, grants, entries, decisions or plugins. |
| <a id="output-presentation"></a>`presentation` | `occasion?`, `target?`, `beat`, `document`, `kind` | A presentation starts. |
| <a id="output-presentationend"></a>`presentationEnd` | `beat`, `document`, `reason?` | The walk finishes or encounters `end`. |
| <a id="output-quest"></a>`quest` | The `QuestAdvance` fields used by play's `quests[]` | A quest or objective changes status in a settle. |
| <a id="output-clock"></a>`clock` | `from`, `to`, `passed?` | The in-game clock moves. |

## Staging record attributes

| kind | `attrs` |
| --- | --- |
| <a id="staging-attr-bg"></a>`bg` | `location?`, `time?`, `assetId?` |
| <a id="staging-attr-music"></a>`music` | `playback?`, `stop?`, `mood?`, `volume?`, `assetId?` |
| <a id="staging-attr-sfx"></a>`sfx` | `sound?`, `assetId?` |
| <a id="staging-attr-vfx"></a>`vfx` | `type`, `label?`, `transition?` |
| <a id="staging-attr-actor"></a>`actor` | `character`, `anchor?`, `action?`, `exit?`, `emotion?`, `costume?`, `posReset?`, `preload?` |
| <a id="staging-attr-camera"></a>`camera` | `focus?`, `framing?`, `move?`, `transition?` |
| <a id="staging-attr-cg"></a>`cg` | `assetId`, `display`, `layout?` |
| <a id="staging-attr-video"></a>`video` | `assetId`, `display` |
| <a id="staging-attr-sequence"></a>`sequence` | `name` |

## Await types

| Await type | Fields | What the host can send next |
| --- | --- | --- |
| <a id="await-awaitchoice"></a>`awaitChoice` | `request`, `menu` | `choose` with this request and an open option. |
| <a id="await-awaitbridge"></a>`awaitBridge` | `request`, `tag`, `document`, `position`, `attrs` (the call's IR `fields` — authored attributes, `@ref`s folded, omitted ones at their declared `default`; never the stamp's `wait`/`duration`/`delay` or an undeclared cross-cutting `stampAttrs` attribute — with `occasion.target` bound; `{}` when none), `results` (each result field content reads → its declared type from index `bridgeResults`) | Perform the bridge call outside the runtime, then send `bridgeResult` (optionally with `writes`). Non-blocking plugin records are write-free: answer them with `hostWrite` at the next `idle`, or declare the call a bridge. |
| <a id="await-idle"></a>`idle` | — | An idle input from the input table. |
| <a id="await-ended"></a>`ended` | `reason: "terminal"` | `newRun` or an `outsideRun` occasion. |
| <a id="await-halted"></a>`halted` | `kind`, `message`, optional `site` | None; restore an earlier snapshot to continue. |
