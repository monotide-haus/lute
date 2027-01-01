---
status: Implemented
---

# CLI grammar: commands, arguments, options and value names

The rules every `lute` command follows for its name, operands, options and value placeholders.
A test over `lute schema` enforces the mechanical parts (§6), so a new command cannot drift.

Sources: POSIX Utility Conventions (XBD 12), GNU Coding Standards §4.8 and its long-option
table, clig.dev "Arguments and flags" / "Subcommands", .NET System.CommandLine design guidance,
Heroku CLI style guide, and peer toolchains (cargo, uv, ruff, tsc, dotnet, kubectl, gh). Owner
decisions (2026-10-19): the project is always `--project`; Lute does not align with canon's
flag names; removed spellings follow D6 (no aliases).

## 1. One name per concept, one concept per name

The same concept is spelled the same way in every command, and a name never means two things.
A reader who has seen an option once can predict it everywhere.

| Concept | Spelling | Value |
|---|---|---|
| The project | `--project <DIR>` | see §2 |
| A project graph node | `--node <NODE>` | `kind:key` as `lute context` prints it |
| An occasion to raise | `--occasion <OCCASION>[@<TARGET>]` | `@` always means "for this target", nowhere else |
| An occasion target used as a filter | `--target <TARGET>` | a targeted occasion's `<prefix>.<member>` |
| A single play / calendar script | `--script <FILE>` | single value (`play`, `calendar`) |
| Play / test scripts to witness | `--scripts <FILE>` (repeatable) / `--all-scripts` | file or directory (`constraints`, `context`) |
| Filter calendar cells | `--filter <EXPR>` | CEL condition (`calendar`) |
| Structured operation input | `--input <JSON\|FILE\|->` | inline JSON object, UTF-8 file, or `-` stdin; merges with disjoint flags |
| The primary output file or directory | `-o, --output <PATH>` | a file when the command writes one artifact, a directory when it writes many (as dotnet's `--output`) |
| A secondary output file | `--<noun>-output <FILE>` | e.g. `--conditions-output` |
| Machine-readable output | `--json` | one `atip/2` answer; always explicit — see §1.1 |
| Another output or file format | `--format <FORMAT>` | never `json` (that is `--json`) |
| Verify a rewrite without writing | `--check` | for commands that rewrite source into a canonical form: exit 1 when a change is needed |
| Run without writing | `--dry-run` | for commands that apply a change: report what would change |
| Apply a dangerous change | `--apply` | see §1.2; no short alias (`--commit` is reserved for L2 `planDigest`) |
| Skip a confirmation prompt | `--yes` | see §1.2 |
| Proceed although the tool would refuse | `--force` | see §1.2; never "don't ask" |
| Plugin provider snapshots | `--providers <DIR>` | |
| Engine capability manifest | `--engine <FILE>` | |
| Mock bridge answers | `--mock <FILE>` | |
| Fail on a diagnostic code / on warnings | `--deny <CODE>` (repeatable) / `--deny-warnings` | |
| Permission profile | `--permission-profile <NAME>` | |
| Explain a diagnostic code | `lute explain <CODE>` | subcommand; also supports `--json` |

Use a standard name where one exists (`--all`, `--apply`, `--dry-run`, `--filter`, `--force`,
`--input`, `--json`, `--output`, `--quiet`, `--yes`, `--help`, `--version`).

### 1.1 Output format is explicit

Owner decision (2026-10-19): human-readable text is the default everywhere, and JSON is
produced only when the command line says `--json`. `lute schema` follows the same rule since
0.54.0. Output never switches on whether stdout is
a terminal, and no environment variable changes the default — the same command line gives the
same output in a terminal, a pipe, CI and an agent harness. Text output stays line-oriented so
`grep` / `head` / `wc` pipes work; a program that reads structure asks for `--json`.

With `--json` before any `--`, a command prints one compact line on stdout,
`{ok, data | error, meta}`, and nothing on stderr, conforming to **ATIP 2.0 CLI L1**. Exit status
`0` is a success, `1` a command that ran and answered negatively or incompletely, `2` a refused
call; there is no other ([0.54.0 §2](../proposals/scenario-dsl/0.54.0.md#2-the-answer)). Every
operation accepts `--input <JSON|FILE|->` (inline JSON object, UTF-8 file, or `-` stdin) and merges
it with disjoint CLI flags before dispatch (`INPUT_CONFLICT` on overlap). `lute schema` serves the
L1 catalog (operations, collections, derived input/output JSON Schemas, effect/idempotency metadata,
and error/warning registries). `--help --json` and `--version --json` return ATIP refusals at exit
`2`. An option that selects a stream (`compile --stream`, `play --events`) does not combine with
`--json`.

### 1.2 Execution, confirmation and danger

- Ordinary commands execute by default; `--dry-run` previews where it helps.
- A **dangerous** command — one that destroys or rewrites data others depend on, or is hard to
  undo — previews by default (prints what it would change, exit 0, writes nothing) and acts
  only with `--apply`. Today: renumbering published line codes (`tag --renumber --apply`).
- `--yes` answers a confirmation prompt; `--force` overrides a refusal (overwrite, ignore a
  lock). The two are never merged, and `--force` never means "skip the question".
- No command prompts when stdin or stdout is not a terminal; a prompted value always has a flag.

### 1.3 One command per action

- A command is named for its action with one lowercase word where possible (toolchain verbs:
  `init`, `new`, `check`, `compile`, `explain`, `fmt`, `lint`, `test`, `run`, `fix`, `schema`);
  read-only views may be nouns (`beats`, `refs`, `lore`, `calendar`). A group command (collection)
  only groups verb subcommands (`loc export`, `scenario graph`, `scenario reach`,
  `scenario envelope`, `scenario knowledge`) and never acts as a dual-role bare command.
- Scope and mode are options, never a second command: one action has one command name.
  Owner decision (2026-10-19): `check` and `check-project` become one `check`; `compile` and
  `compile-stream` become one `compile` (the 0.48 mapping has the details).
- Operand absent = the whole project: a command that acts on documents takes the documents to
  act on as operands, and with none it acts on every document of the project (`cargo check`,
  `tsc -p`). There is no separate `--all` spelling.

## 2. The project

- Every command that works on a project takes it as `--project <DIR>`, and only that way. No
  command takes the project as a positional operand or under another name (`--dir`).
- Default when `--project` is absent: the nearest ancestor directory containing
  `lute.project.yaml`, starting at the command's file operand's directory when the command has
  one (`check`, `compile`, `context`, `trace`), else at the current directory. When none is
  found, commands that need a project refuse the call and name `--project`; commands that
  can run on a lone document keep running without one (their behaviour before 0.48).
- `lute init [<DIR>]` is the exception that proves the rule: its operand is the directory to
  **create**, not an existing project.

## 3. Operands

- An operand is the thing the command acts on, and a command has at most one operand **kind**:
  files or paths (`check <FILE>`, `fmt [<PATH>]…`, `fix [<PATH>]…`), an expression (`expr <EXPR>`),
  a patch request (`patch <FILE>`), a directory to create (`init`).
- Two operands of the same kind in a fixed order are allowed where the order is the meaning
  (`diff <BEFORE> <AFTER>`, as `cp`).
- Everything else is an option: never two operands of different kinds (`impact DIR TARGET` →
  `impact --node <NODE>`).
- A kind that changes the command's own options is a subcommand, not an operand
  (`new <KIND> <NAME>` → `new scene <NAME>`, `new quest <NAME>`, …).
- Path operands that walk a tree default to `.` when omitted.

## 4. Option names

- Lowercase kebab-case; as short as stays clear.
- A **valued** option names its value with a noun (`--choice`, `--relation`, `--script`). A
  **flag** names a mode (`--all`, `--force`, `--check`, `--expand`, `--no-derive`). Verbs as
  valued option names are not used (`--choose`, `--accept`, `--run <FILE>`, `--dump-conditions`).
- A repeatable option normally has a singular name and is repeated (`--occasion a --occasion b`);
  when a separate single-value option already holds the singular name (`--script <FILE>` in `play`
  and `calendar`), the repeatable witness form takes the plural (`--scripts <FILE>` in `constraints`
  and `context`) so one option name never has two arities. Otherwise a plural name means one value
  that is itself a collection (`--providers <DIR>`).
- Negations of a default-on behaviour are `--no-<flag>`.
- Short aliases only for `-h`, `-V` and `-o`.

## 5. Value placeholders

One vocabulary, uppercase in angle brackets in help: `<DIR>`, `<FILE>`, `<PATH>`, `<NODE>`,
`<OCCASION>`, `<TARGET>`, `<CODE>`, `<NAME>`, `<EXPR>`, `<FORMAT>`, `<LOCALE>`, `<N>`, `<ATOM>`,
`<ID>`, `<STEP>`, `<KIND>`, `<RELATION>`, `<QUEST>`, `<COMMAND>`, `<BEFORE>`, `<AFTER>`, `<AXES>`,
`<JSON|FILE|->`, plus the composite forms `<PATH>=<LITERAL>`, `<BRANCH>=<CHOICE>`,
`<FILE>:<LINE>:<COLUMN>`, `<AXIS>=<VALUES>`, `<DIRECTIVE>.<ATTR>` and `<OCCASION>=<AXES>`.
A new placeholder is added here first. clap's derived defaults (`MAX_ITEMS`, `NODE_ID`) are never
shown.

## 6. Shared option groups and enforcement

- Options for one concept are declared once (a `clap` `Args` struct flattened into each command),
  so their spelling, value name and help text cannot diverge.
- The project options are three single-option structs — `--project`, `--providers`,
  `--permission-profile` — each flattened only into the commands where the option can change the
  result (a test shows the effect; a command where none can be shown does not take the option).
  `--project` is on every command that works on a project. The diagnostic gate group (`--deny`,
  `--deny-warnings`) is on every command that reports diagnostics and exits on them. `--json` is
  on every command.
- Two checked-in files are the single source for the mechanical rules:
  [`../cli-vocabulary/cli-vocabulary.jsonl`](../cli-vocabulary/cli-vocabulary.jsonl) lists every option (JSONL records with option name,
  value name or flag kind, and concept) and [`cli-commands.tsv`](cli-commands.tsv) lists, per
  command, whether it takes `--project`, `--providers`, `--permission-profile`, `--json` and the
  gate group.
- A test (`crates/lute-cli/tests/cli_grammar.rs`) walks `lute schema` and fails when: an option
  name is not kebab-case; one option name has two value names or two arities (takes a value, value
  optional, single vs repeatable) across commands; an option is missing from the vocabulary, or a
  vocabulary entry is unused; a placeholder is outside §5; a valued option's name is a denylisted
  verb (`choose`, `accept`, `run`, `explain`, `dump-*`, `out`); a command's options differ
  from its row in the commands file, or a command or row is missing; a short alias other than
  `-o` exists.

## 7. Removed spellings

Pre-1.0 clean cutover (ADR D6): no aliases. A removed spelling is refused with a message and a
hint that name the replacement, kept for one minor release, then refused as any unknown spelling
is. With `--json` a removed command is `OPERATION_NOT_FOUND`, and a removed option is
`INPUT_INVALID` with reason `UNKNOWN_ARGUMENT`.
