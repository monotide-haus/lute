Feature: One line per answer
  # canon: {"schema":1,"at":"2026-12-22T21:35:14Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}

  # canon: {"schema":1,"at":"2026-12-22T21:35:42Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:happy
  @flow:cli-atip-l0.F1
  @cli.json.01
  Scenario: A command with --json answers one compact success line
    Given a project that checks clean
    When `lute check --project <DIR> --json` runs
    Then stdout is one line of compact JSON ended by one LF, with ok true, the former report under data, and meta naming contract atip/2, contractVersion 2.0, schemaVersion, tool lute, toolVersion and operation check; stderr is empty; the exit status is 0

  # canon: {"schema":1,"at":"2026-12-22T21:35:46Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:edge
  @flow:cli-atip-l0.F1
  @cli.json.02
  Scenario: The answer of a command with several outputs names its output
    Given a scene inside a project
    When `lute context` runs with --json, with --node and with --at
    Then meta.output names the output each data follows, and a command with one output has no meta.output

  # canon: {"schema":1,"at":"2026-12-22T21:35:50Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:edge
  @flow:cli-atip-l0.F1
  @cli.json.03
  Scenario: A line a command prints beside its report is a warning of the answer
    Given a scene checked from outside its project
    When `lute check <FILE> --json` runs and discovers the project
    Then stderr is empty and meta.warnings holds the note with the code COMMAND_NOTED

  # canon: {"schema":1,"at":"2026-12-22T21:35:52Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:happy
  @flow:cli-atip-l0.F1
  @cli.json.04
  Scenario: Artifacts are enveloped and written files are not
    Given a scene that compiles
    When `lute compile` runs with --json, and with -o and --json
    Then data is the execution IR in the first and names the written files in the second, and the file holds the same bytes as without --json

  # canon: {"schema":1,"at":"2026-12-22T21:35:55Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:edge
  @flow:cli-atip-l0.F1
  @cli.json.05
  Scenario: --json after -- selects nothing
    Given any command line
    When --json stands after `--`
    Then the process is in text mode, and neither --format json nor schema alone selects JSON mode

  # canon: {"schema":1,"at":"2026-12-22T22:21:14Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F1
  @cli.json.06
  Scenario: A stream is refused in JSON mode
    Given the line protocols `play --events` and `compile --stream`
    When either runs with --json
    Then it is refused as INPUT_INVALID with reason CONSTRAINT, exit status 2, and no stream line is printed
