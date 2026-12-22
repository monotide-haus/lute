//! Screen documents: component, function and catalog declarations.

use lute_manifest::assemble::assemble_snapshot;
use lute_manifest::loader::{load_plugin_dir, LoadedPlugin};
use lute_manifest::resolve::{ActivePlugin, InstalledPlugin, InstalledPlugins};
use lute_manifest::schema::{ComponentDecl, DirectiveDecl};
use lute_manifest::snapshot::CapabilitySnapshot;
use std::collections::BTreeMap;

/// A package `id` loaded from disk: `extra` manifest lines, plus one file per
/// `(export kind, YAML)`.
fn load(id: &str, extra: &str, files: &[(&str, &str)]) -> LoadedPlugin {
    let scratch = lute_scratch::ScratchDir::new();
    let dir = scratch.join(id);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let exports = if files.is_empty() { " {}" } else { "" };
    let mut manifest =
        format!("id: {id}\nversion: 0.1.0\nkind: capability\n{extra}exports:{exports}\n");
    for (kind, yaml) in files {
        manifest.push_str(&format!("  {kind}: {kind}.yaml\n"));
        std::fs::write(dir.join(format!("{kind}.yaml")), yaml).expect("export file");
    }
    std::fs::write(dir.join("plugin.yaml"), manifest).expect("manifest");
    load_plugin_dir(&dir).expect("package loads")
}

/// `packages` assembled over `lute.core`, with each error's code and text.
fn assemble(packages: Vec<LoadedPlugin>) -> (CapabilitySnapshot, Vec<(&'static str, String)>) {
    let mut active = vec![ActivePlugin {
        id: "lute.core".into(),
        options: BTreeMap::new(),
    }];
    let mut installed = InstalledPlugins::default();
    for loaded in packages {
        let id = loaded.manifest.id.clone();
        active.push(ActivePlugin {
            id: id.clone(),
            options: BTreeMap::new(),
        });
        installed.by_id.insert(id, InstalledPlugin { loaded });
    }
    let (snap, errs) = assemble_snapshot(&active, &installed);
    let errs = errs.iter().map(|e| (e.code(), e.to_string())).collect();
    (snap, errs)
}

#[test]
fn a_component_declaration_round_trips() {
    let decl: DirectiveDecl = yaml_serde::from_str(
        "name: tabs\n\
         description: A tab strip\n\
         example: '::tabs{onChange=\"pick()\"}'\n\
         component: { name: Tabs }\n\
         attrs:\n\
         \x20 - { name: onChange, type: action, description: Sent on change }\n\
         \x20 - name: tabs\n\
         \x20   type: { list: { record: [ { name: title, type: string }, \
         { name: child, type: component }, \
         { name: badges, type: { list: { record: [ { name: label, type: string } ] } } } ] } }\n\
         \x20 - { name: footer, type: component }\n\
         \x20 - { name: children, type: { list: component } }\n",
    )
    .expect("component parses");
    let written = yaml_serde::to_string(&decl).expect("component serializes");
    let back: DirectiveDecl = yaml_serde::from_str(&written).expect("written form parses");
    assert_eq!(format!("{back:?}"), format!("{decl:?}"), "{written}");
    assert_eq!(
        back.component,
        Some(ComponentDecl {
            name: "Tabs".into()
        })
    );
    let slots: Vec<&str> = back.child_slots().map(|a| a.name.as_str()).collect();
    assert_eq!(slots, ["footer", "children"]);
}

/// `capabilitySnapshot` hashes this text: a declaration using none of the
/// screen keys must print as it did before they existed.
#[test]
fn a_plain_declaration_prints_as_before() {
    let decl: DirectiveDecl = yaml_serde::from_str(
        "name: give\nattrs: [ { name: item, required: true, type: string } ]\n",
    )
    .expect("directive parses");
    assert_eq!(
        format!("{decl:?}"),
        "DirectiveDecl { name: \"give\", layer: None, attrs: [AttrDecl { name: \"item\", \
         required: true, ty: Str, default: None }], semantics: [], state: None, effects: None, \
         bridge: None, lower: Passthrough }"
    );
}

#[test]
fn structured_and_screen_types_are_a_components_alone() {
    let attrs = "    attrs:\n\
                 \x20     - { name: rows, type: { list: { record: [ { name: title, type: string } ] } } }\n";
    let plain = format!("directives:\n  - name: give\n{attrs}");
    let (_, errs) = assemble(vec![load("p", "", &[("directives", &plain)])]);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].0, "E-PLUGIN-INVALID-DIRECTIVE");
    assert!(
        errs[0]
            .1
            .contains("declares attribute `rows` as `list<record{title}>`"),
        "{errs:?}"
    );

    let component =
        format!("directives:\n  - name: give\n    component: {{ name: Give }}\n{attrs}");
    let (_, errs) = assemble(vec![load("p", "", &[("directives", &component)])]);
    assert!(errs.is_empty(), "{errs:?}");

    let (_, errs) = assemble(vec![load(
        "p",
        "",
        &[(
            "directives",
            "directives:\n  - name: give\n    attrs: [ { name: run, type: action } ]\n",
        )],
    )]);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].1.contains("`action` is admitted only"), "{errs:?}");
}

#[test]
fn a_component_refuses_its_own_keys_and_a_second_child_list() {
    let yaml = "directives:\n\
                \x20 - name: box\n\
                \x20   component: { name: Box }\n\
                \x20   attrs:\n\
                \x20     - { name: each, type: string }\n\
                \x20     - { name: head, type: { list: component } }\n\
                \x20     - { name: tail, type: { list: component } }\n";
    let (_, errs) = assemble(vec![load("p", "", &[("directives", yaml)])]);
    assert_eq!(errs.len(), 2, "{errs:?}");
    for needle in [
        "attribute `each`, a key every component already takes",
        "`tail` as `list<component>` beside `head`",
    ] {
        assert!(errs.iter().any(|(_, m)| m.contains(needle)), "{errs:?}");
    }
}

#[test]
fn components_are_a_namespace_apart_from_directives() {
    let yaml = "directives:\n\
                \x20 - { name: video, component: { name: Video } }\n\
                \x20 - { name: card, component: { name: Card } }\n\
                \x20 - { name: card }\n";
    let (snap, errs) = assemble(vec![load("ui", "", &[("directives", yaml)])]);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(snap.element("video").is_some_and(|d| d.component.is_some()));
    assert!(snap
        .directive("video")
        .is_some_and(|d| d.component.is_none()));
    assert_eq!(snap.directive_owner("video"), Some("lute.core"));
    assert!(snap.element("card").is_some() && snap.directive("card").is_some());

    let reserved = "directives:\n  - { name: match, component: { name: Match } }\n";
    let (snap, errs) = assemble(vec![load("ui", "", &[("directives", reserved)])]);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].0, "E-PLUGIN-RESERVED-NAME");
    assert!(snap.element("match").is_none());

    let card = "directives:\n  - { name: card, component: { name: Card } }\n";
    let (_, errs) = assemble(vec![
        load("a", "", &[("directives", card)]),
        load("b", "", &[("directives", card)]),
    ]);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].0, "E-PLUGIN-DUP-ACROSS");
}

#[test]
fn catalog_id_and_functions_reach_the_snapshot() {
    let functions = "functions:\n\
                     \x20 - { name: required, args: [], returns: bool }\n\
                     \x20 - { name: pick, args: [ { name: from, type: { list: string } } ], returns: none }\n";
    let (snap, errs) = assemble(vec![load(
        "a",
        "catalogId: one\n",
        &[("functions", functions)],
    )]);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(snap.catalog_id.as_deref(), Some("one"));
    assert_eq!(
        snap.functions.keys().collect::<Vec<_>>(),
        ["pick", "required"]
    );

    let nested = "functions:\n  - { name: bad, args: [ { name: x, type: { list: { list: int } } } ], returns: none }\n";
    let (_, errs) = assemble(vec![
        load("a", "catalogId: one\n", &[]),
        load("b", "catalogId: two\n", &[("functions", nested)]),
    ]);
    let codes: Vec<&str> = errs.iter().map(|(code, _)| *code).collect();
    assert_eq!(codes, ["E-PLUGIN-DUP-ACROSS", "E-PLUGIN-PARSE"], "{errs:?}");
}
