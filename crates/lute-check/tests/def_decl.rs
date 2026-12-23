//! dsl 0.21.0 §7b — a `defs:` entry's declaration shape, `E-DEF-DECL`.
//!
//! The defect: a def whose NAME resolved while its body was invisible to
//! `fold_env` (a bare-string value, silently skipped) passed `check` and then
//! failed `compile` with `E-COMPILE-EXPAND … (gate should have caught this)`.
//! The fix makes the bare string the legal SHORTHAND — `name: "<CEL>"`, its
//! type inferred from the body — and every other malformed shape a `check`
//! error, so a declared def always has a body.
use lute_check::{CheckInput, Mode, SchemaImports, check, fold_env, resolve_imports};
use lute_core_span::{Diagnostic, Span};
use lute_manifest::provider::ProviderSet;
use lute_manifest::types::Type;

const HDR: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
state:\n  scene.flag: { type: bool, default: false }\n  scene.n: { type: int, default: 0 }\n";

fn input(text: &str, imports: SchemaImports) -> CheckInput {
    CheckInput::new(
        text.to_string(),
        "def_decl".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            ProviderSet::default(),
            imports,
            Default::default(),
            Default::default(),
        ),
    )
}

/// A scene declaring `defs:\n  <def>` and using `@<used>` as a bool guard.
fn scene(def: &str, used: &str) -> String {
    format!(
        "{HDR}defs:\n  {def}\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n\
         <when test=\"@{used}\">\n@narrator: a\n</when>\n\
         <otherwise>\n@narrator: b\n</otherwise>\n</match>\n"
    )
}

fn diags(text: &str) -> Vec<Diagnostic> {
    check(&input(text, SchemaImports::default())).diagnostics
}

fn codes(ds: &[Diagnostic]) -> Vec<&str> {
    ds.iter().map(|d| d.code.as_str()).collect()
}

/// The one `E-DEF-DECL` for `def`, or a panic naming everything produced.
fn def_decl(def: &str) -> Diagnostic {
    let ds = diags(&scene(def, "x"));
    ds.iter()
        .find(|d| d.code == "E-DEF-DECL")
        .cloned()
        .unwrap_or_else(|| panic!("E-DEF-DECL for `{def}`: {ds:#?}"))
}

fn zero_span() -> Span {
    Span {
        byte_start: 0,
        byte_end: 0,
        line: 1,
        column: 1,
        utf16_range: (0, 0),
    }
}

// --- the shorthand, and inference ---

#[test]
fn shorthand_bool_def_is_clean_and_has_a_body() {
    let text = scene("ready: \"scene.n >= 1\"", "ready");
    let ds = diags(&text);
    assert!(ds.is_empty(), "{ds:#?}");
    let (doc, _) = lute_syntax::parse(&text);
    let (folded, _, _) = fold_env(&doc, &input(&text, SchemaImports::default()));
    assert_eq!(
        folded.def_bodies.get("ready").map(String::as_str),
        Some("scene.n >= 1")
    );
    assert_eq!(folded.env.def_types.get("ready"), Some(&Type::Bool));
    assert_eq!(folded.env.def_params.get("ready"), Some(&Vec::new()));
}

/// The inferred type is load-bearing: a shorthand producing an int used in
/// a bool guard is `E-REF-TYPE`, exactly as the long form `type: int` is.
#[test]
fn shorthand_int_def_is_typed_by_inference() {
    let ds = diags(&scene("n1: \"scene.n + 1\"", "n1"));
    assert!(codes(&ds).contains(&"E-REF-TYPE"), "{ds:#?}");
    assert!(!codes(&ds).contains(&"E-DEF-DECL"), "{ds:#?}");
}

#[test]
fn long_form_type_is_optional_and_inferred() {
    let ds = diags(&scene("n1: { cel: \"scene.n\" }", "n1"));
    assert!(codes(&ds).contains(&"E-REF-TYPE"), "{ds:#?}");
    assert!(!codes(&ds).contains(&"E-DEF-DECL"), "{ds:#?}");
}

/// Round-5 T3-14 (SG-F4): a def whose body only CALLS another def takes the
/// callee's declared type — through a parameterised call, a bare reference,
/// and a chain declared before its callee. The type is load-bearing: a
/// int-typed callee makes the caller `E-REF-TYPE` in a bool guard. A
/// reference cycle still cannot be inferred.
#[test]
fn a_def_calling_a_typed_def_takes_its_type() {
    let defs = "late: \"@harvest\"\n  \
                harvest: \"@onDays(8, 14)\"\n  \
                onDays: { type: bool, params: { first: int, last: int }, \
                cel: \"scene.n >= first && scene.n <= last\" }";
    let text = scene(defs, "late");
    let ds = diags(&text);
    assert!(ds.is_empty(), "{ds:#?}");
    let (doc, _) = lute_syntax::parse(&text);
    let (folded, _, _) = fold_env(&doc, &input(&text, SchemaImports::default()));
    assert_eq!(folded.env.def_types.get("harvest"), Some(&Type::Bool));
    assert_eq!(folded.env.def_types.get("late"), Some(&Type::Bool));

    let ds = diags(&scene(
        "m: \"@count1\"\n  count1: { type: int, cel: \"scene.n\" }",
        "m",
    ));
    assert!(codes(&ds).contains(&"E-REF-TYPE"), "{ds:#?}");
    assert!(!codes(&ds).contains(&"E-DEF-DECL"), "{ds:#?}");

    let d = def_decl("a: \"@b\"\n  b: \"@a\"");
    assert!(d.message.contains("cannot be inferred"), "{}", d.message);
}

#[test]
fn an_undecidable_shorthand_asks_for_the_long_form() {
    let d = def_decl("x: \"scene.flag ? 1 : 'one'\"");
    assert!(d.message.contains("cannot be inferred"), "{}", d.message);
    // 0.21.1 T1-6: the type is a placeholder, never a guessed `bool`.
    assert!(
        d.message
            .contains("x: { type: <bool|number|enum>, cel: \"scene.flag ? 1 : 'one'\" }"),
        "the fix, spelled out: {}",
        d.message
    );
    // Anchored at the def's own key (line 10: `  x: …`), not the meta block.
    assert_eq!(d.span.line, 10, "{:?}", d.span);
}

#[test]
fn an_explicit_type_must_agree_with_the_body() {
    let d = def_decl("x: { type: bool, cel: \"scene.n + 1\" }");
    assert!(
        d.message.contains("declares `type:` a bool") && d.message.contains("produces an int"),
        "{}",
        d.message
    );
    // The string family stays compatible, as it is for `E-REF-TYPE`.
    let ds = diags(&scene("x: { type: string, cel: \"'a'\" }", "x"));
    assert!(!codes(&ds).contains(&"E-DEF-DECL"), "{ds:#?}");
}

// --- malformed shapes ---

#[test]
fn a_non_string_non_mapping_def_is_rejected() {
    let d = def_decl("x: 5");
    assert!(d.message.contains("but this is a number"), "{}", d.message);
    assert!(
        d.message.contains("`x: \"<CEL>\"`") && d.message.contains("{ type: bool, cel: \"…\" }"),
        "both legal shapes named: {}",
        d.message
    );
}

#[test]
fn a_mapping_without_a_string_cel_is_rejected() {
    let d = def_decl("x: { type: bool }");
    assert!(d.message.contains("no `cel:` key"), "{}", d.message);
    let d = def_decl("x: { type: bool, cel: 5 }");
    assert!(
        d.message.contains("must be a string of CEL"),
        "{}",
        d.message
    );
}

#[test]
fn a_bad_type_is_rejected() {
    let d = def_decl("x: { type: nonsense, cel: \"true\" }");
    assert!(d.message.contains("`type:` is not a type"), "{}", d.message);
}

#[test]
fn an_unknown_key_is_rejected_by_name() {
    let d = def_decl("x: { type: bool, body: \"true\", cel: \"true\" }");
    assert!(
        d.message.contains("`body:` is not a def key"),
        "{}",
        d.message
    );
}

#[test]
fn params_require_an_explicit_type() {
    let d = def_decl("x: { params: { n: int }, cel: \"scene.n >= n\" }");
    assert!(
        d.message.contains("must declare its `type:`"),
        "{}",
        d.message
    );
    // With the type, the same def is legal.
    let ds = diags(&scene(
        "x: { type: bool, params: { n: int }, cel: \"scene.n >= n\" }",
        "x(1)",
    ));
    assert!(ds.is_empty(), "{ds:#?}");
}

// --- across `uses:` ---

#[test]
fn an_imported_shorthand_def_has_a_body_and_an_inferred_type() {
    let dir = lute_scratch::ScratchDir::new();
    std::fs::write(
        dir.join("world.schema.yaml"),
        "state:\n  run.x: { type: int, default: 0 }\n\
         defs:\n  ready: \"run.x >= 2\"\n  level: \"run.x\"\n",
    )
    .unwrap();
    let imports = resolve_imports(&dir, &["world.schema.yaml".to_string()], &[], zero_span());
    assert!(imports.diags.is_empty(), "{:#?}", imports.diags);
    let text = scene("local: \"scene.flag\"", "ready");
    let res = check(&input(&text, imports.clone()));
    assert!(res.diagnostics.is_empty(), "{:#?}", res.diagnostics);
    let (doc, _) = lute_syntax::parse(&text);
    let (folded, _, _) = fold_env(&doc, &input(&text, imports.clone()));
    assert_eq!(
        folded.def_bodies.get("ready").map(String::as_str),
        Some("run.x >= 2")
    );
    assert_eq!(folded.env.def_types.get("ready"), Some(&Type::Bool));
    assert_eq!(folded.env.def_types.get("level"), Some(&Type::Int));
    // And the inferred int type is enforced in the importer.
    let res = check(&input(&scene("local: \"scene.flag\"", "level"), imports));
    assert!(
        res.diagnostics.iter().any(|d| d.code == "E-REF-TYPE"),
        "{:#?}",
        res.diagnostics
    );
}

/// The regression: a malformed imported def fails `check` — not only
/// `compile` — carrying the schema's own `E-DEF-DECL` beneath `E-USES-PARSE`.
#[test]
fn a_malformed_imported_def_fails_check() {
    let dir = lute_scratch::ScratchDir::new();
    std::fs::write(dir.join("world.schema.yaml"), "defs:\n  ready: [holds]\n").unwrap();
    let imports = resolve_imports(&dir, &["world.schema.yaml".to_string()], &[], zero_span());
    let res = check(&input(&scene("local: \"scene.flag\"", "ready"), imports));
    assert!(!res.ok, "{:#?}", res.diagnostics);
    let parent = res
        .diagnostics
        .iter()
        .find(|d| d.code == "E-USES-PARSE")
        .unwrap_or_else(|| panic!("{:#?}", res.diagnostics));
    let child = parent
        .related
        .iter()
        .find(|r| r.diagnostic.code == "E-DEF-DECL")
        .unwrap_or_else(|| panic!("{parent:#?}"));
    assert!(
        child.diagnostic.message.contains("but this is a list"),
        "{}",
        child.diagnostic.message
    );
    // `  ready` starts at byte 8: "defs:\n" is 6, then two spaces.
    assert_eq!(child.diagnostic.span.byte_start, 8);
}

#[test]
fn an_undecidable_imported_shorthand_is_named_in_the_importer() {
    let dir = lute_scratch::ScratchDir::new();
    std::fs::write(
        dir.join("world.schema.yaml"),
        "state:\n  run.x: { type: int, default: 0 }\n\
         defs:\n  odd: \"run.x > 0 ? 1 : 'none'\"\n",
    )
    .unwrap();
    let imports = resolve_imports(&dir, &["world.schema.yaml".to_string()], &[], zero_span());
    assert!(imports.diags.is_empty(), "{:#?}", imports.diags);
    let ds = check(&input(&scene("local: \"scene.flag\"", "local"), imports)).diagnostics;
    let d = ds
        .iter()
        .find(|d| d.code == "E-DEF-DECL")
        .unwrap_or_else(|| panic!("{ds:#?}"));
    assert!(
        d.message.contains("world.schema.yaml") && d.message.contains("def `odd`"),
        "{}",
        d.message
    );
}

/// 0.21.1 T1-6: a def body is CEL that lands in every slot using it, but the
/// `@name` use site is exempt from the gates as a macro and nothing looked at
/// the body: `size()` / unparseable CEL all passed `check`. The body now
/// gets the inline slot's profile gate, at the def's own key; a def's own
/// `params:` stay legal bare identifiers. dsl 0.24.0 §1 (T2-1): integer `%`
/// is in the profile, so `wd` — `E-CEL-PROFILE` before 0.24 — is clean, and
/// the body's operand typing (`E-CEL-TYPE`) is checked at the def's key too.
#[test]
fn def_body_gets_the_cel_profile_gate() {
    let t = format!(
        "{HDR}defs:\n  wd: {{ type: int, cel: \"scene.n % 7\" }}\n  \
         sz: {{ type: int, cel: \"size(scene.n)\" }}\n  \
         broken: {{ type: bool, cel: \"scene.n ==\" }}\n  \
         half: {{ type: int, cel: \"scene.n % 2.5\" }}\n  \
         ok: {{ type: bool, params: {{ k: int }}, cel: \"scene.n >= k\" }}\n---\n\
         ## Shot 1.\n@x{{when=\"@wd == 3\"}}: a\n@x{{when=\"@sz == 3\"}}: b\n\
         @x{{when=\"@broken\"}}: c\n@x{{when=\"@ok(2)\"}}: d\n@x{{when=\"@half == 1\"}}: e\n"
    );
    let ds = diags(&t);
    let of = |code: &str| {
        ds.iter()
            .filter(|d| d.code == code)
            .map(|d| d.message.as_str())
            .collect::<Vec<_>>()
    };
    let profile = of("E-CEL-PROFILE");
    assert_eq!(profile.len(), 1, "{ds:?}");
    assert!(profile[0].starts_with("def `sz`:"), "{profile:?}");
    let parse = of("E-CEL-PARSE");
    assert_eq!(parse.len(), 1, "{ds:?}");
    assert!(parse[0].starts_with("def `broken`:"), "{parse:?}");
    let ty = of("E-CEL-TYPE");
    assert_eq!(ty.len(), 1, "{ds:?}");
    assert!(
        ty[0].starts_with("def `half`:") && ty[0].contains("`2.5`"),
        "{ty:?}"
    );
}

/// dsl 0.24.0 §1: `%` produces an int, so a shorthand `wd: "run.day % 7"`
/// (T2-1's weekday def) is typed by inference and clean.
#[test]
fn shorthand_integer_modulo_def_is_a_clean_int() {
    let ds = diags(&format!(
        "{HDR}defs:\n  wd: \"scene.n % 7\"\n---\n## Shot 1.\n@x{{when=\"@wd == 0\"}}: a\n"
    ));
    assert!(ds.is_empty(), "{ds:#?}");
}

/// 0.21.1 T1-6: the undecidable-type hint used to guess `type: bool`; it
/// names the choice as a placeholder instead. (Its old example, `% 7`, types
/// as an int since dsl 0.24.0 §1, so a mixed-type ternary stands in.)
#[test]
fn undecidable_def_type_hint_does_not_guess_bool() {
    let t = format!("{HDR}defs:\n  wd: \"scene.n > 0 ? 1 : 'none'\"\n---\n## Shot 1.\n@x: a\n");
    let ds = diags(&t);
    let d = ds
        .iter()
        .find(|d| d.code == "E-DEF-DECL")
        .expect("E-DEF-DECL");
    assert!(
        d.message.contains("type: <bool|number|enum>"),
        "{}",
        d.message
    );
    assert!(!d.message.contains("type: bool"), "{}", d.message);
}
