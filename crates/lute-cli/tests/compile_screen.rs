//! `lute compile` on a `kind: screen` document prints its A2UI messages,
//! decided from the declared defaults and `--data`.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::{json, Value};

const PROJECT: &str = "\
pluginsDir: plugins/
defaultProfile: all
profiles:
  all:
    plugins: { demo.ui: true }
";

const PLUGIN: &str = "\
id: demo.ui
version: 0.1.0
kind: capability
catalogId: demo
depends: [ { id: lute.core, range: \"^0.0.1\" } ]
exports:
  directives: directives/
";

const COMPONENTS: &str = "\
directives:
  - name: column
    component: { name: Column }
    attrs: [ { name: children, required: true, type: { list: component } } ]
  - name: text
    component: { name: Text }
    attrs: [ { name: text, required: true, type: string } ]
";

/// `data.role` has no default, so the second child needs `--data`.
const SCREEN: &str = r#"---
kind: screen
state:
  data.user.name: { type: string, default: "Kim" }
  data.user.age: { type: int, default: 20 }
  data.role: { type: string }
---
<column>
  ::text{text="{{data.user.name}}"}
  ::text{text="Admin" when="data.role == 'admin'"}
</column>
"#;

const SCENE: &str = "\
---
kind: scene
id: intro
---
## One
@narrator: Hello.
";

fn project() -> lute_scratch::ScratchDir {
    let dir = lute_scratch::ScratchDir::named("compile-screen");
    for (path, content) in [
        ("lute.project.yaml", PROJECT),
        ("plugins/demo.ui/plugin.yaml", PLUGIN),
        ("plugins/demo.ui/directives/ui.yaml", COMPONENTS),
        ("profile.lute", SCREEN),
        ("intro.lute", SCENE),
        ("data.json", r#"{"role": "admin", "user": {"name": "Lee"}}"#),
    ] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    dir
}

fn lute(project: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lute"))
        .args(args)
        .current_dir(project)
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).unwrap()
}

#[test]
fn data_replaces_the_declared_defaults_it_names() {
    let project = project();
    let out = lute(
        &project,
        &["compile", "profile.lute", "--data", "data.json"],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let messages: Value = serde_json::from_str(&stdout(&out)).unwrap();
    let surface = &messages[0]["createSurface"];
    assert_eq!(messages.as_array().unwrap().len(), 1);
    assert_eq!(surface["catalogId"], "demo");
    assert_eq!(
        surface["dataModel"],
        json!({ "role": "admin", "user": { "name": "Lee", "age": 20 } })
    );
    assert_eq!(
        surface["components"],
        json!([
            { "id": "root", "component": "Column", "children": ["root_0", "root_1"] },
            { "id": "root_0", "component": "Text", "text": { "@path": "/user/name" } },
            { "id": "root_1", "component": "Text", "text": "Admin" },
        ])
    );
}

#[test]
fn data_the_screen_does_not_declare_fails_the_compile() {
    let project = project();
    for (data, says) in [
        (
            r#"{"role": "admin", "user": {"nmae": "Lee"}}"#,
            "did you mean `data.user.name`",
        ),
        (r#"{"data.role": "admin"}"#, "the names after `data.`"),
        (
            r#"{"role": "admin", "user": {"age": "20"}}"#,
            "`data.user.age` a string",
        ),
        (
            r#"{"role": "admin", "user": "Lee"}"#,
            "`data.user` a string",
        ),
    ] {
        std::fs::write(project.join("wrong.json"), data).unwrap();
        let out = lute(
            &project,
            &["compile", "profile.lute", "--data", "wrong.json"],
        );
        assert_eq!(out.status.code(), Some(1), "{data}: {out:?}");
        let text = stdout(&out);
        assert!(
            text.contains("[E-SCREEN-DATA]") && text.contains(says),
            "{data}: {text}"
        );
    }
}

#[test]
fn a_condition_without_a_value_fails_the_compile_at_its_position() {
    let project = project();
    let out = lute(&project, &["compile", "profile.lute"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let text = stdout(&out);
    assert!(
        text.starts_with("profile.lute:10:")
            && text.contains("[E-SCREEN-DATA]")
            && text.contains("`data.role`"),
        "{text}"
    );
    // The document itself is sound: only the data is missing.
    let check = lute(&project, &["check", "profile.lute"]);
    assert_eq!(check.status.code(), Some(0), "{check:?}");
}

#[test]
fn data_belongs_to_a_screen() {
    let project = project();
    for args in [
        &["compile", "intro.lute", "--data", "data.json"][..],
        &["compile", "-o", "out", "--data", "data.json"],
        &["compile", "--stream", "intro.lute", "--data", "data.json"],
    ] {
        let out = lute(&project, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("--data"),
            "{args:?}: {out:?}"
        );
    }
}

#[test]
fn a_project_with_a_screen_checks_and_compiles_its_stories() {
    let project = project();
    let check = lute(&project, &["check"]);
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let compile = lute(&project, &["compile", "-o", "out"]);
    assert_eq!(compile.status.code(), Some(0), "{compile:?}");
    assert!(
        String::from_utf8_lossy(&compile.stderr).contains("1 screen document(s) not written"),
        "{compile:?}"
    );
    assert!(project.join("out/intro.lute.json").is_file());
    assert!(!project.join("out/profile.lute.json").exists());
}

#[test]
fn a_trace_refuses_a_screen() {
    let project = project();
    let out = lute(&project, &["trace", "profile.lute"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let text = format!("{}{}", stdout(&out), String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        text.matches("`kind: screen` documents cannot be traced yet")
            .count(),
        1,
        "{text}"
    );
}
