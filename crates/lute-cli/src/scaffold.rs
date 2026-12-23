//! `lute init` / `lute new` — project and document scaffolding.
//!
//! Every generated artifact is designed to pass the checker CLEAN: `lute init`
//! output survives `lute check --project <dir>` (and the `beats` and
//! `investigation` templates' `lute test` and `lute play` as well), and `lute
//! new` output survives `lute check --project` of the project it lands in
//! (modulo the advisory an accept-driven `lute new quest` stub carries until
//! a scene `::accept`s it). Frontmatter stamps the
//! current [`lute_check::LUTE_LANG_VERSION`] unless the manifest's
//! `defaults:` already supplies `luteVersion:`, so no `W-LUTE-VERSION-STALE`
//! fires, and every read state path carries a `default:` so definite
//! assignment holds without a cross-scene envelope.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::envelope::{self, emit_report, outputs, CliError, Outcome};
use lute_check::ident_from_name;
use lute_load::{build_input, manifest_context};
use lute_manifest::project::MetaDefaults;

/// One scaffolded file: a path RELATIVE to the target directory and its
/// verbatim contents.
struct File {
    rel: &'static str,
    content: String,
}

/// The `lute.project.yaml` of the `minimal` template — a
/// core-only profile (no plugins), so each document resolves against the
/// built-in `lute.core` snapshot. The default `voiceKey` already carries
/// `{prefix}` (dsl 0.22.0 §11), so no `identity:` block is needed.
fn project_manifest() -> String {
    "\
# Lute project manifest — core-only profile (no plugins). Every document under
# this directory resolves against the built-in `lute.core` capability snapshot.
defaultProfile: core
profiles:
  core:
    plugins: {}
"
    .to_string()
}

/// The starter content vocabulary shared by every template (dsl 0.9.0 D-F).
///
/// The compiler declares the seven vocabulary SLOTS and ships NO members
/// (`lute_manifest::core::load_core_snapshot`), so using any of them is
/// `E-DOMAIN-UNKNOWN` until a project declares its own. That default has to
/// live SOMEWHERE for a fresh project to check clean, and here — in a
/// scaffolded file the author owns — is the only place it can live without
/// baking a genre into the binary: editing this file is an edit, whereas
/// repudiating a compiled-in member list is a fight.
///
/// All seven slots are filled, not just the ones the starter scene happens to
/// use: a half-filled vocabulary would hand a fresh project an
/// `E-DOMAIN-UNKNOWN` the first time an author reached for `::music` or
/// `::vfx`, which is exactly the first contact this file exists to prevent.
fn vocabulary_schema() -> String {
    "\
# Your project's content vocabulary.
#
# Lute's compiler ships NO members — a general authoring tool should not decide
# what emotions your characters have. This file is yours to edit; the starter
# set below is a convention, not a rule.
#
# `action` must declare `exits:` (which members end a character's presence on
# stage) and `anchor` must declare `default:` (the member used when a `::actor`
# omits it). The compiler reads those instead of guessing from names.
enums:
  emotion: [neutral, surprised, delighted, shy, content, angry, sad]
  anchor:
    members: [left, center, right]
    default: center
  action:
    members: [fadeInUp, sway, lean, idle, fadeOut, hide]
    exits: [fadeOut, hide]
  # The four remaining slots, typed by the staging directives (`::music`,
  # `::vfx`, `::actor`). Declared up front so reaching for one is an edit to
  # THIS list rather than an `E-DOMAIN-UNKNOWN`.
  mood: [peaceful, tense, romantic, sad, upbeat]
  volume: [silent, quiet, normal, loud, full]
  musicPlayback: [start, change, stop, resume, fadeOut]
  vfxType: [whiteOut, blackOut, rain, snow, leaves, petals, raindrop]
"
    .to_string()
}

/// The `minimal` template: one entry scene over a tiny scalar schema, with
/// `id:` identity (the shape `lute new scene` writes, so a fresh project never
/// mixes identity conventions) and one passing scenario test in `tests/`.
fn minimal_files() -> Vec<File> {
    vec![
        File {
            rel: "lute.project.yaml",
            content: project_manifest(),
        },
        File {
            rel: "world.schema.yaml",
            content: "\
# Minimal shared world schema. Imported by scenes via
# `uses: ../world.schema.yaml`. Every path carries a `default:` so each read is
# definitely assigned even in a standalone single-file `lute check`.
state:
  run.greeted: { type: bool, default: false }
"
            .replace("{lang}", lute_check::LUTE_LANG_VERSION),
        },
        File {
            rel: "vocabulary.schema.yaml",
            content: vocabulary_schema(),
        },
        File {
            rel: "scenes/opening.lute",
            content: "\
---
kind: scene
luteVersion: \"{lang}\"
id: opening
title: Opening
uses:
  - ../world.schema.yaml
  - ../vocabulary.schema.yaml
---

## Opening

@narrator{emotion=\"delighted\"}: Welcome to your new Lute project.
::set{ run.greeted = true }
@narrator{when=\"run.greeted\"}: Edit this scene, then run `lute check --project .`.
"
            .replace("{lang}", lute_check::LUTE_LANG_VERSION),
        },
        File {
            rel: "mocks/playthrough.yaml",
            content: "\
# Trace mock. `file:` names the document this mock previews,
# resolved against this file. Preview with:
#   lute trace scenes/opening.lute --mock mocks/playthrough.yaml
file: ../scenes/opening.lute
state:
  run.greeted: false
"
            .replace("{lang}", lute_check::LUTE_LANG_VERSION),
        },
        File {
            rel: "tests/opening.test.yaml",
            content: "\
# Scenario test. Run every test in the project with:
#   lute test --project .
# `file:` is resolved against THIS file, so a test in tests/ names its scene
# as ../scenes/<name>.lute.
file: ../scenes/opening.lute
expect:
  transcriptContains: [\"@narrator: Welcome to your new Lute project.\"]
  state: { run.greeted: true }
  end: complete
"
            .to_string(),
        },
        File {
            rel: "README.md",
            content: readme("minimal"),
        },
    ]
}

/// The `investigation` template: a small whodunit on the `beats` skeleton
/// (manifest `defaults:`, an occasions plugin, beats with `id:`, lore, a
/// quest, `plays/` and `tests/`). The engine raises `arrive`, the targeted
/// `examine` (evidence, `item.<member>`) and `interview` (suspects,
/// `npc.<member>`), and `accuse`. Evidence lore `::assert`s base facts; the
/// schema's rules DERIVE the conclusions, with stratified negation (a
/// suspect is cleared by an alibi unless evidence contradicts it); the
/// accusation's choices are guarded by those derived facts, and the quest
/// is accept-driven. `check --project`, `test` and `play` pass as scaffolded.
fn investigation_files() -> Vec<File> {
    let lang = lute_check::LUTE_LANG_VERSION;
    vec![
        File {
            rel: "lute.project.yaml",
            content: format!(
                "\
# Lute project manifest. The `case` profile activates this project's own
# occasions plugin (plugins/case.occasions): the moments the engine raises
# while the detective works, which beats and lore entries answer.
pluginsDir: plugins/
defaultProfile: case
profiles:
  case:
    plugins: {{ case.occasions: true }}
# Frontmatter every document inherits: no document repeats
# its language version or its schema imports.
defaults:
  luteVersion: \"{lang}\"
  uses: [world.schema.yaml, vocabulary.schema.yaml]
"
            ),
        },
        File {
            rel: "plugins/case.occasions/plugin.yaml",
            content: "\
# A capability plugin that only declares occasions. Add more files under
# occasions/ as your engine raises more moments.
id: case.occasions
version: 0.1.0
kind: capability
depends: [ { id: lute.core, range: \"^0.0.1\" } ]
exports:
  occasions: occasions/
"
            .to_string(),
        },
        File {
            rel: "plugins/case.occasions/occasions/case.yaml",
            content: "\
# The moments your engine raises. A targeted occasion is
# raised FOR something: `examine`'s targets are `item.<member>` of the
# `evidence` entity kind, `interview`'s are `npc.<member>` of `suspect`
# (world.schema.yaml).
occasions:
  arrive:    { select: first, description: The detective arrives at the scene of the crime }
  examine:   { select: first, target: { prefix: item, entity: evidence }, description: The detective studies a piece of evidence (item.<name>) }
  interview: { select: first, target: { prefix: npc, entity: suspect }, description: The detective questions a suspect (npc.<name>) }
  accuse:    { select: first, description: The detective is ready to name the killer }
"
            .to_string(),
        },
        File {
            rel: "world.schema.yaml",
            content: "\
# The case file, imported by every document through the manifest's
# `defaults: uses:`. What the detective has ON RECORD is base facts, asserted
# by the lore and scenes that find it; what the detective CONCLUDES is
# derived by the rules below and never asserted by hand.
state:
  run.accused: { type: { enum: [nobody, blake, cass] }, default: nobody }

entities:
  suspect:  { members: [blake, cass] }
  evidence: { members: [ledger, knife] }

relations:
  # --- base: what is on record (asserted by lore/ and scenes/) ----------
  implicates:  { args: [evidence, suspect], tier: run }
  alibi:       { args: [suspect], tier: run }
  contradicts: { args: [evidence, suspect], tier: run }
  # --- derived: what the detective can conclude (see `rules:`) ---------
  suspected: { args: [suspect], derive: true }
  broken:    { args: [suspect], derive: true }
  cleared:   { args: [suspect], derive: true }
  culprit:   { args: [suspect], derive: true }

# Datalog with stratified negation: `not` reads a relation
# that is fully derived first. A suspect is cleared by an alibi UNLESS the
# evidence contradicts it, and is the culprit if implicated and not cleared.
rules:
  - \"suspected(S) :- implicates(E, S)\"
  - \"broken(S) :- contradicts(E, S)\"
  - \"cleared(S) :- alibi(S), not broken(S)\"
  - \"culprit(S) :- suspected(S), not cleared(S)\"

cast:
  detective: { name: The Detective }
  blake:     { name: Arthur Blake }
  cass:      { name: Cass Moreau }
"
            .to_string(),
        },
        File {
            rel: "vocabulary.schema.yaml",
            content: vocabulary_schema(),
        },
        File {
            rel: "scenes/case/arrival.lute",
            content: "\
---
kind: scene
id: case.arrival
title: The study
# A beat: answers `arrive`, once per run.
on: arrive
once: run
---

## The study

::bg{location=\"study\" time=\"night\"}
@narrator: Lord Ashby lies across his own desk. The ledger is open; a kitchen knife lies on the rug.
@detective{emotion=\"neutral\"}: Two people had a reason tonight. Let's find out which one had the chance.
::accept{quest=\"solveCase\"}
"
            .to_string(),
        },
        File {
            rel: "scenes/interview/blake.lute",
            content: "\
---
kind: scene
id: blake.statement
title: Blake's statement
on: interview
target: npc.blake
once: run
priority: 10
---

## Blake

@blake{emotion=\"angry\"}: I was at my club until one. Ask anyone there.
::assert{ alibi(blake) }
"
            .to_string(),
        },
        File {
            rel: "scenes/interview/cass.lute",
            content: "\
---
kind: scene
id: cass.statement
title: Cass's statement
on: interview
target: npc.cass
once: run
priority: 10
---

## Cass

@cass{emotion=\"sad\"}: I was asleep. Cook brought me tea at eleven and saw me in bed.
::assert{ alibi(cass) }
"
            .to_string(),
        },
        File {
            rel: "scenes/interview/again.lute",
            content: "\
---
kind: scene
id: interview.again
title: Nothing more to say
# The fallback for `interview`: no `target:`, so it answers every suspect;
# lowest priority and repeatable.
on: interview
once: false
---

## Again

@narrator: They have told you all they intend to.
"
            .to_string(),
        },
        File {
            rel: "scenes/accusation.lute",
            content: "\
---
kind: scene
id: case.accusation
title: The accusation
on: accuse
once: run
---

## The drawing room

@detective: I know who killed Lord Ashby.

// Each accusation is offered only when the case file supports it: `culprit`
// is derived, so what the detective has found decides what can be said.
<branch id=\"accusation\" prompt=\"Who do you accuse?\">
  <choice id=\"blake\" text=\"Arthur Blake\" when=\"holds('culprit', ['blake'])\">
    @detective: You were not at your club, Blake. The ledger was written in this room at eleven, in your hand.
    ::set{ run.accused = \"blake\" }
  </choice>
  <choice id=\"cass\" text=\"Cass Moreau\" when=\"holds('culprit', ['cass'])\">
    @detective: It was your knife, Cass.
    ::set{ run.accused = \"cass\" }
  </choice>
  <choice id=\"wait\" text=\"Not yet\">
    @detective: Not yet. Something doesn't fit.
  </choice>
</branch>
"
            .to_string(),
        },
        File {
            rel: "quests/case.lute",
            content: "\
---
kind: quest
id: case.quests   # this document's id; the quest below is `solveCase`
title: Who killed Lord Ashby?
---

// No `start`: the quest begins when a scene runs ::accept{quest=\"solveCase\"}.
// `tier=\"run\"`: one case per playthrough — a new run starts it over.
<quest id=\"solveCase\" title=\"Who killed Lord Ashby?\" tier=\"run\">
  <objective id=\"evidence\" title=\"Examine the evidence\" done=\"count('suspected', ['_']) >= 2\"/>
  <objective id=\"statements\" title=\"Hear both suspects\" done=\"holds('alibi', ['blake']) && holds('alibi', ['cass'])\"/>
  // `by=` fails the quest once a wrong name is on record.
  <objective id=\"accuse\" title=\"Name the killer\" done=\"run.accused == 'blake'\" by=\"run.accused != 'nobody'\"/>
  <on event=\"questComplete\">
    @narrator: Blake is led away. The ledger goes with him.
  </on>
  <on event=\"questFailed\">
    @narrator: The wrong name is in the papers by morning.
  </on>
</quest>
"
            .to_string(),
        },
        File {
            rel: "lore/evidence.lute",
            content: "\
---
kind: lore
id: lore.evidence
title: The evidence
---

// Entry beats: lore that answers `examine` at one item. Each ::assert puts
// a fact on record on the entry's first read only (`entry.<id>.read`).
<entry id=\"knife\" on=\"examine\" target=\"item.knife\" category=\"evidence\" title=\"The kitchen knife\">
  @narrator: A kitchen knife from the Moreau household, its handle monogrammed C.M.
  ::assert{ implicates(knife, cass) }
</entry>

<entry id=\"ledger\" on=\"examine\" target=\"item.ledger\" category=\"evidence\" title=\"The ledger\">
  @narrator: The last entry, dated tonight at eleven, is in Blake's hand: a debt to Lord Ashby, struck through.
  ::assert{ implicates(ledger, blake) }
  ::assert{ contradicts(ledger, blake) }
</entry>
"
            .to_string(),
        },
        File {
            rel: "plays/the-case.play.yaml",
            content: "\
# The whole case, end to end:
#   lute play --project . --script plays/the-case.play.yaml
# Each step raises an occasion the way your engine would; `expect:` asserts
# what happened, and `lute test` runs this script alongside tests/.
choose:
  accusation: blake
steps:
  - occasion: arrive
    expect: { winner: case.arrival, quests: { solveCase: active } }
  - occasion: examine
    target: item.knife
    expect: { winner: knife, facts: [\"culprit(cass)\"] }
  - label: an alibi clears a suspect
    occasion: interview
    target: npc.cass
    expect: { winner: cass.statement, facts: [\"cleared(cass)\"], notFacts: [\"culprit(cass)\"] }
  - occasion: interview
    target: npc.blake
    expect: { winner: blake.statement, facts: [\"cleared(blake)\"] }
  - label: the ledger breaks Blake's alibi
    occasion: examine
    target: item.ledger
    expect: { winner: ledger, facts: [\"culprit(blake)\"], notFacts: [\"cleared(blake)\"] }
  - occasion: interview
    target: npc.blake
    expect: { winner: interview.again }
  - occasion: accuse
    expect: { winner: case.accusation }
expect:
  end: complete
  quests: { solveCase: complete }
  state: { run.accused: blake }
  facts: [\"culprit(blake)\", \"cleared(cass)\"]
  notFacts: [\"culprit(cass)\"]
"
            .to_string(),
        },
        File {
            rel: "tests/accusation.test.yaml",
            content: "\
# A scenario test traces one document against mocks and asserts the outcome:
#   lute test --project .
# Cass's alibi stands, so `not cleared(cass)` fails and she cannot be accused;
# the ledger breaks Blake's, so he can.
file: ../scenes/accusation.lute
facts:
  - \"implicates(knife, cass)\"
  - \"implicates(ledger, blake)\"
  - \"alibi(cass)\"
  - \"alibi(blake)\"
  - \"contradicts(ledger, blake)\"
choose: { accusation: blake }
expect:
  options: { accusation: [blake, wait] }
  facts: [\"culprit(blake)\", \"cleared(cass)\"]
  state: { run.accused: blake }
"
            .to_string(),
        },
        File {
            rel: "README.md",
            content: readme("investigation"),
        },
    ]
}

/// The `beats` template (dsl 0.22.0 §13): the shape the three dogfood games
/// converged on, ready to run. The engine raises occasions (a project
/// plugin's `occasions:` export) and beats — scenes with an `id:` and `on:`,
/// and lore entries with `on=` — answer them; a quest reacts to what they do.
/// The manifest's `defaults:` supplies `luteVersion:`/`uses:`, so no document
/// repeats them. The engine-written clock is `owner: engine`, and the play
/// script writes it with an `engine:` step instead of a fake-engine scene.
/// `plays/` and `tests/` exercise it all: `check --project`, `test` and `play`
/// pass as scaffolded.
fn beats_files() -> Vec<File> {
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

/// The generated project README with next-step commands.
///
/// **No command here names a concrete document** (#31, T10.4, D-E): a command
/// that names a scaffolded file rots the moment the author renames it — the
/// first thing an author does. A `<placeholder>` cannot be pasted and cannot
/// lie; every command WITHOUT one must run green in the fresh project (pinned
/// by `init_readme_names_no_document_that_can_rot`). §8's `mocks/*.yaml` pass
/// cannot reach a README, so the README must be unable to rot rather than
/// checked for rot.
fn readme(template: &str) -> String {
    // `investigation` is built on the `beats` skeleton, so it shares its
    // commands; only `minimal` still previews through trace mocks.
    let commands = if template != "minimal" {
        "\
# Validate the whole project (recursively):
lute check --project .

# Run every scenario test (and every play script that carries `expect:`):
lute test --project .

# Play the project through a script of raised occasions:
lute play --project . --script plays/<your-play>.play.yaml

# Everything you can write against a document — occasions, state, defs, ids:
lute context scenes/<your-scene>.lute --project .

# Check the toolchain and the project setup:
lute doctor --project .

# Add more documents (a beat answers an occasion; a targeted one needs
# `--target <prefix>.<member>`). The file is named after the id; `/` in a
# name nests it (`talk/<name>` lands in scenes/talk/); `--project` names the
# PROJECT, never a subfolder:
lute new scene <name> --occasion <occasion> --target <target>
lute new scene <name>
lute new quest <name>
lute new lore <name>
"
    } else {
        "\
# Validate the whole project (recursively):
lute check --project .

# Run every scenario test under tests/ (a test's `file:` is relative to the
# test file, so tests/ names scenes as ../scenes/<name>.lute):
lute test --project .

# Check one document:
lute check scenes/<your-scene>.lute

# Preview a scene against a trace mock. Keep the mock's own `file:` pointed at
# the scene you pass here — `lute check --project .` reports a mock whose subject
# does not exist, and `lute trace` refuses a mock that names a different one:
lute trace scenes/<your-scene>.lute --mock mocks/<your-mock>.yaml

# Report the scene graph / reachability:
lute scenario --project .

# If your editor and the terminal disagree, the terminal is right; this names
# a stale editor server or a mismatched toolchain:
lute doctor --project .

# Chain scenes into a story you can play with `lute play`:
#   https://lute-lang.vercel.app/getting-started/connect-scenes/

# Add more documents:
lute new scene <name>
lute new quest <name>
lute new lore <name>
lute new schema <name>
"
    };
    format!(
        "\
# Lute project (`{template}` template)

Scaffolded by `lute init --template {template}`. Every file already passes the
checker.

## Next steps

Where a command below names a document it uses a `<placeholder>` — substitute
the one you mean. The scaffolded starting documents are yours to rename or
replace freely; these instructions stay true.

```sh
{commands}```
"
    )
}

/// The file standing where a directory above `path` is needed, if any.
fn blocker(path: &Path) -> Option<&Path> {
    path.ancestors()
        .skip(1)
        .find(|a| fs::metadata(a).is_ok_and(|m| !m.is_dir()))
}

/// Scaffold a new project directory. See [`crate::Command::Init`].
///
/// `dir` defaults to `.`. Refuses (exit `2`, nothing written) an unknown
/// template, or when any file the template would write already exists or a
/// file stands where one of its directories goes, naming it. Otherwise creates
/// the directory tree and every template file, then prints a friendly summary
/// or, with `--json`, answers `{dir, template, files}`. Exit `0` on success,
/// `1` when a directory or file cannot be written.
pub fn run_init(dir: Option<&Path>, template: Option<&str>) -> ExitCode {
    let dir = dir.unwrap_or(Path::new("."));
    let template = template.unwrap_or("minimal");
    let files = match template {
        "minimal" => minimal_files(),
        "investigation" => investigation_files(),
        "beats" => beats_files(),
        other => {
            let message = format!(
                "lute init: unknown template `{}` (expected `minimal`, `investigation`, or `beats`)",
                envelope::shown(other, "<NAME>")
            );
            let expected = ["minimal", "investigation", "beats"].map(str::to_string);
            return envelope::fail(
                CliError::usage(message)
                    .with_argument("--template")
                    .with_expected(expected.into()),
            );
        }
    };

    // A file where a directory is needed would fail halfway; refuse first.
    for file in &files {
        let target = dir.join(file.rel);
        if let Some(blocker) = blocker(&target) {
            return envelope::fail(CliError::exists(
                blocker,
                format!(
                    "lute init: `{}` exists and is not a directory, so `{}` cannot be created — \
                     refusing (nothing was written)",
                    blocker.display(),
                    target.display()
                ),
            ));
        }
    }

    // Refuse to clobber: every file the template would write must be new.
    let existing: Vec<PathBuf> = files
        .iter()
        .map(|file| dir.join(file.rel))
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .collect();
    if !existing.is_empty() {
        let manifest = dir.join("lute.project.yaml");
        let message = if existing.contains(&manifest) {
            format!(
                "lute init: `{}` already contains a lute.project.yaml — refusing to overwrite",
                dir.display()
            )
        } else {
            let names: Vec<String> = existing
                .iter()
                .map(|path| format!("`{}`", path.display()))
                .collect();
            format!(
                "lute init: {} already {} — refusing to overwrite (nothing was written)",
                names.join(", "),
                if names.len() == 1 { "exists" } else { "exist" }
            )
        };
        return envelope::fail(CliError::exists(&existing[0], message));
    }

    for file in &files {
        let path = dir.join(file.rel);
        if let Some(parent) = path.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                let e = lute_manifest::io_reason(&e);
                return envelope::fail(CliError::output(
                    parent,
                    format!("lute init: cannot create `{}`: {e}", parent.display()),
                ));
            }
        }
        if let Err(e) = fs::write(&path, &file.content) {
            let e = lute_manifest::io_reason(&e);
            return envelope::fail(CliError::output(
                &path,
                format!("lute init: cannot write `{}`: {e}", path.display()),
            ));
        }
    }

    if envelope::json_mode() {
        return emit_report(
            &outputs::INIT,
            Outcome::Success,
            &serde_json::json!({
                "dir": dir.display().to_string(),
                "template": template,
                "files": files
                    .iter()
                    .map(|file| dir.join(file.rel).display().to_string())
                    .collect::<Vec<_>>(),
            }),
        );
    }
    let d = dir.display();
    println!("Initialized `{template}` Lute project at {d}");
    println!("  created {} file(s):", files.len());
    for file in &files {
        println!("    {}", dir.join(file.rel).display());
    }
    println!("\nNext steps:");
    println!("  lute check --project {d}");
    if files.iter().any(|f| f.rel.starts_with("tests/")) {
        println!("  lute test --project {d}");
    }
    let play = files.iter().find(|f| f.rel.starts_with("plays/"));
    if let Some(play) = play {
        println!(
            "  lute play --project {d} --script {}",
            dir.join(play.rel).display()
        );
        println!("  lute new scene <name> --occasion <occasion> --project {d}");
    } else {
        println!("  lute scenario --project {d}");
        println!("  lute new scene <name> --project {d}");
    }
    ExitCode::SUCCESS
}

/// A `lute new` document id from its name: every `/`- or `.`-separated
/// segment through [`ident_from_name`], joined by `.` — so a dotted name keeps its
/// dots (`isolde.night` → `isolde.night`, `talk/mara-first` →
/// `talk.maraFirst`), matching the dotted `<group>.<name>` ids the templates
/// and docs use, while `-` (forbidden in a segment, dsl §9.4) still camels.
fn to_id(name: &str, fallback: &str) -> String {
    let segs: Vec<String> = name
        .split(['/', '.'])
        .map(|seg| ident_from_name(seg, fallback))
        .collect();
    segs.join(".")
}

/// Where a `lute new` document named `name` lands under `folder`: named
/// after its id — each `/` of the name a subfolder (its own id segment),
/// the last part's id the file stem (`talk/mara-first` →
/// `talk/maraFirst.lute`, `The Epilogue` → `theEpilogue.lute`,
/// `isolde.night` → `isolde.night.lute`).
fn id_path(folder: &Path, name: &str, fallback: &str) -> PathBuf {
    let mut parts: Vec<&str> = name.split('/').collect();
    let last = parts.pop().unwrap_or(name);
    let mut path = folder.to_path_buf();
    for dir in parts {
        path.push(ident_from_name(dir, fallback));
    }
    path.push(format!("{}.lute", to_id(last, fallback)));
    path
}

/// A `lute new` document's `title:` from its name: the last `/` segment,
/// split at `-`, `_`, `.`, spaces and lower→upper camel boundaries, each word
/// capitalized (`the-cellar` → `The Cellar`, `talk/maraFirst` → `Mara
/// First`) — a title reads as prose, not as a file stem (round-5 FS-F11).
fn title_case(name: &str) -> String {
    let stem = name.rsplit('/').next().unwrap_or(name);
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut prev_lower = false;
    for ch in stem.chars() {
        if (matches!(ch, '-' | '_' | '.' | ' ') || (ch.is_uppercase() && prev_lower))
            && !word.is_empty()
        {
            words.push(std::mem::take(&mut word));
        }
        if !matches!(ch, '-' | '_' | '.' | ' ') {
            if word.is_empty() {
                word.extend(ch.to_uppercase());
            } else {
                word.push(ch);
            }
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
    }
    if !word.is_empty() {
        words.push(word);
    }
    if words.is_empty() {
        stem.to_string()
    } else {
        words.join(" ")
    }
}

/// `path` made absolute against the current directory, with `.`/`..`
/// resolved lexically (the directory need not exist yet).
fn absolute(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Where a `lute new` document lands: the project root `--project` names, and
/// the `defaults:` its manifest supplies — a defaulted key is omitted from
/// the new document's frontmatter (dsl 0.22.0 §13). Outside any project, the
/// requested directory with no defaults. A directory INSIDE a project that is
/// not its root is [`Destination::find`]'s `Err`: `--project` names the project,
/// and the document would otherwise land somewhere the author did not point.
struct Destination {
    root: PathBuf,
    defaults: MetaDefaults,
    in_project: bool,
}

impl Destination {
    /// `Err` carries the (absolute) root of the project enclosing `dir` when
    /// `dir` itself is not that root.
    fn find(dir: &Path) -> Result<Self, PathBuf> {
        if dir.join("lute.project.yaml").is_file() {
            let defaults = match manifest_context(dir) {
                Ok(context) => context
                    .project
                    .map(|project| project.defaults)
                    .unwrap_or_default(),
                Err(e) => {
                    eprintln!("lute new: warning: {e} — writing without its `defaults:`");
                    MetaDefaults::default()
                }
            };
            return Ok(Destination {
                root: dir.to_path_buf(),
                defaults,
                in_project: true,
            });
        }
        let abs = absolute(dir);
        if let Some(root) = abs
            .ancestors()
            .skip(1)
            .find(|d| d.join("lute.project.yaml").is_file())
        {
            return Err(root.to_path_buf());
        }
        Ok(Destination {
            root: dir.to_path_buf(),
            defaults: MetaDefaults::default(),
            in_project: false,
        })
    }

    /// The frontmatter every new document opens with: `kind:`, `id:`, the
    /// language version unless the manifest defaults it, and `title:`.
    fn head(&self, kind: &str, id: &str, title: &str) -> String {
        let mut s = format!("---\nkind: {kind}\nid: {id}\n");
        if self.defaults.get("luteVersion").is_none() {
            s.push_str(&format!(
                "luteVersion: \"{}\"\n",
                lute_check::LUTE_LANG_VERSION
            ));
        }
        s.push_str(&format!("title: {title}\n"));
        s
    }

    /// A scene's `uses:` — nothing when the manifest defaults `uses:`;
    /// otherwise each project schema that EXISTS at the root —
    /// `world.schema.yaml` for state, `vocabulary.schema.yaml` for the dsl
    /// 0.9.0 vocabulary slots — relative to a file `depth` directories below
    /// the root.
    fn uses(&self, depth: usize) -> String {
        if self.defaults.get("uses").is_some() {
            return String::new();
        }
        let up = "../".repeat(depth);
        let schemas: Vec<&str> = ["world.schema.yaml", "vocabulary.schema.yaml"]
            .into_iter()
            .filter(|rel| self.root.join(rel).exists())
            .collect();
        match schemas.as_slice() {
            [] => String::new(),
            [one] => format!("uses: {up}{one}\n"),
            many => {
                let mut s = String::from("uses:\n");
                for rel in many {
                    s.push_str(&format!("  - {up}{rel}\n"));
                }
                s
            }
        }
    }
}

/// Create `path` with `content` (creating parent dirs), refusing to overwrite
/// an existing file. `Err` is the exit code of the reported failure: `2` for
/// a refusal (nothing written), `1` when the file system cannot write.
fn create(path: &Path, content: &str) -> Result<(), ExitCode> {
    if path.exists() {
        return Err(envelope::fail(CliError::exists(
            path,
            format!(
                "lute new: `{}` already exists — refusing to overwrite",
                path.display()
            ),
        )));
    }
    if let Some(blocker) = blocker(path) {
        return Err(envelope::fail(CliError::exists(
            blocker,
            format!(
                "lute new: `{}` exists and is not a directory, so `{}` cannot be created",
                blocker.display(),
                path.display()
            ),
        )));
    }
    if let Some(parent) = path.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            let e = lute_manifest::io_reason(&e);
            return Err(envelope::fail(CliError::output(
                parent,
                format!("lute new: cannot create `{}`: {e}", parent.display()),
            )));
        }
    }
    if let Err(e) = fs::write(path, content) {
        let e = lute_manifest::io_reason(&e);
        return Err(envelope::fail(CliError::output(
            path,
            format!("lute new: cannot write `{}`: {e}", path.display()),
        )));
    }
    Ok(())
}

/// The success lines of `lute new <kind>` or, with `--json`, its
/// `{kind, id, path}` report. `note` is what the report does not carry.
fn created(kind: &str, id: &str, path: &Path, hint: &str, note: Option<&str>) -> ExitCode {
    if envelope::json_mode() {
        if let Some(note) = note {
            eprintln!("{note}");
        }
        return emit_report(
            &outputs::NEW,
            Outcome::Success,
            &serde_json::json!({
                "kind": kind,
                "id": id,
                "path": path.display().to_string(),
            }),
        );
    }
    println!("created {}", path.display());
    println!("  {hint}");
    if let Some(note) = note {
        println!("  {note}");
    }
    ExitCode::SUCCESS
}

/// Whether a beat on `on` (and `target`) answers something the project
/// declares, judged against the new scene's OWN resolution — the snapshot
/// and entity vocabulary `lute check` resolves for it (`crate::build_input`,
/// `fold_env`), so the scaffold cannot disagree with the checker. With no
/// declared occasion vocabulary (shape-only, dsl 0.21.0 §2) any occasion is
/// accepted. A targeted occasion needs `--target`: a scene without one
/// answers every target, which a new scene almost never means (T3-27). `Err`
/// is the refusal naming `--occasion` or `--target`.
fn validate_beat(path: &Path, root: &Path, on: &str, target: Option<&str>) -> Result<(), CliError> {
    let refused = |reason: &str| {
        format!(
            "lute new: {}; nothing was written",
            lute_core_span::plain_message(reason)
        )
    };
    let built = build_input(path, None, Some(root), None)?;
    let occasions = &built.input.snapshot().occasions;
    if occasions.is_empty() {
        return Ok(());
    }
    let Some(decl) = occasions.get(on) else {
        let declared: Vec<&str> = occasions.keys().map(String::as_str).collect();
        let hint = lute_manifest::suggest::did_you_mean(on, declared.iter().copied());
        return Err(CliError::usage(refused(&format!(
            "occasion `{on}` is not declared by the project's plugins{hint} (declared: {})",
            declared.join(", ")
        )))
        .with_argument("--occasion"));
    };
    match target {
        None if decl.target.takes_target() => {
            let example = match &decl.target {
                lute_manifest::schema::OccasionTarget::Domain { prefix, .. } => {
                    format!("{prefix}.<member>")
                }
                _ => "<target>".to_string(),
            };
            Err(CliError::missing(
                "--target",
                refused(&format!(
                    "occasion `{on}` is raised for a target, and a scene without `target:` would \
                     play for every one — pass `--target {example}`, the target this scene answers"
                )),
            ))
        }
        None => Ok(()),
        Some(t) if !decl.target.takes_target() => Err(CliError::conflict(
            "--target",
            refused(&format!(
                "occasion `{on}` is not raised for a target — drop `--target {}`",
                envelope::shown(t, "<TARGET>")
            )),
        )),
        Some(t) => {
            let (doc, _) = lute_syntax::parse(&built.input.text);
            let (folded, _, _) = lute_check::fold_env(&doc, &built.input);
            lute_check::occasion_target_ok(decl, t, &folded.env.rel_vocab.kinds)
                .map_err(|e| CliError::usage(refused(&e.to_string())).with_argument("--target"))
        }
    }
}

/// Where a fresh beat stub on `on` (for `target`) lands among the beats
/// already on `on` under `root` — scenes' frontmatter, lore `<entry on=…>`
/// and bundle `<beat on=…>` (an absent priority is `0`).
#[derive(Debug, Default, PartialEq, Eq)]
struct BeatLadder {
    /// dsl 0.27.0 (T3-11): the lowest priority of the other beats, so the
    /// stub goes below them and never ties one.
    lowest: Option<i64>,
    /// The priorities of the other beats that are candidates whenever the
    /// stub is (untargeted, or on the stub's target): the ones it could tie.
    rivals: std::collections::BTreeSet<i64>,
    /// The highest always-eligible, never-spent rival (no `when:`/`after:`/
    /// `spentBy`, repeatable) — its priority and id. A stub below it would
    /// never win (`W-BEAT-SHADOWED`), so it goes above.
    fallback: Option<(i64, String)>,
}

impl BeatLadder {
    /// The stub's `priority:` and the reason written beside it, or `None`
    /// when `on` has no beat yet.
    fn place(&self, on: &str) -> Option<(i64, String)> {
        let below = self.lowest.map(|l| l.saturating_sub(10));
        match &self.fallback {
            Some((top, id)) if below.is_none_or(|b| b <= *top) => {
                // Between the fallback and the next rival above it when there
                // is room (halfway, so the next stub fits below this one),
                // else just above the fallback, on a priority no rival holds.
                let next = self.rivals.range(top.saturating_add(1)..).next().copied();
                let mut p = match next {
                    Some(n) if n.saturating_sub(*top) >= 2 => top + (n - top) / 2,
                    _ => top.saturating_add(1),
                };
                while self.rivals.contains(&p) {
                    p = p.saturating_add(1);
                }
                let why = match next {
                    Some(n) if n > p => {
                        format!("below the other `{on}` beats, above the fallback `{id}`")
                    }
                    _ => format!("above the fallback `{id}`, which answers every time otherwise"),
                };
                Some((p, why))
            }
            _ => below.map(|b| (b, format!("below every other `{on}` beat"))),
        }
    }

    /// One beat on `on`: `rival` when it is a candidate whenever the stub is,
    /// `fallback` (its id) when it is moreover always eligible and never spent.
    fn add(&mut self, priority: i64, rival: bool, fallback: Option<&str>) {
        if let Some(id) = fallback {
            if self.fallback.as_ref().is_none_or(|(p, _)| priority > *p) {
                self.fallback = Some((priority, id.to_owned()));
            }
            return;
        }
        if rival {
            self.rivals.insert(priority);
        }
        self.lowest = Some(self.lowest.map_or(priority, |l| l.min(priority)));
    }
}

/// The [`BeatLadder`] of `on` under `root` for a stub on `target` (the walk
/// failing leaves it empty: the scaffold then writes no priority).
fn beat_ladder(root: &Path, on: &str, target: Option<&str>) -> BeatLadder {
    let attr = |p: &Option<(String, lute_core_span::Span)>| {
        p.as_ref().map_or(Some(0), |(raw, _)| {
            lute_check::beats::parse_beat_priority(raw)
        })
    };
    // A candidate whenever the stub is: untargeted, or on the stub's target.
    let covers = |t: Option<&str>| t.is_none_or(|t| Some(t) == target);
    let mut ladder = BeatLadder::default();
    let Ok(files) = crate::find_lute_files(root) else {
        return ladder;
    };
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let (doc, _) = lute_syntax::parse(&text);
        if let Some(m) = yaml_serde::from_str::<yaml_serde::Mapping>(&doc.meta.raw_yaml)
            .ok()
            .filter(|m| m.get("on").and_then(yaml_serde::Value::as_str) == Some(on))
        {
            let key = |k: &str| m.get(k);
            let repeatable = matches!(key("once"), Some(yaml_serde::Value::Bool(false)))
                || key("once").and_then(yaml_serde::Value::as_str) == Some("false");
            let rival = covers(key("target").and_then(yaml_serde::Value::as_str));
            let fallback = rival
                && repeatable
                && ["when", "after", "spentBy"]
                    .iter()
                    .all(|k| key(k).is_none());
            let id = key("id").and_then(yaml_serde::Value::as_str).unwrap_or("");
            if let Some(p) = key("priority").map_or(Some(0), yaml_serde::Value::as_i64) {
                ladder.add(p, rival, fallback.then_some(id));
            }
        }
        for e in doc
            .entries
            .iter()
            .filter(|e| e.on.as_ref().is_some_and(|(o, _)| o == on))
        {
            let rival = covers(e.target.as_ref().map(|(t, _)| t.as_str()));
            // An entry without `once` is repeatable.
            let fallback = rival
                && e.once.as_ref().is_none_or(|(o, _)| o == "false")
                && e.when.is_none()
                && e.spent_by.is_none();
            if let Some(p) = attr(&e.priority) {
                ladder.add(p, rival, fallback.then_some(e.id.as_str()));
            }
        }
        for b in doc
            .beats
            .iter()
            .filter(|b| b.on.as_ref().is_some_and(|(o, _)| o == on))
        {
            let rival = covers(b.target.as_ref().map(|(t, _)| t.as_str()));
            // A bundle beat is `once: run` unless it says otherwise.
            let fallback = rival
                && b.once.as_ref().is_some_and(|(o, _)| o == "false")
                && b.when.is_none()
                && b.after.is_none()
                && b.spent_by.is_none();
            if let Some(p) = attr(&b.priority) {
                ladder.add(p, rival, fallback.then_some(b.id.as_str()));
            }
        }
    }
    ladder
}

/// `lute new scene <name> [--occasion <occasion> [--target <target>]]`.
///
/// The scene lands at `<root>/scenes/` named after its id ([`id_path`];
/// `/` in the name nests it) with `id:` = [`to_id`] of the name
/// (`talk/mara-first` → `talk.maraFirst`, `isolde.night` → `isolde.night`).
/// With `--occasion` it is a beat answering that occasion (dsl 0.21.0 §3);
/// the occasion and target are validated against the project — a targeted
/// occasion needs `--target` — and the file, with any directory made for it,
/// is removed again when they do not resolve (exit `2`). Without `--occasion` it is a linear scene opening
/// on a `::bg`. `--occasion` always writes `on:`; when the occasion carries a
/// chain of the project's `chapters:`, it also says how to make the scene a
/// chapter instead (list it in the chain, drop `on:`).
fn new_scene(name: &str, dest: &Destination, on: Option<&str>, target: Option<&str>) -> ExitCode {
    let path = id_path(&dest.root.join("scenes"), name, "scene");
    let id = to_id(name, "scene");
    let title = title_case(name);
    if !path.exists() {
        if let Err(code) = refuse_taken_id(dest, &id) {
            return code;
        }
    }
    let head = dest.head("scene", &id, &title);
    let chapter = on.filter(|on| dest.defaults.chapters().iter().any(|c| c.on == *on));
    let target_line = target.map_or_else(String::new, |t| format!("target: {t}\n"));
    let raised_for = target.map_or_else(String::new, |t| format!(" for `{t}`"));
    let (front, body) = match on {
        Some(on) => {
            let mut front = format!(
                "# A beat: presented when the engine raises `{on}`. Add\n\
                 # `priority:`, `once:` (run | user | false | day | slot | week | season:<name>)\n\
                 # and `when:` as needed.\n\
                 on: {on}\n{target_line}"
            );
            if let Some((priority, why)) = beat_ladder(&dest.root, on, target).place(on) {
                front.push_str(&format!("priority: {priority}   # {why}\n"));
            }
            (
                front,
                format!(
                    "## {title}\n\n@narrator: What happens when `{on}` is raised{raised_for}. Replace this with your own lines.\n"
                ),
            )
        }
        None => (
            String::new(),
            format!(
                "## {title}\n\n::bg{{location=\"{id}\"}}\n@narrator: Replace this with your own lines.\n"
            ),
        ),
    };
    let depth = 1 + name.matches('/').count();
    let content = format!("{head}{front}{}---\n\n{body}", dest.uses(depth));
    // The directories `create` makes for the file, deepest first: a refused
    // beat takes them away with it.
    let made: Vec<&Path> = path
        .ancestors()
        .skip(1)
        .take_while(|a| !a.as_os_str().is_empty() && !a.exists())
        .collect();
    if let Err(code) = create(&path, &content) {
        return code;
    }
    // The beat is judged as the file it is: its `uses:` resolve against its
    // own directory.
    if let Some(Err(refusal)) = on.map(|on| validate_beat(&path, &dest.root, on, target)) {
        let _ = fs::remove_file(&path);
        for dir in made {
            let _ = fs::remove_dir(dir);
        }
        return envelope::fail(refusal);
    }
    let note = chapter.map(|on| {
        format!(
            "note: `{on}` carries a `chapters:` chain; to make `{id}` a chapter instead, add it \
             to that chain's `scenes:` in lute.project.yaml and drop its `on:`"
        )
    });
    created(
        "scene",
        &id,
        &path,
        &format!("check it with: lute check {}", path.display()),
        note.as_deref(),
    )
}

/// `lute new quest <name> [--start]`.
///
/// Heads like `lute new scene` — the same `uses:` of the project's shared
/// schemas (round-5 FS-F11), no state of its own. Its one objective is done
/// once the player has seen the project's first scene (`visited(…)`), a
/// placeholder the comment tells the author to replace; only where the
/// project has no scene yet does it fall back to a self-contained progress
/// counter, since nothing else is there to read. Accept-driven by default —
/// no `start`, so the quest stays inactive until content runs
/// `::accept{quest="<ident>"}`, the shape quest-heavy games start from;
/// `--start` scaffolds the auto-starting `start="true"` form instead. The
/// quest id is [`ident_from_name`] of the name (a single identifier, as
/// `quest.<id>.state` needs); the document id (dsl 0.19.0 §2.1) is
/// [`to_id`] of the name, as typed — no prefix — and the file is named
/// after it ([`id_path`]).
fn new_quest(name: &str, dest: &Destination, start: bool) -> ExitCode {
    let path = id_path(&dest.root.join("quests"), name, "quest");
    let ident = ident_from_name(name, "quest");
    let title = title_case(name);
    let (lifecycle, start_attr) = if start {
        (
            "// `start=\"true\"`: active from the first moment of play.\n",
            " start=\"true\"",
        )
    } else {
        (
            "// Accept-driven: inactive until a scene or a lore `<beat>` runs\n\
             // ::accept{quest=\"IDENT\"} (a lore `<entry>` cannot) — add that where the\n\
             // player takes the quest on.\n",
            "",
        )
    };
    let lifecycle = lifecycle.replace("IDENT", &ident);
    let doc_id = to_id(name, "quest");
    if !path.exists() {
        if let Err(code) = refuse_taken_id(dest, &doc_id) {
            return code;
        }
    }
    let mut content = dest.head("quest", &doc_id, &title);
    content.push_str(&dest.uses(1 + name.matches('/').count()));
    // The counter fallback reads only run state, so the quest says it is
    // run-tier (`W-QUEST-TIER-IMPLICIT`); a `visited(…)` objective is no
    // tier evidence either way and keeps the project's default.
    let (note, done, tier_attr) = match first_scene_id(dest) {
        Some(scene) => (
            "  // Replace `done` with what finishes this step: a path from the shared\n  \
             // schema, a fact (`holds(…)`), or the scene that ends it (`visited(…)`).\n"
                .to_string(),
            format!("visited('{scene}')"),
            "",
        ),
        None => {
            let progress = format!("run.{ident}Progress");
            content.push_str(&format!(
                "# No scene to read yet: a progress counter a scene bumps with\n\
                 # `::set{{ {progress} += 1 }}`. Move it into the shared schema\n\
                 # once the project has one.\n\
                 state:\n  {progress}: {{ type: int, default: 0 }}\n"
            ));
            (String::new(), format!("{progress} >= 1"), " tier=\"run\"")
        }
    };
    content.push_str(&format!(
        "---\n\n{lifecycle}<quest id=\"{ident}\" title=\"{title}\"{tier_attr}{start_attr}>\n\
         {note}  <objective id=\"begin\" title=\"Make progress\" done=\"{done}\"/>\n</quest>\n"
    ));
    if let Err(code) = create(&path, &content) {
        return code;
    }
    created(
        "quest",
        &doc_id,
        &path,
        &format!("check it with: lute check {}", path.display()),
        None,
    )
}

/// Every `.lute` document of the project `dest`, parsed only (like `lute
/// context`'s ids); empty outside a project.
fn project_docs(dest: &Destination) -> Vec<(PathBuf, lute_syntax::ast::Document)> {
    if !dest.in_project {
        return Vec::new();
    }
    crate::find_lute_files(&dest.root)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok()?;
            Some((path, lute_syntax::parse(&text).0))
        })
        .collect()
}

/// The alphabetically first scene id in the project `dest`, `None` outside
/// a project or before its first scene.
fn first_scene_id(dest: &Destination) -> Option<String> {
    let snapshot = manifest_context(&dest.root).map_or_else(
        |_| lute_manifest::core::load_core_snapshot(),
        |context| context.snapshot,
    );
    let owned = lute_check::ProjectDocs::parse(project_docs(dest), &snapshot);
    let views = owned.views();
    lute_check::connectivity::scene_key_set(&views)
        .into_keys()
        .next()
}

/// Refuse (exit `2`, nothing written) a new document whose `id` a scene,
/// quest or lore document of the project already declares: document ids are
/// one namespace, so the new file would fail `lute check --project` at once.
fn refuse_taken_id(dest: &Destination, id: &str) -> Result<(), ExitCode> {
    let snapshot = manifest_context(&dest.root).map_or_else(
        |_| lute_manifest::core::load_core_snapshot(),
        |context| context.snapshot,
    );
    let owned = lute_check::ProjectDocs::parse(project_docs(dest), &snapshot);
    let views = owned.views();
    let taken = lute_check::connectivity::scene_key_set(&views)
        .remove(id)
        .and_then(|sites| sites.into_iter().next().map(|(path, _)| path))
        .or_else(|| {
            views
                .iter()
                .find(|item| lute_check::connectivity::bundle_id(item.meta).as_deref() == Some(id))
                .map(|item| item.path.to_path_buf())
        });
    let Some(path) = taken else {
        return Ok(());
    };
    let shown = path.strip_prefix(&dest.root).unwrap_or(&path);
    Err(envelope::fail(
        CliError::usage(format!(
            "lute new: `{}` already declares `id: {id}` — scenes, quests and lore share one set \
             of document ids; pick another name; nothing was written",
            shown.display()
        ))
        .with_argument("NAME"),
    ))
}

/// `lute new lore <name>` (dsl 0.19.0 §2).
///
/// One `<entry>` whose id is [`ident_from_name`] of the name, attached to
/// `item.<ident>` as a `note`, with one content line; headed like `lute new
/// scene` (the same `uses:`, round-5 FS-F11). Entries live under `lore/`,
/// mirroring `quests/`, in a file named after the document id — [`to_id`]
/// of the name as typed, no prefix, like `lute new quest`'s.
fn new_lore(name: &str, dest: &Destination) -> ExitCode {
    let path = id_path(&dest.root.join("lore"), name, "entry");
    let ident = ident_from_name(name, "entry");
    let title = title_case(name);
    let doc_id = to_id(name, "entry");
    if !path.exists() {
        if let Err(code) = refuse_taken_id(dest, &doc_id) {
            return code;
        }
    }
    let mut content = dest.head("lore", &doc_id, &title);
    content.push_str(&format!(
        "\
# Each <entry> is text the engine looks up (an item description, a found
# note, a codex page). `target` names the engine-owned thing it belongs to;
# `::set`/`::assert` in a body apply on the first read only, after which
# `entry.<id>.read` is true.
{}---

<entry id=\"{ident}\" target=\"item.{ident}\" category=\"note\" title=\"{title}\">
  @narrator: A note about {title}. Replace this with your own text.
</entry>
",
        dest.uses(1 + name.matches('/').count())
    ));
    if let Err(code) = create(&path, &content) {
        return code;
    }
    created(
        "lore",
        &doc_id,
        &path,
        &format!("check it with: lute check {}", path.display()),
        None,
    )
}

/// `lute new schema <name>` — a `<name>.schema.yaml` skeleton at the project
/// root. Schema files are declaration maps (no `.lute` body), imported via
/// `uses:` (or the manifest's `defaults: uses:`); they are not `lute
/// check`-able on their own.
fn new_schema(name: &str, dest: &Destination) -> ExitCode {
    let path = dest.root.join(format!("{name}.schema.yaml"));
    let content = format!(
        "\
# {name} schema. A pure declaration map — no `---`/body. Import it
# from a document with `uses:`, or list it in lute.project.yaml's
# `defaults: uses:`. Every path should carry a `default:` so reads are
# definitely assigned.
state:
  run.example: {{ type: int, default: 0 }}

# Relational vocabulary — uncomment and extend as needed:
# entities:
#   thing: {{ members: [a, b] }}
# relations:
#   rel: {{ args: [thing], tier: run }}
# facts:
#   - \"rel(a)\"
# rules:
#   - \"derived(X) :- rel(X)\"
"
    );
    if let Err(code) = create(&path, &content) {
        return code;
    }
    let hint = if dest.defaults.get("uses").is_some() {
        format!("import it by adding `{name}.schema.yaml` to lute.project.yaml's `defaults: uses:`")
    } else {
        format!("import it with: uses: ./{name}.schema.yaml")
    };
    created("schema", name, &path, &hint, None)
}

/// Where `--project` should have pointed for a directory inside a project that is
/// not its root, spelled as the command to run instead: the subdirectory
/// relative to the root (minus the kind's own folder) moves into `<name>`,
/// and `--project <root>` is added unless the root is the current directory.
/// Only an explicit `--project` can name such a directory: discovery always
/// yields a project root.
fn nested_hint(kind: &str, name: &str, dir: &Path, root: &Path) -> String {
    let rel = absolute(dir);
    let rel = rel.strip_prefix(root).unwrap_or(&rel);
    let folder = match kind {
        "scene" => "scenes",
        "quest" => "quests",
        "lore" => "lore",
        _ => "",
    };
    let sub = if folder.is_empty() {
        Path::new("")
    } else {
        rel.strip_prefix(folder).unwrap_or(rel)
    };
    let mut target = String::new();
    for seg in sub.components() {
        target.push_str(&seg.as_os_str().to_string_lossy());
        target.push('/');
    }
    target.push_str(name);
    let mut suggestion = format!("lute new {kind} {}", envelope::shown(&target, "<NAME>"));
    let root_text = root.display().to_string();
    let root_text = envelope::shown(&root_text, "<ROOT>");
    if std::env::current_dir()
        .map(|cwd| absolute(&cwd))
        .ok()
        .as_deref()
        != Some(root)
    {
        suggestion.push_str(&format!(" --project {root_text}"));
    }
    let resolved = absolute(dir).display().to_string();
    let dir = dir.display().to_string();
    let what = format!(
        "`--project {}` resolves to `{}`",
        envelope::shown(&dir, "<DIR>"),
        envelope::shown(&resolved, "<DIR>")
    );
    let fix = "`--project` names the project, not the destination folder";
    format!(
        "lute new: {what}, which is inside the project at `{root_text}` (its lute.project.yaml) \
         but not its root; {fix} — did you mean `{suggestion}`? (nothing was written)"
    )
}

/// Scaffold one new document into a project. See [`crate::Command::New`].
///
/// Kinds `scene`/`quest`/`lore`/`schema`; `--occasion` on a non-scene,
/// `--target` without `--occasion`, or `--start` on a non-quest is refused
/// (exit `2`), and an unknown kind is a defect. Refuses to overwrite an existing
/// target (exit `2`). A `dir` inside a project but not its root is refused
/// (exit `2`, nothing written) with the `<sub>/<name>` spelling to use:
/// `--project` names the project, and writing to `<root>/scenes/<name>` when
/// the author pointed at `scenes/talk/` would land the document somewhere
/// they did not ask for. Outside a project (no `lute.project.yaml` at or
/// above `dir`) it says so — and refuses `--occasion`, since no occasion is
/// declared there for the beat to answer.
pub fn run_new(
    kind: &str,
    name: &str,
    project: Option<&Path>,
    on: Option<&str>,
    target: Option<&str>,
    start: bool,
) -> ExitCode {
    if !matches!(kind, "scene" | "quest" | "lore" | "schema") {
        return envelope::fail(CliError::internal(format!(
            "lute new: unknown kind `{kind}` (expected `scene`, `quest`, `lore`, or `schema`)"
        )));
    }
    if let (Some(_), false) = (on, kind == "scene") {
        return envelope::fail(CliError::conflict(
            "--occasion",
            format!("lute new: `--occasion` makes a scene a beat; a {kind} takes no `--occasion`"),
        ));
    }
    if let (Some(t), None) = (target, on) {
        let t = envelope::shown(t, "<TARGET>");
        return envelope::fail(CliError::missing(
            "--occasion",
            format!(
                "lute new: `--target {t}` names the target a beat answers for; pass the occasion \
                 too, `--occasion <OCCASION> --target {t}`"
            ),
        ));
    }
    if start && kind != "quest" {
        return envelope::fail(CliError::conflict(
            "--start",
            format!("lute new: `--start` makes a quest auto-start; a {kind} takes no `--start`"),
        ));
    }
    // `--project` names the project explicitly (and a non-root directory is
    // refused); otherwise the nearest `lute.project.yaml` at or above the
    // current directory is the project, and with none the document is
    // written self-contained into the current directory (0.48.0 §2.1).
    let given = project.is_some();
    let discovered = if given {
        None
    } else {
        crate::project::discover_project_from_cwd()
    };
    let dir = project.or(discovered.as_deref()).unwrap_or(Path::new("."));
    let dest = match Destination::find(dir) {
        Ok(dest) => dest,
        Err(root) => {
            return envelope::fail(
                CliError::usage(nested_hint(kind, name, dir, &root)).with_argument("--project"),
            );
        }
    };
    if !dest.in_project {
        if let Some(on) = on {
            let dir = dir.display().to_string();
            return envelope::fail(
                CliError::usage(format!(
                    "lute new: `{}` is not inside a Lute project (no lute.project.yaml at or \
                     above it), so no occasion `{}` is declared for a beat to answer — create \
                     one with `lute init --template beats <dir>`",
                    envelope::shown(&dir, "<DIR>"),
                    envelope::shown(on, "<OCCASION>")
                ))
                .with_argument("--occasion"),
            );
        }
        eprintln!(
            "lute new: note: `{}` is not inside a Lute project (no lute.project.yaml at or above \
             it) — writing a self-contained document; `lute init <dir>` creates a project",
            dir.display()
        );
    }
    match kind {
        "scene" => new_scene(name, &dest, on, target),
        "quest" => new_quest(name, &dest, start),
        "lore" => new_lore(name, &dest),
        _ => new_schema(name, &dest),
    }
}
