# Runtime session conformance cases

Each case contains:

- `project/`: the complete project and `script.play.yaml` input;
- `expected.jsonl`: generated compact `lute play --events` output;
- `inputs.jsonl`: generated seed/input envelopes extracted from that stream.

Use `conformance/regenerate.sh` to regenerate both JSONL files; never edit
them by hand. `lute play --events` does not judge a script's `expect:` blocks,
so the script first plays each case without `--events` and records nothing for a
case that misses one. The conformance test validates the CLI stream and replays
the inputs through the public runtime API.

- `occasion-first` — first selection and priority tie ordering.
- `occasion-sequence` — sequence selection consumes ordered candidates.
- `occasion-all` — all selection and explicit `pick` answers.
- `quest-settle` — earlier quest document updates are visible to later documents.
- `grant-instances` — grants and run-tier repeatable quest instances.
- `clock-raises` — slot/day clock movement raises occasions.
- `hub-once` — once hub option and nested choice suspension/resumption.
- `snapshot-hub` — hub presentation suitable for snapshot/restore at its choice input point.
- `bridge-call` — bridge await (the call's `attrs`, typed `results`), result, plugin record `attrs`, and typed effect.
- `new-run` — run-tier reset and queued `nextRun` acceptance.
- `timed-choice` — timed branch answered by timeout takes its default.
- `stage-snapshot` — runtime stage across bg/music stop/actor emotion/CG and snapshot/restore.
- `clock-writes` — an `advance:` step's `engine:` writes land before the clock moves: the
  `dayStart` beat reads them, its presentation precedes the closing `clock` event.
- `bounded-jump` — a `<branch>` in a bounded loop presented again in the loop's second
  iteration (a new request); a snapshot at that await restores and resumes to the same
  outputs (dsl 0.51.0 §3.7: the loop counters are rebuilt by replay, not saved).
- `hub-leave` — the #216 scene: `take` jumps past the hub, which ends the hub visit (the
  scripted `leave` is never used); the branch after the hub is an input point after the
  leave, where a snapshot restores and resumes to the same outputs (dsl 0.52.0 §5.3: the
  leave is walk-local, the snapshot carries no field for it).
- `beat-after-index-order` — a scene's `after:` keeps it out until its predecessor has
  played; among equal priorities the earlier document wins.
- `occasion-priority-targets` — priority orders targeted and untargeted beats in one
  list; a beat for another target does not compete, whatever its priority.
- `occasion-also-for-kind` — an `also` beat is presented after the winner and never
  wins; a beat naming the target outranks a kind beat at equal priority; a `for` beat is
  presented, judged and spent once per member, in member order.
- `occasion-outside-run` — after `terminal:` holds, an `outsideRun` occasion is still
  raised (the stream's `await` is `ended`), and a new run reopens the game.
- `occasion-raisedWhen-terminal` — the clock moves but raises no occasion while its
  `raisedWhen` is false; the raise that makes `terminal:` hold plays to its last line and
  answers `ended`; the new run closes the gate again.
- `cadence-share-spentBy` — presenting one beat of a `share` key spends the others; a
  `spentBy` beat stays eligible after presentations and, once its condition has held,
  stays spent when the condition turns false again.
- `rearm-instance-preserved` — a `rearm` edge returns a complete quest to `unset` and its
  `start` activates it in the same settle; the next grant carries instance 2; a condition
  that stays true does not rearm again.
- `season-opening-reset` — a season that opens again returns its season-tier quest to
  `unset`, resets `season.<name>.*` (the old value stays under `prev.season.*`) and its
  `tier: season:<name>` fact, and clears a `once: season:<name>` spend; closing resets
  nothing.
- `clock-advance-settle` — an advance settles quests at every position it passes and at
  the one it reaches: an objective true only at a crossed slot completes, and a `by=`
  deadline fails; a beat's `advances=` moves the clock and settles the same way.
- `lore-reread-state` — a second read of an entry shows its current `<match>` arm and
  applies no `::assert` / `::set`; a new run clears `entry.<id>.read`, keeps `everRead`,
  and the next read applies them again.

The `E-RUNTIME-BUSY` rejection cannot be expressed by a play script and is
intentionally omitted. A gate refusal (`E-OCCASION-GATE`) is not a session case
either — a case runs to exit 0 with one output per input; the rejection line is
in `contract-fixtures.jsonl` and the runtime/`--events` tests
(`crates/lute-cli/tests/runtime_gate_041.rs`).
