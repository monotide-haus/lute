---
touches: []
---

# Upgrade lute CLI to ATIP 2.0 CLI L1 and enable pack-cli-design

Source: [cli-grammar.md](docs/design/cli-grammar.md#1-one-name-per-concept-one-concept-per-name), [0.54.0.md](docs/proposals/scenario-dsl/0.54.0.md#1-scope-and-version-contract).

## Intent

Today `lute` meets ATIP 2.0 CLI L0, so `lute schema` lacks JSON Schemas, effect metadata, and error registries, and operations take only flags. Six CLI conflicts also block L1 projection and `cli-design` conformance: root `--explain`, dual-role `scenario`, optional-value `--endings`, reserved `--where` and `--commit`, and conflicting `--script` arities. Moving to ATIP 2.0 CLI L1, removing those conflicts, and gating CI on ATIP L1 and `pack-cli-design` gives agents one contract.

## Desired outcome

==**`lute` serves the ATIP 2.0 CLI L1 catalog via `lute schema`, accepts `--input <JSON|FILE|->`, resolves six CLI conflicts, and passes ATIP L1 and `pack-cli-design` in CI.**==

- Operations project from the command tree with `contractVersion` `"2.0"`, `level` `"L1"`, `binding` `"cli"`, `surface` `"v1"`, effect/idempotency metadata, derived schemas, and error/warning registries.
- Operations merge `--input` with flags per ATIP-0034.

## User flow

1. F1 An agent inspects the CLI → runs `lute schema --json` or a query → ==**reads the projected L1 catalog with schemas, effect metadata, and registries.**==
2. F2 An agent passes structured input → runs an operation with `--input <JSON|FILE|->` and flags → `lute` merges, checks conflicts, validates in ATIP-0034 order, and dispatches.
3. F3 A user or agent runs the cleaned surface → calls `explain`, `scenario` subcommands, updated flags, or help/version → gets L1 behavior and clean JSON refusals.
4. F4 A maintainer edits commands or vocabulary → opens a PR → CI runs the L1 deep checker and `pack-cli-design`, failing on drift.

## Step detail

### F1 L1 catalog discovery via `lute schema`

- ==**`lute schema` projects operations, collections, arguments, and JSON Schemas from the command tree.**==
- Root catalog sets contract ATIP 2, `contractVersion` `"2.0"`, `level` `"L1"`, `binding` `"cli"`, `surface` `"v1"`; `schema` sets `schemaVersion` in `meta` to `"2.0"`.
- Queries: bare `lute schema`, `<OPERATION>`, `--collection <NAME>`, `--schemas`, `--errors`, `--error <CODE>`, `--warnings`, `--warning <CODE>`, `--search <QUERY>`.
- Operations report `effect`, `idempotency`, input/output schemas, and constraints.
- Unknown operations return `OPERATION_NOT_FOUND` with `expected`; unknown collections, errors, warnings, or invalid flag pairs exit `2` with no side effects.

### F2 Structured input via `--input <JSON|FILE|->`

- Operations accept `--input <JSON|FILE|->` (inline JSON, UTF-8 file, or `-` stdin).
- Disjoint flags merge with `--input` and defaults fill before dispatch; overlaps refuse with `INPUT_CONFLICT` naming `field`.
- Framing refuses under `INPUT_INVALID` with `STDIN_TTY`, `UNREADABLE`, `EMPTY`, `NOT_JSON`, `CONTROL_IN_DOCUMENT`, `BATCH_UNSUPPORTED`, `NOT_OBJECT`, `SYNTAX`.
- Validation follows ATIP-0034 order under `INPUT_INVALID`: `UNKNOWN_ARGUMENT`, `MISSING_ARGUMENT`, `INVALID_VALUE`, `CONSTRAINT`.
- Refusals exit `2` (`refused: true`, no `data`, empty stderr, no side effects); all reasons are in `lute schema --errors`.

### F3 Cleaned L1 command surface and help/version paths

- Six conflicts end with no aliases or shims per ADR D6:
  1. `lute explain <CODE> [--json]` replaces root `--explain <CODE>`.
  2. `lute scenario` becomes a singleton collection (`scenario graph [--facts]`, `scenario reach`, `scenario envelope`, `scenario knowledge`); bare `lute scenario --json` refuses with `OPERATION_REQUIRED`.
  3. `lute scenario reach --endings [--occasion <OCCASION>]` makes `--endings` boolean, replacing `--endings[=<OCCASION>]`.
  4. `lute calendar --filter <EXPR>` replaces reserved `--where <EXPR>`.
  5. `lute tag --renumber --apply` replaces reserved `--commit` (L2 `planDigest`).
  6. `lute constraints --scripts <FILE>` and `lute context --scripts <FILE>` separate repeatable `--scripts` from single `--script` in `play` and `calendar`.
- Removed spellings refuse as `INPUT_INVALID` (`UNKNOWN_ARGUMENT`) with a hint.
- `--help` points to `lute schema` (ATIP-0035 §1.3); `--help --json` and `--version --json` return ATIP-0035 §1.2 refusals at exit `2` cleanly.

### F4 CI gates for ATIP L1 and `pack-cli-design`

- The ATIP fixture adds L1 errors, input reasons, and updated operations, keeping `compile --stream` and `play --events` in `notRun`.
- CI runs the ATIP checker at `--level L1 --deep` on the built binary and fixture.
- A JSONL vocabulary replaces the TSV file for grammar tests and `pack-cli-design` in CI.
- CLI docs and Korean twins update to ATIP 2.0 CLI L1.

User names: contractVersion, schemaVersion, planDigest, idempotencyKey, notRun

## Acceptance

- F1: ==**`lute schema --json` and all queries return the projected L1 catalog with schemas, effect metadata, and registries.**== Unknown targets exit `2`.
- F2: Operations accept `--input <JSON|FILE|->` and merge disjoint flags; conflicts return `INPUT_CONFLICT` and bad inputs return `INPUT_INVALID` with ordered ATIP-0034 reasons at exit `2`.
- F3: All six updated commands work and `--help` names `lute schema`; bare `scenario --json`, removed flags, `--help --json`, and `--version --json` exit `2` cleanly.
- F4: CI passes ATIP L1 deep and `pack-cli-design` on the JSONL vocabulary with the TSV removed; drift fails CI.

## Questions and assumptions

- Language: config sets no language, so this brief uses English.
- `contractVersion` stays `"2.0"` at L1; `compile --stream` and `play --events` stay in `notRun` as L2 streams.
- No aliases or shims remain per ADR D6; the JSONL vocabulary replaces the TSV file.

## Out of scope

- L2: `planDigest`, `idempotencyKey`, async work, batches (`BATCH_UNSUPPORTED`), ATIP-0048 streams, `skills`.
- HTTP/MCP bindings, `lute-bench`, `lute-lsp`, VS Code extension, npm launcher, and DSL/IR semantics.

## Materials

- Crate: `atip = "0.21.0"` (`atip::project::Table`, `Catalog::schema_answer`, `atip::input::read`, `atip::help`, `atip::argv`).
- Gates: `@monotide/atip-check@0.30.0 --level L1 --deep` (`target/debug/lute`, `conformance/atip/atip.fixture.json`); `pack-cli-design@5.0.2` (`docs/design/cli-vocabulary.jsonl` replacing `docs/design/cli-vocabulary.tsv`).
- Tests & CI: `crates/lute-cli/tests/cli_grammar.rs`, `.github/workflows/test.yml`.

Approved: journey 2026-12-31T21:38:00Z (approval) — "clean plan review: round 1 approve, no open blocker (review 01MB70JD45AN9WWFFKP7EKGQG5)" (delegated to orchestrator lute-owner-MAS under policy sha256:10a9c40f88ff936aef686d68ef08ba7f36fb8d5cab75f5353f650cfa0e22b49c after review 01MB70JD45AN9WWFFKP7EKGQG5) (code tree 61abdb26a8c51f13fd0517e3868241c0240e71c8) (brief sha256:c08c4483ca29211079bf82094a8f7dd4c4a977cf53c39253724bf9c9844added)
