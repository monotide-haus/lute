Feature: Schema discovery
  # canon: {"schema":1,"at":"2026-12-22T21:35:23Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}

  # canon: {"schema":1,"at":"2026-12-22T21:36:27Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:happy
  @flow:cli-atip-l0.F3
  @cli.schema.01
  Scenario: schema describes the commands inside the envelope
    Given a caller that knows no command
    When `lute schema --json` and `lute schema check --json` run
    Then data holds the commands, then the arguments, options, subcommands and outputs of check, each output with its name and <major>.<minor> version

  # canon: {"schema":1,"at":"2026-12-22T21:36:31Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F3
  @cli.schema.02
  Scenario: schema refuses a path that names no command
    Given a caller that misspells a command
    When `lute schema chek --json` runs
    Then OPERATION_NOT_FOUND answers with the commands in expected and exit status 2
