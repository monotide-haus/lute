use crate::support;

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn write(dir: &Path, relative: &str, text: &str) {
    let path = dir.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn run(dir: &Path, target: &str) -> Output {
    Command::new(BIN)
        .args([
            "impact",
            "--project",
            dir.to_str().unwrap(),
            "--node",
            target,
            "--json",
        ])
        .output()
        .unwrap()
}

fn fixture(tag: &str) -> lute_scratch::ScratchDir {
    let dir = lute_scratch::ScratchDir::named(tag);
    write(
        &dir,
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\ndefaults:\n  uses: [world.schema.yaml]\n  components: [components/greeting.component.lute]\n",
    );
    write(
        &dir,
        "world.schema.yaml",
        "state:\n  run.score: { type: int, default: 0 }\nentities:\n  npc: { members: [kai] }\nrelations:\n  knows: { args: [npc], tier: run }\nfacts:\n  - \"knows(kai)\"\ndefs:\n  ready: \"run.score >= 0\"\n",
    );
    write(
        &dir,
        "scenes/one.lute",
        "---\nkind: scene\nid: scene.one\n---\n\n## One\n\n@narrator{when=\"@ready\"}: Hello.\n::use{component=\"greeting\"}\n",
    );
    write(
        &dir,
        "quests/q.lute",
        "---\nkind: quest\nid: quest.doc\n---\n\n<quest id=\"q\" start=\"true\">\n  <objective id=\"o\" done=\"run.score >= 1\">\n    @narrator: Done.\n  </objective>\n</quest>\n",
    );
    write(
        &dir,
        "lore/l.lute",
        "---\nkind: lore\nid: lore\n---\n\n<entry id=\"e\" when=\"entry.e.read\">\n  @narrator: Entry.\n</entry>\n\n<beat id=\"b\" on=\"talk\">\n  @narrator: Beat.\n</beat>\n",
    );
    write(
        &dir,
        "components/greeting.component.lute",
        "---\ncomponent: greeting\n---\n\n@narrator: Hi.\n",
    );
    dir
}

fn assert_target(dir: &Path, target: &str, kind: &str) {
    let output = run(dir, target);
    assert_eq!(output.status.code(), Some(0), "{target}: {output:?}");
    let report = support::data(&output);
    assert_eq!(report["target"]["kind"], kind, "{target}: {report}");
}

#[test]
fn impact_state_target() {
    assert_target(&fixture("state"), "state:run.score", "state");
}
#[test]
fn impact_line_items_include_declaration_metadata() {
    let dir = fixture("line-metadata");
    let output = run(&dir, "state:run.score");
    assert!(output.status.success(), "{output:?}");
    let report = support::data(&output);
    let line = report["items"]["lines"]
        .as_array()
        .unwrap()
        .first()
        .expect("line impact");
    assert!(line["lineId"].is_string(), "{line}");
    assert!(line["speaker"].is_string(), "{line}");
    assert!(line["file"].is_string(), "{line}");
    assert!(line["line"].is_u64(), "{line}");
}

#[test]
fn impact_fact_target() {
    assert_target(&fixture("fact"), "fact:knows(kai)", "fact");
}

#[test]
fn impact_relation_target() {
    assert_target(&fixture("relation"), "relation:knows", "relation");
}

#[test]
fn impact_scene_target() {
    assert_target(&fixture("scene"), "scene:scene.one", "scene");
}

#[test]
fn impact_quest_target() {
    assert_target(&fixture("quest"), "quest:q", "quest");
}

#[test]
fn impact_objective_target() {
    assert_target(&fixture("objective"), "objective:q.o", "objective");
}

#[test]
fn impact_entry_target() {
    assert_target(&fixture("entry"), "entry:e", "entry");
}

#[test]
fn impact_beat_target() {
    assert_target(&fixture("beat"), "beat:lore.b", "beat");
}

#[test]
fn impact_occasion_target() {
    assert_target(&fixture("occasion"), "occasion:talk", "occasion");
}

#[test]
fn impact_definition_target() {
    assert_target(&fixture("def"), "def:ready", "def");
}

#[test]
fn impact_component_target() {
    assert_target(&fixture("component"), "component:greeting", "component");
}

#[test]
fn malformed_impact_targets_are_usage_errors() {
    let dir = fixture("malformed");
    for target in [
        "",
        "unknown:value",
        "state:",
        "state:run..score",
        "fact:knows(kai",
    ] {
        let output = run(&dir, target);
        assert_eq!(output.status.code(), Some(2), "{target:?}: {output:?}");
        let error = support::error(&output);
        let message = error["message"].as_str().unwrap();
        assert!(message.contains("lute impact"), "{target:?}: {error}");
    }
}

/// The repro project shared by #249–#252: a scene beat reading state, a def
/// that expands a def, a scene writing flat, family and `into=` state, and
/// bundle beats reading the same state.
fn dogfood_fixture(tag: &str) -> lute_scratch::ScratchDir {
    let dir = lute_scratch::ScratchDir::named(tag);
    write(
        &dir,
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core: { plugins: {} }\ndefaults:\n  uses: [world.schema.yaml]\n",
    );
    write(
        &dir,
        "world.schema.yaml",
        "entities:\n  person: { members: [ann, bo] }\nstate:\n  run.flag: { type: bool, default: false }\n  run.n: { type: int, default: 0 }\n  run.seen: { type: int, default: 0, per: person }\ndefs:\n  a: \"run.n > 0\"\n  b: \"@a && run.flag\"\n",
    );
    write(
        &dir,
        "scenes/reader.lute",
        "---\nkind: scene\nid: demo.reader\non: go\nonce: false\nwhen: \"run.flag\"\n---\n\n## Reader\n\n@narrator: reads run.flag in its when.\n",
    );
    write(
        &dir,
        "scenes/defreader.lute",
        "---\nkind: scene\nid: demo.defreader\non: go\nonce: false\nwhen: \"@a\"\n---\n\n## Def reader\n\n@narrator: expands @a in its when.\n",
    );
    write(
        &dir,
        "scenes/writer.lute",
        "---\nkind: scene\nid: demo.writer\non: go\nonce: false\n---\n\n## Writer\n\n::set{run.flag = true}\n::set{run.seen.ann += 1}\n<branch id=\"pick\">\n  <choice id=\"big\" text=\"Big\" into=\"run.n\" value=\"3\">\n    @narrator: big.\n  </choice>\n  <choice id=\"small\" text=\"Small\">\n    @narrator: small.\n  </choice>\n</branch>\n",
    );
    write(
        &dir,
        "lore/beats.lute",
        "---\nkind: lore\nid: demo.lore\n---\n\n<beat id=\"direct\" on=\"go\" once=\"false\" when=\"run.flag\">\n  @narrator: bundle beat, reads run.flag directly.\n</beat>\n\n<beat id=\"viaDef\" on=\"go\" once=\"false\" when=\"@b\">\n  @narrator: bundle beat, reads run.n through @b, which expands @a.\n</beat>\n\n<beat id=\"family\" on=\"go\" once=\"false\" when=\"run.seen.ann > 0\">\n  @narrator: bundle beat, reads one member of the run.seen family.\n</beat>\n",
    );
    dir
}

fn report(dir: &Path, target: &str) -> Value {
    let output = run(dir, target);
    assert_eq!(output.status.code(), Some(0), "{target}: {output:?}");
    support::data(&output)
}

/// The key of every item in `group` (`writers` reads the report's writers).
fn keys(report: &Value, group: &str) -> Vec<String> {
    let rows = if group == "writers" {
        &report["writers"]
    } else {
        &report["items"][group]
    };
    rows.as_array()
        .unwrap_or_else(|| panic!("no `{group}` in {report}"))
        .iter()
        .map(|row| row["key"].as_str().unwrap().to_string())
        .collect()
}

fn item<'a>(report: &'a Value, group: &str, key: &str) -> &'a Value {
    let rows = if group == "writers" {
        &report["writers"]
    } else {
        &report["items"][group]
    };
    rows.as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == key)
        .unwrap_or_else(|| panic!("{key} not in {group}: {report}"))
}

/// #249: a scene beat's frontmatter `when` is followed for state reads and
/// `@def` references, as a bundle beat's is.
#[test]
fn scene_beat_when_reads_state_and_expands_defs() {
    let dir = dogfood_fixture("impact-scene-when");
    let flag = report(&dir, "state:run.flag");
    let reader = item(&flag, "beats", "scene:demo.reader");
    assert_eq!(reader["reasons"][0]["edge"], "reads", "{reader}");
    assert_eq!(reader["reasons"][0]["reason"], "run.flag", "{reader}");
    assert_eq!(
        reader["reasons"][0]["file"], "scenes/reader.lute",
        "{reader}"
    );
    let def = report(&dir, "def:a");
    assert!(
        keys(&def, "beats").contains(&"scene:demo.defreader".to_string()),
        "{def}"
    );
}

/// #250: a def that expands another def, and what uses it, are affected.
#[test]
fn def_that_expands_a_def_is_followed() {
    let dir = dogfood_fixture("impact-def-def");
    let a = report(&dir, "def:a");
    assert_eq!(keys(&a, "downstream"), ["def:b"], "{a}");
    assert!(
        keys(&a, "disclosures").contains(&"beat:demo.lore.viaDef".to_string()),
        "{a}"
    );
    let n = report(&dir, "state:run.n");
    assert_eq!(keys(&n, "downstream"), ["def:a", "def:b"], "{n}");
    assert!(
        keys(&n, "disclosures").contains(&"beat:demo.lore.viaDef".to_string()),
        "{n}"
    );
}

/// #251: the writers of a state path are reported apart from its readers,
/// resolved from the shot or choice holding the write up to the scene.
#[test]
fn state_target_reports_its_writers_separately() {
    let dir = dogfood_fixture("impact-writers");
    let flag = report(&dir, "state:run.flag");
    assert_eq!(keys(&flag, "writers"), ["scene:demo.writer"], "{flag}");
    let writer = item(&flag, "writers", "scene:demo.writer");
    assert_eq!(writer["reasons"][0]["edge"], "writes", "{writer}");
    assert_eq!(writer["file"], "scenes/writer.lute", "{writer}");
    for group in ["beats", "disclosures", "downstream"] {
        assert!(
            !keys(&flag, group).contains(&"scene:demo.writer".to_string()),
            "a writer is not a reader: {flag}"
        );
    }
    let n = report(&dir, "state:run.n");
    assert_eq!(keys(&n, "writers"), ["scene:demo.writer"], "{n}");
    let human = Command::new(BIN)
        .args([
            "impact",
            "--project",
            dir.to_str().unwrap(),
            "--node",
            "state:run.flag",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8(human.stdout).unwrap();
    assert!(
        text.contains("writers\n  scene:demo.writer [proven]\n    - writes:"),
        "{text}"
    );
    let scene = report(&dir, "scene:demo.reader");
    assert!(scene.get("writers").is_none(), "{scene}");
}

/// #252: a `per:` family covers its members; an undeclared path is a usage
/// error with a did-you-mean.
#[test]
fn state_family_covers_members_and_undeclared_path_is_a_usage_error() {
    let dir = dogfood_fixture("impact-family");
    let family = report(&dir, "state:run.seen");
    assert!(
        keys(&family, "disclosures").contains(&"beat:demo.lore.family".to_string()),
        "{family}"
    );
    assert_eq!(keys(&family, "writers"), ["scene:demo.writer"], "{family}");
    for (target, hint) in [
        ("state:run.typo", None),
        ("state:run.flg", Some("did you mean `run.flag`?")),
        ("state:run.sen", Some("did you mean `run.seen`?")),
    ] {
        let output = run(&dir, target);
        assert_eq!(output.status.code(), Some(2), "{target}: {output:?}");
        let error = support::error(&output);
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("is not a declared state path in this project"),
            "{target}: {error}"
        );
        if let Some(hint) = hint {
            assert!(message.contains(hint), "{target}: {error}");
        }
    }
}

/// #341: a `relation:` target reaches what `fact:` does: frontmatter gates,
/// rules that derive from the relation and the readers of what they derive.
#[test]
fn relation_target_follows_frontmatter_gates_and_rules() {
    let dir = lute_scratch::ScratchDir::named("impact-relation-closure");
    write(
        &dir,
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core: { plugins: {} }\ndefaults:\n  uses: [world.schema.yaml]\n",
    );
    write(
        &dir,
        "world.schema.yaml",
        "entities:\n  person: { members: [ada] }\nrelations:\n  met: { args: [person], tier: run }\n  loyal: { args: [person], derive: true }\nrules:\n  - \"loyal(P) :- met(P)\"\n",
    );
    write(
        &dir,
        "wake.lute",
        "---\nkind: scene\nid: k.wake\non: wake\n---\n\n## Wake\n\n::assert{ met(ada) }\n@narrator: Hello.\n",
    );
    for (file, id, when) in [
        ("battle.lute", "k.battle", "holds('met', ['_'])"),
        ("talk.lute", "k.talk", "holds('loyal', ['ada'])"),
        ("any.lute", "k.any", "holds('loyal', ['_'])"),
    ] {
        write(
            &dir,
            file,
            &format!(
                "---\nkind: scene\nid: {id}\non: talk\nwhen: \"{when}\"\n---\n\n## Shot\n\n@narrator: Hi.\n"
            ),
        );
    }
    let relation = report(&dir, "relation:met");
    let beats = keys(&relation, "beats");
    for scene in ["scene:k.any", "scene:k.battle", "scene:k.talk"] {
        assert!(beats.iter().any(|key| key == scene), "{scene}: {relation}");
    }
}

/// #332: an `occasion:` target lists every beat and objective on the
/// occasion, and a name the project does not use is refused.
#[test]
fn occasion_target_lists_every_answerer_and_refuses_a_typo() {
    let dir = lute_scratch::ScratchDir::named("impact-occasion-answerers");
    write(
        &dir,
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core: { plugins: {} }\n",
    );
    write(
        &dir,
        "scenes/meet.lute",
        "---\nkind: scene\nid: meet\non: talk\n---\n\n## S\n\n@narrator: hello\n",
    );
    write(
        &dir,
        "lore/notes.lute",
        "---\nkind: lore\nid: notes\n---\n\n<beat id=\"bundle\" on=\"talk\">\n@narrator: bundle\n</beat>\n\n<entry id=\"rumor\" on=\"talk\">\n@narrator: rumor\n</entry>\n",
    );
    write(
        &dir,
        "quests/q.lute",
        "---\nkind: quest\n---\n\n<quest id=\"chat\" start=\"true\">\n<objective id=\"speak\" on=\"talk\" done=\"true\">\n</objective>\n</quest>\n",
    );
    let talk = report(&dir, "occasion:talk");
    for (group, key) in [
        ("beats", "scene:meet"),
        ("disclosures", "beat:notes.bundle"),
        ("disclosures", "entry:rumor"),
        ("objectives", "objective:chat.speak"),
    ] {
        assert!(
            keys(&talk, group).iter().any(|found| found == key),
            "{key}: {talk}"
        );
    }
    let typo = run(&dir, "occasion:talks");
    assert_eq!(typo.status.code(), Some(2), "{typo:?}");
    let error = support::error(&typo);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("`talks` is not an occasion of this project — did you mean `talk`?"),
        "{error}"
    );
}
