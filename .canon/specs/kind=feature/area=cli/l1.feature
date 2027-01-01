Feature: cli l1
  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}

  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}
  @subject:cli-atip-l1
  @case:happy
  @flow:cli-atip-l1.F1
  @cli.l1.01
  Scenario: lute schema --json serves ATIP 2.0 CLI L1 tree, operations, collections, schemas, and registries
    Given a step

  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}
  @subject:cli-atip-l1
  @case:failure
  @flow:cli-atip-l1.F1
  @cli.l1.02
  Scenario: lute schema refuses unknown operation, collection, or error code
    Given a step

  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}
  @subject:cli-atip-l1
  @case:happy
  @flow:cli-atip-l1.F2
  @cli.l1.03
  Scenario: Operations accept JSON arguments via --input inline, file, or stdin and merge non-conflicting flags
    Given a step

  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}
  @subject:cli-atip-l1
  @case:failure
  @flow:cli-atip-l1.F2
  @cli.l1.04
  Scenario: Invalid --input framing, conflict, unknown/missing/invalid field, or control key is refused in ATIP-0034 order
    Given a step

  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}
  @subject:cli-atip-l1
  @case:happy
  @flow:cli-atip-l1.F3
  @cli.l1.05
  Scenario: Cleaned L1 surface commands (explain, scenario graph, reach --endings --occasion, calendar --filter, tag --apply, --scripts) and --help pointer succeed
    Given a step

  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}
  @subject:cli-atip-l1
  @case:failure
  @flow:cli-atip-l1.F3
  @cli.l1.06
  Scenario: Bare lute scenario --json refuses with OPERATION_REQUIRED and --help/--version --json refuse per ATIP-0035 with no side effects
    Given a step

  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}
  @subject:cli-atip-l1
  @case:happy
  @flow:cli-atip-l1.F4
  @cli.l1.07
  Scenario: atip check --level L1 --deep and pack-cli-design pass against lute binary and docs/design/cli-vocabulary.jsonl
    Given a step

  # canon: {"schema":1,"at":"2026-12-31T21:38:22Z","actor":{"agent_id":"lute-owner-MAS","role":"planner"}}
  @subject:cli-atip-l1
  @case:failure
  @flow:cli-atip-l1.F4
  @cli.l1.08
  Scenario: Drift between CLI options and docs/design/cli-vocabulary.jsonl or fixture registry fails tests and pack-cli-design
    Given a step
