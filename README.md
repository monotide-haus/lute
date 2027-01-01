# Lute

Lute is a scenario-authoring language and toolchain for branching game narrative, including
visual-novel episodes, quests, and the conditions and rewards that tie them together. Authored
`.lute` documents compile to flat engine command records plus CEL condition strings. The language
is **total**, not Turing-complete, so authored scripts remain statically checkable and reduce to
replayable data.

If you are new to Lute and want to write a scene right away, skip the spec stack and start with
[**Write your first Lute scene**](docs/getting-started-first-scene.md). That linear tutorial builds
one small scene from an empty file while running `lute` at every step.

## Install

The toolchain ships on npm as [`@lute-lang/lute`](https://www.npmjs.com/package/@lute-lang/lute):

```sh
bun add -g @lute-lang/lute     # or: npm i -g @lute-lang/lute
lute check scene.lute
bunx @lute-lang/lute check scene.lute   # no install
```

Building from source instead: `cargo install --path crates/lute-cli --path crates/lute-lsp`.

The website (landing, guides, language reference, CLI, and Player docs in en and
한국어) lives in [`packages/website`](packages/website) (Astro Starlight, deployed via Vercel).
The published player libraries are [`@lute-lang/player`](packages/player) and
[`@lute-lang/player-web`](packages/player-web).

## The CLI surface

```sh
lute init my-project           # scaffold project + starter scene + mock (--template beats: occasions, beats, plays, tests)
lute new quest the-hunt        # scaffold one document (scene | quest | lore | schema; scene --occasion <occasion> writes a beat)
lute check scene.lute          # static validation of one document
lute check --project .           # every document + project-wide passes (quest ids, connectivity, fact guards)
lute lint .                    # advisory L-* findings governed by lute.lint.yaml
lute trace scene.lute --mock m.yaml   # preview SOURCE behaviour, every decision explained
lute compile scene.lute -o out.json   # JSON artifact (`compile --project <dir> -o <dir>` for a whole project + index)
lute run out.json --mock m.yaml       # reference runtime over the ARTIFACT an engine consumes
lute lore --project my-project           # world-narrative map: lore entries by target/series, facts revealed
lute play --project my-project --script p.play.yaml   # raise occasions + engine writes, see every beat's verdict + the winner
lute test my-project/tests --project my-project   # execute declared scenario and play expectations
lute beats --project my-project          # beat eligibility, ordering, and coverage report
lute tag .                     # stamp stable content-line codes for localization and voice assets
lute impact --project . --node fact:felled(regent)   # reverse dependency closure (0.36.6)
lute constraints --project .                  # manifest invariants (0.36.6)
lute calendar --project my-project --axis run.day=1..7 --axis run.slot=morning,night   # who answers in every cell
lute loc export --project . --format csv # localization round trip (+ import, word-count report)
lute scenario graph --project .          # read-only graph / reachability / envelope reporting (+ `knowledge`: fact producers)
lute explain E-BAD-ENUM        # explain a diagnostic code (supports `--json`)
lute schema                    # ATIP 2.0 CLI L1 command & schema catalog (`--json`)
lute context scene.lute        # project-resolved authoring surface
lute fmt .                     # canonical, lossless source formatting (0.36.6)
lute diff before after         # semantic revision diff (0.36.6)
lute patch patch.json --project .        # atomic revision-checked edit (0.36.6)
lute doctor                    # diagnose local toolchain + project setup
lute version                   # the three independent version axes
```

### JSON for agents and scripts

Add `--json` to any command and it prints one line of JSON on stdout and nothing on stderr. The CLI
conforms to **ATIP 2.0 CLI L1**, level L1 of the public
[`atip/2`](https://github.com/journeyWorker/atip) contract, so a caller reads every command the same
way:

```sh
lute check --project . --json | jq '.data.files'
lute check --input '{"project": "."}' --json
```

- `ok` is `true` exactly when the exit status is `0`. The result is in `data`; `meta.operation` and
  `meta.schemaVersion` name the command and the version of the shape.
- Exit status `1` means the command ran and the answer is negative or incomplete: `error.code` says
  which (`CHECK_FAILED`, `TRACE_INCOMPLETE`), and the report, if there is one, is still in `data`.
- Exit status `2` means the call was refused and nothing changed on disk: correct what `error`
  names.
- Every operation accepts `--input <JSON|FILE|->` (inline JSON object, UTF-8 file path, or `-` for
  stdin) and merges it with disjoint CLI flags; conflicting fields refuse with `INPUT_CONFLICT`.

`lute schema --json` serves the ATIP 2.0 CLI L1 catalog (operations, collections, input/output JSON
Schemas, effect/idempotency metadata, and error/warning registries). The streams
`lute compile --stream` and `lute play --events` are outside the claim: they keep line protocols of
their own and are refused together with `--json`. The full contract is
[`0.54.0.md`](docs/proposals/scenario-dsl/0.54.0.md).

## Documents by role

Each document owns one role. Browse the full specification and overview mapping in [`docs/documents-by-role/documents-by-role.gen.md`](docs/documents-by-role/documents-by-role.gen.md) (source: [`documents-by-role.json`](docs/documents-by-role/documents-by-role.json)):

- [Writing `.lute` scenarios](docs/documents-by-role/documents-by-role.gen.md#role-writing-scenarios)
- [Writing scenarios, fast (cheatsheet)](docs/documents-by-role/documents-by-role.gen.md#role-writing-scenarios-fast)
- [Authoring quests](docs/documents-by-role/documents-by-role.gen.md#role-authoring-quests)
- [Authoring lore](docs/documents-by-role/documents-by-role.gen.md#role-authoring-lore)
- [Writing a plugin](docs/documents-by-role/documents-by-role.gen.md#role-writing-plugin)
- [Building an engine (execution IR)](docs/documents-by-role/documents-by-role.gen.md#role-building-engine)
- [Building the compiler, checker, and LSP](docs/documents-by-role/documents-by-role.gen.md#role-building-compiler)
- [Reasoning about run, user, and app state](docs/documents-by-role/documents-by-role.gen.md#role-state-model)
- [Authoring characters](docs/documents-by-role/documents-by-role.gen.md#role-authoring-characters)
- [Choosing story beats and running `lute play`](docs/documents-by-role/documents-by-role.gen.md#role-story-beats-play)
- [Configuring lints](docs/documents-by-role/documents-by-role.gen.md#role-configuring-lints)

Worked examples:

- [`docs/examples/games/`](docs/examples/games): fourteen complete games (a detective mystery,
  a roguelike, an otome dating sim, a creature collector, a live-service gacha, and more). Each
  directory has a README explaining what it shows of the language and how to run it, and CI checks
  every game with `lute check --deny-warnings --project <dir>`.
- [`docs/examples/haven/`](docs/examples/haven): a complete small project with scenes, quests, lore
  entries, a shared world schema, and a component.
- [`docs/examples/marina-s01ep02.lute`](docs/examples/marina-s01ep02.lute): a linear episode
  faithful to a real catalog episode; comments, `::camera`, a multi-track `<timeline>`, and a
  `<branch>`/`<match>`/state callback.
- [`docs/examples/quest-grove.lute`](docs/examples/quest-grove.lute): a quest with objectives,
  lifecycle handlers, and declarative rewards on both completion and failure.
- [`docs/examples/arcia-project/date-minigame.lute`](docs/examples/arcia-project/date-minigame.lute):
  a plugin-system demo with a `profile`, scene-local plugin options, a `::minigame` bridge, and a
  `<match>` on its declared result slot.

**Normative specs** (the strict contract) live under [`docs/proposals/`](docs/proposals) and
[`docs/runtime/`](docs/runtime); the **architecture & rationale** docs
([`docs/architecture.md`](docs/architecture.md), [`docs/plugin-system.md`](docs/plugin-system.md),
and the state-model rationale) are the human-facing companions that explain how it is built and why.

## Core ideas

- **Fixed grammar, typed capabilities.** Plugins add directive vocabulary, state shapes, providers,
  bridge signatures, reward kinds, and diagnostics, never arbitrary grammar (see
  [`docs/plugin-system.md`](docs/plugin-system.md)).
- **Conditions and rewards are declarations, not code.** A quest's `start`/`fail`, an objective's
  `done`, and a `<reward/>` are checked data: reachability, satisfiability, and vocabulary are
  verified at build time, and the compiled artifact carries them for journals and balancing.
- **Profiles select capability sets.** A root-level `profile` selects the active environment for a
  document; the reserved `global` profile is inherited by every other profile.
- **Plugins are configured by id.** `plugins.<pluginId>` activates a plugin and carries its typed
  options. There is no `plugins.use` list.
- **Bridge calls are typed directives.** Runtime systems such as minigames or app surfaces are
  invoked through declared bridge capabilities that write declared state. Story logic observes
  state, not arbitrary tool-call output.
- **Comments use `/* ... */`** in the body (frontmatter uses YAML `#`). Body comments may be
  standalone, inline, trailing, or multi-line; they are stripped before classification and ignored
  inside quoted strings.

## Syntax sketch

A scene showing identity, staging, dialogue, and a guarded branch (the `::minigame` bridge and its
`profile` come from the [`arcia-project`](docs/examples/arcia-project) plugin project rather than
from the core language):

```lute
---
kind: scene
id: marina.s01ep05
luteVersion: "0.55.0"
profile: date-minigame
extra:
  arc: main
---

## The service {#service}
::minigame{kind="rhythm" id="marina_service_01" resultKey="service01" sync="true"}

<match subject="scene.minigame.service01.rank">
  <when is="gold">
    @marina{code="0030" emotion="delighted" variant="1"}: Wonderful! A perfect service!
  </when>
  <otherwise>
    @marina{code="0050" emotion="shy" variant="0"}: Shall we try once more? The rhythm takes practice.
  </otherwise>
</match>
```

A quest declaring conditions and rewards as data (`inParty` and `ownsItem` are project-declared
relations; `findHalsin` is a sibling quest in the same project):

```lute
<quest id="hunt" title="The Hunt" start="holds('inParty', ['shadowheart'])" fail="run.dawnBroke">
  <reward id="huntXp" kind="XP" amount="300"/>
  <reward kind="SHARD" amount="1..5" when="run.bonusMet"/>
  <reward kind="SHARD" amount="2" outcome="failed"/>
  <objective id="track" done="count('ownsItem', ['tracks']) >= 3">
    <reward kind="GOLD" amount="10"/>
  </objective>
  <objective id="freeHalsin" quest="findHalsin"/>
  <on event="questComplete">
    @narrator: The First Druid drew a slow breath. "You have my thanks."
  </on>
</quest>
```

## Play a story

A scene or lore entry becomes a **beat** by naming the **occasion** it answers (an engine moment
such as a hub visit or talking to an NPC), along with a `when` condition, a `priority`, and a
repetition policy (`once: run`, `user`, or `false`). `lute play` walks a scripted sequence of
raised occasions through the whole project:

```yaml
# plays/tenth-run.play.yaml
state: { user.runs: 10 }
steps:
  - occasion: townVisit
    expect: { winner: town.welcome }
  - occasion: talk
    target: npc.achilles
  - engine:                # what the engine owns: state, facts, reserved relations
      state: { run.outcome: fell, user.runs: { add: 1 } }
  - newRun: true
  - occasion: inbox
    pick: megNote          # a `select: all` occasion: the beat the player takes
choose:
  gift: accept
expect:
  quests: { tenthRun: complete }
```

```sh
lute play --project my-project --script plays/tenth-run.play.yaml
lute play --project my-project --script plays/tenth-run.play.yaml --json
lute test --project my-project       # runs every play that carries an expect:, beside *.test.yaml
```

For each step, `lute play` lists every candidate beat with its verdict (`once`, `after:`, `when`).
It selects the winner by highest priority and then project order, presents that beat through the
same reference runner as `lute run`, and advances every quest lifecycle so later `when` conditions
over `quest.*` and `after: completed(...)` see real progress.

An `engine:` step writes engine-owned state directly so the harness needs no fake-engine content.
A script can start from a save (`visited:`, `presented:`, `quests:`, `entriesRead:`), and
`expect:` turns a play into a test. Each `newRun` resets `run.*` state, `once: run` spending, and
`<quest tier="run">` quests while preserving the previous run's final values in `prev.run.*`.

To inspect the full schedule at once, run `lute beats` for each occasion's ladder or
`lute calendar` for the winner in every cell of a state grid (such as a day by slot week). See
[Playing a story](https://lute-lang.vercel.app/tooling/play/) for the script format, exit codes,
and transcript shapes, and [`docs/runtime/beats-and-occasions.md`](docs/runtime/beats-and-occasions.md)
for the engine contract. Run `lute init --template beats` to scaffold a project where these flows
pass out of the box.

## Editor support

The `lute-lsp` stdio language server provides diagnostics, hover, completion, go-to-definition,
references, folding, symbols, and highlighting for `.lute` files, paired with a thin client per
editor. Installing `@lute-lang/lute` installs `lute-lsp` alongside `lute`. Clients for
**VS Code**, **Neovim**, and the **Oh My Pi** harness live under [`editors/`](editors) (see
[`editors/README.md`](editors/README.md)).

- **VS Code:** [`editors/vscode/`](editors/vscode) (extension and TextMate grammar).
- **Neovim:** [`editors/nvim/`](editors/nvim) (filetype, LSP autostart, and tree-sitter).
- **Oh My Pi:** [`.omp/lsp.json`](.omp/lsp.json) auto-detects `lute-lsp` for `.lute`.

## CI gates

Pull requests that touch the Rust workspace run a public-API gate alongside the
other test jobs. It builds rustdoc with `--no-deps` for every workspace library
crate at the merge base and at the pull-request revision, then compares each
crate's `all.html` item list. Removed public items fail the gate unless the
pull request has the `api-change` label. The job reads the label when it runs,
so after adding the label, re-run the `public Rust API` job.

The gate compares item paths only. It does not see changed signatures, struct
fields that become private, or changed enum variants. A green run means no
public item disappeared, not that the API is unchanged.

To run the same check locally (the default base is the merge base with
`origin/main`):

```sh
python3 scripts/check-public-api.py
```

Pass `--base <git-ref>` to compare against a specific release, or
`--allow-removals` when reviewing an intentional breaking API change.

## Status

Lute's status splits along three independent axes, held aligned at one visible number per
release (see [`docs/versioning.md`](docs/versioning.md) for the full policy and per-release
history):

- **Language: implemented at 0.55.0.** The normative surface is the versioned spec stack: the [`0.1.0`](docs/proposals/scenario-dsl/0.1.0.md) base plus every delta through [`0.55.0`](docs/proposals/scenario-dsl/0.55.0.md). Release `0.37.0` cleaned up the surface syntax with `##` sections with optional `{#id}` identity, renamed directives (`::actor`, `::cg`, `::sequence`, `::jump`, `::label`), domain-valued camera vocabulary (`framing`, `move`, `transition`), inline text modifiers, `{mono}` judged against the scene's POV, `<reward id=…>` ids, and lowerCamelCase authoring keys. Run `lute fix` to migrate lossless `0.36` forms; components and templates remain compile-time expansion with no separate engine id.
- **IR: 0.55.0.** Every command carries `kind`, `family`, and `position` (formerly `addr`), with timing nested under `timing`; the envelope carries `capabilitySnapshot` and a `sections` table, alongside the compiler-derived, sorted `requiredSemantics`. Engines gate the exact major.minor line, compare `requiredSemantics` with the immutable `lute.engine.yaml` matrix, and refuse removed 0.36 fields (`E-IR-REMOVED-FIELD`). Artifacts are otherwise unchanged from 0.37.0.
- **Implementation: shipped.** The checker, compiler, provider/plugin resolver, reference runtime, LSP, and CLI are implemented, tested Rust crates under [`crates/`](crates), with editor clients under [`editors/`](editors) and npm distribution under [`packages/`](packages). Run `lute version` to print all three axes.

The toolchain is MIT-licensed ([`LICENSE`](LICENSE)); releases are tracked in
[`CHANGELOG.md`](CHANGELOG.md).
