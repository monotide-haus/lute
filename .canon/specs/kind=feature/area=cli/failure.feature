Feature: Failures of a JSON-mode call
  # canon: {"schema":1,"at":"2026-12-22T21:35:19Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}

  # canon: {"schema":1,"at":"2026-12-22T21:35:57Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F2
  @cli.failure.01
  Scenario: A command that ran and answers negatively exits 1 with its report
    Given a scene with a check error
    When `lute check <FILE> --json` runs
    Then the line has ok false, error.code CHECK_FAILED, refused false and the report under data; the exit status is 1 and stderr is empty

  # canon: {"schema":1,"at":"2026-12-22T21:35:59Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F2
  @cli.failure.02
  Scenario: A malformed command line is refused with its reason
    Given an unknown option, a missing argument, a wrong value, an option without its value, and an option given twice
    When each runs with --json
    Then each answers INPUT_INVALID with UNKNOWN_ARGUMENT, MISSING_ARGUMENT, INVALID_VALUE or SYNTAX and a field, no data, and exit status 2

  # canon: {"schema":1,"at":"2026-12-22T21:36:02Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F2
  @cli.failure.03
  Scenario: An unknown or missing command lists what there is
    Given a command name lute does not have, and no command at all
    When each runs with --json
    Then OPERATION_NOT_FOUND and OPERATION_REQUIRED carry a non-empty expected, and the first has no meta.operation and no field

  # canon: {"schema":1,"at":"2026-12-22T21:36:06Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F2
  @cli.failure.04
  Scenario: An unreadable path and an invalid file are refused by name
    Given a path that is not there, a directory where a file is needed, and a patch that is not JSON
    When a command reads each with --json
    Then PATH_NOT_FOUND, PATH_INVALID and a refusal of the document answer, each naming the path in the message

  # canon: {"schema":1,"at":"2026-12-22T21:36:10Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F2
  @cli.failure.05
  Scenario: A stale patch is refused and changes nothing
    Given a patch made against another revision
    When `lute patch <FILE> --json` runs
    Then PATCH_STALE answers with both revisions, no data, exit status 2, and no source file changed

  # canon: {"schema":1,"at":"2026-12-22T21:36:14Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F2
  @cli.failure.06
  Scenario: A walk that stops short exits 1
    Given a trace that meets a guard it cannot decide
    When `lute trace <FILE> --json` runs
    Then TRACE_INCOMPLETE answers with the transcript under data and exit status 1

  # canon: {"schema":1,"at":"2026-12-22T21:36:16Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:failure
  @flow:cli-atip-l0.F2
  @cli.failure.07
  Scenario: A refusal leaves no trace on disk
    Given telemetry on and an empty state directory
    When a refused command, --help, --version and schema run, then a command that succeeds
    Then the state directory stays empty until the last one, which records one line

  # canon: {"schema":1,"at":"2026-12-22T21:36:21Z","actor":{"agent_id":"lute-owner-FIZZ","role":"implementer","session_id":"ses_09c97fd93a5d021d328bd23f"}}
  @subject:cli-atip-l0
  @case:edge
  @flow:cli-atip-l0.F2
  @cli.failure.08
  Scenario: In text mode a refusal prints on stderr only
    Given an unknown command without --json
    When it runs
    Then stdout is empty, stderr says why, and the exit status is 2
