# Haven — a prologue in eleven scenes

A generation ship eleven years into a four-month voyage. The Purser is releasing
modules on a schedule, the crew is in cryo, and Vesna is awake. The prologue ends
either on the bridge or in the shed.

Haven exists to be a **whole small work** rather than a feature demo. Every other
example under `docs/examples/` isolates one construct; this one carries a story
across twenty documents and asks whether the constructs still hold when they
have to coexist. It was written as the instrument of a drive test (over the
eighteen scene, quest, and component documents that predate `lore/`), and the
measurement — 111 entries, 74 of them carrying a verdict — is
[`docs/superpowers/notes/2026-07-31-haven-drive-test-findings.md`](../../superpowers/notes/2026-07-31-haven-drive-test-findings.md).
Read that file if you want to know what 0.9.0 costs an author. Read this one if
you want to know what is in the tree.

## What is here

| | count | |
|---|---|---|
| `scenes/` | 11 | episodes 1–11, one connected graph |
| `quests/` | 6 | five with `follows=`; `hold-the-spine.lute` deliberately without (listed as unanchored) — see "Deliberate imperfections" |
| `lore/` | 2 | `kind: lore` documents (dsl 0.19.0) — the purser's ledger as a `series:` bundle, and the ship's records; see "Lore entries" |
| `components/` | 1 | the Purser's interjection, the only reuse construct in the language |
| `tests/` | 32 | `*.test.yaml` scenario tests, run by `lute test` |
| `world.schema.yaml` | | scalar state, four relations, one Datalog rule, one seed fact |
| `vocabulary.schema.yaml` | | all seven compiler-typed content-vocabulary slots |
| `lute.project.yaml` | | the manifest, including the `identity:` block |

182 content lines, 2,375 words, 15 choices (`lute loc report --project docs/examples/haven`).

## What it is the corpus's first coverage of

Three of these are genuinely first; the fourth is a matter of degree, and the
distinction is kept because a README that oversells is worse than no README.

- **`::end` — first, and still the only.**
  `grep -rl --include='*.lute' '::end' docs/examples` returns `bridge.lute` and
  `shed.lute` and nothing else. (The `--include` is load-bearing: without it the
  same grep also matches `tests/shed-with-module.test.yaml` and this README.)
  Before Haven, no document under `docs/examples/` had ever terminated a walk. Read
  [T5.1 and T5.5](../../superpowers/notes/2026-07-31-haven-drive-test-findings.md)
  before you read `::end` as an *ending*: it is `break` with a label, exactly
  equivalent to falling off the end of the command array, and the two terminals
  here are leaves of the graph by coincidence of `after:` rather than by any
  property the toolchain can see.
- **`identity:` — first, and still the only.** Haven's is the one
  `lute.project.yaml` in the repo that sets `lineId`/`voiceKey` templates, so it
  is the only place the `{prefix}`/`{speaker}`/`{code}` token set is exercised on
  real content. Note that the templates govern only when Haven is compiled as its
  own root; built from `docs/examples`, its scenes take the outer manifest's
  templates. They agree today only because the outer manifest declares none.
- **Scenario tests at scale — 32 of the corpus's 35.** `investigation/` has the
  other three. This is the first suite large enough to say what `lute test` is
  and is not: a good regression harness for authored text and state deltas, and a
  poor specification of the work's logic. Deleting the guard from any lever
  that decides which ending the prologue reaches leaves all 32 green.
- **Derived relations — not first, but first *across documents*.**
  `investigation/world.schema.yaml` and `act1.schema.yaml` both declare
  `derive: true` relations, so the construct is not new here. What is new is the
  distance: `can_halt(C) :- awake(C), knows(C, shed_sequence)` has its premises
  asserted inside `<choice>` arms of episodes 2 and 8 and in a `facts:` seed, and
  its head is gated in six quest documents that assert none of them — up to seven
  episodes upstream. In `investigation`, the one document that reads a derived
  relation is the same document that asserts its base fact.

## Lore entries

`lore/` holds the text the engine looks up rather than plays (dsl 0.19.0,
[`docs/runtime/lore-entries.md`](../../runtime/lore-entries.md)). Each file shows
one piece of the lore surface against the same world schema the scenes use:

- **`purser-ledger.lute` — a series bundle.** The document declares
  `id: haven.purserLedger` and `series: purserLedger`, so its two pages are
  `order` 1 and 2 by position in the file, with no per-entry `order=`. Each
  page **reveals** a fact with a plain `::assert` over the schema's `knows`
  relation — `knows(vesna, manifest)`, then `knows(vesna, true_heading)` — which
  applies on the first read only. Page 2 is **gated on page 1** with
  `when="entry.purserLedger1.read"`, the reserved path the engine sets after a
  presentation.
- **`ship-records.lute` — state-dependent text and a gated bark.** The shed
  plaque selects its text with an ordinary `<match subject="run.shedPressure">`
  (range arms `2..` / `1` / `<otherwise>`). `vesnaManifestBark` is an NPC bark
  attached to `npc.vesna`, eligible only while
  `holds('knows', ['vesna', 'manifest'])` — the fact the ledger (and several scenes)
  reveal.

`lute lore --project docs/examples/haven` prints the resulting map: entries by target and
by series, and for every `knows`/`awake`/`found` fact whether lore, scenes, or
both reveal it (`knows(vesna, manifest)` is `both`; `knows(vesna, true_heading)`
is revealed only by the ledger).

## Running it

```sh
# The checker. Exits 0 with no warnings — none per file on any of the 20
# files, none project-wide.
lute check --project docs/examples/haven

# The 32 scenario tests. Exits 0, 32 passed.
lute test --project docs/examples/haven
lute test --project docs/examples/haven --coverage    # 24 rows (5 branch/hub, 19 match);
                                            # 5 match rows have an unexecuted arm

# The prerequisite graph: 11 scenes over 9 topological layers, and 19 edges —
# 12 scene-to-scene, 5 from a scene to one of the five quests that declare
# `follows=`, and 2 quest-to-quest (`whoWakes` precedes two siblings, one on
# `active` and one on `completed`). After the edges, `holdTheSpine` — the one
# quest without `follows=` — is listed as unanchored.
lute scenario graph --project docs/examples/haven

# Preview one scene. `trace` runs no Datalog fixpoint, so a guard over the
# derived `can_halt` must be seeded — or driven through `lute run` instead.
lute trace docs/examples/haven/scenes/cryobank.lute \
  --project docs/examples/haven --choice whoWakes=wakeToma

# Preview one lore entry on its first read, and the world-narrative map.
lute trace docs/examples/haven/lore/purser-ledger.lute \
  --project docs/examples/haven --entry purserLedger1
lute lore --project docs/examples/haven
```

`check --project docs/examples` (the outer root, which is what CI runs) walks all
twenty of these documents. `lute test --project docs/examples` picks up all 32 of these
tests plus `investigation`'s three.

## Deliberate imperfections

Two things in this tree are wrong on purpose. They are evidence for named
findings, and a reader who "fixes" one deletes the evidence.

1. **`components/purser-interject.component.lute` — a dead `<otherwise>` arm.**
   The component's body is a param-scoped `<match subject="@pressure">` with two arms,
   and it is invoked from exactly one site (`cryobank.lute:14`, `pressure="rising"`).
   `Allocation is nominal.` therefore never plays in this work. Nothing says so:
   `check --project` is clean; the artifact prunes the arm at expansion (compile
   `scenes/cryobank.lute` and the sole `purser` line in it is `Draw exceeds
   projection. …`); `loc export` prunes it too, carrying exactly one entry for
   this component — the same line, with a `source:` naming the component file
   and line; and `lute test --coverage` reports neither an arm row for it,
   because component-internal matches never reach a traced report, nor an
   untested-document entry, because the coverage walk does not treat a
   component body as a document. The arm stays because a one-armed component
   is not a component, and because it is the corpus's only example of the one
   document kind that cannot be tested (**T9.12**).
2. **`quests/hold-the-spine.lute` — the one quest with no `follows=`.** Its five
   siblings all declare one; this one does not, and the file says so in a
   comment. What the omission costs, from `lute scenario graph --project docs/examples/haven`:
   the quest has no topological layer and no edge. The graph holds five quests,
   not six, because `follows=` is the only thing that puts a quest into it. It is
   no longer silently absent, though (dsl 0.21.0 §7a.5): the report lists it
   after the edges, under ``unanchored (no `after` / `follows` — available from
   the start of play; no prerequisites in this graph):``, and `scenario reach
   quest:holdTheSpine` answers ``Unanchored — a quest with no declared `follows`
   edge: available from the start of play; …`` with `follows: (none
   declared) — unanchored: this quest is in no prerequisite graph layer and on
   no edge; it is available from the start of play.` `scenario envelope
   quest:holdTheSpine` still degrades to the defaults-only `D` table plus a note
   offering the project-resolved one if `follows` were declared. The omission
   stays because it is the corpus's only worked example of what the
   connectivity layer does with a bare quest, and because it is honest about the
   story — the coupling can be held the moment somebody who can halt the shed is
   awake, which `start="holds('can_halt', ['toma'])"` already says, so there is no
   route prerequisite to declare (**T4.7**, and the *T4 controller decision*).

Separately, this tree used to trigger 14 project-wide `W-UNPROVEN-RELATIONAL`
warnings — thirteen on quest gates, one on the `when` of the lore bark
`vesnaManifestBark` — each on a correct relational gate the checker declined to
judge, with no discharge path an author could take (**T9.19**). dsl 0.20.0
removed the code: `check-project` now decides every relational query in a
guard as impossible, guaranteed, or possible, and reports only the dead and
the redundant; none of those fourteen gates is either, so all are silent.

`listTheMass` in the purser scene is guarded on `found(ottavio)` and
`knows(ottavio, manifest)`. Episode 6 asserts both on every route to episode 9
within one voyage, but they are `tier: run`: a new run clears them and keeps
`visited()`, so episode 9 can be reached without them. `lute scenario envelope --project
docs/examples/haven --node haven.s01ep09` therefore lists only the seed
`awake(vesna)` under *Guaranteed facts*.

## Reading order

`scenes/wake.lute` (ep01) is the entry point and has no `after:`. From there the
graph is: cryobank (02) → spine-a (03) → {hydroponics (04) | machine-deck (05)} →
stowaway (06) → spine-b (07) → archive (08) → purser (09) → bridge (10), with
shed (11) hanging off spine-b (07) as a leaf that gates nothing.

Three cautions about that sentence. The `{a | b}` is a lie the language cannot
correct: `after:` is a **monotone availability lattice**, so ep04 and ep05 both
unlock at the same instant and nothing prevents visiting both. They are
alternatives in the story and siblings in the graph (**T8.3**). And no choice a
player makes decides which scene comes next — `spine-b`'s three-arm branch is
labelled with intentions, not routes, and says so in a comment (**T8.2**).
And the `archive (08) → purser (09)` arrow overstates: `purser`'s `after:` is
`visited("haven.s01ep07") || visited("haven.s01ep08")`, so ep09 unlocks the instant
ep07 is visited and the archive is optional on the way.
`lute scenario`'s output is the availability lattice, not the story's graph.
