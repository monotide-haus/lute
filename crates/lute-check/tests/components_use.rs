//! Task C3 — `::use` component-invocation validation + presentational body
//! validation + expansion-cycle detection (dsl §13). Scenes + component files are
//! written to a temp dir, resolved via `resolve_components` (the SAME resolver the
//! CLI/LSP call), and validated through the assembled `check()`.
use lute_check::{CheckInput, Mode, check, parse_meta, resolve_components};
use lute_manifest::core::load_core_snapshot;
use lute_manifest::provider::ProviderSet;
use lute_manifest::snapshot::CapabilitySnapshot;
use std::path::Path;

fn write_lute(dir: &Path, name: &str, body: &str) {
    std::fs::write(dir.join(name), body).unwrap();
}

/// Resolve `components:` from `dir` and run the assembled `check()` over the scene
/// text; return every diagnostic code (mirrors the CLI/LSP wiring).
fn codes(dir: &Path, scene: &str) -> Vec<String> {
    let (doc, _) = lute_syntax::parse(scene);
    let (meta0, _) = parse_meta(&doc.meta, &CapabilitySnapshot::default());
    let components = resolve_components(dir, &meta0.components, doc.meta.span);
    let input = CheckInput::new(
        scene.to_string(),
        "scene".into(),
        Mode::Ci,
        lute_check::InputSources::from_parts(
            load_core_snapshot(),
            ProviderSet::default(),
            Default::default(),
            components,
            Default::default(),
        ),
    );
    check(&input)
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect()
}

const GREET: &str = "---\ncomponent: greet\nparams:\n  who: string\n---\n\
## Scene 1.\n::actor{character=@who}\n@narrator: Hello there.\n";

/// The `anchor` slot, declared inline. `GREET`'s `::actor` writes no `anchor`, so
/// `auto-anchor-on-show` reads this `default:` — an undeclared `anchor` there is
/// `E-DOMAIN-UNKNOWN` (dsl 0.9.0 D-D), which would drown out every
/// component-resolution code these fixtures are actually about.
const ANCHOR_ENUMS: &str = "enums:\n  anchor:\n    members: [left, center, right]\n    \
                            default: center\n";

fn scene(components: &str, body: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncomponents: [{components}]\n\
         {ANCHOR_ENUMS}---\n## Shot 1.\n{body}\n"
    )
}

#[test]
fn valid_use_is_clean() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(&dir, "greet.lute", GREET);
    let s = scene("greet.lute", "::use{component=\"greet\" who=\"marina\"}");
    let cs = codes(&dir, &s);
    assert!(
        !cs.iter().any(|c| c.starts_with("E-")),
        "a valid ::use of a valid presentational component must be error-clean; got {cs:?}"
    );
}

#[test]
fn unknown_component_is_undeclared() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(&dir, "greet.lute", GREET);
    let s = scene("greet.lute", "::use{component=\"nope\" who=\"x\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-UNDECLARED".to_string()),
        "an unknown component must flag E-COMPONENT-UNDECLARED; got {cs:?}"
    );
    assert!(
        !cs.contains(&"E-UNKNOWN-DIRECTIVE".to_string()),
        "`use` is a reserved directive and must never be E-UNKNOWN-DIRECTIVE; got {cs:?}"
    );
}

#[test]
fn missing_required_arg_is_component_arg() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(&dir, "greet.lute", GREET);
    let s = scene("greet.lute", "::use{component=\"greet\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-ARG".to_string()),
        "a missing required arg must flag E-COMPONENT-ARG; got {cs:?}"
    );
}

#[test]
fn unknown_arg_is_component_arg() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(&dir, "greet.lute", GREET);
    let s = scene(
        "greet.lute",
        "::use{component=\"greet\" who=\"b\" extra=\"y\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-ARG".to_string()),
        "an unknown arg must flag E-COMPONENT-ARG; got {cs:?}"
    );
}

#[test]
fn component_instance_identity_diagnostics_are_strict() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "greet.lute",
        "---\ncomponent: greet\n---\n## Body\n@narrator: hi\n",
    );

    let duplicate = scene(
        "greet.lute",
        "::use{component=\"greet\" instance=\"same\"}\n::use{component=\"greet\" instance=\"same\"}",
    );
    assert!(codes(&dir, &duplicate).contains(&"E-COMPONENT-INSTANCE-DUPLICATE".to_string()));

    let invalid = scene(
        "greet.lute",
        "::use{component=\"greet\" instance=\"bad.key\"}",
    );
    assert!(codes(&dir, &invalid).contains(&"E-COMPONENT-INSTANCE-INVALID".to_string()));
    let long = scene(
        "greet.lute",
        &format!(
            "::use{{component=\"greet\" instance=\"{}\"}}",
            "a".repeat(65)
        ),
    );
    assert!(codes(&dir, &long).contains(&"E-COMPONENT-INSTANCE-INVALID".to_string()));

    let duplicate_attr = scene(
        "greet.lute",
        "::use{component=\"greet\" instance=\"one\" instance=\"two\"}",
    );
    assert!(!codes(&dir, &duplicate_attr).contains(&"E-COMPONENT-ARG".to_string()));

    let parameter = scene(
        "greet.lute",
        "::use{component=\"greet\" instance=\"opening\"}",
    );
    assert!(!codes(&dir, &parameter).contains(&"E-COMPONENT-ARG".to_string()));
}

#[test]
fn component_instance_duplicate_in_exclusive_branches_still_conflicts() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "greet.lute",
        "---\ncomponent: greet\n---\n## Body\n@narrator: hi\n",
    );
    let source = scene(
        "greet.lute",
        "<branch id=\"route\">\n\
         <choice id=\"left\" text=\"Left\" when=\"true\">\n\
         ::use{component=\"greet\" instance=\"shared\"}\n\
         </choice>\n\
         <choice id=\"right\" text=\"Right\">\n\
         ::use{component=\"greet\" instance=\"shared\"}\n\
         </choice>\n\
         </branch>",
    );
    assert!(codes(&dir, &source).contains(&"E-COMPONENT-INSTANCE-DUPLICATE".to_string()));
}
#[test]
fn mistyped_arg_is_component_arg() {
    let dir = lute_scratch::ScratchDir::new();
    // An int-typed param, supplied a non-numeric string.
    write_lute(
        &dir,
        "badge.lute",
        "---\ncomponent: badge\nparams:\n  count: int\n---\n## B.\n@narrator: badge.\n",
    );
    let s = scene(
        "badge.lute",
        "::use{component=\"badge\" count=\"notanumber\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-ARG".to_string()),
        "a mistyped arg must flag E-COMPONENT-ARG; got {cs:?}"
    );
}

#[test]
fn numeric_arg_of_int_param_is_clean() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "badge.lute",
        "---\ncomponent: badge\nparams:\n  count: int\n---\n## B.\n@narrator: badge.\n",
    );
    let s = scene("badge.lute", "::use{component=\"badge\" count=\"3\"}");
    let cs = codes(&dir, &s);
    assert!(
        !cs.contains(&"E-COMPONENT-ARG".to_string()),
        "a numeric string for an int param must NOT flag E-COMPONENT-ARG; got {cs:?}"
    );
}

#[test]
fn use_ref_arg_type_mismatch_flags() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "c.lute",
        "---\ncomponent: c\nparams:\n  count: int\n---\n## C.\n@narrator: badge.\n",
    );
    // The scene declares a string-typed def `label`; passing it to an `int`
    // param is a DEFINITE type mismatch (str != int) resolvable in scene scope.
    let s = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncomponents: [c.lute]\ndefs:\n  label: { type: string, cel: \"'x'\" }\n---\n## Shot 1.\n::use{component=\"c\" count=@label}\n";
    let cs = codes(&dir, s);
    assert!(
        cs.contains(&"E-COMPONENT-ARG".to_string()),
        "a @ref arg whose def type is definitely incompatible with the param type must flag E-COMPONENT-ARG; got {cs:?}"
    );
}

#[test]
fn use_ref_arg_compatible_ok() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "c.lute",
        "---\ncomponent: c\nparams:\n  count: int\n---\n## C.\n@narrator: badge.\n",
    );
    // An int-typed def for an int param is compatible — no E-COMPONENT-ARG.
    let s = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncomponents: [c.lute]\ndefs:\n  num: { type: int, cel: \"3\" }\n---\n## Shot 1.\n::use{component=\"c\" count=@num}\n";
    let cs = codes(&dir, s);
    assert!(
        !cs.contains(&"E-COMPONENT-ARG".to_string()),
        "a compatible @ref arg (int def for an int param) must NOT flag E-COMPONENT-ARG; got {cs:?}"
    );
}

#[test]
fn recursive_components_is_cycle() {
    let dir = lute_scratch::ScratchDir::new();
    // No `components:` import cycle: the SCENE imports both a and b directly, but
    // a's body `::use`s b and b's body `::use`s a — a pure ::use EXPANSION cycle.
    write_lute(
        &dir,
        "a.lute",
        "---\ncomponent: a\n---\n## A.\n::use{component=\"b\"}\n",
    );
    write_lute(
        &dir,
        "b.lute",
        "---\ncomponent: b\n---\n## B.\n::use{component=\"a\"}\n",
    );
    let s = scene("a.lute, b.lute", "::use{component=\"a\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-CYCLE".to_string()),
        "a ::use expansion cycle across components must flag E-COMPONENT-CYCLE; got {cs:?}"
    );
}

#[test]
fn state_read_in_body_is_v1_error() {
    let dir = lute_scratch::ScratchDir::new();
    // A `<match>` reading scene state in a body is the purity-contract error
    // `E-COMPONENT-STATE` (dsl 0.4.0 §6.2) — the code narrowing this task
    // mandates: the subject reads ambient state, so `E-COMPONENT-BODY` (the
    // "not an admitted form" verdict) no longer fires for it.
    write_lute(
        &dir,
        "logic.lute",
        "---\ncomponent: logic\n---\n## L.\n<match subject=\"scene.x\">\n\
<when test=\"$ == true\">@narrator: a\n</when>\n\
<otherwise>@narrator: b\n</otherwise>\n</match>\n",
    );
    let s = scene("logic.lute", "::use{component=\"logic\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-STATE".to_string()),
        "a `<match>` subject reading ambient scene state in a body must flag E-COMPONENT-STATE; got {cs:?}"
    );
}

#[test]
fn state_write_in_body_is_v1_error() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "writer.lute",
        "---\ncomponent: writer\n---\n## W.\n::set{scene.x = 1}\n",
    );
    let s = scene("writer.lute", "::use{component=\"writer\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-BODY".to_string()),
        "a `::set` state write in a body must flag E-COMPONENT-BODY; got {cs:?}"
    );
}

#[test]
fn undeclared_ref_in_body_is_flagged() {
    let dir = lute_scratch::ScratchDir::new();
    // `@stranger` is not a declared param — only params are the body ref namespace.
    write_lute(
        &dir,
        "greet.lute",
        "---\ncomponent: greet\nparams:\n  who: string\n---\n\
## G.\n::actor{character=@stranger}\n",
    );
    let s = scene("greet.lute", "::use{component=\"greet\" who=\"b\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-UNDECLARED-REF".to_string()),
        "a body `@ref` to a non-param must be flagged; got {cs:?}"
    );
}

#[test]
fn interp_ref_in_body_is_resolved() {
    let dir = lute_scratch::ScratchDir::new();
    // A `{{@ref}}` interpolation in a component body is a referent too (dsl §7.6,
    // §13), resolved against the `@param` namespace: `{{@missing}}` (not a param)
    // is E-UNDECLARED-REF, while `{{@n}}` (a declared renderable param) is clean.
    write_lute(
        &dir,
        "greet.lute",
        "---\ncomponent: greet\nparams:\n  n: int\n---\n\
## G.\n@narrator: you have {{@n}} and {{@missing}}\n",
    );
    let s = scene("greet.lute", "::use{component=\"greet\" n=\"1\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-UNDECLARED-REF".to_string()),
        "an undeclared body interpolation ref must flag E-UNDECLARED-REF; got {cs:?}"
    );
    assert!(
        !cs.contains(&"E-REF-TYPE".to_string()),
        "a declared renderable `@param` interpolation must be clean; got {cs:?}"
    );
}

/// 0.21.1 T1-5: a string `@def` passed to an ENUM param was type-compatible
/// with every enum, so a def that can produce a non-member checked `ok` and
/// matched no arm at runtime. Every value the body can produce must be a
/// member; a body the checker cannot enumerate is refused too.
#[test]
fn def_arg_to_enum_param_must_produce_members() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "comp.lute",
        "---\ncomponent: comp\nparams:\n  depth: { enum: [blazing, brief] }\n---\n\
         ## Scene 1.\n@narrator: hi\n",
    );
    let with_def = |def: &str| {
        format!(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncomponents: [comp.lute]\n\
             {ANCHOR_ENUMS}state:\n  run.flag: {{ type: bool, default: false }}\n  \
             run.name: {{ type: string, default: \"\" }}\n  \
             run.mood: {{ type: {{ enum: [blazing, brief] }}, default: brief }}\n\
             defs:\n  pick: \"{def}\"\n---\n## Shot 1.\n::use{{component=\"comp\" depth=@pick}}\n"
        )
    };
    let count = |def: &str| {
        codes(&dir, &with_def(def))
            .iter()
            .filter(|c| *c == "E-COMPONENT-ARG")
            .count()
    };
    assert_eq!(count("run.flag ? 'blazing' : 'brief'"), 0);
    assert_eq!(count("run.mood"), 0);
    assert_eq!(
        count("run.flag ? 'blazing' : 'brisk'"),
        1,
        "non-member literal"
    );
    assert_eq!(
        count("run.name"),
        1,
        "a string read cannot be proven a member"
    );
    // A bool def is one report, naming what it produces (lighthouse NEW-3).
    let bool_def: Vec<_> = diagnostics(&dir, &with_def("run.mood == 'brief'"))
        .into_iter()
        .filter(|d| d.code == "E-COMPONENT-ARG")
        .collect();
    assert_eq!(bool_def.len(), 1, "{bool_def:#?}");
    assert!(
        bool_def[0].message.contains("is `bool`"),
        "{}",
        bool_def[0].message
    );
}

/// Every diagnostic `check()` reports for `text`, its `components:` resolved
/// from `dir` (the [`codes`] wiring, keeping positions and messages).
fn diagnostics(dir: &Path, text: &str) -> Vec<lute_core_span::Diagnostic> {
    let (doc, _) = lute_syntax::parse(text);
    let (meta0, _) = parse_meta(&doc.meta, &CapabilitySnapshot::default());
    let input = CheckInput::new(
        text.to_string(),
        "doc".into(),
        Mode::Ci,
        lute_check::InputSources::from_parts(
            load_core_snapshot(),
            ProviderSet::default(),
            Default::default(),
            resolve_components(dir, &meta0.components, doc.meta.span),
            Default::default(),
        ),
    );
    check(&input).diagnostics
}

const WEATHER: &str = "---\ncomponent: weather\nparams:\n  \
    sky: { type: { enum: [clear, fog, storm] }, default: fogg }\n  \
    glass: { type: { enum: [steady, guttering] }, default: \"@glassTonight\" }\n---\n\
    ## W.\n@narrator: w.\n";

/// Round-5 T3-23: a literal param default the declared type rejects is the
/// component's own fault — reported once, at its `params:` entry, with a
/// did-you-mean — and never again at a `::use` that omits the param. A
/// `@def` default resolves in each host, so a wrong-typed one stays at the
/// `::use`, and its message names both types.
#[test]
fn a_bad_literal_default_is_reported_at_the_params_line_once() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(&dir, "weather.lute", WEATHER);
    let own = diagnostics(&dir, WEATHER);
    let bad: Vec<_> = own.iter().filter(|d| d.code == "E-COMPONENT-ARG").collect();
    assert_eq!(bad.len(), 1, "{own:#?}");
    assert_eq!(
        bad[0].span.line, 4,
        "at the `sky:` entry: {:?}",
        bad[0].span
    );
    assert!(
        bad[0].message.contains("`fogg`")
            && bad[0].message.contains("enum[clear, fog, storm]")
            && bad[0].message.contains("did you mean `fog`?"),
        "{}",
        bad[0].message
    );

    let host = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncomponents: [weather.lute]\n\
                state:\n  run.flag: { type: bool, default: false }\n\
                defs:\n  glassTonight: \"run.flag\"\n---\n## Shot 1.\n::use{component=\"weather\"}\n";
    let at_use: Vec<_> = diagnostics(&dir, host)
        .into_iter()
        .filter(|d| d.code == "E-COMPONENT-ARG")
        .collect();
    assert_eq!(
        at_use.len(),
        1,
        "the literal default is not repeated: {at_use:#?}"
    );
    assert!(
        at_use[0].message.contains(
            "param `glass` is enum[steady, guttering] but its default `@glassTonight` is bool"
        ),
        "{}",
        at_use[0].message
    );
}
