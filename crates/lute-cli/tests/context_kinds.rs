//! `lute context` offers a section only when the profile allows a document
//! kind that can use it (`permissions.kinds`), and teaches screen documents
//! where `screen` is allowed.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

const PROJECT: &str = "\
pluginsDir: plugins/
defaultProfile: all
profiles:
  all:
    plugins: { demo.ui: true }
  screens:
    plugins: { demo.ui: true }
    permissions: { kinds: [screen], quests: false }
  stories:
    plugins: { demo.ui: true }
    permissions: { kinds: [scene, quest, lore] }
  scenes:
    plugins: { demo.ui: true }
    permissions: { kinds: [scene], directives: [use, body] }
";

const PLUGIN: &str = "\
id: demo.ui
version: 0.1.0
kind: capability
catalogId: demo
depends: [ { id: lute.core, range: \"^0.0.1\" } ]
exports:
  directives: directives/
  functions: functions/
";

const COMPONENTS: &str = r#"directives:
  - name: panel
    component: { name: Panel }
    description: Groups content under a heading
    example: |-
      <panel title="Profile">
        ::button{label="Save" action="save()"}
      </panel>
    attrs:
      - { name: title, type: string }
      - { name: children, required: true, type: { list: component } }
      - { name: footer, type: component }
  - name: button
    component: { name: Button }
    example: '::button{label="Save" action="save()"}'
    attrs:
      - { name: label, type: string, required: true }
      - { name: variant, type: { enum: [plain, primary] }, default: plain }
      - { name: action, type: action, required: true }
  - name: stepper
    component: { name: Stepper }
    description: Progress through a list of steps
    example: |-
      <stepper>
        ::steps{title="Sign in"}
      </stepper>
    attrs:
      - { name: tags, type: { list: string } }
      - name: steps
        required: true
        type:
          list:
            record:
              - { name: title, type: string, required: true }
              - { name: state, type: { enum: [done, current, upcoming] }, default: upcoming }
              - name: badges
                type: { list: { record: [ { name: tone, type: { enum: [calm, loud] }, required: true } ] } }
              - { name: detail, type: component }
      - { name: notes, type: { list: { map: { key: string, value: string } } } }
"#;

const FUNCTIONS: &str = "\
functions:
  - { name: required, args: [ { name: value, type: string, required: true } ], returns: bool }
  - name: length
    description: Checks how long a text is
    args:
      - { name: value, type: string, required: true }
      - { name: max, type: int }
    returns: bool
";

const DOCUMENT: &str = r#"---
kind: screen
state:
  data.form.email: { type: string, default: "" }
  data.rows: { type: { list: { record: [ { name: title, type: string }, { name: state, type: { enum: [open, closed] } } ] } } }
defs:
  filled: "data.form.email != ''"
  returning: "visited('intro')"
---
<panel>
  ::button{label="Save" action="save()"}
</panel>
"#;

const SCREEN_KEYS: [&str; 5] = [
    "screenSyntax",
    "screenComponents",
    "functions",
    "screenData",
    "screenCommands",
];

fn project() -> lute_scratch::ScratchDir {
    let dir = lute_scratch::ScratchDir::named("context-kinds");
    for (path, content) in [
        ("lute.project.yaml", PROJECT),
        ("plugins/demo.ui/plugin.yaml", PLUGIN),
        ("plugins/demo.ui/directives/ui.yaml", COMPONENTS),
        ("plugins/demo.ui/functions/ui.yaml", FUNCTIONS),
        ("screens/profile.lute", DOCUMENT),
    ] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    dir
}

fn context(project: &Path, profile: &str, extra: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_lute"))
        .arg("context")
        .arg(project.join("screens/profile.lute"))
        .arg("--project")
        .arg(project)
        .args(["--permission-profile", profile])
        .args(extra)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn surface(project: &Path, profile: &str) -> Value {
    serde_json::from_str(&context(project, profile, &["--json"])).unwrap()
}

fn has_line(text: &str, line: &str) -> bool {
    text.lines().any(|l| l == line)
}

#[test]
fn a_screen_only_profile_opens_with_the_screen_rules_and_names_no_story_construct() {
    let project = project();
    let text = context(&project, "screens", &[]);
    assert!(
        text.starts_with("screenSyntax (how to write a `kind: screen` document):\n"),
        "{text}"
    );
    for form in [text, context(&project, "screens", &["--json"])] {
        let lower = form.to_lowercase();
        for word in [
            "quest", "beat", "reward", "speaker", "delivery", "occasion", "scene", "visited",
        ] {
            assert!(!lower.contains(word), "`{word}` in:\n{form}");
        }
    }
    assert_eq!(
        surface(&project, "screens")["permissions"],
        json!({ "layers": [{ "kinds": ["screen"] }] })
    );
}

#[test]
fn formatted_text_is_taught_only_where_the_catalog_has_the_function() {
    let project = project();
    let text = context(&project, "screens", &[]);
    assert!(text.contains("No text may stand around it"), "{text}");
    assert!(!text.contains("formatted string"), "{text}");

    let functions = format!(
        "{FUNCTIONS}  - {{ name: formatString, args: [ {{ name: value, type: string, required: \
         true }} ], returns: string }}\n"
    );
    std::fs::write(project.join("plugins/demo.ui/functions/ui.yaml"), functions).unwrap();
    let text = context(&project, "screens", &[]);
    assert!(
        text.contains("text around it makes a formatted string"),
        "{text}"
    );
}

#[test]
fn a_scalar_is_explained_only_where_a_component_uses_it() {
    let project = project();
    let rule = "An attribute typed `text|number|bool`";
    assert!(!context(&project, "screens", &[]).contains(rule));

    let components = format!(
        "{COMPONENTS}  - name: gauge\n    component: {{ name: Gauge }}\n    attrs: [ {{ name: \
         value, required: true, type: scalar }} ]\n"
    );
    std::fs::write(
        project.join("plugins/demo.ui/directives/ui.yaml"),
        components,
    )
    .unwrap();
    let text = context(&project, "screens", &[]);
    assert_eq!(text.matches(rule).count(), 1, "{text}");
    assert!(
        has_line(&text, "  gauge(value: text|number|bool)"),
        "{text}"
    );
}

#[test]
fn a_component_is_a_signature_line_and_its_example() {
    let project = project();
    let text = context(&project, "screens", &[]);
    let expected = r#"  button(label: string, variant?: plain|primary = plain, action: action)
    ::button{label="Save" action="save()"}
  panel(title?: string) { component…; <footer> component? } — Groups content under a heading
    <panel title="Profile">
      ::button{label="Save" action="save()"}
    </panel>
  stepper(tags?: [string]) { steps(title: string, state?: done|current|upcoming = upcoming) { badges?(tone: calm|loud)…; component? }…; notes?(*: string)… } — Progress through a list of steps
    <stepper>
      ::steps{title="Sign in"}
    </stepper>
functions (2; for `action` and `::check`):
  length(value: string, max?: int): bool — Checks how long a text is
  required(value: string): bool
"#;
    assert!(text.contains(expected), "{text}");
}

#[test]
fn the_json_form_carries_row_fields_at_every_depth() {
    let project = project();
    let surface = surface(&project, "screens");
    let stepper = surface["screenComponents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "stepper")
        .unwrap();
    assert_eq!(
        stepper["children"][0],
        json!({
            "name": "steps", "kind": "rows", "takes": "many", "required": true,
            "attrs": [
                { "name": "title", "type": "string", "required": true },
                { "name": "state", "type": "enum", "domain": ["done", "current", "upcoming"],
                  "required": false, "default": "upcoming" },
            ],
            "children": [
                { "name": "badges", "kind": "rows", "takes": "many", "required": false,
                  "attrs": [
                      { "name": "tone", "type": "enum", "domain": ["calm", "loud"],
                        "required": true },
                  ] },
                { "name": "detail", "kind": "slot", "takes": "one", "required": false },
            ],
        })
    );
}

#[test]
fn declared_data_is_listed_with_its_row_fields_and_is_not_story_state() {
    let project = project();
    let text = context(&project, "all", &[]);
    for line in [
        "  data.form.email: string = \"\"",
        "  data.rows: [{ title: string, state: open|closed }]",
    ] {
        assert!(has_line(&text, line), "missing `{line}`:\n{text}");
    }
    let state = surface(&project, "all")["stateSchema"].clone();
    assert!(
        !state
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["path"].as_str().unwrap().starts_with("data.")),
        "{state}"
    );
}

#[test]
fn a_screen_only_profile_lists_only_the_defs_that_read_data() {
    let project = project();
    let names = |profile: &str| -> Vec<String> {
        surface(&project, profile)["defs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names("screens"), ["filled"]);
    assert_eq!(names("all"), ["filled", "returning"]);
}

#[test]
fn a_story_only_profile_shows_no_component() {
    let project = project();
    let surface = surface(&project, "stories");
    for key in SCREEN_KEYS {
        assert!(surface.get(key).is_none(), "{key}: {surface}");
    }
    let text = context(&project, "stories", &[]);
    for absent in ["screenSyntax", "stepper", "upcoming", "Groups content"] {
        assert!(!text.contains(absent), "`{absent}` in:\n{text}");
    }
    assert!(text.contains("\nquestKeys ("), "{text}");
}

#[test]
fn the_default_profile_shows_both_vocabularies() {
    let project = project();
    let surface = surface(&project, "all");
    for key in
        SCREEN_KEYS
            .into_iter()
            .chain(["directives", "beatKeys", "questKeys", "deliveryFlags"])
    {
        assert!(surface.get(key).is_some(), "{key}: {surface}");
    }
    let text = context(&project, "all", &[]);
    assert!(text.starts_with("\nCEL conditions"), "{text}");
    assert!(text.contains("\nbuiltinDirectives (10):\n"), "{text}");
    assert!(text.contains("\nscreenComponents (3;"), "{text}");
}

/// lute#314: `builtinDirectives` was not filtered, so an author was offered
/// `::set` and refused it with `E-PERMISSION-DIRECTIVE`.
#[test]
fn built_in_directives_follow_the_directive_ceiling_and_the_allowed_kinds() {
    let project = project();
    let surface = surface(&project, "scenes");
    let names: Vec<&str> = surface["builtinDirectives"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["name"].as_str())
        .collect();
    // `body` is permitted, but only a lore document can hold what it stands for.
    assert_eq!(names, ["use"]);
    assert!(surface.get("beatKeys").is_some(), "{surface}");
    for key in [
        "questKeys",
        "objectiveKeys",
        "rewardKeys",
        "rewardKinds",
        "questsAllowed",
    ] {
        assert!(surface.get(key).is_none(), "{key}: {surface}");
    }
}
