# Lute runtime conformance fixtures

These fixtures are the **executable acceptance suite for the runtime contract**
(`docs/runtime/*.md` + `schemas/lute-ir-0.54.schema.json`). A third-party engine
that consumes compiled Lute artifacts should **replay every fixture** and check
that its own machine transcript matches the checked-in `expected.json`. They are
small by design — each isolates one contract surface — so a mismatch points
straight at the clause an implementation got wrong.

`lute run` (`crates/lute-cli/src/runner.rs`) is the **reference engine**: it is
the implementation these fixtures were generated from, and the yardstick a new
engine is measured against.

## Fixture layout

Each fixture directory follows the layout in [Fixture layout](../docs/conformance-catalog/conformance-catalog.gen.md#file-source-lute) in [`conformance-catalog.gen.md`](../docs/conformance-catalog/conformance-catalog.gen.md) (source: [`conformance-catalog.json`](../docs/conformance-catalog/conformance-catalog.json)).


## Session cases

`session/<case>/project/` is a complete project and play script. Generated
`expected.jsonl` is the compact `lute play --events` stream; `inputs.jsonl`
contains the corresponding `seed` and every `input` envelope. Regenerate all
session streams with `cargo build -p lute-cli && conformance/regenerate.sh`.
The session test compares the CLI stream byte-for-byte and replays
`inputs.jsonl` through `Runtime::begin`/`step`, comparing each serialized
output with the stream. `session/README.md` lists the cases.

`session/contract-fixtures.jsonl` is hand-written: contract values no session
case emits (each `advanceClock` form, `Verdict`/`Premise` rows, a snapshot, a
`bridgeResult` with `writes`, an `awaitBridge` output with `attrs`/`results`,
`gate` answers, an `E-OCCASION-GATE` rejection). A gate refusal is not a
session case — a session runs to exit 0 with one output per input — so the
rejection appears only here. The generated event/snapshot schemas validate
every line (`tree-sitter-lute/test/json_schema.test.js`).

## Replaying

From the repository root:

```sh
for d in conformance/*/; do
  [ -f "$d/artifact.json" ] || continue
  entry=(); [ -f "$d/entry.txt" ] && entry=(--entry "$(cat "$d/entry.txt")")
  [ -f "$d/beat.txt" ] && entry=(--beat "$(cat "$d/beat.txt")")
  got=$(cargo run -q -p lute-cli -- run "$d/artifact.json" --mock "$d/mock.yaml" "${entry[@]}" --json | jq -S .data)
  diff <(printf '%s\n' "$got") "$d/expected.json" && echo "PASS  $d" || echo "FAIL  $d"
done
```

An engine passes a fixture when its transcript is **byte-identical** to
`expected.json`. That file holds the bare transcript: the `data` of the
`lute run --json` answer, pretty-printed with sorted keys (`jq -S .data`), so
the comparison is a plain `diff`. An engine does not produce the CLI's answer
around it (`ok`, `error`, `meta`). A fixture whose walk is incomplete exits 1
and still has its transcript in `data`.

### The transcript shape

```json
{
  "kind":       "scene" | "quest" | "lore",
  "irVersion":  "0.22",                // the major.minor line the engine gated on
  "exit":       "complete" | "incomplete",
  "commands":   [ /* executed records, in execution order */ ],
  "state":      { "<path>": <value>, ... },   // final scalar state, key-sorted
  "facts":      [ "rel(a, b)", ... ],         // final fact store (base ∪ derived), sorted
  "quests":     { "<id>": "active"|"complete"|"failed"|"unset", ... }
}
```

### The `grant` transcript event (dsl 0.16.0 §3 D-D)

A `<reward/>` (`RewardEntry` on `QuestCmd.rewards`/`ObjectiveEntry.rewards`)
surfaces one `grant` command per fresh lifecycle transition it fires on. An
objective grant fires at first `done` (once, monotone); a quest grant fires
at fresh `complete` or `failed` (§2.3 cascade included, once per instance).
Order within an owner is declaration order; objective grants precede quest
grants at the SAME settling pass, and both precede the fresh transition's
`questComplete`/`questFailed` handler bodies.

```json
{
  "kind":      "grant",
  "quest":     "<questId>",
  "objective": "<objectiveId>",     // only on an objective-level grant
  "reward": {
    "kind":      "<rewardKind>",
    "target":    "<targetId>",       // present only when authored
    "amount":    5,                  // XOR the range pair
    "amountMin": 1, "amountMax": 5   // XOR the scalar
  },
  "onFailed":  true                  // only when the transition was `failed`
}
```

Range bounds are carried **verbatim** on the wire (spec D-C) — a reference
engine NEVER pre-rolls a value into `amount`; the engine's own dice draw
over `[amountMin, amountMax]` at grant time is engine policy the IR does not
fix. `reward.when` is evaluated at the grant instant and is NEVER surfaced
in the transcript: a grant that fires is unconditionally true; a `false`/
`unknown` gate silently skips its entry.

### Exit codes

See [Exit codes](../docs/conformance-catalog/conformance-catalog.gen.md#exit-exit-0) in [`conformance-catalog.gen.md`](../docs/conformance-catalog/conformance-catalog.gen.md) (source: [`conformance-catalog.json`](../docs/conformance-catalog/conformance-catalog.json)).

## The fixtures

See [Conformance fixtures](../docs/conformance-catalog/conformance-catalog.gen.md#fixture-choice-basic) in [`conformance-catalog.gen.md`](../docs/conformance-catalog/conformance-catalog.gen.md) (source: [`conformance-catalog.json`](../docs/conformance-catalog/conformance-catalog.json)).

The component-key uniqueness rule is intentionally strict: duplicate keys in
mutually exclusive branches still conflict when they share one immediate
owner (scenario DSL 0.36.0 §2.1). Checker tests cover that diagnostic; it is
not a runtime conformance fixture.

The save format is engine-owned. `save-collision/migration-report.json` is the
engine contract data: an engine MUST apply the artifact's `identityRenames`
atomically, refuse unequal destination values while leaving the save unchanged,
and MAY coalesce equal values.

The command inventory is intentionally explicit: every currently supported runtime
command kind is covered by at least one fixture above or by the pre-existing
fixtures. `command-staging` covers `bg`, `music`, `sfx`, `vfx`, `actor`,
`camera`, `cg`, `video`, and `barrier`; `staging-sequence-camera` adds
`sequence`; `jump-label` covers `jump`; `command-lifecycle` covers `accept`,
`beat`, and `retract`; `command-plugin` covers `plugin`. Every recorded command
carries its `family` (`content`, `staging`, `state`, `control`, `declaration`,
`plugin`) and `position`. No requested kind is unsupported by the reference
runner. The staging fixture uses a live `luteVersion: "0.41.1"` header, as do
the lifecycle and plugin sources.

### Diagnostic fixtures

`diagnostics/<name>/` pins the checker diagnostics of a deliberately invalid
source (dsl 0.37.0 §8): `expected.json` is the report of the check or the
compile, that is the `data` of the CLI's `--json` answer, pretty-printed with
sorted keys (`jq -S .data`). It is recorded from the fixture directory, with
the directory's absolute prefix
removed. A fixture with a `lute.project.yaml` runs `lute check --project .
--json`; one with `loc/` translations runs `lute compile source.lute
--locale-bundle locales.json --json`; any other runs `lute check source.lute --json`. Each exits
1. `crates/lute-cli/tests/conformance.rs` replays them byte for byte. These
sources are not formatter input (several do not parse).

See [Diagnostic fixtures](../docs/conformance-catalog/conformance-catalog.gen.md#diag-fixture-diagnostics-section-dup) in [`conformance-catalog.gen.md`](../docs/conformance-catalog/conformance-catalog.gen.md) (source: [`conformance-catalog.json`](../docs/conformance-catalog/conformance-catalog.json)).

## Boundaries — what the reference runner deliberately does NOT implement

These are host/engine policy the runtime contract leaves unspecified. The
reference runner records them honestly rather than faking them; a conforming
engine MAY implement them, but no fixture asserts their behavior:

- **No real timeline clock.** `<timeline>` clips are already flattened and
  pre-scheduled by the compiler (timeline-semantics.md). The runner replays the
  stamped records in stream order and treats a `barrier` as a transcript note —
  it honors no `at`/`duration`/`delay` wall-clock timing and models no track
  concurrency or frame pacing.
- **No real bridges.** A `plugin` command (bridge-protocol.md) is recorded as an
  external call; its `op`/literal effects ARE applied, but a `bridgeResult`
  effect has no mock surface to read from and is recorded unresolved. The runner
  invokes no host service and ignores the `wait` attr.
- **No narrative-time history.** `now()` / `validAt(...)` have no mock surface
  and read unknown; the fact store is valid-now (`holds`/`count` over the
  current least-fixpoint).

## Regenerating

Every generated file is re-recorded by one script, which runs the CLI commands
below over the whole corpus (replay, invalid, and diagnostic fixtures):

```sh
cargo build -p lute-cli && conformance/regenerate.sh   # needs jq
```

For one replay fixture the commands are:

```sh
d=conformance/choice-basic
cargo run -q -p lute-cli -- compile "$d/source.lute" -o "$d/artifact.json"
cargo run -q -p lute-cli -- run "$d/artifact.json" --mock "$d/mock.yaml" --json | jq -S .data > "$d/expected.json"
```

(a lore fixture adds `--entry "$(cat "$d/entry.txt")"` and a bundle-beat
fixture `--beat "$(cat "$d/beat.txt")"` to the `run` line; a fixture with
`loc/*.json` translations first runs `lute loc import "$d"/loc/*.json -o
"$d/locales.json"` and adds `--locale-bundle "$d/locales.json"` to the `compile`
line). `invalid/stale-minor` and `invalid/owned-write` are hand-built
artifacts the compiler cannot produce and are not regenerated.

`artifact.json` is checked in (not regenerated on demand) precisely so a
third-party engine can conform against a **frozen** compiler output — an engine
must not need the Lute compiler to run the suite.

## 0.33 semantic fixture inventory

Record (or re-record) the semantic-registry replay fixtures with:

```sh
for d in conformance/{staging-all-directives,staging-video-blocking,timeline-stamps-barrier,quest-handler-snapshot,clock-advance-settle,season-opening-reset,knowledge-keyed-retract,knowledge-negation-aggregate-recursion,lore-first-read-disclosure,lore-bundle-beat}; do
  entry=(); [ -f "$d/entry.txt" ] && entry=(--entry "$(cat "$d/entry.txt")")
  [ -f "$d/beat.txt" ] && entry=(--beat "$(cat "$d/beat.txt")")
  cargo run -q -p lute-cli -- compile "$d/source.lute" -o "$d/artifact.json"
  cargo run -q -p lute-cli -- run "$d/artifact.json" --mock "$d/mock.yaml" "${entry[@]}" --json | jq -S .data > "$d/expected.json"
done
```

The rest of the inventory needs more than one `lute run`, so it is made of
[session cases](session/README.md), which `conformance/regenerate.sh` records.

See [Semantic fixture inventory](../docs/conformance-catalog/conformance-catalog.gen.md#sem-fixture-staging-all-directives-staging-video-blocking) in [`conformance-catalog.gen.md`](../docs/conformance-catalog/conformance-catalog.gen.md) (source: [`conformance-catalog.json`](../docs/conformance-catalog/conformance-catalog.json)).

Invalid engine fixtures use `engine.yaml`, an artifact, and `expected-stderr`; they must exit 2 with `E-ENGINE-SEMANTICS`, `E-ENGINE-IR-VERSION`, and `E-ENGINE-MATRIX` respectively.

## Edit-task suite

The 0.41.0 AI edit-loop conformance suite is in
[`edit-tasks/`](edit-tasks/). It contains 12 inspect/plan/patch/check cases;
`REPORT.json` records the expected outcomes.

Each numbered task directory contains `task.json`, which names the canonical
game directory used as its base:

```json
{"base":"docs/examples/games/summer-station"}
```

The base is never copied into the task fixture. The runner builds one model
for each distinct base game, then applies the reference patch and every
`trap-*.json` as a dry-run against that real directory. Dry-runs stage all
edits and rebuild the staged model, but never write the game tree. The
12 task tests run independently and may execute in parallel. The standalone
job-restriction fixture is at
`edit-tasks/_games/job-restriction/` and is selected by its `task.json`.
