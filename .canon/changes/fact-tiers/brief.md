---
touches: []
waive:
  - rule: prose.length
    section: brief
    reason: "the decision sections fit the budget; the rest is the design table and the reproduction under Materials"
---
# Clear scene and quest facts

Source: issue #327; [the 0.55.0 proposal](docs/proposals/scenario-dsl/0.55.0.md#3-tier-quest).

## Intent

A relation's `tier:` says how long its facts live. `lute play` never clears a `tier: scene` or `tier: quest` fact (issue #327), though the documentation and whole-project `lute check` assume it does.

## Desired outcome

==**A scene fact is gone when its presentation ends, and a quest fact is gone when its owning quest returns to `unset`.**== A write whose fact nothing would ever clear is refused. This ships in 0.55.0 as a fix that changes behavior.

## User flow

1. F1 An author needs memory for one presentation → asserts a scene fact in a scene, bundle beat or entry → the fact is gone when the presentation ends.
2. F2 An author needs memory for one quest → asserts a quest fact in the quest's body → ==**other content reads it until that quest returns to `unset`.**==
3. F3 An author writes a quest fact where no quest owns it → runs `lute check` → sees `E-FACT-TIER-WRITE`.
4. F4 A developer writes such a fact from the host or a play script → runs it → the write is refused.
5. F5 A project lead checks a project → runs whole-project `lute check` → no verdict relies on a cleared fact.

## Step detail

### F1 Scene facts

- Facts go where `scene.*` state is dropped, before quests advance or a raised beat plays.
- A presentation waiting at a choice has not ended.
- A `facts:` seed is the relation's starting value, like a state default. ==**Every presentation starts with exactly the seeds.**==
- A quest body may write a scene relation. As with `scene.*`, the fact is gone before any presentation starts.
- `lute trace`, `run` and `test` still report a walk's facts at its end.

### F2 Quest facts

- The owner is the quest whose `<on>` body, objective body or reward effect asserted the fact.
- A quest returns to `unset` on `rearm`, on a new run for `tier="run"`, and on a season quest's season opening. Completion and failure keep the facts.
- A `user`-tier quest without `rearm` keeps its facts across new runs.
- A fact two quests asserted stays until both have returned. A `::retract` or a `key:` replacement removes it for both.
- A restored snapshot keeps the owners.

### F3 Writes with no owner

- Refused in a scene, bundle beat or entry: `::assert` and `::retract` of a quest relation, a directive's declared effect on one, and a component that writes one. A quest body may use that component.
- A `facts:` seed of a quest relation is refused: no quest wrote it, so no reset could remove or restore it.
- A shared schema and a document declare the relation with the same effect.
- The refusals for derived, reserved and `app` relations keep their precedence.

### F4 Host writes and starting facts

- Both tiers, adds and retractions: `engine:` steps, new-run seeds, runtime inputs that carry writes (bridge answers included), and the starting `facts:` of a play script or runtime seed.
- The host names no presentation and no quest. It cannot write `scene.*` state today for the same reason.
- Expectations still read these relations. Mocks of `trace`, `run` and `test`, and calendar fact axes, still accept them: nothing outlives that evaluation.

### F5 What the checker assumes

- A `questComplete` or `questFailed` handler assumes no scene or quest fact from its guard or starting set, because its body may run later.
- A scene fact with no seed does not hold when a presentation starts, unless rules or the engine can produce it. `W-CAST-ABSENT` and `W-BEAT-PRIORITY-TIE` judge accordingly.

User names: questComplete, questFailed

## Acceptance

- F1, first scenario: the reproduction of #327, written out under Materials. One scene asserts a scene fact and a quest fact. A second scene has a line for each. A run-tier quest completes, then a new run starts.
  - As reported, `lute check` gives `E-FACT-TIER-WRITE` at the quest assert.
  - ==**With that assert moved into the quest's objective, step 2 prints only the quest line, and after the new run neither fact holds.**==
- F1 failure path: a seed retracted in one scene holds again in the next. A fact asserted before a choice still decides its options.
- F2: a completed quest's fact holds until `rearm`, or until its season opens. Failure path: of two owners, one rearms and the fact stays, also in a restored snapshot. It goes when the other rearms.
- F3: an assert, a retract, a directive effect, a component use and a seed each give one `E-FACT-TIER-WRITE`. The component used in a quest passes.
- F4: an `engine:` step, a script starting fact and a runtime host write are each refused, with state unchanged. A `trace` mock of the same fact is accepted.
- F5: a handler guarded on a quest fact draws no `W-FACT-GUARANTEED` for the same guard in its body. Failure path: a speaker present only without a scene fact draws no `W-CAST-ABSENT` on a line before the beat asserts it.

## Questions and assumptions

- Assumed: `E-FACT-TIER-WRITE`, the existing code, covers the refusal.
- Assumed: with two owners, the fact waits for both.
- Assumed: a quest body writing a scene relation stays legal.
- Assumed: refusing bridge answers and starting facts is right. A host resumes by restoring the snapshot.
- The reported script expects the quest fact gone once the quest completes. The decided boundary keeps it until the new run, so that expectation changes.
- No example, conformance case or plugin in the repository declares either tier.

## Out of scope

- New transcript records for cleared facts.
- Reporting a guard as dead because only another document asserts its fact.
- A way for a host to write a fact on a quest's behalf.
- Any change to when `scene.*` or `quest.*` state is cleared.

## Materials

| Design sentence (place) | This brief | Difference and why |
|---|---|---|
| "`tier` is the reset boundary that owns a relation's live facts" ([0.3.0 §4](docs/proposals/scenario-dsl/0.3.0.md#4-fact-schema-declaration)) | F1, F2 | None. |
| Relations use the scalar tiers' reset boundaries ([0.3.0 §11](docs/proposals/scenario-dsl/0.3.0.md#11-interaction-with-scalar-tiers--document-kinds)) | F1, F2 | Names the owner of a quest fact, which no document did. |
| Completion does not clear `quest.<id>.*` ([0.2.0 §5.1](docs/proposals/scenario-dsl/0.2.0.md#51-lifetime--reset-boundary)) | F2 | None; facts follow the same rule. |
| Scene and quest relations live in their document's frontmatter ([0.3.0 §4.1](docs/proposals/scenario-dsl/0.3.0.md#41-composition-uses--extends)) | F3 | Not enforced: the writer decides the owner, not the place of declaration. |
| Scene and quest facts are cleared "with their episode or quest" ([0.20.0 §4](docs/proposals/scenario-dsl/0.20.0.md#4-the-must-set-path-sensitive)) | F1, F2, F5 | "With their quest" means the return to `unset`. |
| A deferred handler adds only facts that outlast a deferral ([0.50.0 §5.4](docs/proposals/scenario-dsl/0.50.0.md#54-analyses)) | F5 | Scene and quest facts join season facts. |

The reproduction, adapted as F1 states. The schema declares `sc` (`tier: scene`) and `qs` (`tier: quest`) over `person: [ada]`, and `run.done`. Scene `s1` (`on: visit`, `priority: 2`) asserts `sc(ada)` and sets `run.done`. Scene `s2` (`on: visit`) has one line guarded on `sc(ada)` and one on `qs(ada)`. Quest `q` is `tier="run"`, `start="true"`, with objective `o` (`done="run.done"`) whose body asserts `qs(ada)`.

```yaml
steps:
  - occasion: visit
  - occasion: visit
    expect: { notFacts: ["sc(ada)"], facts: ["qs(ada)"] }
  - newRun: true
    expect: { notFacts: ["sc(ada)", "qs(ada)"] }
```
