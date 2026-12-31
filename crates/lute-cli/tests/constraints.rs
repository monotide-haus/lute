use crate::support;

use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn manifest(constraints: &str) -> String {
    format!(
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {{}}\nconstraints:\n{constraints}"
    )
}

fn run(root: &Path, args: &[&str]) -> (i32, String) {
    let output = Command::new(BIN)
        .args(args)
        .arg("--project")
        .arg(root)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code().unwrap_or(2), text)
}

fn scene(id: &str, extra: &str) -> String {
    format!("---\nkind: scene\nid: {id}\n{extra}---\n\n## Main\n@narrator: hello\n")
}

#[test]
fn reachable_reports_holds_and_unknown_without_false_violation() {
    let root = lute_scratch::ScratchDir::named("reachable");
    write(
        &root,
        "lute.project.yaml",
        &manifest(
            "  - id: r\n    kind: reachable\n    node: scene:open\n  - id: u\n    kind: reachable\n    node: scene:missing\n",
        ),
    );
    write(&root, "open.lute", &scene("open", ""));
    let (code, out) = run(&root, &["constraints"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("r: reachable holds [proven]"), "{out}");
    assert!(out.contains("u: reachable unknown [unknown]"), "{out}");
    assert!(!out.contains("W-CONSTRAINT-UNKNOWN"), "{out}");
    assert!(!out.contains("E-CONSTRAINT-VIOLATED"), "{out}");
}

#[test]
fn completable_violation_and_run_witness_are_distinct() {
    let root = lute_scratch::ScratchDir::named("completable");
    write(
        &root,
        "lute.project.yaml",
        &manifest("  - id: c\n    kind: completable\n    quest: q\n"),
    );
    write(
        &root,
        "q.lute",
        "---\nkind: quest\nid: q\nstate:\n  run.done: { type: bool, default: false }\n---\n<quest id=\"q\" start=\"false\">\n  <objective id=\"o\" done=\"run.done\"/>\n</quest>\n",
    );
    let (code, out) = run(&root, &["constraints"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("c: completable violated [proven]"), "{out}");
    write(
        &root,
        "plays/q.play.yaml",
        "steps: []\n# mentions complete but never executes a completion transition\n",
    );
    let (code, out) = run(&root, &["constraints", "--all-scripts"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("c: completable violated [proven]")
            || out.contains("c: completable unknown [unknown]"),
        "{out}"
    );
    assert!(!out.contains("witness:"), "{out}");
    write(
        &root,
        "q.lute",
        "---\nkind: quest\nid: q\nstate:\n  run.done: { type: bool, default: false }\n---\n<quest id=\"q\" start=\"true\">\n  <objective id=\"o\" done=\"run.done\"/>\n</quest>\n",
    );
    write(
        &root,
        "tests/q-seeded.test.yaml",
        "file: ../q.lute\nquests: { q: complete }\nexpect:\n  quests: { q: complete }\n  end: complete\n",
    );
    let (code, out) = run(&root, &["constraints", "--all-scripts"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("c: completable unknown [unknown]"), "{out}");
    write(
        &root,
        "tests/q.test.yaml",
        "file: ../q.lute\nstate: { run.done: true }\nexpect:\n  quests: { q: complete }\n  end: complete\n",
    );
    let (code, out) = run(&root, &["constraints", "--all-scripts"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("c: completable holds [witnessed]"), "{out}");
    assert!(out.contains("tests/q.test.yaml: q -> complete"), "{out}");
}

#[test]
fn speaks_only_when_uses_full_guard_context_and_voice_over_lines() {
    let root = lute_scratch::ScratchDir::named("speaks");
    write(
        &root,
        "lute.project.yaml",
        &manifest(
            "  - id: h\n    kind: speaksOnlyWhen\n    speaker: brann\n    when: \"holds('ok', ['brann'])\"\n",
        ),
    );
    write(
        &root,
        "world.schema.yaml",
        "entities:\n  npc: { members: [brann] }\nrelations:\n  ok: { args: [npc], tier: run }\n",
    );
    write(
        &root,
        "scene.lute",
        "---\nkind: scene\nid: test\nuses: [world.schema.yaml]\n---\n<beat id=\"b\" when=\"holds('ok', ['brann'])\">\n  <branch id=\"x\"><choice id=\"y\" when=\"holds('ok', ['brann'])\">\n    @brann{vo}: guarded\n  </choice></branch>\n</beat>\n",
    );
    let (code, out) = run(&root, &["constraints"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("h: speaksOnlyWhen holds [proven]"), "{out}");

    write(
        &root,
        "scene.lute",
        "---\nkind: scene\nid: test\nuses: [world.schema.yaml]\n---\n<beat id=\"b\" when=\"!holds('ok', ['brann'])\">\n  @brann{os}: contradicted\n</beat>\n",
    );
    let (code, out) = run(&root, &["constraints"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("h: speaksOnlyWhen violated [proven]"), "{out}");
    assert!(out.contains("scene.lute"), "{out}");

    write(
        &root,
        "scene.lute",
        "---\nkind: scene\nid: test\nuses: [world.schema.yaml]\nstate:\n  run.flag: { type: bool, default: false }\n---\n## Main\n@brann{vo}: undecided\n",
    );
    let (code, out) = run(&root, &["constraints"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("h: speaksOnlyWhen unknown [unknown]"), "{out}");
    assert!(!out.contains("W-CONSTRAINT-UNKNOWN"), "{out}");
    assert!(!out.contains("E-CONSTRAINT-VIOLATED"), "{out}");
}

#[test]
fn no_single_slot_progress_is_bounded_and_scoped() {
    let root = lute_scratch::ScratchDir::named("slots");
    write(
        &root,
        "lute.project.yaml",
        &manifest("  - id: n\n    kind: noSingleSlotProgress\n    quest: '*'\n"),
    );
    write(
        &root,
        "world.schema.yaml",
        "state:\n  run.day: { type: int, default: 1, owner: engine }\n  run.slot: { type: { enum: [morning, night] }, default: morning, owner: engine }\nclock:\n  day: run.day\n  slot: run.slot\n  slots: [morning, night]\n",
    );
    write(
        &root,
        "q.lute",
        "---\nkind: quest\nid: q\nuses: [world.schema.yaml]\n---\n<quest id=\"q\" start=\"true\">\n  <objective id=\"o\" done=\"false\"/>\n</quest>\n",
    );
    let out = Command::new(BIN)
        .args(["constraints", "--json", "--project"])
        .arg(&*root)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let v = support::data(&out);
    assert!(
        v["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["verdict"] == "holds"),
        "{v}"
    );
    assert!(
        v.to_string()
            .contains("declared clock windows; no path search"),
        "{v}"
    );
}

#[test]
fn declaration_errors_are_field_anchored_and_unknown_is_not_a_warning() {
    let root = lute_scratch::ScratchDir::named("decl");
    write(
        &root,
        "lute.project.yaml",
        &manifest("  - id: bad\n    kind: nope\n    unknown: x\n"),
    );
    write(
        &root,
        "scene.lute",
        "---\nkind: scene\nid: test\n---\n@narrator: hi\n",
    );
    let (code, out) = run(&root, &["check"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("E-CONSTRAINT-DECL"), "{out}");
    assert!(!out.contains("W-CONSTRAINT-UNKNOWN"), "{out}");

    write(
        &root,
        "lute.project.yaml",
        &manifest(
            "  - id: bad\n    kind: speaksOnlyWhen\n    speaker: brann\n    when: \"holds('felled', ['brann'])\"\n",
        ),
    );
    write(
        &root,
        "world.schema.yaml",
        "relations:\n  felled: { args: [foe], kind: fact }\nentities:\n  foe: { members: [regent] }\n  npc: { members: [brann] }\n",
    );
    write(
        &root,
        "scene.lute",
        "---\nkind: scene\nuses: [world.schema.yaml]\n---\n@brann: hi\n",
    );
    let (code, out) = run(&root, &["check"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("E-CONSTRAINT-DECL"), "{out}");
    for (constraints, needle) in [
        (
            "  - id: m\n    kind: reachable\n    extra: x\n    node: scene:test\n",
            "unknown key",
        ),
        ("  - id: m\n    kind: nope\n", "unknown constraint kind"),
        (
            "  - id: m\n    kind: reachable\n",
            "missing a required field",
        ),
        (
            "  - id: m\n    kind: reachable\n    node: malformed\n",
            "bad constraint node reference",
        ),
        (
            "  - id: m\n    kind: reachable\n    node: scene:test\n  - id: m\n    kind: reachable\n    node: scene:test\n",
            "duplicate constraint id",
        ),
        (
            "  - id: m\n    kind: speaksOnlyWhen\n    speaker: brann\n    when: \"[\"\n",
            "not valid CEL",
        ),
    ] {
        write(&root, "lute.project.yaml", &manifest(constraints));
        let (code, out) = run(&root, &["check"]);
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("E-CONSTRAINT-DECL"), "{out}");
        assert!(out.contains(needle), "{out}");
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

/// #145: a play that completes a quest witnesses it. The `play-hub` fixture's
/// `tour` play settles `quest firstEscape -> complete` on its second hub visit.
#[test]
fn a_play_that_completes_a_quest_is_a_witness() {
    let root = lute_scratch::ScratchDir::named("play-witness");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/play-hub"),
        &root,
    );
    let project = root.join("lute.project.yaml");
    let mut text = std::fs::read_to_string(&project).unwrap();
    text.push_str("constraints:\n  - id: c\n    kind: completable\n    quest: firstEscape\n");
    std::fs::write(&project, text).unwrap();

    let (code, out) = run(&root, &["constraints"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("c: completable unknown [unknown]"), "{out}");

    for selection in [
        vec!["--all-scripts"],
        vec!["--scripts", "plays/tour.play.yaml"],
    ] {
        let mut args = vec!["constraints"];
        args.extend(&selection);
        let out = Command::new(BIN)
            .args(&args)
            .arg("--project")
            .arg(&root)
            .current_dir(&root)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(0), "{selection:?}: {text}");
        assert!(
            text.contains("c: completable holds [witnessed]"),
            "{selection:?}: {text}"
        );
        assert!(
            text.contains("plays/tour.play.yaml: firstEscape -> complete"),
            "{selection:?}: {text}"
        );
    }

    // `context --script` classifies the same play as a witness of the quest.
    let quest = root.join("quests/first-escape.lute");
    let out = Command::new(BIN)
        .args(["context"])
        .arg(&quest)
        .args([
            "--node",
            "quest:firstEscape",
            "--scripts",
            "plays",
            "--json",
        ])
        .arg("--project")
        .arg(&root)
        .current_dir(&root)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    let tour = v["plays"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["file"] == "plays/tour.play.yaml")
        .unwrap_or_else(|| panic!("{v}"));
    assert_eq!(tour["classification"], "witnessed", "{v}");
}

/// A `--script` that names no file is refused, not an empty selection: by
/// `constraints`, also in a project without constraints, and by `context`.
#[test]
fn a_missing_witness_script_is_refused() {
    let root = lute_scratch::ScratchDir::named("missing-script");
    write(
        &root,
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n",
    );
    write(&root, "open.lute", &scene("open", ""));
    let missing = root.join("nope.play.yaml");
    let scene_file = root.join("open.lute");
    let missing = missing.to_str().unwrap();
    for args in [
        vec!["constraints"],
        vec![
            "context",
            scene_file.to_str().unwrap(),
            "--node",
            "scene:open",
        ],
    ] {
        let out = Command::new(BIN)
            .args(&args)
            .args(["--scripts", missing, "--json", "--project"])
            .arg(&*root)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let error = support::error(&out);
        assert_eq!(error["code"], "PATH_NOT_FOUND", "{args:?}: {error}");
        assert_eq!(error["x-lute"]["path"], missing, "{args:?}: {error}");
    }
}

/// Guards are compared by meaning (dsl 0.34.0 §5.2): a stronger guard and a
/// guard through a def hold, a contrary one is violated, and a guard that
/// merely starts with the condition's `!` form is undecided, never violated.
#[test]
fn speaks_only_when_compares_guards_by_meaning() {
    let root = lute_scratch::ScratchDir::named("speaks-meaning");
    let mut declared = String::new();
    for (id, speaker, when) in [
        ("same", "ann", "run.day >= 3"),
        ("stronger", "bo", "run.day >= 3"),
        ("via-def", "cy", "run.day >= 3"),
        ("contrary", "di", "run.day >= 3"),
        ("either", "ed", "run.x || run.y"),
    ] {
        declared.push_str(&format!(
            "  - {{ id: {id}, kind: speaksOnlyWhen, speaker: {speaker}, when: \"{when}\" }}\n"
        ));
    }
    write(&root, "lute.project.yaml", &manifest(&declared));
    write(
        &root,
        "world.schema.yaml",
        "state:\n  run.day: { type: int, default: 0 }\n  run.x: { type: bool, default: false }\n  run.y: { type: bool, default: false }\n",
    );
    write(
        &root,
        "a.lute",
        "---\nkind: scene\nid: a\nuses: [world.schema.yaml]\ndefs:\n  late: { type: bool, cel: \"run.day >= 3\" }\n---\n## S\n\n@ann{when=\"run.day >= 3\"}: same text\n@bo{when=\"run.day >= 4\"}: stronger\n@cy{when=\"@late\"}: via a def\n@di{when=\"run.day < 3\"}: contrary\n@ed{when=\"!run.x || run.y\"}: true when run.y is true\n",
    );
    let (code, out) = run(&root, &["constraints"]);
    assert_eq!(code, 1, "{out}");
    for line in [
        "same: speaksOnlyWhen holds [proven]",
        "stronger: speaksOnlyWhen holds [proven]",
        "via-def: speaksOnlyWhen holds [proven]",
        "contrary: speaksOnlyWhen violated [proven]",
        "either: speaksOnlyWhen unknown [unknown]",
    ] {
        assert!(out.contains(line), "{line}:\n{out}");
    }
}
