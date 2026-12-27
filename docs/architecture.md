See the [Surface stability](architecture-tables/architecture-tables.gen.md#surface-execution-ir-schema-irversion) table in [`architecture-tables.gen.md`](architecture-tables/architecture-tables.gen.md) (source: [`architecture-tables.json`](architecture-tables/architecture-tables.json)).

# Lute: Architecture (compiler · AST · validation · LSP)

Status: the language and tooling are **shipped and implemented in Rust**; crates
[`lute-syntax`, `lute-manifest`, `lute-check`, `lute-compile`, `lute-cli`, `lute-lsp`](../crates)
plus editor clients under [`editors/`](../editors). The **early sections below** ("Why" through
the design-session walkthrough) are a **historical, pre-implementation design draft** written
against an older Upstream TypeScript parser (`packages/lute-core/…`, no longer part of this repo),
retained for design rationale. The **shipped implementation** is documented in the versioned
implementation sections near the end of this file and by the normative spec stack; the runtime
target is the flat command-record format the engine consumes.

> This document is the **implementation architecture + design rationale**. The **language** is
> specified normatively as a versioned proposal stack — base grammar
> [`proposals/scenario-dsl/0.1.0.md`](proposals/scenario-dsl/0.1.0.md) plus the per-version
> deltas through released language tip
> [`proposals/scenario-dsl/0.30.0.md`](proposals/scenario-dsl/0.30.0.md). The
> checked-continuation tooling contract ships in the `0.17.0` alignment delta.
> Documents come in three kinds, selected by the `kind:` frontmatter key: `scene`
> (played episodes, the subject of most of this file), `quest` (goal machines, dsl
> 0.2.0 §6), and — since 0.19.0 — `lore`, whose top-level `<entry>` declarations are
> content the engine looks up rather than plays (engine contract:
> [`runtime/lore-entries.md`](runtime/lore-entries.md)). A quest or lore document may
> name itself with a document `id:`, the bundle key it is indexed under. Since 0.21.0 a
> scene (frontmatter `on:`) or a lore entry (`on=`) may be a **beat** answering an engine
> **occasion**; the engine picks the winner among eligible beats (engine contract:
> [`runtime/beats-and-occasions.md`](runtime/beats-and-occasions.md)). Since 0.22.0 the
> reference player (`lute play`) stands in for the engine: `engine:` steps write the state
> and facts the engine owns, a script starts from a save and asserts with `expect:`, and
> `lute test` runs those plays; runs have a lifecycle (`<quest tier="run">`, entry
> `once`, `entry.<id>.everRead`). Since 0.23.0 a lore document may also bundle scene-like
> `<beat>` blocks (canonical id `<document id>.<beat id>`), and `lute beats`, `lute calendar`
> and `lute scenario knowledge` give authors overviews of which beat answers when. Since
> 0.24.0 a schema may declare a `clock:` that `once: day` / `once: slot` and `lute play`'s
> `advance:` steps read, quests take `activate="accept"` / `complete="any"` / `until=`, a
> cast entry may declare `present:`, and an `effects: true` component may write state. Since
> 0.25.0 a relation may declare `excludes:` (checked statically and halting `lute play` /
> `lute trace` on a violation), beats may `share` one spend, a bundle `<beat after=…>` and a
> quest's subquests and `start` reads are scenario-graph edges, and a quest may be
> `accept="external"`. Since 0.26.0 a project scales to many authors: state declared in
> several documents must agree, a schema may `add:` members to a kind another declares,
> directives take `when=`, components gain `@@who:` and param `default:`s, a beat may target
> a whole kind (`target="kind:<kind>"`), and a rule body may count a lower stratum. Since
> 0.27.0 every tool runs a document on one runtime (`lute play`, `run`, `trace` and `test`
> execute the compiled IR on `lute_trace::exec::Machine`), `occasion.target` is a ground term
> and `for="kind:<kind>"` presents a beat per member, the engine seam declares `raisedWhen:`
> gates, a `terminal:` state, a finite clock and directive `asserts` / `retracts`, cadence
> gains `once: week`, `seasons:`, quest `rearm=` and `spentBy:`, a component may be a beat
> template, and the manifest chains scenes into chapters (`chapters:`, one chain per occasion
> since 0.28.0). Since 0.28.0 every condition slot and YAML surface is checked the same way
> (typed comparisons, unknown keys and reserved names refused where they are written), each
> idea has one name (`follows=`, `outcome=`, `visibleWhen=`, `expect.options`, `expect.end`,
> a *mark* for a `::next` target — since 0.37.0 a `::label` for a `::jump`), `spentBy` latches, `occasion.target` can be written, and a
> hub may carry a `<return>` block. Since 0.29.0 every name an author writes follows one
> identifier rule (a letter, then letters, digits or `_`), `lute check --project` prints causes
> first, and a `terminal:` may say its ending persists across runs (`{ when, persists: true }`).
> Since 0.30.0 that rule is a name rule (letters, digits, `_` or `-`, not starting with `-`;
> only a name read bare as `@name` stays an identifier), and a condition reaches a name that
> is not an identifier with a quoted index, as in JavaScript (`quest["zero-coke-001"].state`).
> The **plugin / extensibility system** is specified in
> [`proposals/plugin-system/0.0.1.md`](proposals/plugin-system/0.0.1.md) and its deltas
> through the current owner-metadata contract
> [`0.0.7`](proposals/plugin-system/0.0.7.md); human overview:
> [`plugin-system.md`](plugin-system.md). Use the specs as the SoT and this doc
> for the AST/compiler/LSP architecture.
## Project loading (0.34.0)

All project commands load through one project model per nearest manifest root.
`check --project`, `context`, `scenario`, `beats`, `impact`, `calendar`, `play`,
and `test` build reports from that model; single-file analysis uses the same
input assembly. This note records the architectural ownership only; command
semantics remain in the normative 0.34 proposal and command references.

>
> **The `.lute` snippets in this file are illustrative prose, not gated fixtures.** No CI job
> checks them semantically: the `examples` job runs `lute check --project docs/examples` and the
> `website` job checks syntax highlighting, neither of which reads this document's code fences.
> They are kept consistent by review. Anything you intend to *run* belongs in
> [`examples/`](examples), which is gated.

## Why

Moving the player runtime to Flutter unlocks two things the current format can't express:
**camera direction** (ordered, timed transforms) and **conditional branching on remembered
state**. This draft adds exactly those, plus the static-validation machinery an LLM/human
co-authored format needs: *without renaming or replacing existing directives, and without
embedding a Turing-complete scripting language.*

Two load-bearing constraints from the session:

1. **Reuse the SoT, add on top.** The existing directives (`::bg`, `::music`, `::sfx`,
   `::actor`, …) and the compiled `arcia_script_commands` format are the source of truth. New
   capability is *layered on*, never an alias/rename. (Two false starts here came from
   designing in the abstract instead of reading the parser and the compiled output first.)
2. **Total, not Turing-complete.** Conditions are [CEL](https://cel.dev) (terminating,
   side-effect-free). Everything desugars to flat command records + CEL strings at compile
   time. **Litmus:** the first construct that *cannot* desugar to data is the signal to stop
   extending the bespoke DSL and embed a sandboxed interpreter (e.g. QuickJS) instead.

## System layers & boundaries (DSL · compiler · engine)

Three distinct systems, each with its own source of truth, tooling, and execution time. Do not
conflate them: most design mistakes come from reasoning about one in the terms of another.

| Layer | Who acts | Job | When | SoT / tooling |
|---|---|---|---|---|
| **DSL** (authoring surface) | human / AI *writes* | `:speaker`/`::actor`/`<branch>`/`<timeline>`/CEL: expressiveness, readability, static validatability | author time | `.lute` text · parser → AST · LSP · tree-sitter |
| **compiler** (`lute`) | the build *transforms* | AST → engine format: lowering, **auto-injection** (stage resolution), `@ref` expansion, asset binding, validation | **build time, once** | AST → `arcia_script_commands` · `generator` · `validator` |
| **engine** (Flutter runtime) | the player *runs* | walk flat records, render, timing (`wait`/`delay`), evaluate CEL against runtime state (player choices) | **play time** | `arcia_script_commands` + save-state |

The load-bearing boundary is strict: the engine never sees the DSL, only the compiled flat records.
"Everything desugars to flat records + CEL strings" *is* the compiler↔engine contract. CEL
straddles the boundary: `@ref` macros expand at **compile** time; the inlined CEL string is
evaluated at **runtime** by the engine.

### Auto-injection is a deterministic compile-time GC, not runtime GC

The compiler's implicit insertion (auto-show a speaker not on stage, reposition existing
actors, `posReset` a dirty pose, auto-hide on exit/scene-change) is **lifetime management of
stage entities**: GC-*like in spirit* (you don't write the cleanup; it's inferred from a
stage-state model), but mechanically a **deterministic, inspectable, build-time insertion pass**,
closer to RAII/lifetime-inference than a runtime collector. The stage is the heap; show = alloc,
hide = free, "hide whoever's no longer speaking" = collecting an unreachable entity. GC's failure
modes map to the checks this needs: *leak* (never auto-hidden) and *use-after-free* (auto-hidden
then spoken) are caught by determinism + provenance (`{by, explanation}`) + LSP-visible
resolved view + conflict warnings. See **Compiler: stateful resolution** below.

### Implementation language (open)

The compiler is build-time batch: **not** a latency bottleneck, so a Rust rewrite *for speed
alone* isn't justified and would add a second toolchain to a TS/Bun monorepo. Where Rust + a
CEL impl (`cel-rust`) genuinely pays is the **LSP + tree-sitter** layer (continuous, incremental,
already that ecosystem). The clean end-state, if the LSP becomes a real investment: **one Rust
core (parser + checker + CEL + lowering) shared by the CLI compiler and the LSP** (no TS/Rust
parser drift), with the **Dart engine keeping its own runtime CEL (`cel-dart`)**. CEL is what
makes this polyglot story tractable: it is spec'd with conformance tests, so `cel-rust`
(compile/LSP) and `cel-dart` (runtime) stay in sync (a payoff of choosing CEL over Lua / a
bespoke expression syntax). **Prerequisite either way: land the capability manifest first** so
the vocabulary is data both a Rust and a TS core can consume; making the implementation language
a later, swappable decision rather than a lock-in now.

## Layer model & bracket rule

Three authoring layers, distinguished by syntax so a reader can tell them apart at a glance:

| Layer | Syntax | Examples |
|---|---|---|
| **Content** | `:name{attrs}: text`: speaker selects dialogue / narration (`narrator`) / player (monologue = a `{mono}` delivery flag) | dialogue, narration |
| **Staging (leaf)** | `::name{attrs}` | `::bg`, `::music`, `::sfx`, `::actor`, `::camera`, `::cg`, `::set` |
| **Logic / timeline (nesting)** | `<tag>…</tag>` | `<branch>`, `<choice>`, `<match>`, `<when>`, `<otherwise>`, `<timeline>`, `<track>` |

**Bracket rule: the single organizing axis is _nesting vs leaf_, not logic-vs-staging:**

- Has children → JSX-style `<tag>…</tag>` (self-naming close, folding, nesting: the "what
  does this close?" pain only ever lived in nested constructs).
- Single-line leaf → directive `::name{attrs}` (JSX buys nothing for a childless node; `::`
  stays consistent with the existing `::bg`/`:speaker` family).
- Content text after `: ` is **opaque to end-of-line**: parens, `(?)`, `<`, anything is literal,
never parsed. Every content line is prefixed `:speaker{attrs}:` (no bare prose), so classification is trivial.

> **Worked example:** [`examples/marina-s01ep02.lute`](examples/marina-s01ep02.lute) — the real
> content-repo S01EP02 in this format, with `::camera`, the finger-beam `<timeline>` (four
> tracks on one clock), and a `<branch>`/`<match>`/state callback woven in (each marked NEW/demo).

## Existing directives: reuse verbatim (do NOT rename or reinvent)

Canonical attrs per `parser.ts`, as renamed by the 0.37.0 surface cleanup (before 0.37.0:
`::auto`, `::cut`, and `action=` on music/cut/video). New timing attrs (below) may be *added*;
existing attrs and names stay.

| Directive | Attrs |
|---|---|
| `::bg` | `location`, `time`, `assetId` |
| `::music` | `playback` (domain `musicPlayback`, e.g. `start\|change\|stop\|resume\|fadeOut`), `mood`, `volume` (domain `volume`, e.g. `silent\|quiet\|normal\|loud\|full`, absolute levels), `assetId` |
| `::sfx` | `sound` (description), `assetId` |
| `::actor` | `character`, `anchor` (domain `anchor`), `action` (domain `action`, e.g. `fadeInUp` / `fadeOutDown` / `pose*`), `emotion`, `costume`: **character entrance/exit/pose lives here** |
| `::vfx` | `type` (e.g. `blackOut`), `label`, `transition` |
| `::cg` | `assetId` (`CUT.*`), `display` = `show\|hide`, `layout?` (domain `cgLayout`) |
| `::video` | `assetId` (`VID.*`), `display` = `show\|hide`, `wait?` |
| `:name` | `code`, `emotion`, `variant`, `action`, `dialogMotion` |

> Mistakes this table corrects (recorded so they aren't repeated): there is no `::scene`
> (it's `::bg`); music is not `play`/`to` (it's `playback`/`mood`/`volume`-enum); sfx carries
> `sound`+`assetId` separately (not a single `asset`); character staging is `::actor`+action-id
> (not a `::sprite`/`::char` with `enter`/`pose`). A music fade-out is `playback="fadeOut"`,
> character exit is `::actor{action="fadeOutDown"}` — both already exist.

## New additions (this is the entire delta)

### 1. `::camera`: net new (no camera in current format)

`::camera{focus, framing, move, transition, duration, delay, wait}`: `focus` names a cast
member; `framing`, `move`, and `transition` are members of the project-declared `framing`,
`cameraMove`, and `transition` domains; at least one of the four is required (`E-CAMERA-EMPTY`).
A single `::camera` with multiple attrs = **one combined transform** applied together over
`duration` (covers "reframe while moving", the common case). A sequential move (reframe *then*
move) = two consecutive `::camera` directives.

### 2. Timing attrs + concurrency: reuse `wait`, **no `<parallel>`, no `detached`**

The engine already has a per-directive **`wait`** flag: `wait="true"` means **the script holds
until the effect completes** (blocking); absent / `wait="false"` means **non-blocking**; the
next directive/line proceeds immediately, i.e. runs concurrently. So concurrency is just
consecutive non-`wait` directives; no `<parallel>` wrapper, and **no invented `detached`** (it
was the inverse of the existing `wait`).

Verified against the SoT: `::video` defaults to `wait=true` and opts out with `wait="false"`
(`parser.ts:649`, "holds until the clip ends … non-blocking/background video"); in compiled
output only `background` (99) and `video` (6) carry `wait`; every other type is non-blocking.
**There is no global "blocking default" to set**: each directive carries its own `wait`
default. (An earlier draft asserted a global blocking-default + `detached` opt-out; both wrong.)

New timing attrs add only:
- `duration="0.6"`; transform length.
- `delay="0.3"`: offset from the directive's own slot start.
- `wait="true"`: opt into blocking when a beat needs it ("pan to her, *then* she speaks").

New `::camera` verbs each declare a `wait` default in their schema (a slow push-in may default
non-blocking so dialogue rides over it; a focus-then-speak beat sets `wait="true"`).

```
::sfx{sound="문이 노크 없이 벌컥" assetId="PLACEHOLDER_door_slam"}
::camera{move="shake" duration="0.2"}                          /* no wait → next runs concurrently */
::actor{character="elena" anchor="center" action="fadeInUp"}
@elena{code="0010" emotion="delighted" variant="1" action="sway"}: 매니저. 안녕…

::camera{focus="elena" framing=@tight duration="0.5" wait="true"}  /* holds → the line waits for the pan */
@elena{code="0020" emotion="neutral" action="lean"}: 그러니까, 매니저. 딱 한 뼘. 두 뼘.
```

Every `emotion=`/`action=`/`anchor=`/`move=` value above (and the `framing` member `@tight`
folds to) is a member of a **project-declared** vocabulary, not a built-in one: since dsl 0.9.0
the compiler declares the slot and ships no members, so this snippet checks only in a project
whose schema declares `emotion`, `action` (with its `exits:`), `anchor` (with its `default:`),
`framing`, and `cameraMove`. See
[`examples/base.schema.yaml`](examples/base.schema.yaml) for the declaration these values come
from, and [`proposals/scenario-dsl/0.9.0.md`](proposals/scenario-dsl/0.9.0.md) §3 for the rules.

### 3. `<timeline>`: multi-track choreography block (After-Effects model)

> Named `<timeline>` + `<track>` (Unity-Timeline model), not `<cutscene>`/`<lane>`: `cut` and
> `scene`/`sceneId` were already taken when this was decided (`::cut` — `::cg` since 0.37.0 —
> and `## Scene N.`), so `cutscene` is out. `timeline`
> is collision-free. `<track>` is effectively collision-free too: a `track=` attr existed only on
> the **legacy `::bgm` alias** (verified — used in just one un-migrated character's scenarios,
> *eris*; canonical `::music` never used `track=` across the whole catalog). `<track>` is a tag,
> `track=` a legacy attr — different positions; 0.37.0 removed `::music{track}` outright
> (`assetId` names the file), so the word is free for the tag.

A **bounded, non-interactive choreography unit** with its own local clock: distinct from the
dropped `<parallel>` (whose only job, concurrency, the engine's `wait` already does). The value
is **temporal scoping + unit blocking**: multiple **tracks** (camera, a character, music, vfx)
each hold time-positioned clips, all tracks play concurrently as the playhead advances, and the
whole block blocks following content until it completes.

```
<timeline duration="2.4">
  <track subject="camera">
    ::camera{focus="door" duration="1.2"}      /* at 0.0 */
    ::camera{framing="closeUp" duration="0.4"} /* omitted at → after prev clip → 1.2 */
  </track>
  <track subject="elena">
    ::actor{character="elena" action="walkIn" at="0.4"}
    ::actor{character="elena" action="poseTurn" at="1.6"}
  </track>
  <track channel="music"> ::music{playback="change" mood="tense" at="0.8"} </track>
  <track channel="vfx">   ::vfx{type="whiteOut" transition="flash" at="1.6"} </track>
</timeline>
```

Locked rules:

- **`<track>` is canonical** (a flat `at=`-only form may be added later as sugar that lowers to
  tracks). The track gives authors the AE mental model and the checker a real track boundary.
- **Time = absolute, with sequential-omission sugar.** `at="1.6"` is absolute timeline time;
  an omitted `at` starts after the previous clip in that track (first = `0.0`). `at` is **never**
  a relative nudge, that ambiguity is locked out.
- **One writer per track.** Each `subject`/`channel` key appears once; duplicate track keys are
  invalid. No two `subject="camera"` tracks (they'd silently fight): explicit `property=` tracks
  (`subject="camera" property="framing"`) are a later addition, gated on a write-set checker.
- **Staging-only, non-interactive.** Tracks hold `::` staging leaves (+ `::set` for state marks);
  **no `:speaker`/prose/`<choice>`/`<branch>`/`<match>` inside**: those would make it reader-paced,
  not clock-paced. No nested timelines initially.
- **Lowering** (no new runtime concept): resolve omitted `at` per track cursor → validate
  track-local overlap → validate cross-track write conflicts → emit the **same flat command
  records** sorted by `resolvedAt` → append a final barrier at `duration` (or `max resolvedEnd`).
  Still data, non-Turing, inspectable.
- **Two views.** The nested `<track>` source is the *authoring* view; the compiler/LSP renders a
  *resolved timeline table* as the debugging view:

  ```
  0.0  camera  focus door   dur 1.2
  0.4  elena   walkIn
  0.8  music   change tense
  1.2  camera  framing closeUp  dur 0.4
  1.6  elena   poseTurn  ·  vfx whiteOut
  2.4  barrier
  ```

  LSP folds per `<track>`, renders this table, and warns past `>8` tracks / `>12` clips per track /
  `>40` clips total.

### 4. Logic layer: replaces `::choice`/`:::route` with nesting JSX

```
<branch id="couch">                          # unique-in-episode; auto-records to scene.choices.couch
  <choice id="help" text="같이 옮긴다">        # id = recorded key; text = shown text
    @fixer{code="0020"}: ...알겠습니다.
    ::set{scene.affect.elena += 2}           # scene.* spans sections within THIS episode
  </choice>
  <choice id="ignore" text="모른 척한다" when="@warm">   # when = availability gate (CEL)
    @fixer{code="0030"}: 제 업무 범위를 다시 확인하고 오겠습니다.
    ::set{scene.affect.elena -= 1}
  </choice>
</branch>

<match subject="scene.affect.elena">         # state-driven branch (no player input); intra-episode
                                             # (to carry to the NEXT episode, write run.* — see 0.0.1.md §9.1)
  <when is="3.."> ... </when>                # literal pattern; 3.. = inclusive range (dsl 0.18.0)
  <when is="1 | 2"> ... </when>
  <when test="$ > 0.5"> ... </when>          # $ = the subject; pure CEL for what `is` can't say
  <when test="@chose('couch', 'ignore')"> ... </when>   # subject-independent guard
  <otherwise> ... </otherwise>
</match>
```

- `<match>` arms are **first-match-wins**; validator warns on provably-overlapping arms.
- **Exhaustiveness only for finite domains** (enum, bool, branch child-ids) and, since
  0.18.0: `number` subjects whose `is` ranges cover the whole real line; otherwise
  `<otherwise>` is mandatory. `unset` is a domain member.
- `::set{path <op> celExpr}`: one assignment per `::set`; ops `=` `+=` `-=` (`*=` for
  numbers); operator/type matrix (`bool` → `=` only). The compound-assignment **operator is a
  token, not a string value**, so the old `value="+2"` string-vs-increment ambiguity can't
  arise. Lint binds each `::set` against the *current* state schema, not just syntax.

### 5. Definitions & conditions

One typed `defs` table (predicates + constant staging values + parameterized macros are the
same thing: named, typed CEL). Referenced as `@name` / `@fn(args)`; **`@` is a compile-time
macro expansion to inline CEL.** validator validates each `@ref` against its use-context type
(bool-as-number / number-as-guard = compile error). Params are typed.

```yaml
defs:
  warm:    { type: bool,   cel: "scene.affect.elena >= 2" }
  tight:   { type: string, cel: "'closeUp'" }   # folds to a `framing` member
  chose:   { type: bool, params: { q: choiceRef, opt: choiceId }, cel: "scene.choices[q] == opt" }   # intra-episode; choices are episode-scoped (§11.1)
```

Dynamic staging args are bare `@symbol` references only (`::camera{framing=@tight}`), and the def
must fold to a constant (a state-reading def is `E-ATTR-DEF-DYNAMIC`): no inline
`{js}` expressions; all attribute values are strings (or a bare `@ref`), schema-coerced by
type. This keeps staging non-Turing-complete.

### 6. State

- **Explicit namespaces named by reset boundary (lifetime):** `scene.*` (episode end, one
  `.lute` doc; survives across its sections) · `run.*` (new run, cross-episode carry within one
  attempt) · `user.*` (profile wipe, survives runs) · `app.*` (uninstall, identity-independent,
  content-read-only). One axis;
  the engine owns each backend + fires each reset. The `run`/`user`/`app` schema is a single
  imported SoT (`uses`); declarations live in `---` frontmatter (not a `:::meta` fence: there
  is no `:::` in the grammar). Full normative model: `proposals/scenario-dsl/0.0.1.md` §9.
- **Definite-assignment analysis (path-sensitive):** every read resolves to a declared default /
  dominating write / guard / def param. Reading an undeclared path = compile error
  (`E-UNDECLARED`, never null/false). Non-`scene` paths are **maybe-unset at scene entry** unless
  schema-defaulted; a dominating `::set{p=…}` or guard (`has(p)` for identifier paths, or
  `'k' in a.b` for non-identifier keys) proves them after.
  Compound `::set` (`+=`/`-=`/`*=`) carries an implicit read. Diagnostics distinguish
  `E-UNDECLARED` from `E-MAYBE-UNSET`.

## Compile target

Everything desugars to the existing `arcia_script_commands` flat records + CEL strings.
Camera/timing directives additionally carry **resolved absolute `start`/`duration`/`writes`**
so authors can see what `delay` became (and so same-subject/same-property overlapping writes
can be flagged as errors via each directive's schema `writes[]`).

## Compiler: stateful resolution (auto-injection)

Lowering is **not** a pure 1:1 map. The compiler maintains scene state while walking the node
stream and **injects implicit commands** the author didn't write: today this is tangled mutable
flags in one big loop in `generator.ts` (two sets, `anchoredCharacters` + `dirtyCharacters`,
threaded through inline `if`s that emit `posReset`, reposition rows, and a look-ahead-emotion
sprite load). The clean structure:

1. **Explicit typed `StageState`** (`{ onStage: Map<char,{anchor,pose,emotion}>, dirty: Set, bg,
   music }`): one value passed through, not scattered loop-local sets.
2. **Lowering as a pure reducer**: `lower(state, node, lookahead) → { state', emit: Command[] }`.
   Deterministic; testable by feeding a node + state and asserting `emit` + `state'`.
3. **Two passes.** *Pass 1*: direct lowering: each directive → its explicit record(s), pure and
   manifest-driven (data). *Pass 2*: stage resolution: fold the stream through the `StageState`
   reducer + injection ruleset, emitting the implicit commands (code). This physically separates
   "what the author wrote" from "what the compiler added."
4. **Injection rules = named, ordered, pure ruleset** (not inline `if`s), each unit-testable:
   `auto-pose-reset` (dirty & !stateful & !exit → `posReset`), `auto-anchor-on-show` (show w/o
   anchor → compute anchors + reposition existing), `entry-emotion-lookahead` (show → next
   dialogue's emotion for the sprite), `stage-bookkeeping` (show/exit/anchor → update `onStage`).
5. **Provenance on every injected command**: `{ by: "auto-pose-reset",
   explanation: "…" }` (formalizing the `comment:` strings the current code already writes). Surfaced
   in the resolved view + LSP timeline → the injection is *visible*, not silent magic; conflicts
   (author-written vs would-be-injected) become warnings.
6. **Manifest-driven, code-executed**, which directives touch stage state is declared by the
   per-directive `reads`/`writes`/`semantics` flags (`::actor` → `writes.stagePose`,
   `mayExitCharacter`, `usesAnchor`; `:speaker` → `reads.onStage`). The resolver is *driven by* those
   flags but its algorithm stays code (a closed-registry named hook). This is the data-vs-code
   boundary made concrete: manifest says *which* participates, code says *how* it injects.

This is the "deterministic compile-time GC for stage entities" from the system-layers box: the
named rules are the collector, provenance is the visible free-list, and determinism + conflict
warnings catch the leak / use-after-free analogues.

## AST

The parser uses two tiers and produces a deliberately *generic* **ParseAst** (the LSP reads this:
stable across new directives); the compiler then lowers it to a **CheckedIr** with per-tag
typed commands. Keeping `Directive` generic in the ParseAst means adding a new staging verb is
schema work, not grammar/AST churn.

```
# ── ParseAst (LSP-facing; generic, stable) ──
Document
├─ Meta            { state: StateDecl[], defs: Def[] }
└─ Section[]       { heading, id?, span, body: Node[] }   # `## Heading {#id}`
   Node =
   │  Line         { speaker, attrs{code,emotion,variant,action,dialogMotion,as,…}, flags{mono,os,vo}, text, span }
   │                # speaker distinguishes dialogue / narration (narrator) / monologue (player + {mono})
   │  Directive    { tag, attrs: Attr[], span }          # leaf: bg/music/sfx/actor/vfx/cg/video/camera/sequence
   │  Set          { path, op, expr: CelSlot, span }     # distinct node — state mutation
   │  Branch       { id, choices: Choice[], span }
   │  Choice       { id, text, when?: CelSlot, body: Node[], span }
   │  Match         { subject: CelSlot, arms: Arm[], span }
   │  Timeline     { duration?: CelSlot|number, tracks: Track[], span }   # multi-track timeline
   Track   { key: {subject?|channel?|property?}, clips: Clip[], span }
   Clip   { node: Directive|Set, at?: number, duration?: number,
            resolvedAt, resolvedEnd, writeSet }
   Arm =
   │  When         { test: CelSlot, body: Node[], span } # `$` binds to Match.subject
   │  Otherwise    { body: Node[], span }
Attr     { key, value: string | CelSlot, span }
CelSlot  { kind: condition|attr-value|set-expr|match-subject,
           raw: string, ast?: CelAst, span, id: StableNodeId }   # @name / @fn(args) live in ast

# ── CheckedIr (compiler-facing; per-tag typed) ──
CameraCmd | ActorCmd | SfxCmd | BgCmd | MusicCmd | CgCmd | SetCmd | …
```

`CelSlot` is the single biggest LSP win: every CEL-bearing field is a ranged child node
(not an opaque string), so: `@ref`/`$`/`scene.*` resolve *inside* the original document ranges;
incremental reparse replaces only a damaged slot, not its parent; and invalid CEL stays
attached as `ast: undefined` + diagnostics instead of poisoning the surrounding DSL tree (error
recovery). The CEL parser owns expression syntax; the DSL parser owns structure; the slot is
the seam, preserving both `raw` source slice and `ast`.

Resolution inputs the AST is checked against: the **directive/attr schemas** (per-tag,
incl. enum domains, timing/`wait`/`writes`), the **state schema** (from `Meta.state`), the
**defs table** (from `Meta.defs`), and external **character + asset registries** (character
ids, `assetId`/`CUT.*`/`VID.*` catalogs, `sound` ↔ assetId).

## Validation core: one `check()`, three surfaces

The LSP is the real investment because validation has **two live consumers**: **AI agents** author
`.lute` and must verify the instant they write (no editor; they call validation headlessly in
their write→verify loop), and **human managers** edit `.lute` in an editor and need live squiggles +
fix-its + the resolved/injection views. Both must see the *same* result.

So the contract is a checker core, **not** the LSP protocol (LSP is transport/presentation, not the
validation contract):

```ts
check(input: CheckInput): CheckResult
// CheckInput  = { text, uri, workspaceSnapshot, manifestVersion, providerSnapshotIds, mode }
// CheckResult = {
//   ok,
//   diagnostics: [{ code, severity, message,
//                   span:{byteStart,byteEnd,line,column,utf16Range},
//                   layer: content|staging|logic|cel,
//                   fixits:[{title,kind,edit,confidence}], provenance? }],
//   resolved?: { commands, timeline, injections }   // resolved view + injected-command provenance
// }
```

The **core** owns parse, type/check, CEL-slot validation, lowering preview, injection provenance,
and fix-it generation. Three surfaces wrap the *same* `check()`:

| Surface | Consumer | Wraps `check()` how |
|---|---|---|
| **editor LSP** | human managers | converts `CheckResult` → LSP diagnostics/code-actions; owns only doc-sync, routing, presentation |
| **headless API** | AI agents | calls `check()` directly (CLI / JSON-RPC); returns the structured `CheckResult` (byte spans + stable codes + machine-applicable edits) for self-correction |
| **CI / batch** | gates | same `check()` over many files |

Agents and managers see the same diagnostics: the LSP builds an immutable `DocumentSnapshot` and
calls the same core; incremental parsing, when added, is an optimization *behind* the same
`check(snapshot)` contract; never a second code path. Enforce with a **golden test comparing
headless output vs LSP-published diagnostics byte-for-byte** (after normalization).

## LSP feature map

The AST + schemas + registries above are exactly what each surface renders from a `CheckResult`.
For **managers (non-programmers)** the highest-value features are plain-language squiggles,
quick-fixes, hover docs, and (more than clever completion) the **resolved timeline view** and the
**injection-provenance view** ("this command was auto-injected by rule X because Y"), with
diagnostics grouped by *narrative cause*, not compiler phase. Noise to avoid: deep AST views,
generic refactors, over-rich CEL autocomplete, type-theory wording.

| Capability | Source |
|---|---|
| **Diagnostics** | parse errors + validator lint: non-exhaustive `<match>`, overlapping arms, definite-assignment (`E-UNDECLARED`/`E-MAYBE-UNSET`), `::set` schema-binding + op/type matrix, unknown directive/attr, bad enum value, undeclared `@ref`/state-path/choice-id, type-mismatched `@ref` use, wait-omission suspicion (a timed `::camera`/`::actor` move immediately followed by dialogue with no `wait`; possible unintended race), unknown `assetId`/character |
| **Hover** | directive/attr docs from schema; `@ref` → its CEL definition + type; state path → declared type/default; emotion/action/anchor enum docs; `assetId` → catalog entry |
| **Completion** | directive names; attr keys per directive schema; attr enum values (music `playback`/`volume`, `anchor`, `emotion`, camera `framing`/`move`/`transition`); character ids (registry); `assetId`/`CUT.*`/`VID.*` (catalog); `@ref` names (defs); state paths; choice ids inside `<match subject=>` |
| **Go-to-definition** | `@ref` → defs entry; state path → state decl; `scene.choices.<id>` → `<branch id>`; `::jump{to}` target → its `::label{name}` |
| **Find-references** | `@ref` uses; state-path reads/writes; choice id |
| **Folding** | `<…>` blocks; sections; per `<track>`; + a rendered *resolved timeline table* view for `<timeline>` |
| **Semantic tokens** | 3 layers colored distinctly (content / staging / logic); CEL sub-tokens; `@ref`s; state paths |
| **Document symbols** | sections, branches, matches |

Architecture: two parsers, one grammar.

1. **tree-sitter grammar**: editor-side incremental parse for syntax highlight + folding +
   bracket matching (fast, runs on every keystroke). This is also what gives the JSX `<>`
   blocks free matched-tag/fold behavior, and answers the initial "is an LSP hard?" question.
   Most of the cost is here and tree-sitter amortizes it.
2. **the `check()` core**: reuses the canonical `lute-core` parser for the authoritative AST and
   the **existing validator validators** for diagnostics (the semantic checks above are mostly already
   implemented as `validator lint`/`validator validate` rules). The LSP server is a thin adapter exposing
   `check()` over `textDocument/publishDiagnostics`; the headless agent API and CI call the same
   `check()`. Completion/hover/definition draw on the directive schemas + defs + state schema +
   asset/character registries.

The expensive part (semantic validation) already exists as `validator`; every surface is an adapter
over one `check()` core, and tree-sitter handles the editor-surface intelligence. That split is
what makes this LSP cheap relative to a general-purpose one.

First build the daemon, not Rust: three surfaces strengthen the case for a clean core *API*,
not immediately for Rust. A warm **daemon / headless JSON service around the TS core** removes the
cold-start that would otherwise dominate the agent's write→check→rewrite loop, so the daemon, not
a rewrite, is the first move. Reach for a shared Rust core (`cel-rust`) only when measurements
justify it (agents spawning a checker per chunk needing sub-50ms cold-start, or visible CI
throughput limits): see **System layers → Implementation language**.

## Extensibility: see the plugin system spec

How capability is *extended* (the capability manifest, the data↔code boundary, plugin packaging,
profile-based activation, providers, typed directives/state/bridge, and lowering hooks) is
specified normatively in [`proposals/plugin-system/0.0.1.md`](proposals/plugin-system/0.0.1.md),
with the human-facing overview in [`plugin-system.md`](plugin-system.md). The compiler/AST/validation/LSP machinery
in this document consumes the resolved **capability snapshot** that spec produces; the named
lowering hooks a plugin may target live in *Compiler: stateful resolution* above.

## Checked streaming continuation compiler (0.17.0)

The continuation surface has two layers with different promises:

```text
append-only UTF-8 body chunks
        │
        ▼
lute-syntax continuation framer ──> complete top-level body units
        │
        ▼
lute-compile ContinuationCompiler ──> check + normalize + expand + lower
        │                               accumulated source per complete unit
        ▼
full ordinary Artifact snapshots ──> host-owned runtime cursor and state
```

[`lute-syntax/src/incremental.rs`](../crates/lute-syntax/src/incremental.rs) owns the
lower-level `lute_syntax::incremental::IncrementalContinuationParser`. It preserves exact
unit source and ranges and exposes local syntax diagnostics. It deliberately fabricates no
`Document` and performs no static checking, resolution, merge, lowering, addressing, or IR
assembly. That public parser remains useful for editors and source transports, but it is not
the runtime-facing feature.

[`lute-compile/src/streaming.rs`](../crates/lute-compile/src/streaming.rs) owns the checked
service. `ContinuationCompiler::new(CheckInput, IdentityTemplates)` resolves nothing mutable:
the caller supplies a complete scene prefix and its already resolved capability, provider,
schema, component, defaults, and identity inputs. Construction checks and compiles that prefix,
requires at least one section, freezes it, and establishes the initial ordinary artifact. All
continuation text is admitted only as body source appended to the final existing section.

`push(&str)` feeds the syntax framer. Every complete top-level unit is appended in source order
and compiled through the **existing whole-document pipeline**. This is the central correctness
rule: continuation compilation does not grow a second checker, normalization pass, component
expander, stage reducer, lowerer, or address allocator. It buys first-output latency by
recompiling cumulative source per complete unit; it is not an asymptotically incremental
compiler, and one unfinished outer block still waits for its close.

Each accepted unit produces:

```text
CompilationUpdate {
  sequence,       // 1, 2, … per accepted body unit
  append_from,    // previous snapshot's command count
  artifact,       // complete ordinary immutable Artifact
}
```

Before publication, the service compares the candidate with its latest accepted artifact.
Only typed `position` and typed control-target strings are canonicalized to unpadded numeric
`(section, index)` pairs. This permits uniform position padding to widen as the command count grows.
All previous commands must otherwise be semantically identical and existing state-table entries
must be unchanged. Any retroactive line-identity, stage-injection, payload, control-flow, or
state-default change is `E-STREAM-PREFIX-CHANGED`; emitted IR is never amended.

The snapshot consumer replaces the immutable program image and rebuilds address lookup on every
update, while retaining its numeric command cursor, live state, facts, selected control-flow
stack, and host effect/idempotency records. It initializes only newly declared state slots and
must not reapply existing defaults or seed facts. `append_from` describes the new array region;
it is not a runtime PC and does not bypass the ordinary choice/match/hub/jump dispatcher.
Reaching the temporary frontier means wait, not complete. Successful `finish` marks transport
completion; an authored `::end` remains the distinct ordinary runtime terminator.

The CLI exposes the same lifetime as newline-delimited JSON:
`lute compile --stream <scene.lute> [--project DIR] [--providers DIR]`. It resolves the template
once, prints and flushes `start`, each `update`, then either `finish` or `error`. Invalid UTF-8
is rejected before the Rust `&str` API, and broken stdout stops further stdin consumption.
The service performs no model call, remote operation, plugin bridge, publication, persistence,
or host side effect and does not claim to be a secure capability sandbox.

Normative contract:
[`scenario-dsl/0.17.0`](proposals/scenario-dsl/0.17.0.md). Implementation design:
[`superpowers/specs/2026-09-14-streaming-continuation-compiler-design.md`](superpowers/specs/2026-09-14-streaming-continuation-compiler-design.md).
User and runtime guide:
[`runtime/incremental-continuations.md`](runtime/incremental-continuations.md).

## Relational facts & Datalog derivation (0.3.0)

Unlike the design-session sections above (pre-implementation TS draft), this section documents
the **shipped Rust implementation** (`lute-syntax`, `lute-manifest`, `lute-check`, `lute-compile`
crates) of dsl 0.3.0's relational state kernel. Normative spec:
[`proposals/scenario-dsl/0.3.0.md`](proposals/scenario-dsl/0.3.0.md).

### The model (spec §3–§4)

Closed vocabulary blocks in frontmatter, unioned across `uses`/`extends` composition:

- `entities:`: entity-kind decls, either a closed `members:` list or `open: engine` (the
  engine mints ids for an open kind at runtime; **not** membership-checkable statically, D10).
- `enums:`: as 0.2.0, reused as fact-arg domains too.
- `relations:`: `name: { args: [Kind|Enum|bool, …], tier?, derive?, reserved?, key? }`. `tier`
  defaults to `run`; `derive: true` marks a relation as engine-computed by `rules:` (never
  author-written); `reserved: true` marks a relation as engine-populated by non-Datalog means.
  The runtime bounds `scene` and `quest` facts (0.55.0 §3): a `scene` fact ends with its
  presentation and the seeds hold again; a `quest` fact is held by the quests that wrote it
  (`questFacts`) and ends when the last of them returns to `unset`.
- `facts:`: ground seed facts, checked exactly like a seeded `::assert` (D12: no wildcards).
- `rules:`. Horn clauses, `Head :- Body` (spec Appendix C grammar).

**One id, one kind** (§3.1): a closed-kind member cannot double as a different closed kind's
member. Composition diagnoses peer collisions and `extends` signature drift: see Diagnostics.

### `::assert` / `::retract` (spec §5)

New leaf body directives, admitted everywhere `::set` is (scene content, `<on>`/quest/objective
arms): **NOT inside `<track>` clips** (D9; an `::assert` there parses as an unknown directive).
`::assert` args are ground literals only; `_` wildcards are retract-pattern-only
(`E-RETRACT-WILDCARD-ASSERT` on an assert-side wildcard).

Write policy (`fact_write.rs`), checked in order: `derive: true` → `E-DERIVED-WRITE` (it's
`rules:`-computed); `reserved: true` → `E-RELATION-RESERVED-WRITE`; `app`-tier → `E-FACT-TIER-WRITE`
(mirrors `E-APP-READONLY` for scalar state); `quest`-tier outside a quest body → the same code,
since no quest would clear the fact (0.55.0 §4); otherwise the pattern's arity/domain is validated by
the same closure checker seed facts use. Lowered to `Command::Assert`/`Command::Retract`
(`AssertCmd`/`RetractCmd`): ground-literal patterns, position-ordered alongside every other command.

### The Datalog rule surface (spec §7)

`Rule ::= Head :- Body`, `Body` = comma-separated positive atoms, `not`-negated atoms,
`Term = Term` / `Term != Term` comparisons, and `cel("…")` guards (§7.3). A rule head relation
MUST be `derive: true` (`E-DERIVE-UNDECLARED`); a `derive: true` relation with zero rules is
`W-DERIVE-NO-RULES` (warning: legal but permanently empty, almost always a typo'd head name).

**Static analyses only (D1): `datalog_check.rs`, pure graph properties of the DECLARED rule
set, never an evaluation:**

- **Safety** (`E-DATALOG-UNSAFE`): every head/negated-atom variable must be bound by a
  positive atom or an equality.
- **Stratification** (`E-DATALOG-UNSTRATIFIED`): no cycle through a `not` edge in the
  predicate-dependency graph, checked on the MERGED post-composition rule set (a cross-file
  negation cycle is caught, not missed per-document).
- **Function-freedom** (`E-DATALOG-FUNCTION`): compound/function terms (`f(x)`, arithmetic)
  are rejected at the grammar level (`lute-syntax/src/datalog.rs`): Datalog, not Prolog.
- **Guard firewall** (`E-DATALOG-GUARD-FACT`, D7): a rule-body `cel(...)` guard may read
  scalar state but NEVER `holds`/`count`/`validAt`/`now()`: threading a fact query through a
  guard would hide a non-monotonic dependency from the safety/stratification analysis above.
- Ground `Const` terms, including in rule heads, e.g. `alerted(absolute, F)`: are
  domain-checked under `E-FACT-DOMAIN` too (D6, a deliberate extension past Appendix A's
  asserted/seeded/retract-pattern scope).

### The CEL fact-query surface (spec §8)

`holds('rel', ['args'])`, `count('rel', ['args'])`, `validAt('rel', ['args…'], narrativeTimeExpr)`, and `now()` are
closed CEL-profile additions (`cel_resolve.rs`), condition-surface only (guard-firewalled per
above, never a rule-body dependency):

- Every query's relation pattern is validated against the merged `RelVocab` the same way seeded
  facts and `::assert`/`::retract` are (`E-RELATION-UNKNOWN`/`E-RELATION-ARITY`/`E-FACT-DOMAIN`).
- `validAt` over a `derive: true` relation whose rule closure carries a CEL guard in some
  feeding stratum is `E-VALIDAT-DERIVED`: a guard makes membership depend on a scalar read, and
  scalars keep no history, so "was this true at T" is ill-defined without re-running the
  fixpoint (which Lute never does). `holds`/`count` stay fine on the same relation: they only
  read "now".
- A `<match subject="…">` subject may not itself be a relation query (`E-MATCH-RELATION-SUBJECT`):
  match subjects stay scalar, preserving the exhaustiveness/definite-assignment guarantees in
  *Existing directives* / *State* above.
- **Fact envelopes (dsl 0.20.0, project-level).** `check --project` decides every `holds`/`count`
  query in a guard slot from two sets: the argument-level, flow-insensitive **may** set
  (`fact_env.rs`, seeds, every live `::assert` in the root, reserved-relation universes, and the
  rules' closure over them) and the path-sensitive **must** set (`fact_must.rs`, a forward
  must-dataflow over each document, propagated across the `after:` graph with the scalar
  envelope's structural recursion; only monotone facts cross a document boundary, and guards
  are assumptions inside their regions). `fact_check/eval.rs` feeds the verdict (impossible,
  guaranteed, or possible) into `decide`, so a dead relational guard reuses its slot's code
  (`E-ARM-DEAD`, `E-OBJECTIVE-UNSATISFIABLE`, `E-QUEST-UNREACHABLE`, `W-OBJECTIVE-HIDDEN`, and
  the new `E-ENTRY-UNREACHABLE`) and a guaranteed one inside a guard is `W-FACT-GUARANTEED`.
  Single-file `check()` leaves relational queries undecided: a sibling's asserts are invisible
  to it.
- **Beats (dsl 0.21.0).** A scene's `when:` beat condition is a CEL slot checked like a quest
  `start` (`check/guard.rs::check_beat_when`: profile, definite assignment, no `scene.*` reads) and
  decided per file by `reachability.rs` and under the project fact envelope by `fact_check/mod.rs`,
  so a never-eligible beat is `E-BEAT-UNREACHABLE` (an entry beat keeps
  `E-ENTRY-UNREACHABLE`). `beats.rs` owns the shape rules (`E-BEAT-ATTR`), the occasion
  vocabulary folded from plugin `occasions:` exports (`E-OCCASION-UNKNOWN`, shape-only when no
  plugin declares any), and the `check --project` selection pass `check_project_beats`
  (`W-BEAT-SHADOWED`: a `select: first` beat an earlier, always-eligible, never-spent beat
  always beats). Since 0.22.0 the same pass checks occasion target domains
  (`occasion_target_ok`, shared with `lute play`) and adds `W-BEAT-PRIORITY-TIE` (equal
  priorities on one `select: first` occasion whose `when`s are not provably exclusive) and
  `W-BEAT-ONCE-RUN-USER` (a `once: run` beat gated only on user-tier state);
  `project_check.rs` adds `W-QUEST-HANDLER-DEAD`.
- **Harness derivation (dsl 0.22.0).** `lute trace`, `lute test` and the reference runner
  behind `lute run` / `lute play` share one Datalog evaluator, `lute_trace::datalog`
  (stratified negation over seed, mocked and asserted facts), so the toolchain cannot disagree
  with itself about what a project's rules conclude; `derive: false` / `--no-derive` opt out.
- **Overviews and the sharper decider (dsl 0.23.0).** `beats.rs::project_beats` is the one
  list of every scene, entry and bundle beat (`bundles.rs` owns the bundle shape rules and
  canonical ids); `check_project_beats`, `lute beats` (`beats_cmd.rs`, which attaches the
  `check --project` verdicts to each ladder row) and play all read it. `lute calendar`
  (`play/calendar.rs`) seeds a world per grid cell from a save and runs play's own
  `eligible_at`, so the calendar and `lute play` cannot disagree; `lute scenario knowledge`
  (`knowledge.rs`) traces queried atoms through rules to their asserting sites via
  `connectivity.rs::collect_asserts`. `decide` flattens an undecided `&&` / `||`, groups
  operands by path, and compares their solution sets (`solution.rs`: intervals, value sets,
  exclusions, with `unset` as a value), so a same-path contradiction decides false and a
  covering disjunction true. `check --project <dir> --wip` re-checks a newly dead fact guard against a
  second may set in which unproduced relations are unbounded (`FactEnv::with_wip`); since dsl
  0.26.0 §2.6 a relation only a component `::assert` with an unbound `@param` writes counts as
  unproduced too (`fact_must::unproduced_relations`), and a required `<objective quest=…>` whose
  child quest is dead only for want of such producers is graded a warning as well.
- **Clock, presence and effects (dsl 0.24.0).** `lute_manifest::clock` is the one piece of
  clock arithmetic (`clock.index`, weekday, `once: day` / `slot` spending, advance) shared by
  the checker (`lute_check::clock`, `E-CLOCK-DECL` and the reserved `clock.*` paths), the
  compiler (the IR carries the declaration verbatim), trace and the reference runner, so
  every tool derives the reserved paths identically. `cast.rs` checks speakers and staged
  characters against a declared cast and decides `W-CAST-ABSENT` from the guards around each
  line, `component_effects.rs` binds and splices an `effects: true` component's writes where
  its `::use` sits for both the checker and `normalize`, `rule_index.rs` grounds a rule
  guard's entity-indexed read into one IR rule per member, and `usage.rs` owns the
  project-wide `W-RELATION-UNREAD` / `W-DEF-UNUSED` advisories.
- **Exclusion, shared spends and graph anchors (dsl 0.25.0).** `rel_schema.rs` owns a
  relation's `excludes:` (the symmetric closure, `E-RELATION-DECL` for mismatched argument
  kinds or a malformed `changedOn:`, `E-RULE-EXCLUSIVE` for a rule that derives one side from
  the other); `decide/chain.rs::exclusive_pairs` lets the decider read a guard needing both sides as
  false and a negation as following, and `fact_check/exclusive.rs` reports the provable
  `E-FACT-EXCLUSIVE` assert. The dynamic half is `lute_trace::eval`'s
  `exclusive_violations`, which the trace walk and `lute test` refuse at the write, and
  `lute play`'s own, which halts at the step. `beats.rs` groups beats by `share` key and checks one
  `once` per key, and `lute play` spends the key together; `connectivity.rs` draws the bundle
  beat `after=`, `[subquest]` and `[start]` edges (`quest_anchors` / `start_anchors`), and
  `cast.rs` reads a reserved relation's `changedOn:` to narrow `assume: true`.
- **Scale and many authors (dsl 0.26.0).** `fact_env.rs` prepares one root's derived must
  closure once and extends it semi-naively with a route's asserts (a slot that reads no fact
  never computes it), and `lute test` (`testcmd.rs`) loads and checks a project once and runs
  its tests in parallel. `state_decls.rs` compares every frontmatter `state:` declaration of
  one path (`E-STATE-DECL-CONFLICT`); `rel_schema.rs` / `schema_import.rs` merge each
  `add:` into the one declaration of its kind and fold a `subsetOf:` child's members into its
  parent, and `lute_manifest::project` expands `defaults.uses` globs and `questTier`.
  `match_check/` checks entity-typed directive attributes and a reward kind's `target:`
  (`E-REWARD-TARGET`); `datalog_check.rs` stratifies rule-body `count(…)` aggregates
  (`E-RULE-AGGREGATE-CYCLE`); `display_names.rs` owns `W-DISPLAY-NAME-DUP` and `lore.rs`
  `W-ENTRY-WRITE-REREAD`. `beats.rs` resolves a `target="kind:<kind>"` beat to its members
  (`occasion.target`) and ranks it after a member-specific beat at equal priority, which the
  compiler carries as `targetKind`; a directive's `when=` lowers to a one-arm match in
  `normalize` / `expand`, and the trace walk follows a taken `::jump`.
- **One runtime, seasons, templates (dsl 0.27.0).** `templates.rs` desugars a `<beat use=…>`
  into an ordinary bundle beat from its component's `beat:` header and `chapters.rs` derives
  `on:` / `after:` / `priority:` from the manifest's `chapters:` (dsl 0.28.0), both before any check, so
  every later pass sees plain beats. `gates.rs` judges a beat under its occasion's
  `raisedWhen:` gate and the project's `terminal:` condition; `season.rs` folds `seasons:`
  and checks `season.<name>.*`, `once: season:<name>` and `tier="season:<name>"`
  (`E-SEASON-DECL`); `lute_manifest::clock` bounds a finite clock (`last:` / `days:`). The
  parser owns `E-SET-SHAPE` and `E-ATTR-QUOTE`, and `project_check.rs`
  `W-QUEST-TIER-IMPLICIT`. The monolithic `check.rs`, `match_check.rs` and `lute-cli`'s
  `play.rs` are split into the `check/`, `match_check/` and `play/` module directories.
  Messages carry no spec citation (`lute_core_span::plain_message`); `lute-cli`'s
  `codes.rs` registry holds each code's grade, meaning and sections for `--explain`,
  `--deny` and the diagnostics reference.
- **One rule per slot, one name per idea (dsl 0.28.0).** `cel_types.rs` types every
  comparison in every condition slot (`E-CEL-TYPE`), and the literal-domain and member checks
  run in `rearm`, `spentBy`, season `live`, `raisedWhen`, `terminal`, rule `cel()` guards and
  def bodies as in `when`. `lute_manifest::reserved` is the one table of reserved names,
  refused where they are declared by `reserved_names.rs` (`E-RESERVED-NAME`);
  `lute_manifest::yaml_text` locates every YAML surface's unknown keys with a did-you-mean
  (`E-MANIFEST-KEY`, `E-PLUGIN-KEY`, `E-STATE-DECL`). `chapters.rs` replaces `sequence.rs`,
  `target_writes.rs` checks each `occasion.target` write once per member, `clock_positions/`
  decides clock-reading guards at every position the clock can stand (`W-BEAT-UNRAISED`,
  `W-CHAPTER-STALL`), `check/literal_text.rs` owns the `W-TEXT-*` markup advisories, and the
  parser's `foreign.rs` names the Lute form of an Ink or Yarn line.
- **One identifier rule, intent you can state (dsl 0.29.0).** `lute_manifest::ident` owns
  the identifier predicate (`is_ident`, `is_dotted_ident`) and the one wording every slot
  reports a bad name with (`ident_fault` naming the `camel_case` spelling), so scene, beat,
  entry, quest, objective, branch, hub, choice and mark ids, `share` keys, seasons,
  relations, defs, kinds, members, component params and plugin exports all refuse a `-` the
  same way under their own codes. `gates.rs` reads `terminal:`'s long form
  (`{ when, persists }`, keys closed) and `check/fold/mod.rs` folds `terminal_persists`, which
  silences `W-TERMINAL-PERSISTENT`, reaches the IR as `terminalPersists` and tells
  `lute play` the game is over for good. `lute-cli`'s `cmd_check_project.rs` ranks
  project-wide rows by cause (`CauseRank`: manifest, plugins, schemas, documents in path
  order, then project-wide rows) before printing.
- **Names as written, paths like JavaScript (dsl 0.30.0).** `lute_manifest::ident` owns
  the name predicate (`is_name`, `is_dotted_name`) and the wording every slot reports a bad
  name with (`name_fault`, `dotted_name_fault` listing the allowed characters); `ident_fault`
  is left for the names read bare as `@name` (defs, def params, component and template
  params). `lute_syntax::path` reads a path an author writes outside a CEL parse (a `::set`
  target, a `{{…}}`, a `state:` key, `--state`), where `["lab-b2"]` / `['lab-b2']` and
  `.labB2` are two spellings of one segment; `lute_cel::path` does the same over a parsed
  condition (`static_path`, `atom_arg` for a quoted fact argument). Every consumer keys on the
  canonical dotted form (`render_path`), whose segments never contain `.`, and every message
  shows a path the way a condition writes it (`bracket_spelling`); a non-identifier name after
  a `.` is one `E-PATH-IDENT` naming the bracket form (`glued_message`).

### Narrative time (spec §6, D11)

`Type::NarrativeTime` is an ENGINE-surfaced type: a plugin's `state_shapes` capability export
may declare an anchor path of this type, but an AUTHOR `state:` decl of `type: narrativeTime`
is rejected (`E-TEMPORAL-ARG` at the decl site). The only checker surface over narrative time is
**ordering-only** (`temporal.rs`): `<`, `<=`, `==`, `>`, `>=` between two narrative-time values
are admitted; `!=` is rejected (D8; identity-negation is a broader predicate than §6's ordering
surface; write `!(a == b)` instead). Interval/tombstone/key-auto-invalidation/evaluation-instant
semantics (spec §3.2/§6.1/§8.1) are entirely engine-side; Lute only emits the data that drives
them.

### Artifact fields (compiled JSON, spec §10 "reduces to data")

`Artifact` gains, alongside the unchanged 0.1.0/0.2.0 fields, entries `#[serde(skip_serializing_if
= "Vec::is_empty")]` so a document with no relational declarations is byte-identical to 0.2.0
minus the version bump (D15):

- `entities` / `enums` / `relations`: merged, name-sorted vocabulary.
- `seedFacts`: merged seed `facts:`, in vocabulary (import-then-inline) order.
- `rules`: merged Datalog `rules:`, emitted **as data** for the engine's fixpoint.
- `Command::Assert(AssertCmd)` / `Command::Retract(RetractCmd)`: per-write delta records,
  position-ordered alongside every other command.

### THE static/dynamic boundary: read this before touching any of the above

> **Lute is the STATIC layer ONLY: parse → statically check → emit JSON. The ENGINE evaluates
> the Datalog least-fixpoint at RUNTIME.** Spec §7.2: "[Derivation] is recomputed by the
> engine; content never sees a partially-updated view." Spec §10: "…a finite rule set + a
> finite stream of assert/retract deltas. **The engine evaluates the fixpoint
> deterministically**; nothing is author-iterated."

No part of this implementation is a Datalog evaluator, fixpoint loop, semi-naive engine, fact
store, or timestamp logic: every checker pass above is a compile-time property of the
DECLARED schema/rule set, never a runtime derivation over live facts.

### Checker pass ordering (`lute-check/src/check/fold/mod.rs::fold_env`)

1. **Schema**: `rel_schema::build_rel_vocab` merges the `uses`/`extends`-composed vocabulary
   into one `RelVocab`, validating decl shape (`E-RELATION-*`, `E-ENTITY-KIND-*`,
   `E-KIND-NAME-CLASH`, `E-USES-DUP-RELATION`, `E-EXTENDS-RELATION-SIG`) and seed facts.
2. **Datalog graph analyses**: `datalog_check::check_rules` (per-rule safety/shape), then
   `check_stratification` (whole-rule-set negation-cycle + guard-taint), over the merged vocab.
3. **Write policy**: `fact_write::check_assert`/`check_retract`, per `::assert`/`::retract`
   node, during the AST walk.
4. **CEL queries**: `cel_resolve::check_fact_queries` (per fact-query pattern) and
   `check_rule_guards` (the guard firewall over every rule body).
5. **Temporal**: `temporal::check_temporal`, the ordering-only narrative-time pass, over the
   same CEL-slot walk as step 4.

### Diagnostics: the 0.3.0 delta (spec Appendix A has the full authoritative list)

| Code | Status | Note |
|---|---|---|
| `E-DOMAIN-DUP` | **Narrowed (D2)** | Still fires for plugin/core-vs-project and cross-plugin collisions; no longer fires for project-project `enums:`/entity-kind peer collisions (superseded by the two rows below). |
| `E-USES-DUP-RELATION` | **New (D2)** | A `uses`-PEER collision on an `enums:` name: the project-project half `E-DOMAIN-DUP` used to own. |
| `E-KIND-NAME-CLASH` | **New (D2)** | A peer collision on an entity-KIND name, or a kind name colliding with a relation name. |
| `E-DATALOG-PARSE` | **New, spec-amendment flagged (D3)** | An `::assert`/`::retract` payload, or a `facts:`/`rules:` entry, that fails the Appendix C grammar (`lute-syntax/src/datalog.rs::{parse_fact,parse_rule}`). Appendix A has no code for a structurally malformed fact/rule string today: this is a plan-local addition flagged for a spec Appendix A amendment, shipped with adversarial fixtures like every Appendix A code. |
| `E-RELATION-UNKNOWN`, `E-RELATION-DUP`, `E-RELATION-EMPTY`, `E-RELATION-ARITY`, `E-RELATION-DOMAIN`, `E-ENTITY-KIND-SHAPE`, `E-ENTITY-KIND-CLASH`, `E-EXTENDS-RELATION-SIG`, `E-FACT-DOMAIN`, `E-DERIVED-WRITE`, `E-RELATION-RESERVED-WRITE`, `E-FACT-TIER-WRITE`, `E-RETRACT-WILDCARD-ASSERT`, `E-TEMPORAL-ARG`, `E-VALIDAT-DERIVED`, `E-DERIVE-UNDECLARED`, `E-DERIVE-TIER`, `W-DERIVE-NO-RULES`, `E-DATALOG-FUNCTION`, `E-DATALOG-UNSAFE`, `E-DATALOG-UNSTRATIFIED`, `E-DATALOG-GUARD-FACT`, `E-MATCH-RELATION-SUBJECT` | New, Appendix A-native | Full definitions in the spec; each ships with at least one adversarial fixture (one-fixture-per-invariant discipline, spec §12). |

Worked example: [`examples/quest-rescue-halsin.lute`](examples/quest-rescue-halsin.lute) +
[`examples/act1.schema.yaml`](examples/act1.schema.yaml): the spec's own Appendix B scenario
end-to-end (derived recursion `canReach`, epistemic derivation `believesLocation`, seeds,
key-relations, quest gating on `holds`).

## Writer experience (0.4.0)

Documents the **shipped Rust implementation** (`lute-check`, `lute-compile`, `lute-cli`,
`lute-lsp`, plus the new terminal crate **`lute-trace`**) of dsl 0.4.0's writer-experience
layer. Normative spec: [`proposals/scenario-dsl/0.4.0.md`](proposals/scenario-dsl/0.4.0.md).
Five deltas, all either tooling over existing semantics or sugar reducing to existing
records: **zero new grammar productions** (spec §3 B1; see *Highlighting model* in
[`editors/README.md`](../editors/README.md) for the corpus proof).

### `decide()`: the §5.1 decided-constant fragment

The one reusable primitive of this release (`lute-check/src/decide/mod.rs`), consumed by
reachability (below), param-scoped `<match>` (§6), the compile-time §6.4 fold, `when=` dead
guards (§7.2), and `lute-trace`'s ground-operation evaluator (D3: the ONE shared seam,
`apply_op`). `decide(expr, ctx) -> Option<Decided>` is **total** (never panics) and
implements **exactly** R1–R5: the spec's Closure clause forbids anything stronger (no SAT,
no interval/path-sensitive narrowing, no cross-section state flow); a non-finite arithmetic
result (overflow, `/0`) also stays undecided rather than deciding to `NaN`/`inf`:

- **R1 (literals)**: a literal AST node decides to itself.
- **R2 (domain membership)**, `S == lit` / `S != lit` / `S in […]` where `S` is a
  finite-domain subject (`DollarBinding::Domain`, a declared `enum`/`bool` path, `$` bound
  to one, or an `enum`/`bool` component param) decide by set membership against `lit`
  outside/inside the domain. `unset` is a domain member only when the subject is
  maybe-unset: a defaulted path or a bound param is never `unset`.
- **R3 (ground operations)**: all operands decided → `apply_op` (the CEL synthetic-operator
  vocabulary: `_&&_`, `_==_`, `_+_`, `_?_:_`, `@in`, `!_`, …), shared verbatim with
  `lute-trace`.
- **R4 (connectives)**: `&&`/`||` short-circuit on a decided-false/decided-true side even
  with an undecided other side (K2); `!d` negates; `c ? x : y` with a decided `c` decides to
  the chosen branch's decision.
 - **R5 (everything else undecided)**, a state-path read, `has(a.b)`, any fact query
  (`holds`/`count`/`validAt`), `now()`, comprehensions, `None`, always. No assumption about
  runtime values is ever made.

`decide_slot(raw, defs, ctx)` is the §5.1 entry point: it textually expands `@def`s
(`cel_expand`, moved to `lute-check` in T1 so the checker can expand-then-decide with no
dependency cycle), re-parses the expanded text via `lute_cel::parse_slot_marked_refs` so `$`
and `@param` markers survive expansion as `Ident`s, then calls `decide`. A bodiless ref (a
component param) or any expansion failure (cycle, unresolved def, arity mismatch) leaves the
raw text intact: the marked re-parse then resolves it as a param marker (R2) or lands in R5.
`DollarBinding` has two modes: `Domain(&DomainInfo)` for checker contexts (R2 domain
reasoning over `$`) and `Value(Decided)` for the compile-time §6.4 fold, where the subject
is already a decided literal.

Soundness is exactly the boundary discipline: a decided constant is provably the
expression's runtime value on *every* reachable run (R2 by schema closure, since the same schema
is the source of truth for checker and engine, and the rest by literal semantics), so `decide()`
can never false-positive. Every consumer's soundness argument reduces to "correctly consuming
`Option<Decided>` — never treating `None` as a value" (spelled out in
`reachability.rs`'s module doc).

### Reachability & the provable-only boundary (spec §5)

A new whole-document pass (`lute-check/src/reachability.rs`, modeled on `check_line_codes`:
a free function over `&Document`, wired once in `check()` step 8) plus a per-literal
extension of the existing exhaustiveness engine (`match_check/`). All analysis is **local**
to one `<match>`/`<branch>`/`<hub>`/`<quest>`: no cross-construct graph, no cross-document
reasoning (spec §9 non-goals).

> **Boundary (normative, restated in `reachability.rs`'s module doc).** An error here fires
> **only** when `decide_slot` resolves a guard to `Some(Decided::Bool(false))`, or an arm's
> `is` set is provably subsumed by earlier **unguarded** sibling arms. An undecided guard is
> **never** flagged. A §5 error on a document that has a satisfying run is a conformance bug,
> not a tuning matter.

| Code | Severity | Fires when |
|---|---|---|
| `E-WHEN-LITERAL-DOMAIN` | error | an `is` literal (or `unset`) outside the subject's decided finite domain: a foreign enum member, a domain-shape mismatch, or `unset` on a never-unset subject. Owns the foreign-literal root by construction (D4): contributes nothing to subsumption unions or `W-OTHERWISE-DEAD` coverage, so an all-foreign arm is skipped by the dead-arm pass below (already rooted). |
| `E-ARM-DEAD` | error | an arm/choice that can never fire: (1) a decided-false `test`/`when` guard, or (2) an `is` set fully subsumed by the union of earlier **unguarded** siblings' `is` sets (first-match-wins). Guarded earlier arms never count toward subsumption. |
| `W-OTHERWISE-DEAD` | warning | an `<otherwise>` provably unreachable because earlier unguarded `is` arms already cover the whole domain: a warning, not an error: a defensive `<otherwise>` is a legitimate hedge against schema evolution. |
| `E-OBJECTIVE-UNSATISFIABLE` | error | an `<objective done>` that decides false. If the objective is required, the quest-level consequence rides as a **note on this diagnostic**, never a second error (C4). |
| `E-QUEST-UNREACHABLE` | error | a `<quest>` that can never complete: `start` decides false (never activates), or `fail` decides true (precedence over completion). One diagnostic per quest, naming whichever standalone cause(s) hold (D21): a dead `start` *and* a dead objective's `done` yield both `E-QUEST-UNREACHABLE` and `E-OBJECTIVE-UNSATISFIABLE` (distinct roots). |
| `W-OBJECTIVE-HIDDEN` | warning | a **required** objective whose visibility `when` decides false: the `0.2 §6.3` softlock prose, now checkable. A warning because `done` is independent of visibility, so completion may still be reachable. |

**Limitation: reachability is *not* proven for fact-query-gated objectives.** §5's
provable-only guarantee covers *decided* guards only; per R5 a `holds`/`count`/`validAt`
query is always **undecided**, so `E-OBJECTIVE-UNSATISFIABLE`/`E-QUEST-UNREACHABLE` can
never fire on an objective whose `done` is gated by a relational fact query, even one that
no authored rule, seed `facts:`, or `::assert` can ever produce. Such a relation may still
be legitimately engine-populated (`reserved: true`, `0.3 §4`), so "no author-side producer"
is not a sound impossibility signal (the §5 Closure clause forbids firing an error on
reasoning outside R1–R5). Consequently a genuinely unreachable *relational* objective can
pass `check` clean, and `lute trace` can be driven to a false "complete" by mocking the exact
fact that was never achievable: `trace` trusts its mocks and never runs the Datalog
fixpoint (D1, §4.2). **Neither a check-clean verdict (§5) nor a trace-clean run (§4, no
unresolved atoms) proves or disproves the runtime reachability of a relationally-gated
objective** (a trace under different or under-specified mocks can report "incomplete" for a
reachable objective and "complete" for an unreachable one). `lute trace` only explores the *authored mock scenarios* you supply (a coverage
aid, never a proof: §4.2); genuinely proving a derived-fact objective reachable requires
running the actual engine (Datalog fixpoint + event sequencing) at integration time, outside
both the static surface (§5) and `trace`.

Interaction with the pre-existing checker: an `E-ARM-DEAD` arm suppresses the pre-existing
`W-OVERLAP-ARMS` on the same span (a new post-pass suppressor, modeled on
`suppress_exhaustive_subject_reads`); the dead-arm error is the root (C4); `E-HUB-NO-EXIT`
and `E-BRANCH-ALL-GUARDED` keep their purely-structural definitions unchanged.
**Corpus fixture (D17):** `cargo run -p lute-cli -- check --project docs/examples` is the
normative gate that the shipped example corpus checks clean under §5; re-run in every task
that touches this pass and again at the final release gate (below).

### Component param dispatch (spec §6)

A component body stays presentational (`0.1 §13.4`), but 0.4.0 admits **exactly one**
exception: a `<match>` whose subject is a bare declared param reference (`on="@tier"`).
Dispatch on a param is a pure read of an invocation argument: it touches no ambient state
and records nothing, so it doesn't violate the purity contract that keeps `<branch>`/`<hub>`
forbidden (recording a choice is a state *write*, which no component-body shape may do).

`walk_component_body` (`lute-check/src/check/component_body.rs`) admits the param-`<match>` shape and
recurses through its arms; every other shape hits one of two diagnostics:

- **`E-COMPONENT-STATE`**, new (D6): a **positive scan** (unlike the ordinary
  declared-schema resolution `check_cel_slot` uses) over every component-body CEL slot and
  `{{…}}` interpolation for a state-path read, fact query, or `now()`, and, orthogonally
  (D7), any directive anywhere in the body whose *resolved* decl declares actual writes
  (`DirectiveState.declares` or `DirectiveEffects.writes` non-empty; tested for
  non-emptiness, not merely `Option::is_some`, so a future write-free `DirectiveEffects`
  variant can't false-flag a presentational directive). The empty component env's incidental
  `E-UNDECLARED`/`E-RELATION-UNKNOWN` for the same sites are then RETAIN-filtered out (they'd
  misreport a path that may be perfectly declared *in the consuming scene*); `E-UNDECLARED-REF`
  (an unknown `@param`) is untouched.
- **`E-COMPONENT-BODY`**, narrowed, not removed: still fires for `<branch>`/`<hub>`/
  `<timeline>`/`<on>`/`<objective>`/`::set`/`::assert`/`::retract` and for a `<match>` whose
  subject is anything other than a bare param (a compound expression, a literal, no domain
  to dispatch on).

**Exhaustiveness (§6.3)** applies the existing `0.1 §11.2` obligation over the param's
declared type: `bool`/`enum` params are coverable by `is` arms (a param is **never**
`unset` (every invocation binds every param) so `is="unset"` on a param subject is itself
`E-WHEN-LITERAL-DOMAIN`); `number`/`string` params always require `<otherwise>`
(`E-NONEXHAUSTIVE`). `E-ARM-DEAD` and `E-WHEN-LITERAL-DOMAIN` apply inside component bodies
exactly as at scene level: component-body `<match>`es are walked by the same reachability
per-construct functions, reused rather than duplicated.

**Compile-time fold (§6.4, `lute-compile/src/normalize.rs::fold_component_matches`, run
inside `expand_use`).** `::use` expansion decides the param-`<match>` under §5.1 with the
bound args substituted as `DollarBinding::Value`:

1. **Static selection**: if every arm condition decides (the common case: args are literal
   at almost every call site), expansion replaces the whole `<match>` with the selected
   arm's nodes (or `<otherwise>`'s). No match record is emitted: the component costs
   nothing at runtime.
2. **Residual dispatch**: otherwise (an arg bound to a non-literal, e.g. a caller-side
   `@def` ref reading the caller's own state), the `<match>` lowers to an ordinary match
   command record on the substituted subject: the same record kind a scene-level `<match>`
   already produces.

Either path emits only record shapes that already exist: no new IR, no new engine
obligation. Worked example: [`examples/components/reaction.component.lute`](examples/components/reaction.component.lute)
/ [`examples/affinity-reaction.lute`](examples/affinity-reaction.lute): the deduplicated
affinity-reaction pair from spec §6.5.

### `when=` gated-line sugar (spec §7)

The audited ceremony tax concentrated in the gated line: 8 lines (`<match>` + `<when>` +
the line + closers + mandatory `<otherwise>`) to show one line conditionally. `when=` joins
the content-line attr vocabulary (`lute-syntax/src/ast.rs`: `Line.when: Option<CelSlot>`,
parsed by `parse_line`'s `take_cel`) as a `CelString` guard; same key/type/closed profile as
`<choice when>`/`<on when>`.

- **Desugar shape (D8, `lute-compile/src/normalize.rs::synth_when_match`)**: a normalize-pass
  rewrite, running BEFORE expand/stage/address: `Line{when: Some(g), ..}` ⇒
  `Match{ subject: g, arms: [When{is: None, test: "$", body: [the line, when=None]},
  Otherwise{body: []}] }`. This is exactly the spec's canonical equivalence
  (`@s{when="G"}: T` ≡ `<match subject="G"><when test="$">@s: T</when><otherwise/></match>`): a
  dedicated identity test JSON-compares the sugared artifact's `MatchCmd` (incl. `arms[].expr`)
  against the hand-expanded twin's, modulo `position`/label churn.
- **`$` is NOT in scope (D9)**: the guard is checked under a `Ctx{ in_match: false,
  match_subject: None }` clone even when the line sits inside a `<match>` arm
  (`check/walker.rs`, `Node::Line` walk), matching `<on when>`'s existing rule; a bare `$` in a
  `when=` slot is `E-DOLLAR-OUTSIDE-MATCH`.
- **Identity invariants (§7.4)**: the sugar never adds, removes, renames, or reorders
  content lines relative to its explicit equivalent: `code` back-fill, `lineId` derivation,
  `voiceKey`, and `lute tag` behavior are byte-for-byte unaffected. A document using no sugar
  compiles byte-identically to 0.3.0 (spec §3 B2). A guard that decides false under §5.1 is
  itself `E-ARM-DEAD` on the synthesized one-arm match: the same reachability pass, no
  special-casing.
- **`W-CHOICE-INTO-NO-PERSIST` (§7.3)**: the audit's obvious second sugar (implying
  `persist="run"` from a bare `into=`) was **rejected**: today `into=` without `persist=`
  silently records nothing, and reinterpreting it would silently start writing `run.*` state
  in documents that are valid *today*; exactly the meaning-change B1–B3 forbid. 0.4.0 instead
  names the trap as a warning offering both remedies (add `persist="run"`, or remove the dead
  `into=`) as `fixits` with `kind: "refactor"`: **never** `"migrate"`, and **never** applied
  by `lute fix`, since both remedies change the author's meaning (D16); the only surface is an
  author-chosen LSP code action (`lute-lsp/src/code_action.rs`).

### Diagnostic presentation (spec §8)

Two presentation contracts, conformance requirements for any shipping checker/CLI/LSP but not
language semantics (spec §3 B4: message text and collapse counts are not compatibility
surface).

`covered` and collapse (§8.2): `Diagnostic` gains one additive field,
`covered: Vec<Span>` (`lute-core-span/src/lib.rs`, `#[serde(default,
skip_serializing_if = "Vec::is_empty")]`), populated only by `lute-check`'s post-passes,
wired at the tail of `check()` step 8/9, in this order:

1. **C3, `suppress_unproven_absence`** (D12): when a `uses:`/`extends:`/`components:` import
   fails (`E-USES-NOT-FOUND`/`-PARSE`/`-CYCLE`, `E-COMPONENT-PARSE`), drop every
   absence-of-declaration diagnostic whose claim depends on the merge that failed to build,
   `E-UNDECLARED`, `E-UNDECLARED-REF`, `E-MAYBE-UNSET`, `E-RELATION-UNKNOWN`,
   `E-COMPONENT-UNDECLARED`. Runs BEFORE C1 so a suppressed diagnostic never reaches C1's
   key-building pass.
2. **C1, `collapse_same_root`** (D11): diagnostics sharing a code and a root subject (the
   undeclared path / ref name / relation name / reserved path / component name, the first
   backtick-quoted token of the message) collapse to one primary at the first document-order
   occurrence, carrying every further occurrence's span in `covered`. Site-specific analyses
   (e.g. `E-MAYBE-UNSET`, whose verdict depends on each site's own dominators/guards) are
   exempt. Human output renders the primary with a trailing `(+N more: 12:3, 47:9, …)`;
   `ok`/error counting is by primaries: five reads of one typo is one error.
3. **C4, implied-consequence suppression**: covered above (`E-ARM-DEAD` ⇒ no
   `W-OVERLAP-ARMS`; `E-OBJECTIVE-UNSATISFIABLE` ⇒ its quest consequence rides as a note,
   never a second `E-QUEST-UNREACHABLE`), enforced by construction at each emission site,
   not a separate post-pass.
4. **C5: presentation only**: collapse never changes ordering (primaries still sort exactly
   as today) or determinism, and never crosses files.

`E-CEL-PARSE` message contract (§8.1, `lute-check/src/cel_message.rs`): a CEL syntax
error used to reach the writer as the embedded backend parser's own text verbatim (ANTLR
"no viable alternative…", "token recognition error…") or the panic-path's blanket "invalid
CEL expression". `translate_cel_parse` replaces both with a **pre-parse lexical scan** of the
raw slot text (string-mask aware via `cel_string_mask`, so `&`/`|`/`=`/`and`/`or`/`not`
*inside* a CEL string literal is inert), independent of the backend's own error taxonomy:

- **T1 (no leakage)**: the message MUST NOT contain backend vocabulary in any surface (CLI
  human, CLI JSON `message`, LSP).
- **T2 (six detections, first-match-wins over the masked bytes)**: whitespace-only slot;
  unbalanced quote; `=<`/`=>` (reversed comparison); a bare `=` (assignment where `==` was
  meant); a bare `&`/`|` (C-style logic); a whole-identifier `and`/`or`/`not`. Each names the
  canonical fix (e.g. `run.act = 1` → "did you mean `run.act == 1`?").
- **T3 (fallback)**: a neutral "not a valid condition expression" plus the slot text, at the
  backend's recovered span when it looks like a real position in this slot, else the whole
  slot. Never the raw backend text, even on the panic path.
- **T4 (unchanged mechanics)**, code, severity, and the existing parse-failure suppression of
  downstream per-slot analyses (profile, refs, paths, temporal, domain, C2) are untouched;
  this is a message contract only. `lute-cel` itself stays byte-untouched and keeps no message
  policy of its own: the "one evaluator" discipline extended to "one message policy, and it
  lives in the checker".

### `lute trace`: the D1 quarantine (spec §4)

`lute trace` is the third leg of the authoring loop (`check` proves, `compile` emits, `trace`
*explains*) and, by design, the weakest: it holds **no** authority. It is the tree's first
expression evaluator, so D1 ("Lute declares; the engine executes") is restated as hard,
structurally-enforced conformance rules, not conventions.

Crate map: `lute-trace` is a **terminal crate** depending on `lute-core-span`,
`lute-syntax`, `lute-cel`, `lute-manifest`, `lute-check`, `lute-compile`; wired **only** into
`lute-cli`, `lute-wasm` and `lute-bench` (the only reverse edges, their `Cargo.toml`s'
`lute-trace` path deps). The workspace
`members = ["crates/*"]` glob picks it up with no root edit. The layer check of the
shared Rust check guards the quarantine in CI: the layers of `lute-core-span`,
`lute-syntax`, `lute-cel`, `lute-manifest`, `lute-check`, `lute-compile` and `lute-lsp`
(`packs.rust.config.layers` in `.agent-packs.yaml`) may not import `trace`, so a
dependency on `lute-trace` in one of their manifests fails the run. It does not read
`[dev-dependencies]`.

**One runtime (dsl 0.27.0, [`design/runtime-unification.md`](design/runtime-unification.md)).**
Since 0.27 `lute-trace` also owns the one executor every tool runs a document on:
`exec::Machine` walks a COMPILED artifact and a `Driver` (`exec/driver.rs`) supplies only what
the runtimes decide differently (decisions, refusals, bridge answers, whether an unknown
halts) and receives every transcript record. `lute run` drives it with `RunDriver`
(`lute-cli/src/runner.rs`), `lute play` with `PlayDriver` (`exec/session/`, the playthrough
world: tiers, `once` spending, the clock, quest settling, `engine:` writes), and `lute trace` /
`lute test` / the playground's `trace_source` with `TraceDriver` (`trace.rs`). `exec/seam.rs`
honours `raisedWhen:` gates and `terminal:`, `exec/cadence.rs` weeks, seasons and quest
`rearm`, and `datalog.rs` is the one stratified fixpoint all of them derive with. The old AST
walker (`walk.rs`) is gone. The differential test (`lute-cli/src/differential_test.rs`,
`differential_trace_vs_run`, part of `cargo test`) runs every `docs/examples` document,
conformance fixture and test fixture through trace and run with concrete inputs and fails on
any difference in transcript, final state, facts, quest states or exit.

**§4.2 rules, restated as implemented:**

1. **`trace` MUST NOT feed `check`/`compile`.** No diagnostic, verdict, or artifact byte may
   depend on whether `trace` ran. Verified structurally (the layer check above) and by
   smoke (final gate step 4, below).
2. **`trace` output is never a static guarantee.** The §5 codes, computed by the checker
   alone, are the only static reachability surface.
3. **No engine machinery beyond the shared runtime.** A `derive: true` relation is derived by
   the one stratified fixpoint `lute run` and `lute play` use (`datalog.rs`, since 0.22), over
   the mock's seeded facts, reusing `rel_schema::check_atom` for the same
   unknown/arity/foreign-arg checks seeded facts get (D18); no capability bridge (bridge
   results come from the mock's `bridges:` answers or stay unknown), dice, or scheduler.
4. **Isolation is structural.** Per the crate map above.
5. **The evaluated subset is closed.** `eval::eval` implements exactly §4.3's subset under
   three-valued (Kleene/K3) logic: `Value::Unknown` propagates; `false && unknown = false`,
   `true || unknown = true`, otherwise unknown; a comparison/arithmetic/`?:` node with an
   unknown operand is unknown. The ONE shared seam with `decide()` is `apply_op` (D3): R3's
   ground-operation semantics, lifted over `Unknown` here, written once in `lute-check`.
   `has(a.b)` is **definite** (D19: see below); a bare value read of an unset path is
   `unknown`.

Walk (§4.4, `trace::trace_document`): the document is gated, its mocks validated, then
compiled (`lute_compile::compile_mapped`) and the artifact executed by the `Machine` with a
`TraceDriver`: writes apply as it goes (`::set`, directive effects, `::assert` / `::retract`);
`<match>` arms top-to-bottom, an `unknown` arm halts the trace at that point (incomplete, exit 1,
unresolved atoms reported; trace never guesses past an unknown guard); `<branch>`/`<hub>`
eligibility is re-evaluated at each presentation point against the then-effective state, so a
choice enabled by an earlier in-flow write is never wrongly refused. Because trace runs what
the compiler emits, component binding, the `when=` desugar and the persist desugar are
inherited by construction (D14); the compile-time `SourceMap` maps each record back to its
span and authored text.

Output (§4.5): deterministic for identical inputs; human transcript or
`--json`, whose `data` is the serialized `TraceReport` (normative keys
`file`/`seeds`/`steps`/`decisions`/`unresolved`/`coverage`) in the common
answer of [0.54.0 §2](proposals/scenario-dsl/0.54.0.md#2-the-answer).
Exit codes: `0` complete; `1` refused by the trace (`TRACE_FAILED`: check errors or
invalid mocks; `E-TRACE-*` render exactly as check diagnostics do) or incomplete
(`TRACE_INCOMPLETE`: an `unknown` guard halted the walk); `2` a refused call, such as an
unreadable file.

D20 (auto-selection honesty, confirmed and ratified in spec §4.4): at a `<branch>`/`<hub>`
with no `--choose` entry, zero true-eligible choices, and at least one unknown-guarded
choice, the walk halts incomplete (exit 1) rather than guessing past the unknown eligibility;
`--choose` remains the documented escape hatch. Confirmed by the hub design decision (hub is
an interactive conversation wheel, `0.1 §7.3.2`): trace cannot simulate the player's weave
under unknown eligibility, so halting honestly is the correct preview behavior.

### Diagnostics: the 0.4.0 delta (spec Appendix A has the full authoritative list)

| Code | Status | Note |
|---|---|---|
| `E-TRACE-MOCK-UNDECLARED`, `E-TRACE-MOCK-TYPE`, `E-TRACE-MOCK-FACT`, `E-TRACE-CHOICE` | New | Trace-only mock validation (§4.3) and forced-choice refusal (§4.4); render exactly as check diagnostics in both output forms. |
| `E-TRACE-EVENT`, `E-TRACE-ACCEPT` | New | Two-path quest activation (§4.4): `E-TRACE-EVENT` rejects a lifecycle name (`questActive`/`questComplete`/`questFailed`) in `--event`/`events:`; those are engine-derived, never user-fired; `E-TRACE-ACCEPT` rejects `--accept`/`accepts:` naming an unknown quest id or a `start`-having quest (declarative, needs no accept). |
| `E-ARM-DEAD`, `E-WHEN-LITERAL-DOMAIN`, `W-OTHERWISE-DEAD`, `E-OBJECTIVE-UNSATISFIABLE`, `E-QUEST-UNREACHABLE`, `W-OBJECTIVE-HIDDEN` | New | §5 reachability: see the table above. |
| `W-CHOICE-INTO-NO-PERSIST` | New | §7.3 bare-`into=` trap. |
| `E-COMPONENT-STATE` | New | §6 component purity: see above. |
| `E-COMPONENT-BODY` | **Narrowed** | No longer fires for the admitted param-`<match>` shape; message now names the exception. Still fires for every other logic/write construct. |
| `E-CEL-PARSE` | **Message contract** | T1–T4, never raw backend text: see above. |
| `E-UNDECLARED`, `E-UNDECLARED-REF`, `E-RELATION-UNKNOWN`, `E-CHOICELOG-READ`, `E-COMPONENT-UNDECLARED` | **Collapse (C1/C5)** | Same-root occurrences fold into one primary + `covered`. |
| `E-USES-NOT-FOUND`, `E-USES-PARSE`, `E-USES-CYCLE`, `E-COMPONENT-PARSE` | **Suppression (C3)** | Now suppress dependent absence diagnostics in the affected namespace. |
| `W-OVERLAP-ARMS` | **Suppressed on `E-ARM-DEAD`** | C4: the dead-arm error is the root. |
| *(version consts)* | **D13** | `LUTE_LANG_VERSION`/`LUTE_IR_VERSION` (`lute-compile/src/lib.rs`) bumped to `"0.4.0"` with the 5 insta goldens + envelope tests updated in the same commit (T22). Spec B2's "byte-identical" is read as modulo the version stamp (the 0.3.0 D15 precedent); `luteVersion` in frontmatter is a universal key only, never validated against the consts. **Designer-confirmed (0.4.0).** |

Reused unchanged and exercised in new fixtures: `E-NONEXHAUSTIVE`/`E-UNSET-UNCOVERED` (param
matches), `E-COMPONENT-ARG`/`-UNDECLARED`/`-CYCLE`/`-DUP`/`-PARSE`, `E-UNKNOWN-ATTR`,
`E-HUB-NO-EXIT`/`E-BRANCH-ALL-GUARDED` (purely structural, untouched), `E-DUP-LINE-CODE`
(identity), `E-DOLLAR-OUTSIDE-MATCH` (D9).

**Designer-ratified interpretations (confirmed for 0.4.0; normative):**

 - **D19**: `has(a.b)` in `trace` is **definite** (true iff an effective value exists
  via trace-write → mock seed → schema default; false on unset). For non-identifier keys,
  use `'k' in a.b`. A bare value read of an unset path is `unknown`. This keeps both inside
  §4.3's "Evaluated" list and lets `!has(run.x)` decide on a fresh mock world with no seeded state.
- **D13**: the version-stamp reading of B2's "byte-identical" (above).

Worked example: [`examples/gated-line.lute`](examples/gated-line.lute) (§7.2) and
[`examples/choice-persist.lute`](examples/choice-persist.lute) (the spec §4.6 trace walkthrough
: `lute trace docs/examples/choice-persist.lute --choose sofaHelp=help`).

## Capability permission architecture (0.17.0)

Capability permissions are a project/host policy layer over the existing
capability snapshot, not a new capability source. The implementation preserves
the current resolver as the one authority for plugins, directives, state shapes,
bridges, and vocabulary, then attaches a conjunctive `Permissions` value:

```text
lute.project.yaml
  root permissions
  global + ancestor + selected-profile permissions
                    |
                    v
        resolve_document_snapshot
                    |
                    v
 CapabilitySnapshot { capabilities, permissions }
                    |
          +---------+----------+
          |                    |
          v                    v
 shared permission pass   context / LSP filtering
          |
          v
 compiler recheck -> lowering -> Artifact
```

`lute-manifest` owns parsing, validation, inheritance, normalization, and
matching. Each `PermissionSet` retains optional fields for directives, state
writes, fact writes, bridges, rewards, and quests; `Permissions` retains a
vector of those sets. A missing field is unrestricted, an explicit empty set is
deny-all, and every applicable layer is ANDed. Keeping layers rather than
intersecting pattern strings is necessary because exact paths, `*`, and
descendant-only `foo.*` patterns do not have a sound general textual
intersection.

The resolved permissions live inside `CapabilitySnapshot`. Unrestricted layers
normalize away, which leaves all policy-free snapshot serialization and
`capabilitySnapshot` stamps byte-identical. A restrictive layer participates in
the same deterministic hash so context caches cannot conflate two authoring
surfaces. No artifact field is added: the existing `capabilitySnapshot` is
restamped. The hash remains compatibility metadata, never an authorization
token.

`lute-check` owns one complete, reusable permission walk. It runs after ordinary
resolution and before consumers trust the document. The walk covers specialized
set/assert/retract/use AST nodes, explicit and implicit writes, state defaults
and seed facts, plugin writes/bridges, quests/rewards, nested constructs, and
transitive invoked components. It checks authored source even in unreachable
branches. An invoked component inherits the caller's policy; its own
frontmatter cannot grant authority. Unrestricted snapshots take a fast path.

`lute-compile::compile_with_check` invokes the same cheap pass again before
lowering. This closes the public seam where a caller could otherwise supply a
successful `CheckResult` produced under another policy, without duplicating the
project-reconciled definite-assignment gate. The continuation compiler inherits
that recheck for its fixed template and every cumulative body candidate.

The CLI's trusted `--permission-profile NAME` uses the manifest resolver to
construct an additional project/global/ancestor/name ceiling, then calls
`CapabilitySnapshot::restrict_permissions`; it does not select that profile's
plugins or rewrite source. The same resolved snapshot flows to check, compile,
`compile --project`, `compile --stream`, context, and the LSP. `context` and completion
filter what they advertise, while checker diagnostics and the compiler gate
remain enforcement. There is deliberately no second editor authorization
algorithm.

This architecture is compile-time admission control only. It makes no AI call,
ships no product plugin, provides no runtime/process/network sandbox, and
implements no reward settlement. The engine and host still authorize and
execute every real bridge, persistence, and reward effect. Normative details:
[`proposals/plugin-system/0.0.6.md`](proposals/plugin-system/0.0.6.md);
runtime/security guidance:
[`runtime/capability-permissions.md`](runtime/capability-permissions.md).

## Roadmap / open items

1. **`::camera` `wait` defaults**: each camera verb declares its `wait` default in schema,
   consistent with the engine's existing per-directive `wait` (verified: `video`/`bg` default
   `wait=true`, the rest non-blocking). Resolved: the marker is `wait`, there is no global
   blocking default, and `detached` is dropped.
2. `::camera` verb set + per-method schema (`types`/`timing`/`wait`/`writes`).
3. Land the new front-end (JSX logic + `::camera` + timing attrs) on the existing
   `arcia_script_commands` compiler.
4. validator lint rule set: exhaustiveness, definite-assignment, `::set` schema-binding,
   wait-omission suspicion, `@ref`/asset/character resolution.
5. tree-sitter grammar → editor highlight/fold; then the LSP adapter over `lute-core` + validator.
6. Persistence backends, one per lifetime tier with its own engine-fired reset trigger: `run.*`
   (new run), `user.*` (per-identity, survives runs), `app.*` (device-global). `scene.*` needs no
   backend (in-memory, dropped at scene end). Ship order `scene` → `run` → `user`/`app`. The
   `run`/`user`/`app` schema is a single imported SoT (`uses`, 0.0.1.md §9.2).
7. `<timeline>` track resolver: omitted-`at` track cursor → track-local overlap + cross-track
   write-conflict checks → flat records sorted by `resolvedAt` + final barrier; resolved
   timeline-table renderer (shared by compiler diagnostics and the LSP).
8. Two-tier AST (`ParseAst` generic → `CheckedIr` per-tag typed) + `CelSlot` ranged CEL nodes
   for incremental reparse and CEL-internal resolution.
9. Capability manifest MVP, in order: enums + directive attr schemas → manifest → generate
   parser/checker validation tables → generate LSP completion/diagnostics → provider snapshot
   interface → narrow named lowering hooks → manifest hash checks → (last) tree-sitter
   generation. One golden test per directive (DSL → CheckedIr → records → diagnostics).
10. Refactor `generator.ts` auto-injection into the explicit `StageState` reducer + named,
    ordered injection ruleset + provenance tags (per **Compiler: stateful resolution**); golden
    test per injection rule.
11. Implementation-language decision (per **System layers**): keep the compiler TS for now; reach
    for a shared Rust core (`cel-rust`) only when the LSP is the real investment, and only after
    the manifest makes the vocabulary language-portable. Engine CEL stays `cel-dart`; track
    CEL conformance across impls.
12. `check(input) → CheckResult` core + three adapters (editor LSP / headless agent API / CI),
    with the structured `CheckResult` (byte spans, stable codes, fixits, resolved+injection views)
    and a byte-for-byte golden test (headless vs LSP-published). **Build the warm daemon around
    the TS core first** (kills agent-loop cold-start); Rust later only if measured.
13. Implement v0.0.1 block comments: `/* ... */` is body trivia, may be standalone/inline/trailing,
    is ignored inside quoted strings, does not nest, and errors if unterminated. The current
    `parser.ts` has no comment handling.

## Provenance

Design converged over an iterative review with a `codex` DSL-critic peer (via `agent swarm`,
10 rounds). Later rounds added the two-tier AST (`ParseAst` → `CheckedIr`) + `CelSlot`, the
capability-manifest extensibility architecture (data-vs-code boundary, snapshot-first providers,
narrow named lowering hooks), the `check()` core + three-surface validation (editor LSP /
headless agent / CI, daemon-first), and the
multi-track `<timeline>` block (After-Effects tracks, absolute time + sequential-omission
sugar, one-writer-per-track, lowering to flat records + a barrier). Key reversals it drove:
deleted subject-elided `is` in favor of a `$` placeholder
(pure CEL); kept fluent ergonomics but moved leaf staging back to directives (nesting-vs-leaf
rule); `::set` compound-assignment operators over string values. Human review then dropped
`<parallel>` and `detached`, the engine's existing per-directive **`wait`** flag (`wait=true`
holds, absent = non-blocking) already expresses both blocking and concurrency, and corrected
the invented `::sfx`/`::music`/`::scene`/`::char` attrs back to the real
`::bg`/`::music`/`::sfx`/`::auto` vocabulary (`::auto` became `::actor` in 0.37.0). (The
recurring failure mode: designing in the abstract instead of reading the parser, the compiled
output, and the engine first.)
