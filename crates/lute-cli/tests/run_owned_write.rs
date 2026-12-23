use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn artifact(tag: &str, ir: serde_json::Value) -> (lute_scratch::ScratchDir, PathBuf) {
    let dir = lute_scratch::ScratchDir::named(tag);
    let path = dir.join("artifact.json");
    std::fs::write(&path, serde_json::to_vec(&ir).unwrap()).unwrap();
    (dir, path)
}

fn run(ir: serde_json::Value) -> std::process::Output {
    let (_dir, path) = artifact("test", ir);
    Command::new(BIN)
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap()
}

fn base() -> serde_json::Value {
    serde_json::json!({"irVersion":"0.54.0", "kind":"scene", "requiredSemantics":["lute.core/1"], "commands":[]})
}

#[test]
fn run_refuses_engine_owned_state_write_before_execution() {
    let mut ir = base();
    ir["state"] = serde_json::json!([{"path":"clock.day", "owner":"engine"}]);
    ir["commands"] = serde_json::json!([{"kind":"set", "position":"set", "path":"clock.day", "op":"=", "value":"1"}]);
    let out = run(ir);
    assert_eq!(out.status.code(), Some(1));
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("E-RUN-OWNED-WRITE"), "{error}");
}

#[test]
fn run_refuses_reserved_relation_assert_before_execution() {
    let mut ir = base();
    ir["requiredSemantics"] = serde_json::json!(["lute.core/1", "lute.knowledge.facts/1"]);
    ir["relations"] = serde_json::json!([{"name":"engineFact", "reserved":true}]);
    ir["commands"] = serde_json::json!([{"kind":"assert", "position":"assert", "relation":"engineFact", "args":[]}]);
    let out = run(ir);
    assert_eq!(out.status.code(), Some(1));
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("E-RUN-OWNED-WRITE"), "{error}");
}

/// #338: a directive's declared effects are the engine's own writes, so `run`
/// applies them to reserved relations and `owner: engine` paths.
#[test]
fn run_applies_directive_effects_to_engine_owned_targets() {
    let dir = lute_scratch::ScratchDir::named("run-effect-owned");
    for (rel, text) in [
        (
            "lute.project.yaml",
            "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    \
             plugins: { town: true }\ndefaults:\n  uses: [world.schema.yaml]\n",
        ),
        (
            "world.schema.yaml",
            "state:\n  run.gold: { type: int, default: 0, owner: engine }\n\
             entities:\n  item: { members: [key] }\n\
             relations:\n  holding: { args: [item], tier: run, reserved: true }\n",
        ),
        (
            "plugins/town/plugin.yaml",
            "id: town\nversion: 0.1.0\nkind: capability\n\
             depends: [ { id: lute.core, range: \"^0.0.1\" } ]\n\
             exports:\n  directives: directives/\n",
        ),
        (
            "plugins/town/directives/d.yaml",
            "directives:\n  - name: give\n    attrs:\n      \
             - { name: item, required: true, type: { entity: item } }\n    effects:\n      \
             writes:\n        - { scope: run, path: [gold], value: { op: increment, by: 1 } }\n      \
             asserts: [\"holding(@item)\"]\n",
        ),
        (
            "scenes/wake.lute",
            "---\nkind: scene\nid: wake\non: go\n---\n\n## Wake\n::give{item=\"key\"}\n\
             @narrator{when=\"holds('holding', ['key'])\"}: You have the key.\n",
        ),
    ] {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let compiled = Command::new(BIN)
        .args(["compile", "--project"])
        .arg(&*dir)
        .arg("-o")
        .arg(dir.join("out"))
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}{}",
        String::from_utf8_lossy(&compiled.stdout),
        String::from_utf8_lossy(&compiled.stderr)
    );
    let out = Command::new(BIN)
        .arg("run")
        .arg(dir.join("out/scenes/wake.lute.json"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("run.gold = 1"), "{stdout}");
    assert!(stdout.contains("You have the key."), "{stdout}");
}
