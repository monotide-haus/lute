# lute CLI conforms to ATIP 2.0 CLI L0

Source: guillotine #548 (option `break-in-054`), issue #293.

## Intent

Today an agent that drives `lute --json` must learn lute's own envelope: pretty-printed multi-line JSON, report fields flattened beside `command`, `schemaVersion: "<release>.<name>"` and `ok`, failures coded `E-CLI-*` with the message repeated on stderr, and a `command: null` when no command resolved (issue #293, gaps 1 to 3). Decision #548 moves lute to the public `atip/2` contract of journeyWorker/atip, so any agent that already speaks that contract can call lute without a lute-specific adapter. This is the L0 slice only: the envelope, the error object and registry, the JSON-mode channel rules and the exit status (ATIP-0001, 0004, 0009, 0010, 0011, with 0002 and 0008 where they reach those rules). The catalog (L1) and the preview, plan and skills features (L2) are not part of it.

## Desired outcome

==**Every `--json` invocation of `lute` prints exactly one compact UTF-8 line `{ok, data | error, meta}` and nothing else on stdout, and the public package `@monotide/atip-check@0.11.0` passes `atip check --level L0` against the lute binary in CI.**==

- `meta` carries `contract: "atip/2"`, `contractVersion: "2.0"`, `schemaVersion: "<major>.<minor>"`, `tool: "lute"`, `toolVersion` (the toolchain release, `0.54.0`) and `operation` once the command resolved.
- A failure is `{ok: false, error: {code, refused, retryable, message, ...}, meta}`; `ok` is `true` exactly when the exit status is `0`, a refusal exits `2`, a command that ran and found a negative result exits `1`.
- In JSON mode stderr never carries the result or the error; no telemetry or other file is written on a refusal, on `--help`, on `--version` or on `schema`.
- The release is `0.54.0` and a breaking change: `CHANGELOG.md` lists it with its migration (guillotine #548). No old shape is kept beside the new one.

## User flow

1. F1 An agent needs a lute result → runs `lute check scenes/a.lute --json` (or any command with `--json`) → reads stdout as one line, finds `ok: true` and the former report under `data`, and the report's shape version in `meta.schemaVersion`.
2. F2 An agent's call fails → the invocation was wrong, a path or input file is unreadable or invalid, or the command ran and the answer is negative → stdout is one failure line with a registered `error.code`, `error.refused`, `error.retryable` and a `hint`; the exit status is `2` for a refusal and `1` for a negative answer, and stderr holds nothing the agent must read.
3. F3 An agent does not know the command surface → runs `lute schema --json` (then `lute schema <command> --json`) → reads the command tree inside the same envelope, with `meta.contract` and `meta.contractVersion` naming the contract it can rely on.
4. F4 A maintainer changes a command → opens a pull request → CI runs `atip check` from the public npm package against the built `lute` and a committed fixture, and a break of an L0 check fails the pull request.

## Step detail

### F1 One line per answer

- JSON mode is any `--json` before the first `--`, even when argv parsing then fails (ATIP-0010 1.4). `schema` is no longer JSON mode by itself: without `--json` it prints text.
- Every report keeps its fields, moved under `data` unchanged in name and content; `command` and the top-level `ok` of the 0.43 envelope are gone, and the command is `meta.operation`.
- `meta.operation` is the command id with dots for spaces: `check`, `scenario.reach`, `loc.report`, `catalog.refresh`. It is omitted when no command resolved.
- `meta.schemaVersion` is `<major>.<minor>` per output, starting at `1.0` for every output of 0.54.0; a `schema` answer carries the contract minor `2.0` instead (ATIP-0001 1.5). The `0.48.0.check`-style strings leave the wire; the release a shape was last changed in moves to the website reference.
- Output that was an artifact (`compile --json`, `run --json`, `version --json`) is also enveloped: the former document is `data`. The IR written by `compile -o` is a file and stays byte-identical, so engines read it as before.
- Output is compact: no space, tab, CR or LF outside strings, one LF at the end. `pretty_json` leaves JSON mode.
- Absent optional members are omitted. The 0.43 `null` values (`command: null`, `schemaVersion: null` in `lute schema` outputs) are gone outside `data`.
- The output kind and shape never depend on a terminal, `CI`, `TERM` or user configuration (ATIP-0010 1.3).

### F2 Failures

- Exit `0` is `ok: true`. Exit `2` is a refusal (`refused: true`, no `data`): bad arguments, an unreadable or invalid input, a stale patch. Exit `1` is a command that ran and answered negatively (`refused: false`): diagnostics at error level, a failing test, a patch accepted with semantic changes; `data` carries the partial report the command prints today (ATIP-0011 1.1, ATIP-0002 1.3).
- Each exit-`1` outcome gets a registered code of its own, `<SUBJECT>_FAILED` (`CHECK_FAILED`, `TEST_FAILED`, and so on). The refusal codes `E-PATCH-STALE` and its kin become `PATCH_STALE`-style codes; diagnostic ids inside `data` (`E-…`, `W-…`) keep their spelling.
- The 0.43 codes map as follows: an unknown command is `OPERATION_NOT_FOUND` with `expected`, a bare `lute --json` is `OPERATION_REQUIRED` with `expected`, a bad or missing argument is `INPUT_INVALID` with reason `UNKNOWN_ARGUMENT`, `MISSING_ARGUMENT` (a required argument is absent), `INVALID_VALUE` or `SYNTAX` with `field: ""` (an option without its value, or given twice; the checker reads this one at L1 only), an unreadable path is a `PATH_*` refusal, and an invalid input file is a `DOCUMENT_INVALID` refusal. `E-CLI-USAGE`, `E-CLI-IO` and `E-CLI-INPUT` are retired as wire codes; they stay in the diagnostics reference only if the human wants them for text mode.
- `error.argument` becomes `error.field` (an RFC 6901 pointer) where an argument can be named, and the parser's suggestion becomes `error.suggestions` and `hint.text`.
- In JSON mode stderr is empty; the human message appears on stderr only in text mode. In text mode a refusal prints nothing on stdout.
- Telemetry records a run only when the command ran (exit `0` or `1`); a refusal, `--help`, `--version` and `schema` write nothing, not even to `$HOME` (ATIP-0008 2.1). The opt-out variables stay.
- Nothing prompts: a missing required value is refused at once (already true).

### F3 Schema discovery

- `lute schema` and `lute schema <command>` keep the 0.48 command-tree content (`commands`, `arguments`, `options`, `subcommands`, `outputs`) under `data`, in the new envelope. An unknown path is `OPERATION_NOT_FOUND` with `expected`.
- `outputs[].schemaVersion` carries the new `<major>.<minor>` strings.
- The registry of error codes (`code`, `refused`, `retryable`, `reasons`) is a committed file the CI fixture lists and a test compares with every code the CLI can emit. A registry answer in `lute schema` (`--errors`) is L1 and not built here.
- The claim is `ATIP 2.0 CLI L0`, written in the README and `lute schema` documentation. No level is declared inside the tree until L1.

### F4 CI

- A job in `.github/workflows/test.yml` builds the binary (the `gates` job already does), installs `@monotide/atip-check@0.11.0` from the public registry with no internal credentials, and runs `atip check --bin <lute> --fixture <fixture> --level L0 --deep`.
- The fixture lives in the repo (for example `conformance/atip/atip.fixture.json`) with a `probe`, `registry`, a `warnings` list when needed, and one `ok` and one `missingValue` request per operation the check needs.

## Migration list

Found by `rg` over `scripts`, `packages`, `editors`, `.github`, `conformance` and `crates`; the build step re-runs the same search before it closes.

- **Emitters** (`crates/lute-cli/src`): `envelope.rs` (`report`, `CliError::envelope`, `fail`, `OUTPUTS`, `version`, `json_mode_in`), `output.rs` (`pretty_json`), and every caller of `pretty_json`: `beats_cmd.rs`, `cmd_check.rs`, `cmd_compile.rs`, `cmd_context.rs`, `cmd_schema.rs`, `runner.rs` (`run --json`); the emitters that build their own JSON: `cmd_patch.rs` (`report_json`), `scenario_fmt.rs` (`envelope_json`), `doctor.rs`, `play/json.rs`, `cmd_version.rs`, `lore_report.rs`, `loc.rs`, `cmd_trace.rs`, `cmd_expr.rs`, `cmd_fmt.rs`, `lint.rs`, `rewrite.rs`, `scaffold.rs`, `knowledge.rs`, `endings.rs`, `explain.rs`, `testcmd/mod.rs`, `compile_all.rs`, `cmd_check_project.rs`; `telemetry.rs` and the doctor telemetry check; `removed.rs` and `lib.rs` (removed-spelling and usage errors); `codes/registry.rs` and `codes/mod.rs` (`E-CLI-*`).
- **Other crates**: `lute-check` (`check/mod.rs`, `component_import.rs`, `schema_import.rs`, `timeline.rs`, `evidence.rs`) names `--json` or `E-CLI-*` in messages; each is read and changed only where it tells a caller the old shape. `lute-bench` has its own `0.36.0.bench` report and is a separate binary: unchanged (see Questions).
- **Tests** (`crates/lute-cli/tests`): 138 files mention `--json` or `--format json`, 655 hits. The envelope contract tests are rewritten for the new shape: `envelope_errors_a.rs`, `envelope_reports_a.rs`, `envelope_reports_b.rs`, `schema.rs`, `cli_reports.rs`, `cli_surface.rs`, `cli_check_compile.rs`, `tooling_project_checks.rs`, `diff.rs`, `expr.rs`, `conformance.rs`; the rest parse reports and move to reading `data`.
- **Scripts**: `scripts/cli-snapshot.py` (drives the CLI commands with `--json` and compares snapshots), `scripts/check-doc-snippets.py` (parses `lute context --json`), `scripts/check-docs-consistency.py` (`lute version --json`). `scripts/bench-ab.py` and `scripts/compare-bench.py` read `lute-bench` output and are unaffected.
- **Conformance corpus**: `conformance/harness/run.sh`, `conformance/regenerate.sh`, the `conformance/diagnostics/*/expected.json` files (thirteen directories) and `conformance/identity/save-collision/migration-report.json` are regenerated; `conformance/README.md` is updated.
- **CI**: `.github/workflows/docs.yml` (the `capabilityVersion` hash reads `lute context --json`), `test.yml` (gets the new job), `conformance.yml`. `benchmarks.yml` and `publish.yml` use `lute-bench` and `npm view --json`: unaffected.
- **Docs**: `docs/handbook/ai-harness.md`, `docs/design/cli-grammar.md`, `README.md`, `AGENTS.md`, the website pages that show `--json` output (`getting-started/installation.md`, `connectivity/envelopes.md` and the others `rg` finds, each with its `ko/` twin), `packages/website/public/llms.txt` and `llms-full.txt`, a new `docs/proposals/scenario-dsl/0.54.0.md` that replaces §3 to §6 of `0.43.0.md` as the CLI contract, and `CHANGELOG.md`.
- **No change found**: `packages/cli` (the npm launcher), `packages/player`, `packages/runtime`, `editors/` (the VS Code extension only runs `lute --version` as text) and `lute-lsp` do not read the JSON of the CLI.

## Acceptance

- `atip check --bin <lute> --fixture <fixture> --level L0 --deep`, from `@monotide/atip-check@0.11.0` installed from the public npm registry on `ubuntu-latest`, exits `0` in CI on the pull request that ships 0.54.0. The checks it must pass are `L0.envelope`, `L0.compact`, `L0.no-null`, `L0.contract`, `L0.outcome`, `L0.error-class`, `L0.registry`, `L0.unknown-operation`, `L0.bare`, `L0.text-refusal`, `L0.json-mode`, `L0.one-document`, `L0.stderr`, `L0.stderr-quiet`, `L0.no-prompt`, `L0.no-env-switch`, `L0.refusal-effects` and `L0.effects`.
- A test per exit class shows one line on stdout, an empty stderr in JSON mode, and the exit status the envelope names: success `0`, a command that ran and failed `1`, a refusal `2`.
- A test compares the committed error registry with the codes the CLI can emit, so a code outside the registry fails the build.
- A test shows a refusal, `--help`, `--version` and `schema` leave the state directory untouched while a successful run still records telemetry.
- Every consumer in the migration list passes its own existing gate (`cargo nextest`, the doc gates, `scripts/cli-snapshot.py`, the conformance harness) on the new shape.
- `CHANGELOG.md` has a CLI breaking-change entry for `0.54.0` with the migration, and the version axes are stamped `0.54.0`.
- The brief is approved by a human before any scenario, code or evidence exists for it.

## Questions and assumptions

- Which language should this brief be in? `canon.yaml` sets none; it is written in English, the language of the request.
- The orchestrator answered Q1, Q2, Q3 and Q6 on 2026-12-23. The operator may still change them.
- Q1 Streams. Decision: `compile --stream` and `play --events` keep their 0.53 line protocols in 0.54.0 and are listed under `notRun` in the fixture. The README names both as outside the L0 claim. ATIP-0010 1.2 sends stream operations to ATIP-0048, an L2 specification.
- Q2 Artifacts. Decision: `run --json` (the reference transcript), `compile --json`, `version --json` and `loc export --json` move under `data` like reports. The IR file from `-o` is unchanged. The conformance corpus is regenerated from the new `data`.
- Q3 Telemetry. Decision: it stays on by default and skips every run that exits `2` plus `--help`, `--version` and `schema`.
- Q4 Registry subjects. The code names in step F2 (`CHECK_FAILED`, `PATCH_STALE`, `PATH_*`, `DOCUMENT_INVALID`) are proposals that follow `<SUBJECT>_<CONDITION>`; the build step fixes the final list in the registry file and the human sees it in review.
- Q5 `lute-bench`. Assumption: its `0.36.0.bench` report is a benchmark artifact of a separate binary and is outside the claim.
- Q6 Deep run. Decision: CI runs `--level L0 --deep`, so the claim covers the refusal-effects and no-echo rules too.
- Q7 First run. `atip check --level L0 --deep` from `@monotide/atip-check@0.11.0` ran against lute 0.53.2 with a fixture of two operations: 11 MUST checks passed and 9 failed (`no-null`, `compact`, `contract`, `outcome`, `registry`, `refusal-effects`, `unknown-operation`, `bare`, `no-prompt`). Every failure is one this brief removes. The checker sends `lute schema --json`, which 0.53.2 refuses; F3 adds it. Whether it accepts the new `schema` answer is known only once that answer exists.
- Assumption: the `ko` website pages and the `ko/` twin of any doc are updated in the same pull request, as the repo already requires.
- Assumption: the pull request that ships 0.54.0 is one change; it can land as units (emitters, tests, corpus, docs), but the main branch is never left with a half-migrated CLI.

## Out of scope

- L1: the `schema` catalog with `data.kind`, `binding`, `level`, `surface`, operation `effect` and `idempotency`, input JSON Schemas, `--errors` and `--warnings` registries, `--input`, and the command-line grammar rules of ATIP-0033 to 0035.
- L2: `--commit --plan-digest` and previews, dry runs, idempotency keys, accepted work, batches, ATIP-0048 streams and `skills`.
- HTTP and MCP bindings.
- The language, the IR schema, the diagnostics catalog and the runtime; only the CLI's JSON wrapper changes.
- Keeping the 0.43 envelope behind a flag, an alias or an environment variable.
- Any change to `lute-bench`, `lute-lsp`, the VS Code extension and the npm launcher.

Approved: journey 2026-12-22T19:57:58Z (approval) — "clean plan review: round 1 approve, no open blocker (review 01MAFN5KV3H92XQ1NR2ZXJEHQ8)" (delegated to orchestrator secretariat under policy sha256:36891fb151888324ae886726e2ee34dcfbbde61c230a629ed6b31b36bcfac42c after review 01MAFN5KV3H92XQ1NR2ZXJEHQ8) (code tree 304bb202461615867f7f006f9e8d752b094e62ba) (brief sha256:2dacd4261b606b44fdc185bb25b1efabe80129760dbba90e7a4e50e53479fb78)
