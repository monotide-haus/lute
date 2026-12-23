//! dsl 0.23.0 §5 (lamplight F2/F30) — a component `string` param interpolated
//! as `{{@p}}` is substituted at expansion: each `::use` site ships its OWN
//! sentence as plain line text (no placeholder, no ref to a param that no
//! longer exists), under that call site's component-scoped `lineId`/`voiceKey`
//! (0.22.0 §11) — so each sentence is its own translation unit.
use std::path::Path;

use lute_check::{CheckInput, Mode, check, parse_meta, resolve_components, resolve_imports};
use lute_compile::compile;
use lute_compile::locale::{LocaleBundle, merge_locales};
use lute_manifest::provider::ProviderSet;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_test_vocab::vocab_snapshot;

fn input_for(dir: &Path, scene_text: &str) -> CheckInput {
    let (doc, _) = lute_syntax::parse(scene_text);
    let (meta0, _) = parse_meta(&doc.meta, &CapabilitySnapshot::default());
    let components = resolve_components(dir, &meta0.components, doc.meta.span);
    let imports = resolve_imports(dir, &meta0.uses, &meta0.extends, doc.meta.span);
    CheckInput::new(
        scene_text.to_string(),
        "scene.lute".into(),
        Mode::Ci,
        lute_check::InputSources::from_parts(
            vocab_snapshot(),
            ProviderSet::default(),
            imports,
            components,
            Default::default(),
        ),
    )
}

const LAMPS_OUT: &str = "---\ncomponent: lampsOut\nparams:\n  memory: string\n---\n\
## Lamps out\n@narrator{code=\"0010\"}: The lamps gutter.\n\
@marina{code=\"0020\"}: {{@memory}} Then nothing.\n";

const SCENE: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
components: [lamps-out.component.lute]\n---\n## Shot 1.\n\
::use{component=\"lampsOut\" memory=\"Four minutes.\"}\n\
@narrator{code=\"0100\"}: The train rolls on.\n\
::use{component=\"lampsOut\" memory=\"The Ossery lamps, again.\"}\n";

#[test]
fn each_use_site_ships_its_own_sentence_under_its_own_line_id() {
    let dir = lute_scratch::ScratchDir::new();
    std::fs::write(dir.join("lamps-out.component.lute"), LAMPS_OUT).unwrap();
    let input = input_for(&dir, SCENE);
    let res = check(&input);
    assert!(
        !res.diagnostics.iter().any(|d| d.code.starts_with("E-")),
        "{:#?}",
        res.diagnostics
    );
    let mut artifact = compile(&input).unwrap_or_else(|e| panic!("{e:#?}"));

    let lines: Vec<serde_json::Value> = artifact
        .commands
        .iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .filter(|v| v["kind"] == "line" && v["text"].as_str().unwrap().ends_with("Then nothing."))
        .collect();
    assert_eq!(lines.len(), 2, "one thought line per `::use`: {lines:#?}");
    assert_eq!(lines[0]["text"], "Four minutes. Then nothing.");
    assert_eq!(lines[1]["text"], "The Ossery lamps, again. Then nothing.");
    for l in &lines {
        assert!(
            l.get("placeholders").is_none(),
            "the param is spliced, never left as a placeholder: {l:#?}"
        );
    }
    let ids: Vec<&str> = lines
        .iter()
        .map(|l| l["lineId"].as_str().unwrap())
        .collect();
    assert_ne!(ids[0], ids[1], "each call site is its own translation unit");
    assert_ne!(lines[0]["voiceKey"], lines[1]["voiceKey"]);
    assert!(
        ids[0].contains("lampsOut#1") && ids[1].contains("lampsOut#2"),
        "keyed by the host's component scope (0.22.0 §11): {ids:?}"
    );

    // A locale bundle keyed by those lineIds translates each call site's
    // sentence separately.
    let bundle = LocaleBundle::from_triples([
        (ids[0].to_string(), "ko".to_string(), "4분.".to_string()),
        (
            ids[1].to_string(),
            "ko".to_string(),
            "오서리의 등불.".to_string(),
        ),
    ]);
    merge_locales(&mut artifact, &bundle);
    let texts: Vec<serde_json::Value> = artifact
        .commands
        .iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .filter(|v| ids.contains(&v["lineId"].as_str().unwrap_or("")))
        .map(|v| v["texts"]["ko"].clone())
        .collect();
    assert_eq!(texts, ["4분.", "오서리의 등불."]);
}

const SAID: &str = "---\ncomponent: said\nparams:\n  what: string\n---\n\
## Said\n@narrator{code=\"0010\"}: {{@what}}\n\
@marina{code=\"0020\"}: {{@what}} :speed[then {{@what}}]{rate=0.5}\n";

const SAID_SCENE: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
components: [said.component.lute]\n---\n## Shot 1.\n\
::use{component=\"said\" what=\":emphasis[x] {y} a]b\"}\n";

/// dsl 0.37.0 §3.6: a string argument is literal text — inline modifier
/// syntax in it never becomes a modifier (and never closes an authored
/// span), while a modifier authored in the component body still lowers.
#[test]
fn a_string_argument_never_becomes_inline_modifier_syntax() {
    let dir = lute_scratch::ScratchDir::new();
    std::fs::write(dir.join("said.component.lute"), SAID).unwrap();
    let input = input_for(&dir, SAID_SCENE);
    let artifact = compile(&input).unwrap_or_else(|e| panic!("{e:#?}"));
    let lines: Vec<serde_json::Value> = artifact
        .commands
        .iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .filter(|v| v["kind"] == "line")
        .collect();
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert_eq!(lines[0]["text"], ":emphasis[x] {y} a]b");
    assert!(lines[0].get("segments").is_none(), "{:#?}", lines[0]);
    assert_eq!(
        lines[1]["text"],
        ":emphasis[x] {y} a]b then :emphasis[x] {y} a]b"
    );
    assert_eq!(
        lines[1]["segments"],
        serde_json::json!([
            {"text": ":emphasis[x] {y} a]b "},
            {"text": "then :emphasis[x] {y} a]b", "rate": 0.5}
        ])
    );
}
