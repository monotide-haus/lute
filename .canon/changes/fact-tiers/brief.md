---
touches: []
waive:
  - rule: prose.length
    section: brief
    reason: "one acceptance line per rule, as the plan review asks, plus the design table and the reproduction under Materials"
  - rule: prose.length
    section: acceptance
    reason: "the plan review asks for one failable line per rule"
---
# Clear scene and quest facts

Source: issue #327; [the 0.55.0 proposal](docs/proposals/scenario-dsl/0.55.0.md#3-tier-quest).

## Intent

A relation's `tier:` says how long its facts live. `lute play` never clears a `tier: scene` or `tier: quest` fact (issue #327), though the documentation and whole-project `lute check` assume it does.

## Desired outcome

==**A scene fact is gone when its presentation ends, and a quest fact is gone when its owning quests return to `unset`.**== A write whose fact nothing would ever clear is refused. This ships in 0.55.0 as a fix that changes behavior.

## User flow

1. F1 An author needs memory for one presentation → asserts a scene fact in a scene, bundle beat or entry → the fact is gone when the presentation ends.
2. F2 An author needs memory for one quest → asserts a quest fact in the quest's body → ==**other content reads it until that quest returns to `unset`.**==
3. F3 An author writes a quest fact where no quest owns it → runs `lute check` → sees `E-FACT-TIER-WRITE`.
4. F4 A host developer gives facts from outside the content → by a write, a bridge answer or a save → a fact with a holder is taken, another is refused.
5. F5 A project lead checks a project → runs whole-project `lute check` → sees the verdicts that the new boundaries change.

## Step detail

### F1 Scene facts

- Facts go where `scene.*` state is dropped, before quests advance or a raised beat plays.
- A presentation waiting at a choice has not ended.
- A `facts:` seed is the relation's starting value. ==**Seeds are restored whenever scene facts are dropped.**==
- A quest body may write a scene relation. As with `scene.*`, the fact is gone before any presentation starts.
- `lute trace`, `run` and `test` still report a walk's facts at its end.
- An `expect:` of an unseeded scene fact cannot pass after its step.
- Clearing emits no record, so a host reads facts from the world view.

### F2 Quest facts

- The owner is the quest whose `<on>` body, objective body or reward effect wrote the fact.
- A quest returns to `unset` on `rearm`, on a new run for `tier="run"`, and on a season quest's season opening. Completion and failure keep the facts.
- A `user`-tier quest without `rearm` keeps its facts across new runs.
- A fact two quests asserted stays until both have returned. A `::retract` or a `key:` replacement removes it for both.
- A handler that runs after its quest is back at `unset` reads its own assert until its body ends.

### F3 Writes with no owner

- Refused in a scene, bundle beat or entry: `::assert` and `::retract` of a quest relation, a directive's declared effect on one, and a component that writes one. A quest body may use that component.
- A `facts:` seed of a quest relation is refused: no quest wrote it, so no reset could remove or restore it.
- A shared schema and a document declare the relation with the same effect.
- The refusals for derived, reserved and `app` relations keep their precedence.

### F4 Facts from the host

- A bridge answer's writes follow the call they answer. In a presentation they may write scene facts; in a quest body both tiers, owned by that quest.
- Refused, for adds and retractions: `engine:` steps, new-run seeds, host writes, writes that come with an occasion or a clock move, and starting `facts:`.
- The world view gives `questFacts` beside the quest states: each quest fact with its owning quests. A runtime seed's save and a play script accept the same shape, and a snapshot keeps it.
- A saved quest fact is refused when an owner is unknown or `unset` in that save.
- Mocks of `trace`, `run` and `test`, and calendar fact axes, still accept both tiers.
- A `reserved:` scene relation is left with its seeds, declared effects and bridge answers; a quest one with effects and answers in quest bodies.

### F5 What the checker changes

- A `questComplete` or `questFailed` handler assumes no scene or quest fact from its guard or starting set, so `W-FACT-GUARANTEED` and `E-ARM-DEAD` verdicts resting on one go.
- A scene fact no seed names does not hold when a presentation starts, which changes `W-CAST-ABSENT` and `W-BEAT-PRIORITY-TIE`.
- A `reserved:` relation of these tiers counts as engine-filled only where a bridge call may be answered with it. Otherwise guards nothing can satisfy become dead-guard errors.

User names: questComplete, questFailed, questFacts

## Acceptance

F1

- First scenario, the reproduction of #327 under Materials: as reported, `lute check` gives `E-FACT-TIER-WRITE` at the quest assert.
- ==**With that assert moved into the quest's objective, step 2 prints only the quest line, and after the new run neither fact holds.**==
- A bundle beat's and an entry's scene facts are gone when each ends, while one asserted before a choice still decides its options.
- A quest objective that waits on a scene's fact does not complete in the settle after that scene.
- A seed retracted by a scene or a quest body holds again once scene facts are dropped.

F2

- A completed and a failed quest keep their facts until `rearm`, and a season quest until its season opens.
- A `user`-tier quest without `rearm` keeps its facts across a new run that clears a run quest's.
- Facts written by a reward effect and by a directive effect clear with their quest.
- Of two owners, one rearms and the fact stays until the other rearms.
- A third quest's `::retract` or `key:` replacement removes a fact for every owner.
- A handler running after its quest is back at `unset` reads its assert, and the fact is gone when the body ends.

F3

- An assert, a retract, a directive effect, a component use and a seed each give one `E-FACT-TIER-WRITE`, and a quest may use the component.

F4

- An `engine:` add or retraction, a new-run seed, a host write and a script or runtime starting fact are each refused with state unchanged.
- A bridge answer in a scene writes a scene fact and is refused a quest fact; in a quest body it writes both.
- A save read from the world view, begun against a changed bundle, holds its quest facts, which clear with their quest.
- A saved quest fact with an unknown or `unset` owner is refused, naming the fact and the quest.
- A restored snapshot clears quest facts when the session it came from would.
- A `trace` mock of a quest fact is still accepted.

F5

- A handler guarded on a quest fact draws no `W-FACT-GUARANTEED` for the same guard in its body.
- A speaker present only without a scene fact draws no `W-CAST-ABSENT` before the beat asserts it, but does when a seed names it.
- A beat asserting a scene fact and one gated on it draw no `W-BEAT-PRIORITY-TIE`, but do when a seed names it.
- A guard on a `reserved:` scene relation that nothing fills is dead, and is not once a bridge call can fill it.
- The play guide, diagnostics reference, runtime contract and lifecycle pages state these rules, and a conformance session case clears a scene fact and a two-owner fact.

## Questions and assumptions

- Assumed: `E-FACT-TIER-WRITE`, the existing code, covers the refusal.
- Assumed: with two owners, the fact waits for both.
- Assumed: a quest body writing a scene relation stays legal.
- A save made by 0.54 names no owners, so its host names them or drops those facts.
- The reported script expects the quest fact gone once the quest completes. The decided boundary keeps it until the new run, so that expectation changes.
- No example, conformance case or plugin in the repository declares either tier.

## Out of scope

- New transcript records for cleared facts.
- Reporting a condition on a scene fact that only another document asserts.
- Dropping the scene-relation edges between documents that `lute scenario --facts` draws, and the calendar axes on scene facts.
- A host write of a quest fact outside a quest body or a save.
- Any change to when `scene.*` or `quest.*` state is cleared.

## Materials

| Design sentence (place) | This brief | Difference and why |
|---|---|---|
| "`tier` is the reset boundary that owns a relation's live facts" ([0.3.0 §4](docs/proposals/scenario-dsl/0.3.0.md#4-fact-schema-declaration)) | F1, F2 | None. |
| Seeds are materialized at load and at the tier's reset ([0.3.0 §4](docs/proposals/scenario-dsl/0.3.0.md#4-fact-schema-declaration)) | F1, F3 | A quest seed is refused: it has no owner, so no quest's reset is its reset. |
| A bridge answer's writes apply at the call ([0.41.0 §5.3](docs/proposals/scenario-dsl/0.41.0.md#53-bridgeresultwrites-blocking-calls-52)) | F4 | A quest fact is taken only for a call in a quest body. |
| Restore refuses another bundle or minor version ([0.38.0 §7.2](docs/proposals/scenario-dsl/0.38.0.md#72-snapshot)) | F4 | Quest facts cross both through the save. |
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

Approved: journey 2026-12-25T14:58:46Z (approval) — "clean plan review: round 2 approve, no open blocker (review 01MAPV99Y2ZN4BDCPPCQJV8QWT)" (delegated to orchestrator lute-owner-FIZZ under policy sha256:36891fb151888324ae886726e2ee34dcfbbde61c230a629ed6b31b36bcfac42c after review 01MAPV99Y2ZN4BDCPPCQJV8QWT) (code tree 866da40c81b15ef8c8bd657f9b568c509c4ca1cb) (brief sha256:486718b26af4a218eddbd88a14920eddc3761e86df6f500f7d3482b441502cd0)
