//! The `investigation` template.

use super::File;
use super::readme::readme;
use super::vocabulary::vocabulary_schema;

/// The `investigation` template: a small whodunit on the `beats` skeleton
/// (manifest `defaults:`, an occasions plugin, beats with `id:`, lore, a
/// quest, `plays/` and `tests/`). The engine raises `arrive`, the targeted
/// `examine` (evidence, `item.<member>`) and `interview` (suspects,
/// `npc.<member>`), and `accuse`. Evidence lore `::assert`s base facts; the
/// schema's rules DERIVE the conclusions, with stratified negation (a
/// suspect is cleared by an alibi unless evidence contradicts it); the
/// accusation's choices are guarded by those derived facts, and the quest
/// is accept-driven. `check --project`, `test` and `play` pass as scaffolded.
pub(crate) fn investigation_files() -> Vec<File> {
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
