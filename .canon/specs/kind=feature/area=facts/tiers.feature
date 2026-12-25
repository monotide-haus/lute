Feature: facts tiers
  # canon: {"schema":1,"at":"2026-12-25T15:00:48Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}

  # canon: {"schema":1,"at":"2026-12-25T15:00:48Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F1
  @facts.tiers.01
  Scenario: The reported project is refused for its quest write in a scene
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:48Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F1
  @facts.tiers.02
  Scenario: A scene fact goes with its scene and a quest fact with its quest's new run
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:49Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F1
  @facts.tiers.03
  Scenario: Beat and entry facts go when each ends, and no quest sees them after
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:49Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F1
  @facts.tiers.04
  Scenario: A retracted scene seed holds again
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:50Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F2
  @facts.tiers.05
  Scenario: A finished quest keeps its facts until it is rearmed or its season opens
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:51Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.06
  Scenario: A user-tier quest keeps its facts across a new run
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:51Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.07
  Scenario: Facts from reward and directive effects go with their quest
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:52Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.08
  Scenario: Two owners hold a fact until both reset, and a retract removes it for both
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:52Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.09
  Scenario: A handler selected before its quest restarted leaves no fact behind
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:53Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F3
  @facts.tiers.10
  Scenario: A quest write outside a quest is refused
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:53Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F4
  @facts.tiers.11
  Scenario: An ownerless host write or starting fact is refused
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:53Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F4
  @facts.tiers.12
  Scenario: A bridge answer writes what its call can hold
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:54Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F4
  @facts.tiers.13
  Scenario: Saved quest facts come back with their owners
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:54Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F4
  @facts.tiers.14
  Scenario: A saved quest fact with an unknown or unset owner is refused
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:55Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F2
  @facts.tiers.15
  Scenario: A restored snapshot clears quest facts
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:56Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F5
  @facts.tiers.16
  Scenario: A deferred handler guard assumes no quest fact
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:57Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F5
  @facts.tiers.17
  Scenario: A speaker's absence assumes no scene fact at the start
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:58Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:edge
  @flow:fact-tiers.F5
  @facts.tiers.18
  Scenario: Two beats told apart by a scene fact do not tie
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:58Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:failure
  @flow:fact-tiers.F5
  @facts.tiers.19
  Scenario: A guard on a reserved relation nothing fills is dead
    Given a step

  # canon: {"schema":1,"at":"2026-12-25T15:00:59Z","actor":{"agent_id":"lute-fact-tiers","role":"implementer"}}
  @subject:fact-tiers
  @case:happy
  @flow:fact-tiers.F4
  @facts.tiers.20
  Scenario: The conformance session clears a scene fact and a two-owner quest fact
    Given a step
