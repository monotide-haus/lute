Feature: Conformance to atip/2 L0
  # canon: {"schema":1,"at":"2026-12-22T21:35:32Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}

  # canon: {"schema":1,"at":"2026-12-22T21:36:34Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:happy
  @flow:cli-atip-l0.F4
  @cli.conformance.01
  Scenario: The public checker passes on the built binary
    Given the committed fixture and the built lute
    When `atip check --level L0 --deep` of the public package runs in CI
    Then it exits 0

  # canon: {"schema":1,"at":"2026-12-22T21:36:37Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F4
  @cli.conformance.02
  Scenario: A code outside the committed registry fails the build
    Given an error code added to the CLI and not to the fixture
    When the tests run
    Then the test that compares the registry with the fixture fails
