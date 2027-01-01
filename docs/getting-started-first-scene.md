# Write your first Lute scene

This is the "start here" for a scenario writer who has never touched Lute: no compiler
background required. It builds **one small real scene** from an empty file, step by step,
running the actual `lute` tool at every step so you can see exactly what it says.

The other documents in this repo (the `docs/proposals/scenario-dsl/` spec stack) are the
**normative reference**: the precise rulebook the tool itself is built from. You will not need
them to finish this tutorial. Read them later, only for the specific thing you need to look up
(the last section below tells you where).

## What you need

1. A plain-text editor.
2. A terminal.
3. The `lute` command-line tool, built once from the repo root:

   ```sh
   cargo build -p lute-cli
   ```

   This produces `./target/debug/lute`. Every command below is that program: from the repo
   root, run it as `./target/debug/lute <command> <file>`.

Everything you write in this tutorial is **core Lute only**: no plugins, no project
configuration. Just the language itself.

## Part 1: The minimal skeleton

Create an empty file, `my-scene.lute`, and run the checker on it: the checker is the tool that
tells you whether a `.lute` file is valid:

<!-- lute-diagnostics -->
```
$ ./target/debug/lute check my-scene.lute
my-scene.lute:1:1: error [E-KIND-MISSING] required frontmatter key `kind` is missing; every root document must declare `kind: scene`, `kind: quest`, or `kind: lore`
my-scene.lute:1:1: error [E-META-MISSING] a scene needs an `id:`, its key in the project — write `id: opening` in the frontmatter
failed: my-scene.lute (2 error(s), 0 warning(s))
```

That's the whole idea of `lute check`: it reads your file and tells you, line by line, exactly
what is wrong and why; never a silent failure. Every `.lute` file starts with a YAML
**frontmatter block** (between two `---` lines) that answers "what is this document, and whose
scene is it?". Add one:

```yaml
---
kind: scene
title: A Quiet Table
character: mira
season: 1
episode: 1
pov: fixer
---
```

- `kind: scene`: this file is a scene (the other root kinds, `quest` and `lore`, are for
  quest-logic and lore-entry files, which you do not need today).
- `character`, whose episode this is (the point-of-view character's storyline).
- `season` / `episode`, which episode this scene belongs to.
- `pov`: the id of the player character (the protagonist the player controls).

The `E-META-MISSING` error above asks for an `id:`. `character` / `season` / `episode` are the
older way to name a scene and still satisfy it; Part 5 shows both, and `id:` is the one to reach
for in new work.

Save that and re-check:

```
$ ./target/debug/lute check my-scene.lute
ok: my-scene.lute (0 warning(s))
```

Clean, but the file has no content yet. Try adding a line of narration directly under the
frontmatter:

```
@narrator: The diner is empty at this hour, and Mira likes it that way.
```

Check again:

<!-- lute-diagnostics -->
```
$ ./target/debug/lute check my-scene.lute
my-scene.lute:10:1: error [E-CONTENT-OUTSIDE-SECTION] content lives inside a section; add a `## <title>` heading above it
failed: my-scene.lute (1 error(s), 0 warning(s))
```

This is the rule to remember: **all content lives under a heading.** A Lute document is a
sequence of **sections** (beats of the scene) and every line of dialogue, narration, or staging
has to sit inside one. Add a heading before the line:

```
## The Counter {#counter}

@narrator: The diner is empty at this hour, and Mira likes it that way.
```

(The heading is free text after `## `: `## The Counter`, `## Scene 1. The diner`, `## Prologue` are all
valid. `The Counter`, `The Regular`, … stays a fine convention, but the number is not grammar: sections are
numbered by their document order.)

The `{#counter}` at the end is optional: it gives the section a **stable id**, which is not part
of the heading text. Section numbers shift whenever you add or reorder sections; the id stays
put, so tools that follow a section across edits use it. An id starts with a letter, continues
with letters, digits, `_` or `-`, and is unique within the document. It names the section and
nothing more: it is not something the story can jump to.

```
$ ./target/debug/lute check my-scene.lute
ok: my-scene.lute (0 warning(s))
```

That's the whole skeleton: frontmatter, a heading, one line under it. Everything from here is
just filling it in.

## Part 2: Speaking, narrating, feeling

A content line always has the same shape: `@who{attributes}: what they say`. Narration uses the
reserved speaker `@narrator`. Add a line where Mira speaks:

```
@mira{emotion="content" variant="0"}: {{userName}}, you made it.
```

- `@mira` is the speaker. `emotion="content"` and `variant="0"` pick which portrait/pose to
  show.
- `{{userName}}` is an **interpolation**: text wrapped in double braces gets filled in at
  runtime. `{{userName}}` is the one that's always available: the player's own name.

Save and check. This one does **not** pass yet:

<!-- lute-diagnostics -->
```
$ ./target/debug/lute check my-scene.lute
my-scene.lute:14:16: error [E-DOMAIN-UNKNOWN] `emotion` is not a declared domain — declare its members in an `enums:` block in this document's own frontmatter, in a project schema reached through `uses:`, or in a plugin's `enums` export before using `emotion`
failed: my-scene.lute (1 error(s), 0 warning(s))
```

Nothing is misspelled. This is the rule that **Lute ships the slot, you ship the members.**
`emotion` is one of the vocabulary *slots* the language knows about (`emotion`, `action`,
`anchor`, `costume`, `mood`, `volume`, `musicPlayback`, `vfxType`, and the camera, CG, sequence
and text-style slots) but the compiler holds no opinion about
which emotions your characters have. That is your story's call, so no value is legal until you
say it is. Declare the members where you declare everything else about the document: the
frontmatter:

```yaml
enums:
  emotion: [neutral, surprised, delighted, shy, content, angry, sad]
```

Declare only the slots your scene actually uses; this one uses `emotion` and nothing else. Two
slots carry required semantics once you declare them: `action` needs an `exits:` list naming the
members that take a character off stage, and `anchor` needs a `default:`. You don't have to type
any of this by hand for a real project: `lute init` scaffolds seven of them (`emotion`, `anchor`,
`action`, `mood`, `volume`, `musicPlayback`, `vfxType`) with a starter member list into a shared
`vocabulary.schema.yaml` that scenes pull in with `uses:`, which is the
right shape once several files share one vocabulary. For a single tutorial file, frontmatter is
simpler.

Re-check:

```
$ ./target/debug/lute check my-scene.lute
ok: my-scene.lute (0 warning(s))
```

Now add an inner-voice line for Mira: her private thought, not spoken aloud:

```
@mira{mono}: I should not be this pleased about a coffee order.
```

`{mono}` is a **delivery flag**: a bare word in the braces (no `=value`) that changes how the
line is delivered. `{mono}` means "this is that character's inner monologue": it renders as
thought, not speech. Two other delivery flags exist alongside it: `{os}` marks a line as
**off-screen** (the speaker is heard but not currently staged/visible), and `{vo}` marks it as
**voiceover** (narration-style delivery layered over the scene). All three are mutually
exclusive (at most one per line) and none is allowed on `@narrator`. `lute context` (Part 6)
always lists the full set with its meanings.

Check the file again. This one does **not** pass yet:

<!-- lute-diagnostics -->
```
$ ./target/debug/lute check my-scene.lute
my-scene.lute:18:7: error [E-MONO-POV] `@mira{mono}` is an interior monologue, but `mira` is not this document's point of view (`fixer`) and not in `monoSpeakers:` (which lists none) — only the POV character and the speakers `monoSpeakers:` lists may speak `mono`; add `mira` to `monoSpeakers:`, or write the line as dialogue, `{os}` or `{vo}`
failed: my-scene.lute (1 error(s), 0 warning(s))
```

Whose thoughts the player may hear is a story decision, so Lute makes you state it. By default
only the point-of-view character (the `pov:` you declared, here the player's `fixer`) has an
inner voice. To let the player hear Mira think, list her in the frontmatter:

```yaml
monoSpeakers: [mira]
```

```
$ ./target/debug/lute check my-scene.lute
ok: my-scene.lute (0 warning(s))
```

The file so far:

```lute check
---
kind: scene
title: A Quiet Table
character: mira
season: 1
episode: 1
pov: fixer
monoSpeakers: [mira]
enums:
  emotion: [neutral, surprised, delighted, shy, content, angry, sad]
---

## The Counter {#counter}

@narrator: The diner is empty at this hour, and Mira likes it that way.

@mira{emotion="content" variant="0"}: {{userName}}, you made it.

@mira{mono}: I should not be this pleased about a coffee order.
```

## Part 3: Giving the player a choice

A `<branch>` presents the player with a menu; each `<choice>` inside it is one option, with its
own `id`, a `text` (the button text), and the lines that play if the player picks it.

Sometimes a choice should only appear under certain conditions: say, only if the player has met
Mira before. That's a **guard**: `when="<condition>"`. Guards read declared **state** (a small
named value the engine tracks) so first declare one in the frontmatter, inside a `state:` block:

```yaml
state:
  scene.knowsMira: { type: bool, default: false }
```

(`scene.knowsMira` is a true/false switch, scoped to this scene, starting `false`. State is its
own topic. Part 6 points you to where it's covered properly. For now, just: declare it, then
guard with it.)

Now the branch:

```lute
<branch id="orderChoice">
  <choice id="black" text="Order it black">
    @mira{emotion="content" variant="0"}: Good. No nonsense in a cup.
  </choice>
  <choice id="familiar" text="Say hi like an old friend" when="scene.knowsMira">
    @mira{emotion="surprised" variant="0"}: You remembered. That's new.
  </choice>
</branch>
```

The first choice, `black`, has no `when`: it's always offered. The second, `familiar`, only
shows up once `scene.knowsMira` is true. (A branch always needs at least one unguarded choice:
otherwise the player could be shown an empty menu, which the checker catches for you.)

Check once more:

```
$ ./target/debug/lute check my-scene.lute
ok: my-scene.lute (0 warning(s))
```

## Part 4: The loop (check → read → fix → compile → trace)

This is the day-to-day rhythm of writing Lute. `lute check` is your spellchecker: you'll run it
constantly, and often it catches something small enough that `lute fix` can repair it for you
automatically.

Say you type the old-style sigil out of habit (a colon instead of `@`) on the mono line:

```
:mira{mono}: I should not be this pleased about a coffee order.
```

<!-- lute-diagnostics -->
```
$ ./target/debug/lute check my-scene.lute
my-scene.lute:21:1: error [E-LEGACY-CONTENT-SIGIL] content line sigil `:` was replaced by `@` in 0.2.2 — write `@speaker{…}: text`; `lute fix` applies this migration automatically
failed: my-scene.lute (1 error(s), 0 warning(s))
```

Diagnostic format: `file:line:col: error [CODE] message`. Here it names the exact line
(21), the exact problem (an old sigil), and exactly what to write instead. When the message is
not enough, `./target/debug/lute explain E-LEGACY-CONTENT-SIGIL` prints what the code means and
the link to its entry in the diagnostics reference. For this specific, mechanical class of fix,
you don't have to hand-edit it: run:

```
$ ./target/debug/lute fix my-scene.lute
lute: applied 1 fix(es)
```

`lute fix` rewrites the file in place (only what needs to change; nothing else is touched) and
re-check comes back clean:

```
$ ./target/debug/lute check my-scene.lute
ok: my-scene.lute (0 warning(s))
```

Once a file checks clean, `lute compile` turns it into the flat JSON command list the game
engine actually plays: one entry per line/choice/jump, in order:

```
$ ./target/debug/lute compile my-scene.lute
{
  "kind": "scene",
  "lute": "0.55.0",
  "irVersion": "0.55.0",
  "capabilitySnapshot": "529a74383209e1736d16b44daa4c140501893cd74051ec6b53ad0c8ebfe457ae",
  "requiredSemantics": ["lute.core/1"],
  "meta": {
    "id": "mira.s01ep01",
    "character": "mira",
    "season": 1,
    "episode": 1,
    "episodeId": "s01ep01",
    "title": "A Quiet Table"
  },
  "state": [
    {
      "path": "scene.choices.orderChoice",
      "type": "enum",
      "domain": ["black", "familiar", "unset"],
      "default": "unset",
      "provenance": "branch:orderChoice"
    },
    { "path": "scene.knowsMira", "type": "bool", "default": false }
  ],
  "enums": [
    { "name": "emotion",
      "members": ["neutral", "surprised", "delighted", "shy", "content", "angry", "sad"] }
  ],
  "commands": [
    { "kind": "line", "family": "content", "position": "001-0100", "role": "narration",
      "speaker": "narrator",
      "text": "The diner is empty at this hour, and Mira likes it that way.",
      "lineId": "mira.s01ep01.narrator_0010", "voiceKey": "mira.s01ep01.narrator-0010" },
    { "kind": "line", "family": "content", "position": "001-0200", "role": "dialogue",
      "speaker": "mira", "text": "{{userName}}, you made it.", "emotion": "content", "variant": 0,
      "lineId": "mira.s01ep01.mira_0010", "voiceKey": "mira.s01ep01.mira-0010",
      "placeholders": [{ "kind": "reserved", "token": "userName" }] },
    { "kind": "line", "family": "content", "position": "001-0300", "role": "mono",
      "speaker": "mira", "text": "I should not be this pleased about a coffee order.",
      "lineId": "mira.s01ep01.mira_0020", "voiceKey": "mira.s01ep01.mira-0020" },
    { "kind": "choice", "family": "control", "position": "001-0400", "branchId": "orderChoice",
      "selectionKey": "scene.choices.orderChoice",
      "options": [
        { "id": "black", "text": "Order it black",
          "lineId": "mira.s01ep01.orderChoice.black", "target": "001-0500" },
        { "id": "familiar", "text": "Say hi like an old friend",
          "lineId": "mira.s01ep01.orderChoice.familiar",
          "when": { "cel": "scene.knowsMira", "expr": { "path": "scene.knowsMira" } },
          "target": "001-0700" }
      ],
      "converge": "001-0900" },
    { "kind": "line", "family": "content", "position": "001-0500", "role": "dialogue",
      "speaker": "mira", "text": "Good. No nonsense in a cup.", "emotion": "content", "variant": 0,
      "lineId": "mira.s01ep01.mira_0030", "voiceKey": "mira.s01ep01.mira-0030" },
    { "kind": "jump", "family": "control", "position": "001-0600", "target": "001-0900" },
    { "kind": "line", "family": "content", "position": "001-0700", "role": "dialogue",
      "speaker": "mira", "text": "You remembered. That's new.", "emotion": "surprised", "variant": 0,
      "lineId": "mira.s01ep01.mira_0040", "voiceKey": "mira.s01ep01.mira-0040" },
    { "kind": "jump", "family": "control", "position": "001-0800", "target": "001-0900" }
  ],
  "sections": [
    { "section": 1, "heading": "The Counter", "id": "counter" }
  ],
  "outsideRun": [],
  "celEnv": {
    "variables": [{ "name": "scene", "type": "map(string, dyn)" }],
    "functions": []
  }
}
```

(Shown reformatted for space; the real output is one JSON document with the same fields in the
same order.) Your `enums:` declaration rides along into the artifact's own **`enums`** block, so
the engine resolves values against exactly the vocabulary the checker used. **`family`** sorts
every record into one of a few groups: `content` for lines, `control` for choices and jumps,
`staging`, `state`, and so on. **`position`** is the record's place, `{section}-{index}`; it is
recomputed whenever you reorder the source, so it is a place, not a name. **`sections`** carries
your `## ` headings through to the artifact, each with its `{#id}`. You will never
hand-edit this file: it's the compiled artifact the engine consumes.
Its existence, and that it compiled without error, is proof the scene is **statically valid** (every construct well-formed, every state path declared, every `<match>` exhaustive) and that
the artifact emitted successfully. It is not proof the scene is playable end to end: that's a
runtime property, verified at integration time (see below).

Finally, `lute trace` lets you **preview a playthrough** without opening the game: you tell it
which choice to take at each branch with `--choice <branchId>=<choiceId>`, and it walks the
scene and prints exactly what would show on screen:

```
$ ./target/debug/lute trace my-scene.lute --choice orderChoice=black
trace: my-scene.lute  (seeds: 0 paths, 0 facts; 1 selection)
  ## The Counter
    @narrator  The diner is empty at this hour, and Mira likes it that way.
    @mira{emotion="content" variant="0"}  {{userName}}, you made it.
    @mira{mono}  I should not be this pleased about a coffee order.
  <branch orderChoice>   eligible: black   -> black
    @mira{emotion="content" variant="0"}  Good. No nonsense in a cup.
trace complete: 1 decision; choices 1/2 (orderChoice)
```

That transcript is a preview of exactly the mock scenario you supplied (the choice you told it
to take, with no other state/facts seeded): an authoring aid for sanity-checking a branch reads
right, never proof of how the scene behaves at runtime. Genuine runtime behavior (the engine's
actual walk, with its own state and fact resolution) is verified at integration time, not here.

## Part 5: Sequencing scenes with `after:`

So far you have written one scene in isolation. A real episode is a *sequence*: one
scene is meant to come after the player has seen another, or finished some quest. You
declare that intended ordering with one frontmatter key: **`after:`**.

`after:` **declares the routes that Lute's checker and `lute scenario` analyses assume
reach this scene**: the prerequisites those analyses treat as holding by the time control
arrives here. It doesn't move the player anywhere and it isn't a jump. It's *advisory*: the
tool uses it to verify your episodes fit together into one coherent, analysable graph, but
whether a game engine actually *enforces* this ordering at runtime is engine-dependent;
`after:` is not a Lute-guaranteed lock on when the scene may play.

### What you can write in `after:`

`after:` is deliberately tiny, not arbitrary code. You get exactly three building blocks:

- `visited("<sceneKey>")`: true once the player has seen that scene.
- `completed("<questId>")`: true once that quest is finished. The `<questId>` is the
  `id` on a `<quest>` (the *other* document kind, from Part 6's pointers).
- `active("<questId>")`: true *while* that quest is running: started, not yet finished.
  `completed` and `active` are not opposites: `completed` is a permanent fact about the past,
  `active` is a window that opens and closes.

You combine them with `&&` (both) and `||` (either):

```yaml
after: 'visited("mira.s01ep01")'
after: 'visited("mira.s01ep01") && completed("theCoffeeDebt")'
after: 'visited("mira.s01ep01") && active("theCoffeeDebt")'
after: 'visited("mira.s01ep01") || visited("mira.s01ep02")'
```

That is the **whole** vocabulary. There is no `!` (you cannot say "*not* visited"), no
arithmetic, and no reading state (`run.*`, `scene.*`): those are intentionally left out.
If you type `!visited(...)` or a state path in here, the checker rejects it. Ordering is all
`after:` expresses; anything conditional on runtime state stays in your `when=` guards.

### The scene key: how to name a scene in `visited(...)`

`visited("…")` needs a scene's **canonical key**. The primary way to name one (and
the shape you should reach for in new work) is to *author* it, with one dedicated
frontmatter key (dsl 0.15.0 §2):

```yaml
id: mira.s01ep01
```

`id:` is a plain string (letters, digits, `_`, `-`, `.`) that identifies this scene
project-wide. `visited("mira.s01ep01")` in another scene's `after:` names *this* one;
the same string is the prefix every `lineId`/`voiceKey` in the compiled artifact is
built from (`"lineId": "mira.s01ep01.narrator_0010"` and
`"voiceKey": "mira.s01ep01.mira-0010"` in the Part 4 output: the default `voiceKey`
template is `{prefix}.{speaker}-{code}`, so two scenes' `mira` lines with the same
code never share a recording). With
`id:` declared, `character:` / `season:` / `episode:` become optional: keep them if
they carry useful metadata (search, TMS), drop them if they don't. If you write
`id:` **and** any of those legacy identity keys in the same document, the checker
draws one `W-META-LEGACY` per key: identity now comes from `id:`, and anything
descriptive belongs under `extra:` (see §3 of the same spec).

Legacy fallback (no `id:` declared): every existing scene that authored
`character:` / `season:` / `episode:` (including this tutorial's diner) is still
valid: when `id:` is absent, the canonical key derives from the frontmatter as

```
{character}.{episodeId}
```

where `{character}` is the `character:` value and `{episodeId}` is the `episodeId:`
key when declared, otherwise `s{season}ep{episode}` zero-padded to two digits each.
Our tutorial scene declares `character: mira`, `season: 1`, `episode: 1` and no
explicit `id:` or `episodeId:`, so its canonical key is still **`mira.s01ep01`**:
the same string you would get by writing `id: mira.s01ep01` outright, which is why
the Part 4 compile output shows `"meta": { "id": "mira.s01ep01", … }` regardless.
You never have to reverse-engineer the key from compiler output: read it straight
off the frontmatter, either the authored `id:` or the derived join.

### Worked example: a second scene that follows the diner

Let's give Mira a follow-up. A scene that plays *after* the diner should be able to lean on
something the diner established, but remember from Part 3 that `scene.*` state is scoped to
one scene and clears at episode end. To carry a fact across episodes you need the **`user.`**
tier, which persists. So first, teach the diner scene to remember the meeting: declare a
`user.metMira` switch and set it. Add to the diner's frontmatter:

```yaml
state:
  user.metMira: { type: bool }
```

and one line at the end of The Counter:

```
::set{user.metMira = true}
```

(`::set` writes declared state: the flip side of the `when=` reads from Part 3.)

Now the follow-up. Because `after:` and cross-scene reads only make sense across *several*
files, put both scenes in a folder: an **episodes project**. Alongside them drop a one-line
`lute.project.yaml` so the tool knows the folder is a project root:

```
episodes/
  lute.project.yaml
  diner.lute        ← the scene from Parts 1–4 (now with user.metMira)
  booth.lute        ← the new follow-up, below
```

```yaml
# episodes/lute.project.yaml
defaultProfile: core
profiles:
  core:
    plugins: {}
```

```lute check-in-project="docs/examples/episodes/booth.lute"
---
kind: scene
title: The Usual Booth
character: mira
season: 1
episode: 2
pov: fixer
after: 'visited("mira.s01ep01")'
enums:
  emotion: [neutral, surprised, delighted, shy, content, angry, sad]
state:
  user.metMira: { type: bool }
---

## The Counter {#counter}

@mira{emotion="content" variant="0" when="user.metMira"}: Back again. You know where you sit.

@narrator: The coffee is already poured.
```

Vocabulary is declared per document, so the booth repeats the diner's `enums:` block verbatim.
Two files is exactly where you stop copying it: move the block into a `vocabulary.schema.yaml`
sitting next to them and replace it in each scene with `uses: [./vocabulary.schema.yaml]`.
`check --project` still reports the same three `ok:` lines, and that is precisely the layout
`lute init` scaffolds.

`booth.lute` is `mira.s01ep02`. It declares `after: 'visited("mira.s01ep01")'` (it becomes
reachable only once the diner has been seen) and its guarded line reads `user.metMira`, the
switch the diner sets.

Single-file `lute check` can't judge any of this: a `.lute` file on its own has no idea what
other episodes exist. The **project** checker can. Point it at the folder:

```
$ ./target/debug/lute check --project episodes
ok: episodes/booth.lute (0 warning(s))
ok: episodes/diner.lute (0 warning(s))
ok: episodes (2 file(s), 0 project-wide warning(s))
```

Clean: the key resolved, the ordering is acyclic, and the cross-scene read is safe. Now
inspect the graph you just described. `lute scenario` is the read-only design surface for
everything `after:` implies. `scenario graph` prints the whole graph in play order:

```
$ ./target/debug/lute scenario graph --project episodes
project root: episodes
  topological layers:
    layer 0: scene(mira.s01ep01)
    layer 1: scene(mira.s01ep02)
  edges (prerequisite -> dependent) [atom kind(s)]:
    scene(mira.s01ep01) -> scene(mira.s01ep02) [visited]
```

`reach --node <key>` answers "can the player ever get here, and by what route?":

```
$ ./target/debug/lute scenario reach --project episodes --node mira.s01ep02
project root: episodes
reach scene(mira.s01ep02):
  verdict: Reachable — a satisfiable route exists under your declared routes.
  after: visited("mira.s01ep01")
  referenced node(s) (see `after` above for the && / || structure — this is NOT a flat requirement list):
    - scene(mira.s01ep01): Reachable — a satisfiable route exists under your declared routes.
```

And `envelope --node <key>` answers the question you most want before writing a `when=` guard:
*what state is safe to read here?*; i.e. what every route into this scene guarantees is
already set:

```
$ ./target/debug/lute scenario envelope --project episodes --node mira.s01ep02
project root: episodes
envelope for scene(mira.s01ep02) (pre-entry — state available when control REACHES this node, before its own writes):
  Guaranteed (safe to read under your declared routes):
    - user.metMira   written by: scene(mira.s01ep01)
  Possible (set on SOME but not every declared route reaching this node; the Guaranteed paths above are not repeated):
    (none)
  Guaranteed facts (hold on every declared route reaching this node):
    (none)
  Possible \ Guaranteed -- warning-grade reads (set on SOME but not every declared route; suppressed by default in `check --project`, surfaced here):
    (none)
```

`user.metMira` is **Guaranteed** *because of the route, not a default*: it's declared with no
`default:`, so it starts unset; the only thing that makes it safe to read here is that every
declared route into the booth passes through the diner, which always `::set`s it. That's a
genuine cross-scene guarantee: the diner's write propagates forward into the booth's pre-entry
envelope, so the booth's `when="user.metMira"` read is provably safe. (These verdicts describe
your *declared* `after` routes; they're what holds if play follows the graph you wrote.)

The tier matters. A new run clears `run.*` state while `visited("mira.s01ep01")` stays true, so the
same route guarantees nothing about a `run.` path: its read would stay `E-MAYBE-UNSET`.

### What the project checker catches for you

These are the connectivity diagnostics `check --project` adds on top of single-file `check`
(which structurally can't see across files): the ones you'll meet most, not an exhaustive
list. Each is a helpful catch, not a nuisance:

- **`E-CONN-UNKNOWN-NODE`**: a `visited("…")`/`completed("…")` key that no scene/quest in the
  project matches (usually a typo). It suggests the nearest real key: *"did you mean
  `mira.s01ep01`?"*.
- **`E-CONN-CYCLE`**: an unsatisfiable ordering among the scenes/quests in the offending chain
  (e.g. A `after` B `after` A, or quests waiting on each other): nothing in that chain can be
  sequenced. It prints the offending chain, and the `lute scenario graph` view still isolates
  exactly which nodes form the cycle. Scenes on or downstream of the cycle can't have their
  `reach`/`envelope` computed (their ordering is unresolvable), and `envelope` reports the cycle
  instead of a silent empty table, but scenes *independent* of the cycle still get their real
  `reach`/`envelope`, so one tangled corner doesn't blind the rest of the project.
- **`E-CONN-UNREACHABLE`**: a scene no declared route ever reaches; it can't be played as
  authored.
- **`E-CONN-FORMULA-TOO-COMPLEX`**: an `after` formula with too many terms for the checker to
  analyse (past its complexity cap); usually a sign the clause was machine-generated rather
  than hand-written. Simplify it into something a reader (and the checker) can follow.
- **`E-CONN-EPISODE-ID-DUP`**: two scenes resolving to the *same* canonical scene id
  (whether authored with `id:` or derived from `{character}.{episodeId}`), so
  `visited("…")` would be ambiguous. Give one a distinct `id:`, or a distinct
  `episode`/`episodeId` on the derived side.
- **`E-STATE-MAYBE-UNAVAILABLE`**: a `when=`/read of a `run.*`/`user.*` path that NO declared
  route into this scene sets at all, which is the exact condition the `envelope` above screens for. (A path
  set on *some* but not all routes is only a suppressed warning, not this error.)

Reach for `lute scenario` whenever you want to *see* the shape of your story (the layers, the
routes, the guaranteed state at each node) instead of guessing.

## Part 6: Where to go next

**Not sure what's legal to write?** `lute context <file>` prints exactly the vocabulary your
project accepts, the staging directives, their attributes, the vocabulary members in scope
(your `emotion` list, say), the declared state, the delivery-flag vocabulary, the language's
own built-in directives, and the scene ids you can name in `visited(…)`, resolved for the
specific file you give it:

```
$ ./target/debug/lute context my-scene.lute

CEL conditions (standard CEL profile):
  numbers: int and double are distinct; arithmetic/comparison do not mix them; use int(x) or double(x) explicitly; int / int truncates toward zero; % is int-only
  presence: has(path) tests whether path has an effective value; "key" in map tests key presence
  host functions:
    holds(string, list(dyn)) -> bool
    count(string, list(dyn)) -> int
    countDistinct(string, list(dyn), int) -> int
    validAt(string, list(dyn), int) -> bool
    now() -> int
    visited(string) -> bool
  relation arguments: use list form, e.g. holds('inParty', ['elena', '_']); single quotes are required inside double-quoted attributes
capabilitySnapshot: 529a74383209e1736d16b44daa4c140501893cd74051ec6b53ad0c8ebfe457ae
permissions: unrestricted (authoring/compile-time restrictions; not runtime sandbox enforcement)
directives (13):
  actor: character: string (required), anchor: domain:anchor, action: domain:action, emotion: domain:emotion, costume: domain:costume   [reads.onStage usesAnchor mayExitCharacter writes.characterState]
  bg: location: string, time: string, assetId: string   [mutatesScene]
  camera: focus: string, framing: domain:framing, move: domain:cameraMove, transition: domain:transition, duration: double, delay: double, wait: bool
  cg: assetId: string (required), display: enum[show, hide], layout: domain:cgLayout
  clear:    [reads.onStage mayExitCharacter]
  end: reason: string   [terminatesWalk]
  jump: to: string (required), when: string
  label: name: string (required)
  music: playback: domain:musicPlayback, mood: domain:mood, volume: domain:volume, assetId: string   [mutatesScene]
  sequence: name: domain:sequence (required), wait: bool
  sfx: sound: string, assetId: string
  vfx: type: domain:vfxType, label: string, transition: string
  video: assetId: string (required), display: enum[show, hide], wait: bool
bridges (0):
rewardKinds (0):
occasions (0):
questsAllowed: true
enums (0):
stateSchema (3):
  scene.choices.orderChoice: enum [black, familiar, unset] (owner: engine)
  scene.knowsMira: bool
  user.metMira: bool
deliveryFlags (3):
  {mono}: interior monologue / thought (not spoken aloud in-scene); only the document's point of view (`pov:`, else the project's `defaults.pov`) or a speaker its `monoSpeakers:` lists may speak it (E-MONO-POV / E-MONO-NO-POV)
  {os}: off-screen: the speaker is heard but not currently staged/visible
  {vo}: voiceover: narration-style delivery layered over the scene
textModifiers (inline, content-line text only):
  :pause{s=0.5} [leaf]: a pause of `s` seconds (required, non-negative) at that point of the line
  :speed[text]{rate=1.25} [span]: the wrapped text is delivered at `rate` (required, positive); a nested speed uses the innermost rate
  textStyle: not declared (declare `textStyle` in `enums:` for style spans)
  the IR `text` is the plain derivation (markup removed, escapes decoded, `{{…}}` kept, one `placeholders` entry each); a modified line adds `segments`: text runs {text, styles?, rate?} and {pause} leaves; in `text`, segment runs and `texts` a literal `{{` is written `\{{` and a literal backslash directly before `{{` is doubled
projectEnums (1):
  emotion: neutral, surprised, delighted, shy, content, angry, sad
builtinDirectives (10):
  ::set{ <path> = <expr> [when="<condition>"] }  (also += / -=) — write a declared state path; engine-owned paths are the engine's (E-ENGINE-OWNED-WRITE)
  ::assert{ <relation>(<arg>, …) [when="<condition>"] } — assert a ground fact of a declared, non-derived, non-reserved relation
  ::retract{ <relation>(<arg | _>, …) [when="<condition>"] } — retract the matching facts of a declared, non-derived, non-reserved relation
  ::accept{quest="<questId>" [at="nextRun"] [when="<condition>"]} — accept a quest that has no `start` condition; `at="nextRun"` queues it until after the next new run
  ::use{component="<name>" <param>=<value> … [when="<condition>"]} — expand an imported component with named arguments; a param with a default may be omitted
  ::body — in a component with a `beat:` header, at the top level of its body: where a `<beat use=…>`'s own body goes
  ::jump{to="<string>" [when="<condition>"]} — jump forward to the `::label` named by `to` (only while `when` holds)
  ::label{name="<string>" [when="<condition>"]} — name the position a `::jump{to=…}` jumps to
  ::end{[reason="<string>"] [when="<condition>"]} — end this presentation here
  ::clear{[when="<condition>"]} — take every character on stage off it; takes no attributes
directiveAttrs (5; beyond each directive's own):
  when: condition — every directive
  duration: double — every directive but ::clear
  delay: double — every directive but ::clear
  wait: bool — every directive but ::clear
  at: time — a directive inside a <track> clip only
beatKeys (12; scene frontmatter `key: value`; <entry> / <beat> attributes `key="value"`):
  on: <occasion> — the occasion the beat answers
  target: <prefix>.<member> | kind:<kind> — the one target it answers, or every member of a kind (read as occasion.target)
  for: kind:<kind> — on an untargeted `select: sequence` occasion: presented once per member whose `when` holds, binding occasion.target
  when: <condition> — eligible only while it holds
  priority: <integer> — the higher eligible beat wins
  once: run | user | false | day | slot | week | season:<name> — presented at most once per run, ever, without limit, per clock day / slot / week, or per window of a season
  spentBy: <condition> — spent once the condition has held; `once` sets how long it stays spent (`run` unless written)
  also: true — scene and bundle beats, on a `select: first` occasion: presented after the winner too
  share: <key> — beats with one `share` key spend one `once` together
  after: <prerequisite> — scene and bundle beats: eligible once it holds, e.g. visited("<id>")
  use: <component> — bundle `<beat>`: its header from the component's `beat:` template, the component's params as attributes
  advances: slot | day | <whole number ≥ 1> — moves the clock after this beat presents
questKeys (10; <quest> attributes):
  id="<questId>" — read as quest.<id>.state
  title="<text>" — the quest's name
  start="<condition>" — activates the quest when it holds; without it the quest is accept-driven
  fail="<condition>" — fails the active quest when it holds
  follows="<prerequisite>" — the quest's place in the scene graph; never gates activation (to wait, write start="visited('…')")
  tier="user | run | season:<name>" — when it returns to unset: never, at each new run, or each time the season opens
  activate="accept" — a child that waits for an ::accept instead of activating with its parent
  complete="all | any" — completes when every / any one required objective is done
  accept="external" — the engine accepts the quest outside any document
  rearm="<condition>" — returns the quest to unset (objectives cleared) each time the condition goes false→true
objectiveKeys (10; <objective> attributes):
  id="<objectiveId>" — read as quest.<quest>.objectives.<id>.done / .failed
  done="<condition>" — the objective is done once it holds
  quest="<questId>" — a subquest objective: done when that quest completes
  visibleWhen="<condition>" — hides the objective while false; never gates `done`
  title="<text>" — the objective's name
  optional="true" — not required for the quest to complete
  on="<occasion>" — judged when that occasion is raised
  by="<condition>" — a deadline: the first time it holds while not done, the objective fails
  target="<prefix>.<member>" — with `on`: judged only for a raise for that target
  until="<condition>" — with `on`: a deadline judged only when the objective's occasion is raised, after `done`
rewardKeys (6; <reward> attributes):
  id="<token>" — the reward's stable identity, unique among its quest's rewards
  kind="<rewardKind>" — what the engine pays
  target="<id>" — what the reward is for, per its kind
  amount="<integer> | <N>..<M>" — how much
  when="<condition>" — granted only while it holds
  outcome="failed" — grant when the quest fails; without it the reward grants on complete
enginePaths (13; the engine writes these — read them, never declare or ::set them):
  quest.<quest>.state: enum [active, complete, failed, unset] [quest] — the quest's lifecycle; `unset` until it activates (always assigned)
  quest.<quest>.failedBy: enum [unset, fail, by, until, subquest, cascade, superseded] [quest] — why the quest failed: its `fail`, a required objective's `by` / `until`, a required `subquest` that failed, a `cascade` from its parent, or `superseded` by a sibling; `unset` while it has not failed
  quest.<quest>.activatedAt: narrativeTime [quest] — the moment the quest activated
  quest.<quest>.objectives.<objective>.done: bool [quest] — the objective is done
  quest.<quest>.objectives.<objective>.failed: bool [quest] — the objective failed (its `by` / `until` deadline passed first)
  entry.<entry>.read: bool [run] — the entry was read this run
  entry.<entry>.everRead: bool [user] — the entry was ever read (a new run does not reset it)
  scene.choices.<branch> [scene] — the choice a `<branch>` / `<hub>` took: one of its choice ids, `unset` before
  scene.visited.<hub>.<choice> [scene] — that `<hub>` choice was ever taken (bool)
  occasion.target [occasion] — in a beat of a targeted occasion: the member the answered raise is for
  occasion.payload.<field> [occasion] — in a beat of an occasion with a `payload:`: that field of the answered raise
  clock.<field> [run] — derived from the declared `clock:` (day, slot, weekday, index, ended …)
  prev.<path> [run] — the previous run's (or season window's) value of `<path>`
scenes (1; read as visited("<id>")):
  mira.s01ep01
```

`enums (0)` is not a bug: that line counts members supplied by the active *plugins*, and this
file activates none. Your own declarations show up under **`projectEnums`**: the vocabulary
that actually resolves `emotion="content"`.

`stateSchema` is the same story for state: your own declarations (`scene.knowsMira` from Part 3,
`user.metMira` from Part 5) and `scene.choices.orderChoice`, which the `<branch>` declares on your
behalf so a later construct can read which option the player took.

`deliveryFlags` is always present (a fixed, project-independent list) so it's the one place you
can always confirm what `{mono}`/`{os}`/`{vo}` mean without hunting through this tutorial. If
the scene reads a quest's reserved `quest.<id>.state` or `quest.<id>.objectives.<oid>.done`
path, `context` also lists exactly those referenced paths under a `reservedQuestPaths` section
(omitted here since this scene reads no quest state: see `docs/proposals/scenario-dsl/0.2.0.md`
for quests).

`builtinDirectives` lists the directives the language itself provides: `::set` from Part 5 is
one. `beatKeys` and `questKeys` list every key a beat's header (a scene's frontmatter, an
`<entry>` or `<beat>`) and a `<quest>` element may carry, with one line on what each does.
`scenes` lists the ids `visited("…")` can name. Pass `--project episodes` and that
list covers every scene in the project, alongside its quests and lore entries.

Run it any time you need to double check a directive name, an attribute, or a legal `emotion`
value instead of guessing.

From here, three worked full-length episodes to read (real, checkable `.lute` files, not
snippets):

- [`docs/examples/marina-s01ep02.lute`](examples/marina-s01ep02.lute): a complete linear
  episode with staging (`::bg`, `::music`, `::camera`), a multi-track `<timeline>` beat, a
  `<branch>` with an `into=` run-record choice, and a `<match>` reacting to the choice afterward.
- [`docs/examples/showcase/episode01.lute`](examples/showcase/episode01.lute) and its
  [README](examples/showcase/README.md): a feature-by-feature tour with a line-number index.
- [`docs/examples/quest-grove.lute`](examples/quest-grove.lute): an example of the *other*
  document kind, `quest`.

Building a game the engine drives by moments (the player walks into the hub, talks to
someone, ends the day) rather than a fixed episode order? `lute init --template beats
my-game` scaffolds a working example: an occasions plugin, beats that answer those moments, a
quest, lore entries, a play script, and scenario tests, where `lute check --project`, `lute test`,
and `lute play` all pass as scaffolded (`docs/proposals/scenario-dsl/0.21.0.md` and `0.22.0.md`
specify beats, occasions, and play scripts).

And when you're ready to go deeper than this tutorial:

- **Quests, objectives, and long-running state** ("did the player already do this, three scenes
  ago?"): `docs/proposals/scenario-dsl/0.2.0.md`.
- **Facts about the world** (relationships, membership, "is this NPC in the party?"):
  `docs/proposals/scenario-dsl/0.3.0.md`.
- **`lute trace` in full** (seeding state, mocking facts, firing quest events):
  `docs/proposals/scenario-dsl/0.4.0.md` §4, or `lute trace --help`.
- Everything else about the language, precisely: `docs/proposals/scenario-dsl/0.1.0.md` (the
  base spec) plus the version deltas layered on top of it. Use it as a reference, not required
  reading: look up the one construct you need, when you need it.
