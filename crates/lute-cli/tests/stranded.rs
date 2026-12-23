//! 0.41.0 §3.4: `W-OBJECTIVE-STRANDED` fires, in a project that checks
//! without errors, for an objective only clock-windowed beats can complete; it
//! skips a quest that re-arms and an objective something else can complete.

use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

const DONE: &str = "<objective id=\"done\" done=\"run.done\"/>";

/// A quest document holding `body` and a clocked scene that sets `run.done`
/// through the effects component `mark`; `other` is the body of one more
/// scene, which is no beat.
fn project(tag: &str, quest_attrs: &str, body: &str, other: Option<&str>) -> std::process::Output {
    let dir = lute_scratch::ScratchDir::named(tag);
    write(
        &dir,
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\ndefaults:\n  luteVersion: \"0.54.0\"\n  uses: [world.schema.yaml]\n  components: [components/mark.component.lute]\n",
    );
    write(
        &dir,
        "world.schema.yaml",
        "state:\n  run.day: { type: int, default: 1, owner: engine }\n  \
         run.slot: { type: { enum: [morning, evening] }, default: evening, owner: engine }\n  \
         run.done: { type: bool, default: false }\nclock:\n  day: run.day\n  slot: run.slot\n  \
         slots: [morning, evening]\n  raise: tick\n  raiseAtStart: true\n",
    );
    write(
        &dir,
        "components/mark.component.lute",
        "---\ncomponent: mark\neffects: true\n---\n\n## Mark\n\n::set{run.done = true}\n",
    );
    write(
        &dir,
        "quests/q.lute",
        &format!(
            "---\nkind: quest\nid: quests\n---\n<quest id=\"main\" {quest_attrs} start=\"true\">\n\
             {body}\n</quest>\n"
        ),
    );
    write(
        &dir,
        "scenes/main.lute",
        "---\nkind: scene\nid: main\non: tick\nwhen: \"clock.index == 1\"\nadvances: slot\n---\n\
         ## Main\n@narrator: Main.\n::use{component=\"mark\"}\n",
    );
    if let Some(other) = other {
        write(
            &dir,
            "scenes/later.lute",
            &format!("---\nkind: scene\nid: later\n---\n## Later\n@narrator: Later.\n{other}\n"),
        );
    }
    Command::new(BIN)
        .arg("check")
        .arg("--project")
        .arg(&*dir)
        .output()
        .unwrap()
}

#[test]
fn stranded_fires_in_a_valid_project_only_when_nothing_else_can_complete() {
    let out = project("stranded-fires", "tier=\"user\"", DONE, None);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(
        text.contains(
            "warning [W-OBJECTIVE-STRANDED] required objective `done` can only be completed by \
             beats whose clock windows close at day 1 evening; it has no `until=` or `by=`"
        ),
        "{text}"
    );
    let handler = format!("{DONE}\n<on event=\"questActive\">\n::use{{component=\"mark\"}}\n</on>");
    for (tag, attrs, body, other) in [
        ("stranded-run", "tier=\"run\"", DONE, None),
        (
            "stranded-rearm",
            "tier=\"user\" rearm=\"run.day > 1\"",
            DONE,
            None,
        ),
        (
            "stranded-other-writer",
            "tier=\"user\"",
            DONE,
            Some("::set{run.done = true}"),
        ),
        (
            "stranded-scene-use",
            "tier=\"user\"",
            DONE,
            Some("::use{component=\"mark\"}"),
        ),
        ("stranded-handler-use", "tier=\"user\"", &handler, None),
        // Judged at the clock's own raise, beat or no beat.
        (
            "stranded-occasion",
            "tier=\"user\"",
            "<objective id=\"done\" on=\"tick\" done=\"true\"/>",
            None,
        ),
        // Already done on the schema default.
        (
            "stranded-default",
            "tier=\"user\"",
            "<objective id=\"done\" done=\"!run.done\"/>",
            None,
        ),
    ] {
        let out = project(tag, attrs, body, other);
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(0), "{tag}:\n{text}");
        assert!(!text.contains("W-OBJECTIVE-STRANDED"), "{tag}:\n{text}");
    }
}
