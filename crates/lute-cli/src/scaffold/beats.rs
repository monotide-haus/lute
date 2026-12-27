//! The `beats` template.

use super::File;
use super::readme::readme;
use super::vocabulary::vocabulary_schema;

/// The `beats` template (dsl 0.22.0 §13): the shape the three dogfood games
/// converged on, ready to run. The engine raises occasions (a project
/// plugin's `occasions:` export) and beats — scenes with an `id:` and `on:`,
/// and lore entries with `on=` — answer them; a quest reacts to what they do.
/// The manifest's `defaults:` supplies `luteVersion:`/`uses:`, so no document
/// repeats them. The engine-written clock is `owner: engine`, and the play
/// script writes it with an `engine:` step instead of a fake-engine scene.
/// `plays/` and `tests/` exercise it all: `check --project`, `test` and `play`
/// pass as scaffolded.
pub(crate) fn beats_files() -> Vec<File> {
    let lang = lute_check::LUTE_LANG_VERSION;
    vec![
        File {
            rel: "lute.project.yaml",
            content: format!(
                "\
# Lute project manifest. The `game` profile activates this project's own
# occasions plugin (plugins/game.occasions): the moments the engine raises,
# which beats answer.
pluginsDir: plugins/
defaultProfile: game
profiles:
  game:
    plugins: {{ game.occasions: true }}
# Frontmatter every document inherits: no document repeats
# its language version or its schema imports.
defaults:
  luteVersion: \"{lang}\"
  uses: [world.schema.yaml, vocabulary.schema.yaml]
"
            ),
        },
        File {
            rel: "plugins/game.occasions/plugin.yaml",
            content: "\
# A capability plugin that only declares occasions. Add more files under
# occasions/ as your engine raises more moments.
id: game.occasions
version: 0.1.0
kind: capability
depends: [ { id: lute.core, range: \"^0.0.1\" } ]
exports:
  occasions: occasions/
"
            .to_string(),
        },
        File {
            rel: "plugins/game.occasions/occasions/game.yaml",
            content: "\
# The moments your engine raises. A beat answers one with
# `on:`; `select: first` presents the single best eligible beat. A targeted
# occasion is raised FOR something: `talk`'s targets are `npc.<member>` for a
# member of the `npc` entity kind (world.schema.yaml).
occasions:
  townVisit: { select: first, description: The player arrives in town }
  talk:      { select: first, target: { prefix: npc, entity: npc }, description: The player talks to someone (npc.<name>) }
  dayEnd:    { select: first, description: \"The engine closed the day; run.day is already advanced\" }
"
            .to_string(),
        },
        File {
            rel: "world.schema.yaml",
            content: "\
# The shared world schema, imported by every document through the manifest's
# `defaults: uses:`. Every path carries a `default:` so reads are definitely
# assigned.
state:
  # Written by the engine, read by content: a `::set` of it
  # is an error. `lute play` writes it with an `engine:` step.
  run.day:        { type: int, default: 1, owner: engine }
  user.bond.mara: { type: int, default: 0 }

entities:
  npc:  { members: [mara, tomas] }
  item: { members: [lamp] }

relations:
  # What the player has learned this run.
  knows: { args: [item], tier: run }

# Named conditions, read as `@firstDay`. The shorthand is the CEL body alone;
# its type is inferred (bool).
defs:
  firstDay: \"run.day == 1\"
  trusted:  \"user.bond.mara >= 1\"
"
            .to_string(),
        },
        File {
            rel: "vocabulary.schema.yaml",
            content: vocabulary_schema(),
        },
        File {
            rel: "scenes/town/welcome.lute",
            content: "\
---
kind: scene
id: town.welcome
title: First arrival
# A beat: answers `townVisit`, once per save (`once: user`).
on: townVisit
once: user
priority: 10
---

## The town

::bg{location=\"town\" time=\"day\"}
@narrator: The lamps along the square are lit — all but the one by the door.
"
            .to_string(),
        },
        File {
            rel: "scenes/town/morning.lute",
            content: "\
---
kind: scene
id: town.morning
title: Another morning
# Repeatable (`once: false`) and only after the first day.
on: townVisit
once: false
when: '!@firstDay'
---

## Morning

@narrator: Day {{run.day}}. The square is already awake.
"
            .to_string(),
        },
        File {
            rel: "scenes/town/day-end.lute",
            content: "\
---
kind: scene
id: town.dayEnd
title: Lamps out
on: dayEnd
once: false
---

## Night

@narrator: One by one, the lamps go out.
"
            .to_string(),
        },
        File {
            rel: "scenes/talk/mara-first.lute",
            content: "\
---
kind: scene
id: mara.first
title: Mara by the door
on: talk
target: npc.mara
once: user
priority: 10
---

## Mara

@mara{emotion=\"content\"}: You're new. The lamp by the door has been dark for a week.

<branch id=\"maraAsk\" prompt=\"What do you say?\">
  <choice id=\"lamp\" text=\"Offer to find out why\">
    @mara{emotion=\"delighted\"}: Would you? Tomas keeps the oil. Ask him.
    ::set{ user.bond.mara += 1 }
    ::accept{quest=\"lampOut\"}
  </choice>
  <choice id=\"leave\" text=\"Say nothing\">
    @mara: Suit yourself.
  </choice>
</branch>
"
            .to_string(),
        },
        File {
            rel: "scenes/talk/mara-idle.lute",
            content: "\
---
kind: scene
id: mara.idle
title: Mara, any other time
# The fallback for `talk` at npc.mara: lowest priority, repeatable.
on: talk
target: npc.mara
once: false
---

## Mara

@mara{emotion=\"shy\" when=\"@trusted\"}: Any luck with the lamp?
@mara{when=\"!@trusted\"}: Mm.
"
            .to_string(),
        },
        File {
            rel: "quests/lamp.lute",
            content: "\
---
kind: quest
id: lamp.quests   # this document's id; the quest below is `lampOut`
title: The lamp by the door
---

// No `start`: the quest begins when a scene runs ::accept{quest=\"lampOut\"}.
// `tier=\"run\"`: it belongs to this run — a new run starts it over.
<quest id=\"lampOut\" title=\"The lamp by the door\" tier=\"run\">
  <objective id=\"ask\" title=\"Ask Tomas about the oil\" done=\"holds('knows', ['lamp'])\"/>
  // Judged when the engine raises `dayEnd`.
  <objective id=\"wait\" title=\"Wait for the day to end\" on=\"dayEnd\" done=\"run.day >= 2\"/>
  <on event=\"questComplete\">
    @narrator: By morning the lamp by the door is burning again.
  </on>
</quest>
"
            .to_string(),
        },
        File {
            rel: "lore/tomas.lute",
            content: "\
---
kind: lore
id: lore.tomas
title: Tomas
---

// Entry beats: lore that answers `talk` at npc.tomas. The first applies its
// ::assert on its first read only (`entry.tomasOil.read`).
<entry id=\"tomasOil\" on=\"talk\" target=\"npc.tomas\" category=\"bark\" title=\"Tomas and the oil\" priority=\"10\" when=\"quest.lampOut.state == 'active'\">
  @tomas: Oil? Top shelf. Tell Mara it's the wick, not the oil.
  ::assert{ knows(lamp) }
</entry>

<entry id=\"tomasBusy\" on=\"talk\" target=\"npc.tomas\" category=\"bark\" title=\"Tomas, busy\">
  @tomas: Busy.
</entry>
"
            .to_string(),
        },
        File {
            rel: "plays/first-day.play.yaml",
            content: "\
# One day, end to end:
#   lute play --project . --script plays/first-day.play.yaml
# Each step raises an occasion the way your engine would; an `engine:` step
# writes what the engine owns; `expect:` asserts what happened, and `lute test`
# runs this script alongside tests/.
choose:
  maraAsk: lamp
steps:
  - occasion: townVisit
    expect: { winner: town.welcome }
  - occasion: talk
    target: npc.mara
    expect: { winner: mara.first }
  - occasion: talk
    target: npc.tomas
    expect: { winner: tomasOil, offered: [tomasOil, tomasBusy] }
  - label: the engine closes the day
    engine:
      state: { run.day: { add: 1 } }
  - occasion: dayEnd
  - occasion: townVisit
    expect: { winner: town.morning, notOffered: [town.welcome] }
expect:
  end: complete
  quests: { lampOut: complete }
  state: { run.day: 2, user.bond.mara: 1 }
  facts: [knows(lamp)]
"
            .to_string(),
        },
        File {
            rel: "tests/mara-first.test.yaml",
            content: "\
# A scenario test traces one document against mocks and asserts the outcome:
#   lute test --project .
file: ../scenes/talk/mara-first.lute
choose: { maraAsk: lamp }
expect:
  transcriptContains: [\"Tomas keeps the oil. Ask him.\"]
  state: { user.bond.mara: 1 }
"
            .to_string(),
        },
        File {
            rel: "tests/lamp-quest.test.yaml",
            content: "\
# The quest completes once the lamp is understood and the day has ended.
file: ../quests/lamp.lute
accepts: [lampOut]
facts: [\"knows(lamp)\"]
state: { run.day: 2 }
occasions: [dayEnd]
expect:
  quests: { lampOut: complete }
  transcriptContains: [\"By morning the lamp by the door is burning again.\"]
"
            .to_string(),
        },
        File {
            rel: "README.md",
            content: readme("beats"),
        },
    ]
}
