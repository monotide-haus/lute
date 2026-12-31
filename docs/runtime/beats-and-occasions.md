# Beats and occasions

A narrative game picks its next piece of story at moments of its own: a hub
visit, entering a room, talking to an NPC, a new day, the start of a run. Lute
calls those moments **occasions** and the story pieces that answer them
**beats** (dsl 0.21.0). The engine raises occasions; Lute defines which beats
are eligible and which one wins. The grounding here is `ir::{SceneMeta,
BeatIr, EntryCmd}`, `ProjectIndex.beats`, and the proposals
[`0.21.0.md`](../proposals/scenario-dsl/0.21.0.md) and
[`0.22.0.md`](../proposals/scenario-dsl/0.22.0.md) (entry `once`, target
domains, closing an offered list).

## Occasions

An occasion is **engine vocabulary**: a named moment the engine raises,
optionally *for* a target (`talk` → `npc.vesna`, `roomEnter` → `room.lab`).
Which occasions exist, and when each fires, is the engine's design. A plugin
manifest MAY declare them:

```yaml
occasions:
  townVisit:  { select: first }
  talk:       { select: first, target: { prefix: npc, entity: person } }
  examine:    { select: first, target: true }
  inbox:      { select: all }
  evening:    { select: sequence }
```

- `select: first` (the default) — the engine presents the single winning beat,
  then any eligible `also` beat (below).
- `select: all` — the engine offers every eligible beat, in selection order,
  and the player picks one (or none, below).
- `select: sequence` (dsl 0.23.0 §3) — the engine presents **every** eligible
  beat, one after another, in selection order: a routine followed by the
  day's event.
- `target: true` — the occasion is raised for a target, and a beat may
  restrict itself to one. Targets are any dotted id (shape only).
- `target: { prefix, entity }` (dsl 0.22.0 §8) — a **target domain**: the
  occasion is raised for `<prefix>.<member>`, where `<member>` is a member of
  the project's entity kind `entity` (`entities:` in the schema; any
  `<prefix>.<id>` when the kind is `open:`, its members engine-populated).
  Raise it with targets of that shape: they are the ids every beat target of
  the occasion was checked against.
- `target: { prefix, entity, members: [ids] }` (0.23.1) — a target domain
  narrowed to a **member subset**: the occasion is raised only for
  `<prefix>.<member>` of a listed member. Every listed member must belong to
  `entity` when that kind is closed (`E-BEAT-ATTR` names the stray member,
  with a did-you-mean over the kind's members); under an `open:` kind the list
  itself is the domain. An empty list, or a member listed twice, is a load
  error of the declaration file. The subset narrows every consumer alike:
  beat and objective targets, `lute play` step targets, `lute calendar`
  columns.
- `judge: before` (dsl 0.24.0 §2) — the occasion judges its objectives
  **before** presenting its beats (§Occasions judge objectives below). The
  default `judge: after` keeps the 0.21 order. Use it for a closing moment
  whose beats read the verdict: an epilogue on `chapterEnd` that sees
  `quest.<id>.state` / `failedBy` already settled by the chapter's `on=`
  objectives. Only the judging moves: the `<on>` handler bodies the raise
  answers — the same-named event's and the `questComplete` / `questFailed`
  (and `questActive`) handlers of the transitions it settles — still run
  **after** the beats, so their narration follows the scene that
  establishes it.

Occasion declarations are not in the artifact; they are part of the capability
snapshot (`capabilitySnapshot`), where an occasion's `target` serializes as
`false`, `true`, `{ "prefix", "entity" }`, or `{ "prefix", "entity",
"members" }`. A domain changes the stamp, and so does its member list; a
domain without `members` keeps its 0.22 stamp, and an occasion declared only
with `target: true` / `false` keeps its 0.21 stamp. `judge: before` changes
the stamp; an occasion that never declares `judge:` keeps its 0.23 stamp. An
engine raising an occasion that no resolved plugin declares uses
`select: first`. The checker guarantees every compiled beat names a declared
occasion once any plugin declares one (`E-OCCASION-UNKNOWN`), a scene or
bundle beat target only on an occasion declared with `target: true` or a
domain (`E-BEAT-ATTR`), and, on a domain occasion, only a target inside the
domain (`E-BEAT-ATTR`). An entry beat MAY carry `target` on an occasion
declared without one (dsl 0.24.0 §6): there it is the entry's metadata (what
the entry is about, its lookup key), not a candidate restriction — see
[Selection](#selection).

## Beats in the IR

A **scene beat** is a scene whose envelope carries `meta.beat`:

```ts
type SceneMeta = {
  id: string;
  // … legacy identity, title, extra, plugin …
  beat?: BeatIr;          // absent: the scene is reached by explicit flow only
};

type BeatIr = {
  on: string;             // the occasion this scene answers
  target?: string;        // candidate only when the occasion is raised for this target
  when?: CelPair;         // eligibility, `@def`-expanded
  priority: number;       // resolved; unauthored → 0; higher wins
  once: "run" | "user" | "none" | "day" | "slot" | "week" | `season:${string}`;
                          // unauthored → "run"; "none" is source `once: false`
  also?: true;            // dsl 0.23.0 §3; present only when authored true
  share?: string;         // dsl 0.25.0 §2; the shared-spend key, present only when authored
  targetKind?: TargetKind; // dsl 0.26.0 §5; beside `target: "kind:<kind>"`
  forKind?: ForKind;      // dsl 0.27.0 §3; presented once per member
  spentBy?: CelPair;      // dsl 0.27.0 §5; latches: spent for `once` after it has held (§Spent by condition)
};

type TargetKind = { kind: string; prefix: string; members: string[] };
type ForKind = { kind: string; members: string[] };
```

An **entry beat** is an `entry` record (`lore-entries.md`) that carries `on`:

```ts
type EntryCmd = {
  // … id, target, category, title, series, order, when, body …
  on?: string;            // the occasion this entry answers
  priority?: number;      // absent → 0
  once?: "run" | "user" | "day" | "slot" | "week" | `season:${string}`; // dsl 0.22.0 §7; absent: repeatable
  share?: string;         // dsl 0.25.0 §2; only beside `once`
  targetKind?: TargetKind; // dsl 0.26.0 §5
  forKind?: ForKind;      // dsl 0.27.0 §3
  spentBy?: CelPair;      // dsl 0.27.0 §5; the entry then always carries `once` ("run" unless written)
};
```

An entry beat's candidate target is its ordinary `target` — on an occasion
declared with a target; on one declared without, the `target` is metadata
and the entry answers every raise (dsl 0.24.0 §6) — and its
eligibility is its ordinary `when` plus its `once` (or its `spentBy`).
Re-presentation is an entry's nature, so without `once` an entry beat is never
spent, as in 0.21. With `once` (dsl 0.22.0 §7) and no `spentBy` it is spent by
its own read flags (`lore-entries.md`), not by a presentation record:

- `once: "run"` — not eligible while `entry.<id>.read` is true (read this
  run; a run start resets it);
- `once: "user"` — not eligible once `entry.<id>.everRead` is true (read in
  any run; never reset).
- `once: "day"` / `"slot"` / `"week"` / `"season:<name>"` — spent by the
  engine's presentation position instead, as for a scene beat (below).

The flags are set by any first read, so an entry the engine presented by
looking it up (its `target`, `category`) spends its `once` too. A `spentBy`
entry is not spent by being read: its `once` is only the period of its latch
(§Spent by condition).

A **bundle beat** (dsl 0.23.0 §4) is a `beat` record of a lore artifact: a
scene-like beat written as `<beat>` in a lore document, beside other beats and
entries. Like an `entry` record, it heads its own addressing unit, and its
body segment follows it:

```ts
type BeatCmd = {
  kind: "beat";
  family: "declaration";
  position: Position;
  id: string;             // canonical: `<document id>.<beat id>`
  on: string;
  target?: string;
  title?: string;
  titleLineId?: string;   // `<id>.title`
  when?: CelPair;         // eligibility, `@def`-expanded
  priority: number;       // resolved; unauthored → 0
  once: "run" | "user" | "none" | "day" | "slot" | "week" | `season:${string}`; // unauthored → "run"
  also?: true;
  share?: string;         // dsl 0.25.0 §2
  targetKind?: TargetKind; // dsl 0.26.0 §5
  forKind?: ForKind;      // dsl 0.27.0 §3
  spentBy?: CelPair;      // dsl 0.27.0 §5
  after?: string;         // dsl 0.25.0 §3: raw `after=`, a scene `after:`'s grammar
  body: Position;         // first record of the body segment
};
```

The canonical `id` is the beat's `ProjectIndex.beats` row id, its key in the
presentation record, and its `visited()` key. The body segment runs from
`body` to the next `entry` or `beat` record, or the end of the artifact, and
holds what a scene section holds (lines, choices, hubs, matches, staging,
writes). A bundle beat is otherwise a **scene beat**: its eligibility is its
`after=` (dsl 0.25.0 §3; the artifact's `prereqEdges` carries the same text
in a row whose `node` is the beat's `id`), its `when`, and its `once` against
the presentation record (or its `spentBy`).

`ProjectIndex.beats` (`lute compile --project`) lists every beat in the project so
an engine can build its `occasion → candidates` table without loading every
artifact:

```ts
type IndexBeat = {
  id: string;             // the scene's meta.id, the entry id, or a bundle beat's canonical id
  kind: "scene" | "entry" | "bundle";
  document: string;       // the owning documents[].path
  on: string;
  target?: string;
  priority: number;       // resolved (unauthored → 0)
  once?: "run" | "user" | "none" | "day" | "slot" | "week" | `season:${string}`; // scene rows: always; entry rows: the authored `once`, absent = repeatable
  when?: string;          // dsl 0.23.0 §1: the beat's condition, `@def`-expanded
  title?: string;         // dsl 0.23.0 §11: scene `title:`, entry or bundle beat `title=`
  share?: string;         // dsl 0.25.0 §2: the shared-spend key
  targetKind?: TargetKind; // dsl 0.26.0 §5: a `target: "kind:<kind>"` beat's members
  forKind?: ForKind;      // dsl 0.27.0 §3: a `for` beat's members
  spentBy?: string;       // dsl 0.27.0 §5: the spend condition, `@def`-expanded
};
```

Rows also carry `when` (the raw condition after `@def` expansion) and `title`
(a scene's `title:`, an entry's or bundle beat's `title=`), each omitted when
absent (dsl 0.23.0 §1, §11), so a tool can list the beats and an engine can
label a `select: all` menu without loading every artifact.

Rows are in **document order**: documents in `documents` (path) order, beats
in declaration order within each. That order is the selection tiebreak below.
An engine that does not read the index MUST reproduce the same order.
`beats` is omitted from an index whose project declares no beat.

## Selection

When the engine raises occasion `O`, optionally for target `T`:

1. **Candidates** are the beats with `on == O` that answer `T`. A beat without
   `targetKind` answers when its `target` is absent or equal to `T`, so an
   occasion raised without a target has only untargeted candidates. A **kind
   target** (dsl 0.26.0 §5: `target: "kind:<kind>"`, resolved into
   `targetKind`) answers when `T` is `<targetKind.prefix>.<member>` of a
   listed member; that member is bound as `occasion.target` while the beat is
   judged and presented. A **`for` beat** (dsl 0.27.0 §3, `forKind`, on an
   untargeted `select: sequence` occasion) is one candidate per member of
   `forKind.members`, in that order, each judged, presented and spent for its
   own member, bound the same way. On an occasion declared **without** a
   target (`target: false` or absent), a beat's `target` restricts nothing: it
   can only be an entry's metadata there (dsl 0.24.0 §6), and that entry is a
   candidate at every raise. An occasion no plugin declares keeps the 0.21
   rule (a target restricts).
2. A candidate is **eligible** when all of these hold:
   - a scene beat's `after:` (or a bundle beat's `after=`, dsl 0.25.0 §3)
     holds — the parsed `formula` of the artifact's `prereqEdges` row whose
     `node` is the beat's `id`, evaluated as it is for any scene (`quest-lifecycle.md`); an entry
     has no `after:`;
   - its `when` is absent or evaluates true against live state and facts
     (`evalSlot(when.cel, when.expr, …)`, `execution-model.md`) at the moment
     the occasion is raised (a `select: sequence` beat again at its turn,
     step 4);
   - a beat without `spentBy` has not spent its `once`. A scene or bundle
     beat: `run` — not yet presented this run; `user` — never presented;
     `none` — never spent. An entry beat: `run` — `entry.<id>.read` is false;
     `user` — `entry.<id>.everRead` is false; absent — never spent. For either
     kind, `day` / `slot` / `week` (`state-lifecycle.md` §clock) — not
     presented since the current clock day / slot / week began;
     `season:<name>` — not presented since the season last opened
     (`state-lifecycle.md` §seasons). A `for` beat's `once` is spent per
     member. A beat with a `share` key (below) is also spent while its key is;
   - a `spentBy` beat is not latched and its condition does not hold now
     (§Spent by condition).
3. Eligible beats are **ordered by `priority` descending**. At equal priority a
   beat without `targetKind` comes before a kind beat, and a sub-kind's beat
   (its members a strict subset) before its parent kind's; whatever is left
   keeps `ProjectIndex.beats` order, a `for` beat's members in member order.
   Scene, entry and bundle beats on the same occasion compete in one list.
4. `select: first` presents the first eligible beat that is not `also` (the
   **winner**), then every eligible `also` beat in selection order (dsl 0.23.0
   §3). `select: sequence` presents every eligible beat in selection order, and
   judges each later beat again just before its turn (dsl 0.28.0): once an
   earlier beat of the raise has played and the quests have settled, step 2 is
   applied again to the next candidate. A beat an earlier one made ineligible
   is skipped, and one it made eligible plays. The project's `terminal:` and
   the occasion's `raisedWhen` stay as decided at the raise.
   `select: all` offers the ordered list and presents the one the player
   picks. Beats offered but not picked are not presented and spend nothing.
   The player may also close the list without picking (dsl 0.22.0 §10): then
   nothing is presented or spent, and the occasion still judges its
   objectives (below).
5. **No eligible beat** — the occasion passes with no story, and the engine's
   default behavior for that moment applies.

The engine keeps the presentation record a scene or bundle beat's `once`
reads. The run record resets with the **run** tier and the user record persists
with the **user** tier (`state-lifecycle.md`); both are keyed by the beat's
`id`, a `for` beat's by `<id>@<member>`. Content never reads or writes them.
An entry beat's `once` reads the entry's read flags instead, which the engine
already keeps (`lore-entries.md`). A `for` entry's are per member: the
reference runtime keeps an engine-internal `entry.<id>.readFor.<member>` for
`once: run` (`entry.<id>.read` holds once any member was read) and records
`once: user` under `<id>@<member>`.

### Spent by condition: `spentBy`

A `spentBy` beat (dsl 0.27.0 §5) is spent by its condition, never by being
presented or read. The condition **latches**: from the first settled world in
which it holds, the beat stays spent for its `once` period, even if the
condition turns false again (dsl 0.28.0). The period is `run` unless written,
and the IR carries it in `once`:

| `once` | the beat stays spent |
| --- | --- |
| `run` | until a new run |
| `user` | for good |
| `day` / `slot` / `week` | while the clock stays in the day / slot / week the condition held in |
| `season:<name>` | until the season next opens |

A settled world is one where the quest lifecycle has reached its fixpoint
(`quest-lifecycle.md`); an engine checks every `spentBy` beat there, never
between two passes of a settle, and records each one that holds. A kind beat
or `for` beat is checked and latched per member, with `occasion.target` bound
to it. An undecided condition latches nothing. When a new run starts the clock
over, the `day` / `slot` / `week` latches go with it.

**Shared spends** (dsl 0.25.0 §2). Beats that stand for one event in several
places carry the same `share` key (project-wide; scene, entry and bundle
beats alike). Presenting any beat of a key (an entry: reading it) spends
**every** beat of the key for their `once` period, exactly as if each had
been presented: the engine records the spend under every member's `id` in
the run / user presentation record, and for `once: "day"` / `"slot"` at the
current clock position. A shared entry is then spent although its own read
flags stay false. The checker guarantees every beat of a key writes the
same `once`, and never `false` (`E-BEAT-ATTR`).

Selection is deterministic: for the same state, facts, and presentation
record, every engine picks the same beat. An engine MAY layer its own policy
on top — weighted randomness, cooldowns — but that policy is the engine's, and
the reference tooling implements exactly the order above.

```ts
type Presented = {
  run: Set<string>;                    // spend keys
  user: Set<string>;
  period: Map<string, ClockPosition | undefined>;  // where each key was last spent: day, slot, week, season
  latched: Map<string, ClockPosition | undefined>; // `spentBy` conditions that have held
};

// One beat, and the member it is judged and presented for (a kind beat's or a
// `for` beat's).
type Candidate = { beat: IndexBeat; member?: string };

// `once` is spent per member only by a `for` beat; a `spentBy` latch is kept
// per member for a kind beat too.
const spendKey = ({ beat, member }: Candidate) =>
  beat.forKind ? `${beat.id}@${member}` : beat.id;
const latchKey = ({ beat, member }: Candidate) =>
  member === undefined ? beat.id : `${beat.id}@${member}`;

function candidates(index: ProjectIndex, occasion: string, target: string | undefined): Candidate[] {
  return index.beats.flatMap((beat): Candidate[] => {
    if (beat.on !== occasion) return [];
    if (beat.targetKind) {
      const { prefix, members } = beat.targetKind;
      const member = members.find((m) => target === `${prefix}.${m}`);
      return member === undefined ? [] : [{ beat, member }];
    }
    if (beat.target !== undefined && beat.target !== target &&
        // dsl 0.24.0 §6: an entry's metadata target
        declaredOccasion(occasion)?.target !== false) return [];
    if (beat.forKind) return beat.forKind.members.map((member) => ({ beat, member }));
    return [{ beat }];
  });
}

// §Selection step 3; a stable sort over `candidates()` order.
declare function selectionOrder(cands: Candidate[]): Candidate[];

function raise(index: ProjectIndex, occasion: string, target: string | undefined,
               state, facts, presented: Presented) {
  const select = declaredOccasion(occasion)?.select ?? "first";
  const ordered = selectionOrder(candidates(index, occasion, target));
  const eligible = ordered.filter((c) => isEligible(c, state, facts, presented));
  const play = (c: Candidate) => {
    present(c, state, facts, presented);
    settleQuests(state, facts); // every presentation is an evaluation instant, quest-lifecycle.md
    observeSpentBy(index, state, facts, presented); // the settled world
  };
  if (select === "all") {
    const chosen = playerPicks(eligible); // undefined: the player closed the list
    if (chosen) play(chosen);
  } else if (select === "sequence") {
    let played = false;
    for (const c of ordered) {
      // Judged at the raise until a beat has played, then again at its turn.
      if (played ? isEligible(c, state, facts, presented) : eligible.includes(c)) {
        play(c);
        played = true;
      }
    }
  } else {
    // alsoOf: a scene's meta.beat.also, a bundle beat's `also`; an entry never
    const winner = eligible.find((c) => !alsoOf(c.beat));
    if (winner) play(winner);
    eligible.filter((c) => alsoOf(c.beat)).forEach(play);
  } // no eligible beat: the occasion passes with no story, engine default
  judgeObjectives(occasion, state, facts); // objectives with `on`, quest-lifecycle.md
}

function isEligible(c: Candidate, state, facts, presented: Presented) {
  const { beat, member } = c;
  const { when, spentBy } = beatDecl(beat); // meta.beat, or the `entry` / `beat` record
  bindOccasionTarget(member); // `occasion.target` in `when` and `spentBy`
  const holds = (p: CelPair) => truthy(evalSlot(p.cel, p.expr, state, facts));
  if (spentBy) {
    // Still inside the `once` period of the latch, or holding now.
    if (stillLatched(beat.once, latchKey(c), state, presented) || holds(spentBy)) return false;
  } else {
    const key = spendKey(c);
    if (beat.once === "run" && presented.run.has(key)) return false;
    if (beat.once === "user" && presented.user.has(key)) return false;
    if (beat.kind === "entry") {
      const read = beat.forKind ? `entry.${beat.id}.readFor.${member}` : `entry.${beat.id}.read`;
      if (beat.once === "run" && state.get(read)) return false;
      if (beat.once === "user" && !beat.forKind && state.get(`entry.${beat.id}.everRead`)) return false;
    }
    if (spentThisPeriod(beat.once, key, state, presented)) return false; // day, slot, week, season
  }
  if (beat.kind !== "entry" && !afterHolds(beatArtifact(beat), beat.id, state, facts)) return false;
  return !when || holds(when);
}

// Run on every settled world, the first one included.
function observeSpentBy(index: ProjectIndex, state, facts, presented: Presented) {
  for (const beat of index.beats) {
    const { spentBy, once } = beatDecl(beat);
    if (!spentBy) continue;
    for (const member of (beat.forKind ?? beat.targetKind)?.members ?? [undefined]) {
      const key = latchKey({ beat, member });
      if (stillLatched(once, key, state, presented)) continue;
      bindOccasionTarget(member);
      if (truthy(evalSlot(spentBy.cel, spentBy.expr, state, facts))) {
        presented.latched.set(key, clockPosition(state));
      }
    }
  }
}

// dsl 0.25.0 §2: the beats one presentation spends — every beat of its key.
const spentTogether = (beat: IndexBeat) =>
  beat.share ? index.beats.filter((b) => b.share === beat.share) : [beat];

function present({ beat, member }: Candidate, state, facts, presented: Presented) {
  const keys = spentTogether(beat).map((b) => spendKey({ beat: b, member }));
  const record = () => {
    for (const key of keys) {
      presented.run.add(key);
      presented.user.add(key);
    }
  };
  const recordPeriod = () => {
    for (const key of keys) presented.period.set(key, clockPosition(state));
  };
  if (beat.kind === "entry") {
    presentEntry(entryRecord(beat.id), member, state, facts); // lore-entries.md: sets read / everRead
    if (beat.share || beat.forKind) record();
    recordPeriod();
    return;
  }
  record();
  recordPeriod();
  run(beatArtifact(beat), member, state, facts);             // execution-model.md
}
```

## Presentation

Presenting a **scene beat** runs the scene: its artifact's command stream from
the first record, exactly as any other scene (`execution-model.md`).

Presenting an **entry beat** follows the entry rules (`lore-entries.md`): its
body runs against live state, and its `set` / `assert` / `retract` records
apply only on the first read in a run, after which the engine sets
`entry.<id>.read = true` and `entry.<id>.everRead = true`.

Presenting a **bundle beat** is presenting a scene beat: the engine adds its
canonical id to the presentation record (so `visited('<document id>.<beat
id>')` holds from then on), then runs its body segment — from `body` to the
next `entry` or `beat` record — exactly as a scene's command stream runs
(`execution-model.md`): choices, hubs, and matches select, staging plays, and
every `set` / `assert` / `retract` applies (there is no first-read rule).
`scene.*` state is fresh for each presentation, as for a scene.

Every beat an occasion presents is presented in full, spends its own `once`
(a `spentBy` beat does not: its condition spends it),
and is followed by a quest settle before the next one begins: a `select:
sequence` routine and the day's event, or a `select: first` winner and the
`also` beats riding along, are each an evaluation instant for quest
lifecycles (`quest-lifecycle.md`). A `::end` ends the presentation it runs in
(its settle still runs); the occasion's other presentations and judging go on.

An `also` beat (`also: true` in a scene's frontmatter, or a bundle beat's
`also`, dsl 0.23.0 §3) is a side remark: it never competes for the win and
never replaces the main beat. It is presented after the winner when it is
eligible — and when no main beat is eligible at all. `also` means something
only on a `select: first` occasion; on `select: all` or `sequence` every
eligible beat is already offered or presented, so there it is `E-BEAT-ATTR`.
An entry beat cannot ride along (`<entry also>` is `E-BEAT-ATTR`).

## Occasions judge objectives

An occasion also judges quest objectives that name it (dsl 0.21.0 §7a.2): an
`ObjectiveEntry` with `on` is evaluated only when its occasion is raised
while its quest is `active` (`quest-lifecycle.md`). Raising an occasion
therefore does two things, by default in this order: select and present a
beat as above, then answer the raise in every active quest and settle those
quests. An occasion declared `judge: before` (dsl 0.24.0 §2) swaps the two:
it answers the raise and settles the quests first, then selects its beats —
whose `when` and bodies therefore read the judged quests. The handler
bodies that raise fires (below, and each lifecycle transition's) are held
and run after the beats, in the order they fired; each one's `when` is
decided where it fired, and the quests settle again after them (so the
objectives judged at that raise do not read what those handlers write, as
they do under `judge: after`). Answering the raise
is itself two steps, in this order (0.23.1): when a world event of the same
name is declared, the engine fires it — every active quest's `<on event>`
handler for that name runs, once — and then every active quest's objectives
with that `on` are evaluated, so an objective can read what the handler
wrote. A handler without `target` answers every raise of its event; an
`<on event="E" target="T">` (dsl 0.24.0 §2, `OnCmd.target`) runs only when
`E` is raised **for `T`** — the beat target rule — never for a plain world
event nor for a raise for another target. An occasion referenced only by
objectives or same-named handlers is still raised — with no beat to present,
only the answering step runs, and so does a `select: all` list the player
closed without picking. An occasion never fires a quest lifecycle event
(`questActive`, `questComplete`, `questFailed`). An objective's occasion is
checked against the vocabulary exactly as a beat's `on`
(`E-OCCASION-UNKNOWN`, `E-BEAT-ATTR`). An objective without `target` is
judged whenever its occasion is raised, whatever the target. An objective
with `target=` (dsl 0.23.0 §2) follows the beat target rule: it is judged only
when the occasion is raised for that target. Its target — and an `<on>`
handler's — is checked like a beat's: `E-BEAT-ATTR` when it is not a quoted
dotted id, names no occasion, sits on an occasion that takes no target, or
lies outside the occasion's domain.

## Static guarantees

An artifact that compiled cleanly carries these guarantees:

- `on` is an identifier, `target` a dotted id or `kind:<kind>`, `priority` an
  integer, a scene or bundle beat's `once` one of the `BeatIr` values above and
  an entry beat's absent or one of the `EntryCmd` values; beat keys never
  appear without `on` (`E-BEAT-ATTR`).
- `also` is `true` or `false`, and appears only on a scene or bundle beat of a
  `select: first` occasion (`E-BEAT-ATTR`).
- `share` (dsl 0.25.0 §2) is an identifier, written only beside an authored
  `once` that is not `false`, and every beat of one key declares the same
  `once` (`E-BEAT-ATTR`, the last one at `check --project`).
- A bundle beat's `after=` (dsl 0.25.0 §3) parses under the scene `after:`
  grammar (`E-CONN-PROFILE`) and names known nodes (`E-CONN-UNKNOWN-NODE`,
  `check --project`); it is a scenario edge as a scene's `after:` is.
- `on` names a declared occasion whenever any resolved plugin declares
  occasions (`E-OCCASION-UNKNOWN`), and a `target` of a domain occasion is
  `<prefix>.<member>` of that domain (`E-BEAT-ATTR`).
- A beat's `when` is not provably always false (`E-BEAT-UNREACHABLE`), and it
  never reads the scene's own `scene.*` state, which does not exist until the
  scene runs.

Three `check --project` warnings are advisory. `W-BEAT-SHADOWED` names a
`select: first` beat that an earlier-ordered, always-eligible, never-spent
beat (a scene with `once: false`, an entry without `once`) on the same
occasion and target beats every time — and (dsl 0.24.0) an untargeted beat on
an occasion whose target domain is closed when, on every target of the
domain, such a beat for that target beats it. `W-BEAT-PRIORITY-TIE` names
beats on one `select: first` occasion, either untargeted or for the same
target, with equal priority and eligibilities not provably exclusive, whose
winner therefore falls to `ProjectIndex.beats` order. A beat's eligibility
there is its `when` and its `once` (an entry's `once="user"` requires
`!entry.<id>.everRead`, `once="run"` `!entry.<id>.read`, a scene's or bundle
beat's `once: user` `!visited('<id>')` — for a shared beat, every flag of its
key, dsl 0.25.0 §2), and a `holds(A)` of a derived atom
whose every rule is ground and `cel()`-only stands for its rules' guards.
Both ignore `also` beats, which never compete for the win: an `also` beat is
never shadowed, never shadows, and never ties. `W-BEAT-ONCE-RUN-USER` names a
beat whose `once` is defaulted to `run` and whose `when` reads only user-tier
state (`user.*`, `entry.<id>.everRead`, `quest.<id>.*` of a quest without
`tier="run"`, `holds` / `count` of a `tier: user` relation), so once it holds
it replays every run; an authored `once: run` (an entry's `once="run"`)
acknowledges that and silences it, and a `prev.run.*` read counts as run
history, not user state.

## Reference tooling

- `lute play --project <dir> --script <play.yaml>` walks a playthrough as a sequence of
  raised occasions: for each step it computes the candidates and their
  verdicts, presents the winner and its eligible `also` beats (every eligible
  beat on a `select: sequence` occasion, or the step's `pick` on a `select:
  all` occasion; `pick: none` closes the list), runs each with the reference
  runner, and advances every quest lifecycle as `lute run` does after each
  presentation, so `when` conditions over `quest.*` and `after: completed(…)`
  see real progress; a step's occasion also judges the objectives that name
  it, for the step's `target`. A step target outside the occasion's target
  domain is a usage error with a did-you-mean, and so is `pick:` on a
  `select: sequence` occasion. A step's `expect: { presented: [ids] }` matches
  the ids presented, in order.
  `--json` answers with the same transcript as `data`
  ([0.54.0 §2](../proposals/scenario-dsl/0.54.0.md#2-the-answer)): `presented`
  is a step's first presentation and `then`
  lists the rest in order. A candidate or presentation that rides along
  carries `also: true`.
  On a `judge: before` occasion the quest transitions its raise made print
  under the step header, before the candidates (`--json`: the step's
  `judgedBefore`, while its `quests` are the ones after the presentations);
  the handler bodies that raise fired print after the presentations.
- In `lute play`, a `::end` ends only the presentation (or quest handler) it
  runs in; the playthrough goes on with the next step. A step `end: true`
  ends the playthrough: exit 0, and every later step is listed as skipped
  (`skipped: [{ step, label }]` in `--json`). The transcript prints staging as
  authored (`::bg{…}`, `::actor{…}`, a plugin directive by its own name); `--ir`
  prints the lowered records instead, compiler-injected ones included.
- `lute calendar --project <dir> --script <play.yaml>` starts every cell from the
  script's save with its steps replayed as `lute play` plays them; `--until
  <step number | label>` stops before that step. An axis
  `quest.<id>.state=…` seeds the quest's status (an `unset`/`active` seed
  drops the route's objective progress), `holds(<fact>)=true,false` asserts or
  retracts a base fact, and an axis the calendar cannot apply (another
  `quest.*` path, a derived fact) is a usage error. `--filter <cel>` keeps only
  the cells where the condition holds after the axes are applied and quests
  settle — independent axes otherwise combine into saves no run reaches. A
  targeted occasion gets one column per target its beats name (or per
  `--target`), never the unanswered rest of its declared domain.
- `lute calendar` axes (dsl 0.24.0): besides a declared state path,
  `quest.<id>.state`, `quest.<id>.objectives.<oid>.done` and
  `holds(<fact>)`, an axis `visited('<id>')=true,false` puts a scene or
  bundle-beat id in or out of the save's visited set (what `after:` and CEL
  `visited()` read; an unknown id is a usage error with a did-you-mean). An
  axis of none of these kinds is a usage error that lists them.
  `--occasion-axes <name>=<axis>[=<value>],…` varies only the named axes for that
  occasion: it is evaluated in the cells where every other axis is at its
  first value (or the named `=<value>`) and left out elsewhere — blank in
  the text grid, no result in `--json`, no row in `--format csv` — so an occasion
  the engine raises once per day (`--occasion-axes dayEnd=run.day`) is read once per day.
  `--relation <relation>` (repeatable) shows, per cell, the facts of that
  relation that hold once the cell has settled (the runner's fixpoint): a
  table with a row per first argument and a column per cell in text, a
  per-cell `facts` map in `--json`, a `facts:<relation>` column in `--format csv`.
  After the beats never eligible in any cell, the report lists the beats
  eligible in some cell but presented in none, with what was presented over
  them (`?` where an unknown `when` decided the cell) — `neverPresented`
  with `beatenBy` in `--json`, a second table after a blank line in `--format csv`.
- `lute scenario graph --project <dir>` draws every bundle beat as a node
  `beat(<doc>.<beat>)` — an entry node, or (dsl 0.25.0 §3) the dependent of
  the edges its `after=` draws; `scenario reach|envelope` accept its
  canonical id, bare or `beat:`-prefixed. A scene or bundle beat without
  `after` whose `when` has a `visited('<id>')` conjunct is listed as
  unanchored — the conjunct gates it but draws no edge — with the `after`
  that would (`unanchoredHints` in `--json`).
- `lute beats` shows a beat's `share` key in its `once` column (`day, share
  solWarm`; `share` in `--json`), and `lute play` / `lute calendar` spend the
  whole key at a presentation: a sibling reads `once: day — share: solWarm
  already spent today by <id>`.
- `lute trace` / `lute run` raise occasions for a quest walk with the mock
  key `occasions: [runEnd]` or `--occasion runEnd` (repeatable), applied in
  order after the walk settles. A raise for a target is written
  `<occasion>@<target>` (`occasions: [talk@npc.maud]`, `--occasion
  talk@npc.maud`); it judges the objectives on that occasion whose `target`
  is absent or equal to it.
- `lute trace <lore.lute> --beat <id>` and `lute run <lore artifact> --beat
  <id>` present one bundle beat by its local or canonical id, outside any
  selection: `when` is evaluated and shown on the beat's head, not enforced,
  together with its `after=` over the mocked `visited:` and quest states
  (dsl 0.25.0 §3),
  and the body runs as a scene's (a mock's `choose:` picks). An unknown id is
  `E-TRACE-BEAT` (`trace`, exit 1) or a usage error (`run`, exit 2).
