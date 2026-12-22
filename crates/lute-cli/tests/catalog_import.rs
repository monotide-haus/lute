//! `lute catalog import`: a catalog becomes a plugin and a profile that the
//! ordinary project loader reads back as the declarations of screen components.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use lute_manifest::project::{load_project, resolve_document_snapshot, resolve_permissions};
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_syntax::ast::Node;
use yaml_serde::Value;

/// One component per mapping row, and one property per thing that cannot be
/// declared. Written out so the key order is the file's.
const CATALOG: &str = r##"{
  "catalogId": "https://example.test/catalog.json",
  "components": {
    "TextLabel": {
      "type": "object",
      "description": "Shows a line of text. A second sentence is cut.",
      "properties": {
        "component": { "const": "TextLabel" },
        "text": {
          "$ref": "common_types.json#/$defs/DynamicString",
          "description": "The text, e.g. a name. More."
        },
        "count": { "$ref": "common_types.json#/$defs/DynamicNumber" },
        "ratio": { "type": "number" },
        "lines": { "type": "integer", "default": 3 },
        "strong": { "type": "boolean", "default": false },
        "open": { "$ref": "common_types.json#/$defs/DynamicBoolean" },
        "tone": { "type": "string", "enum": ["plain", "loud"], "default": "plain" },
        "title": {
          "anyOf": [
            { "type": "string", "minLength": 1 },
            { "$ref": "common_types.json#/$defs/DataBinding" }
          ]
        },
        "weight": { "$ref": "#/$defs/Weight" }
      },
      "required": ["component", "text"]
    },
    "TagList": {
      "type": "object",
      "properties": {
        "component": { "const": "TagList" },
        "tags": { "type": "array", "items": { "type": "string" } },
        "names": { "$ref": "common_types.json#/$defs/DynamicStringList" }
      },
      "required": ["component", "tags"]
    },
    "Divider": {
      "type": "object",
      "properties": { "component": { "const": "Divider" } },
      "required": ["component"]
    },
    "MetaCard": {
      "type": "object",
      "properties": {
        "component": { "const": "MetaCard" },
        "meta": {
          "type": "object",
          "properties": {
            "key": { "type": "string" },
            "size": { "type": "integer", "default": 1 }
          },
          "required": ["key"],
          "additionalProperties": false
        }
      },
      "required": ["component"]
    },
    "PushButton": {
      "type": "object",
      "allOf": [
        { "$ref": "common_types.json#/$defs/Checkable" },
        {
          "type": "object",
          "properties": {
            "component": { "const": "PushButton" },
            "child": { "$ref": "common_types.json#/$defs/Child" },
            "action": { "$ref": "common_types.json#/$defs/Action" }
          },
          "required": ["component", "child", "action"]
        }
      ]
    },
    "Stack": {
      "type": "object",
      "properties": {
        "component": { "const": "Stack" },
        "children": { "$ref": "common_types.json#/$defs/ChildList" }
      },
      "required": ["component", "children"]
    },
    "TabSet": {
      "type": "object",
      "properties": {
        "component": { "const": "TabSet" },
        "tabs": {
          "type": "array",
          "items": {
            "type": "object",
            "properties": {
              "title": { "$ref": "common_types.json#/$defs/DynamicString" },
              "child": { "$ref": "common_types.json#/$defs/Child" }
            },
            "required": ["title", "child"]
          }
        }
      },
      "required": ["component", "tabs"]
    },
    "Grid": {
      "type": "object",
      "properties": {
        "component": { "const": "Grid" },
        "rows": {
          "type": "array",
          "items": { "type": "object", "additionalProperties": { "type": "string" } }
        },
        "id": { "type": "string" },
        "total": { "type": ["string", "number", "boolean"] },
        "extra": {
          "type": "object",
          "additionalProperties": { "anyOf": [{ "type": "string" }, { "type": "number" }] }
        }
      },
      "required": ["component", "rows"]
    }
  },
  "functions": {
    "required": {
      "returnType": "validationResult",
      "properties": {
        "@call": { "const": "required" },
        "args": {
          "type": "object",
          "properties": { "value": { "description": "The value." } },
          "required": ["value"]
        }
      }
    },
    "openUrl": {
      "returnType": "void",
      "properties": {
        "args": {
          "type": "object",
          "properties": { "url": { "type": "string" } },
          "required": ["url"]
        }
      }
    },
    "total": { "returnType": "number" }
  },
  "$defs": { "Weight": { "type": "number", "description": "The relative weight." } }
}"##;

const DECLARATIONS: &str = r#"
textLabel:
  name: textLabel
  component: { name: TextLabel }
  description: Shows a line of text.
  example: '::textLabel{text="text"}'
  semantics: []
  attrs:
    - { name: text, required: true, type: string, description: "The text, e.g. a name." }
    - { name: count, required: false, type: double }
    - { name: ratio, required: false, type: double }
    - { name: lines, required: false, type: int, default: 3 }
    - { name: strong, required: false, type: bool, default: false }
    - { name: open, required: false, type: bool }
    - { name: tone, required: false, type: { enum: [plain, loud] }, default: plain }
    - { name: title, required: false, type: string }
    - { name: weight, required: false, type: double, description: The relative weight. }
tagList:
  name: tagList
  component: { name: TagList }
  example: '::tagList{tags="{{data.tags}}"}'
  semantics: []
  attrs:
    - { name: tags, required: true, type: { list: string } }
    - { name: names, required: false, type: { list: string } }
divider:
  name: divider
  component: { name: Divider }
  example: '::divider{}'
  semantics: []
  attrs: []
metaCard:
  name: metaCard
  component: { name: MetaCard }
  example: '::metaCard{}'
  semantics: []
  attrs:
    - name: meta
      required: false
      type:
        record:
          - { name: key, type: string, required: true }
          - { name: size, type: int, default: 1, required: false }
pushButton:
  name: pushButton
  component: { name: PushButton }
  example: "<pushButton action=\"pushButtonAction({})\">\n  ::divider{}\n</pushButton>"
  semantics: []
  attrs:
    - { name: child, required: true, type: component }
    - { name: action, required: true, type: action }
stack:
  name: stack
  component: { name: Stack }
  example: "<stack>\n  ::divider{}\n</stack>"
  semantics: []
  attrs:
    - { name: children, required: true, type: { list: component } }
tabSet:
  name: tabSet
  component: { name: TabSet }
  example: "<tabSet>\n  <tabs title=\"title\">\n    ::divider{}\n  </tabs>\n</tabSet>"
  semantics: []
  attrs:
    - name: tabs
      required: true
      type:
        list:
          record:
            - { name: title, type: string, required: true }
            - { name: child, type: component, required: true }
grid:
  name: grid
  component: { name: Grid }
  example: "<grid>\n  ::rows{key=\"key\"}\n</grid>"
  semantics: []
  attrs:
    - { name: rows, required: true, type: { list: { map: { key: string, value: string } } } }
    - { name: total, required: false, type: scalar }
    - { name: extra, required: false, type: { map: { key: string, value: scalar } } }
"#;

const FUNCTIONS: &str = r#"
openUrl:
  name: openUrl
  args:
    - { name: url, required: true, type: string }
  returns: none
required:
  name: required
  args:
    - { name: value, required: true, type: string, description: The value. }
  returns: bool
"#;

const FILES: [&str; 3] = [
    "plugins/demo.ui/plugin.yaml",
    "plugins/demo.ui/directives/catalog.yaml",
    "plugins/demo.ui/functions/catalog.yaml",
];

fn import(catalog: &Path, into: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lute"))
        .args(["catalog", "import"])
        .arg(catalog)
        .args(["--plugin", "demo.ui", "--into"])
        .arg(into)
        .output()
        .expect("run lute catalog import")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn snapshot(project: &Path) -> CapabilitySnapshot {
    let config = load_project(project)
        .expect("the project loads")
        .expect("the project file exists");
    let (snapshot, diags) = resolve_document_snapshot(Some(&config), None, &BTreeMap::new());
    assert!(diags.is_empty(), "{diags:?}");
    let permissions = resolve_permissions(&config, "demo.ui").expect("the profile resolves");
    assert!(permissions.allows_kind("screen"));
    assert!(!permissions.allows_kind("scene"));
    snapshot
}

#[test]
fn every_mapping_row_is_declared_and_loads() {
    let dir = lute_scratch::ScratchDir::named("catalog-import");
    let catalog = dir.join("catalog.json");
    std::fs::write(&catalog, CATALOG).unwrap();
    let project = dir.join("app");

    let out = import(&catalog, &project);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");

    // Each thing that cannot be declared is named.
    for named in [
        "component `Grid`, property `id`",
        "function `required`, property `value`",
        "function `total`",
    ] {
        assert!(stderr.contains(named), "no warning for {named}: {stderr}");
    }
    assert_eq!(stderr.matches("warning:").count(), 3, "{stderr}");

    let snapshot = snapshot(&project);
    assert_eq!(
        snapshot.catalog_id.as_deref(),
        Some("https://example.test/catalog.json")
    );
    let expected: BTreeMap<String, Value> = yaml_serde::from_str(DECLARATIONS).unwrap();
    assert_eq!(
        snapshot.elements.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (tag, declaration) in &expected {
        let actual = yaml_serde::to_value(&snapshot.elements[tag]).unwrap();
        assert_eq!(&actual, declaration, "component {tag}");
    }
    let expected: Value = yaml_serde::from_str(FUNCTIONS).unwrap();
    assert_eq!(yaml_serde::to_value(&snapshot.functions).unwrap(), expected);

    // Every example is screen syntax, one component each.
    let examples: Vec<&str> = snapshot
        .elements
        .values()
        .filter_map(|d| d.example.as_deref())
        .collect();
    let source = format!(
        "---\nkind: screen\n---\n<stack>\n{}\n</stack>\n",
        examples.join("\n")
    );
    let (document, diags) = lute_syntax::parse(&source);
    assert!(diags.is_empty(), "{diags:?}\n{source}");
    let [Node::Element(root)] = document.screen.as_slice() else {
        panic!("one root element: {source}");
    };
    assert_eq!(examples.len(), snapshot.elements.len());
    assert_eq!(root.body.len(), examples.len(), "{source}");

    // A second import of the same catalog writes the same bytes.
    let first: Vec<String> = FILES.iter().map(|f| read(&project.join(f))).collect();
    let manifest = read(&project.join("lute.project.yaml"));
    assert_eq!(import(&catalog, &project).status.code(), Some(0));
    let second: Vec<String> = FILES.iter().map(|f| read(&project.join(f))).collect();
    assert_eq!(first, second);
    assert_eq!(read(&project.join("lute.project.yaml")), manifest);
}

#[test]
fn a_file_that_is_no_catalog_writes_nothing() {
    let dir = lute_scratch::ScratchDir::named("catalog-import-bad");
    let project = dir.join("app");
    let no_id = dir.join("no-id.json");
    std::fs::write(&no_id, r#"{ "components": {} }"#).unwrap();
    let not_json = dir.join("not.json");
    std::fs::write(&not_json, "catalogId: x").unwrap();

    for catalog in [no_id, not_json, dir.join("absent.json")] {
        let out = import(&catalog, &project);
        assert_eq!(out.status.code(), Some(1), "{}", catalog.display());
        assert!(!project.exists(), "{}", catalog.display());
    }
}

#[test]
fn an_existing_project_file_is_never_rewritten() {
    let dir = lute_scratch::ScratchDir::named("catalog-import-existing");
    let catalog = dir.join("catalog.json");
    std::fs::write(&catalog, CATALOG).unwrap();
    let project = dir.join("app");
    std::fs::create_dir_all(&project).unwrap();
    let manifest = project.join("lute.project.yaml");
    let before = "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n";
    std::fs::write(&manifest, before).unwrap();

    let out = import(&catalog, &project);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("kinds: [screen]"), "{stderr}");
    assert_eq!(read(&manifest), before);
    assert!(!project.join("plugins").exists());

    // With the printed lines added, the plugin is written.
    let after = format!(
        "{before}  demo.ui:\n    plugins:\n      demo.ui: true\n    permissions:\n      kinds: [screen]\n"
    );
    std::fs::write(&manifest, &after).unwrap();
    let out = import(&catalog, &project);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(read(&manifest), after);
    assert!(project.join(FILES[0]).exists());
}
