Feature: facts tiers
  # canon: {"schema":1,"at":"2026-12-25T15:00:48Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}

  # canon: {"schema":1,"at":"2026-12-25T15:00:48Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F1
  @facts.tiers.01
  Scenario: The reported project is refused for its quest write in a scene
    Given a scene that asserts a scene fact and then a quest fact
    When `lute check --project` runs
    Then it reports one `E-FACT-TIER-WRITE`, at the quest assert

  # canon: {"schema":1,"at":"2026-12-25T15:00:48Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F1
  @facts.tiers.02
  Scenario: A scene fact goes with its scene and a quest fact with its quest's new run
    Given a run quest whose objective asserts a quest fact, and a scene that asserts a scene fact and then reads it
    When the quest completes, the scene plays and a new run starts
    Then the scene reads its fact, which is gone after the scene
    And the quest fact holds until the new run

  # canon: {"schema":1,"at":"2026-12-25T15:00:49Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F1
  @facts.tiers.03
  Scenario: Beat and entry facts go when each ends, and no quest sees them after
    Given a bundle beat and an entry that each assert a scene fact, and a quest objective waiting on either
    When the beat plays and then the entry is read
    Then neither fact holds afterwards and the quest stays active

  # canon: {"schema":1,"at":"2026-12-25T15:00:49Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F1
  @facts.tiers.04
  Scenario: A retracted scene seed holds again
    Given a seeded scene fact and a scene that retracts it
    When the scene plays
    Then the scene reads it as absent and the seed holds again afterwards

  # canon: {"schema":1,"at":"2026-12-25T15:00:50Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F2
  @facts.tiers.05
  Scenario: A finished quest keeps its facts until it is rearmed or its season opens
    Given a completed rearmable quest and a completed season quest that each wrote a quest fact
    When nothing else changes
    Then both facts hold
    When the first quest is rearmed and then the season opens again
    Then each fact goes with its own quest's reset

  # canon: {"schema":1,"at":"2026-12-25T15:00:51Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.06
  Scenario: A user-tier quest keeps its facts across a new run
    Given a completed user-tier quest without `rearm` and a completed run quest, each with a quest fact
    When a new run starts
    Then the user quest is still complete and its fact holds
    And the run quest's fact is gone

  # canon: {"schema":1,"at":"2026-12-25T15:00:51Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.07
  Scenario: Facts from reward and directive effects go with their quest
    Given a quest whose reward and whose directive call each declare a quest fact
    When the quest completes and is then rearmed
    Then both facts hold until the rearm and are gone after it

  # canon: {"schema":1,"at":"2026-12-25T15:00:52Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.08
  Scenario: Two owners hold a fact until both reset, and a retract removes it for both
    Given two rearmable quests that assert the same quest fact
    When one is rearmed
    Then the fact holds
    When the other is rearmed
    Then the fact is gone
    When instead a third quest retracts it while both still hold it
    Then it is gone for both
    When a third quest replaces it by its `key:`
    Then only the new fact holds

  # canon: {"schema":1,"at":"2026-12-25T15:00:52Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.09
  Scenario: A handler selected before its quest restarted leaves no fact behind
    Given a `questComplete` handler selected before its quest rearms in the same step
    When the handler's body asserts a quest fact
    Then the body runs and the fact does not hold afterwards

  # canon: {"schema":1,"at":"2026-12-25T15:00:53Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F3
  @facts.tiers.10
  Scenario: A quest write outside a quest is refused
    Given a quest fact retracted in a beat, asserted in an entry, asserted in a quest and seeded by `facts:`
    When `lute check --project` runs
    Then the beat, the entry and the seed are refused with `E-FACT-TIER-WRITE`
    And the quest's write is not
    When a scene calls a directive with a quest effect and uses a component that asserts a quest fact
    Then both are refused, and the same component used in a quest is not

  # canon: {"schema":1,"at":"2026-12-25T15:00:53Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F4
  @facts.tiers.11
  Scenario: An ownerless host write or starting fact is refused
    Given scene and quest relations
    When a starting fact, an `engine:` add or retraction, a new-run seed or a host write names one
    Then it is refused, naming the relation's tier

  # canon: {"schema":1,"at":"2026-12-25T15:00:53Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F4
  @facts.tiers.12
  Scenario: A bridge answer writes what its call can hold
    Given one bridge call made in a scene and in a quest body
    When the scene's answer writes a scene fact
    Then it is applied and gone after the scene
    When the quest's answer writes a scene and a quest fact
    Then both are accepted and the quest fact goes when that quest is rearmed
    When the scene's answer writes a quest fact
    Then it is refused
    And a runtime host's input is rejected with the state unchanged and the call still pending

  # canon: {"schema":1,"at":"2026-12-25T15:00:54Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F4
  @facts.tiers.13
  Scenario: Saved quest facts come back with their owners
    Given a play script that saves a completed quest and its quest fact in `questFacts`
    When the play starts
    Then the fact holds
    When that quest is rearmed
    Then the fact is gone

  # canon: {"schema":1,"at":"2026-12-25T15:00:54Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F4
  @facts.tiers.14
  Scenario: A saved quest fact with an unknown or unset owner is refused
    Given a saved quest fact whose owner is no quest, or is `unset` in the save
    When the play starts
    Then it is refused, naming the fact and the quest
    When instead the save gives two quest facts of one `key:`
    Then it is refused, naming both facts

  # canon: {"schema":1,"at":"2026-12-25T15:00:55Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.15
  Scenario: A restored snapshot clears quest facts
    Given a session whose quest has written a quest fact
    When its snapshot is restored and the quest is rearmed
    Then the restored session no longer holds the fact or lists it in `questFacts`

  # canon: {"schema":1,"at":"2026-12-25T15:00:56Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F5
  @facts.tiers.16
  Scenario: A deferred handler guard assumes no quest fact
    Given a `questComplete` handler guarded on a quest fact, with the same guard in its body
    When `lute check --project` runs
    Then it reports neither `W-FACT-GUARANTEED` nor `E-ARM-DEAD`

  # canon: {"schema":1,"at":"2026-12-25T15:00:57Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F5
  @facts.tiers.17
  Scenario: A speaker's absence assumes no scene fact at the start
    Given a speaker present only without a scene fact that another scene asserts
    And a speaker present only without a reserved scene fact that nothing writes
    When `lute check --project` runs
    Then it reports `W-CAST-ABSENT` for both speakers' lines
    When a speaker present only without a reserved scene fact speaks before and after a call with a bridge result
    Then only the line after the call is reported

  # canon: {"schema":1,"at":"2026-12-25T15:00:58Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F5
  @facts.tiers.18
  Scenario: Two beats told apart by a scene fact do not tie
    Given two beats on one occasion, one gated on a scene fact, which a third scene asserts
    When `lute check --project` runs
    Then it reports no `W-BEAT-PRIORITY-TIE`

  # canon: {"schema":1,"at":"2026-12-25T15:00:58Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F5
  @facts.tiers.19
  Scenario: A guard on a reserved relation nothing fills is dead
    Given a line guarded on a reserved scene relation that no seed, effect or bridge answer fills
    When `lute check --project` runs
    Then it reports `E-ARM-DEAD`
    When a scene calls a directive with a bridge result
    Then the guard is not dead

  # canon: {"schema":1,"at":"2026-12-25T15:00:59Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F4
  @facts.tiers.20
  Scenario: The conformance session clears a scene fact and a two-owner quest fact
    Given the conformance session `fact-tiers`, with two quests holding one quest fact and a scene asserting a scene fact
    When the scene plays
    Then the scene fact is gone and the quest fact holds
    When one quest is rearmed
    Then the quest fact holds
    When the other is rearmed
    Then it is gone
