//! B2.2 — `E-REF-TYPE`: a declared `@ref` def used in a CEL slot whose
//! statically-known expected type is incompatible with the def's produced type
//! (dsl §8). Fed through the assembled `check()` over inline `state:`/`defs:`
//! frontmatter (mirrors `group_d.rs`'s harness).
use lute_check::{CheckInput, Mode, Namespace, SchemaImports, StateDecl, check};
use lute_manifest::provider::ProviderSet;
use lute_manifest::schema::DefDecl;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::{Field, Type};

const HDR: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n";

fn codes(text: &str) -> Vec<String> {
    let input = CheckInput::new(
        text.to_string(),
        "ref_type".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            ProviderSet::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    );
    check(&input)
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect()
}

/// Same harness as [`codes`], but with `imports` pre-populated — the surface a
/// plugin `state_shapes` export / imported schema doc folds through. Since dsl
/// 0.8.0 §4 an AUTHOR `state:` block may only declare scalars
/// (`E-STATE-COLLECTION`), so a record-shaped decl has to arrive this way.
fn codes_with_imports(text: &str, imports: SchemaImports) -> Vec<String> {
    let input = CheckInput::new(
        text.to_string(),
        "ref_type".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            ProviderSet::default(),
            imports,
            Default::default(),
            Default::default(),
        ),
    );
    check(&input)
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect()
}

#[test]
fn setexpr_nested_path_mismatch_flags_ref_type() {
    // NESTED-path resolver: `scene.player` is a Record with `hp: number`; a
    // `def flag: bool` assigned to `scene.player.hp` is a clear mismatch. This
    // exercises `set_op::resolve_type`'s descend-into-Record branch (the
    // reviewer's required correction over exact-key lookup).
    //
    // The record decl is injected through `imports.state` rather than an
    // author `state:` block: dsl 0.8.0 §4 narrowed author state to scalars
    // (`E-STATE-COLLECTION`, decl NOT installed), so the descend branch is now
    // reachable ONLY from the plugin/imported surface — which is exactly the
    // surface this resolver serves.
    let mut imports = SchemaImports::default();
    imports.state.decls.insert(
        "scene.player".to_string(),
        StateDecl {
            ty: Type::Record(vec![Field {
                name: "hp".to_string(),
                ty: Type::Int,
                default: None,
                required: false,
                shape: None,
            }]),
            default: None,
            namespace: Namespace::Scene,
            owner: None,
        },
    );
    let t = format!(
        "{HDR}defs:\n  flag: {{ type: bool, cel: \"true\" }}\n---\n## Shot 1.\n\
         ::set{{scene.player.hp = @flag}}\n"
    );
    let cs = codes_with_imports(&t, imports);
    assert!(
        cs.contains(&"E-REF-TYPE".to_string()),
        "bool def assigned to a nested number field must flag E-REF-TYPE; got {cs:?}"
    );
    assert!(!cs.contains(&"E-STATE-COLLECTION".to_string()), "{cs:?}");
}

#[test]
fn condition_number_def_flags_ref_type() {
    // A `def num: number` used as a `<when test>` guard (Condition ⇒ Bool) is a
    // clear mismatch: number is not bool.
    let t = format!(
        "{HDR}state:\n  scene.n: {{ type: int, default: 0 }}\n\
         defs:\n  num: {{ type: int, cel: \"scene.n\" }}\n---\n## Shot 1.\n\
         <match subject=\"scene.n\">\n\
         <when test=\"@num\">@narrator: a\n</when>\n\
         <otherwise>@narrator: b\n</otherwise>\n\
         </match>\n"
    );
    assert!(
        codes(&t).contains(&"E-REF-TYPE".to_string()),
        "number def in a bool guard must flag E-REF-TYPE; got {:?}",
        codes(&t)
    );
}

#[test]
fn condition_bool_def_is_clean() {
    // A `def ok: bool` used as a `<when test>` guard is compatible ⇒ no flag.
    let t = format!(
        "{HDR}state:\n  scene.flag: {{ type: bool, default: false }}\n\
         defs:\n  ok: {{ type: bool, cel: \"scene.flag\" }}\n---\n## Shot 1.\n\
         <match subject=\"scene.flag\">\n\
         <when test=\"@ok\">@narrator: a\n</when>\n\
         <otherwise>@narrator: b\n</otherwise>\n\
         </match>\n"
    );
    assert!(
        !codes(&t).contains(&"E-REF-TYPE".to_string()),
        "bool def in a bool guard must NOT flag E-REF-TYPE; got {:?}",
        codes(&t)
    );
}

#[test]
fn marina_style_fond_bool_def_is_clean() {
    // Mirrors the real `docs/examples/marina-s01ep02.lute` def
    // `fond: { type: bool, cel: "scene.affect.marina >= 1" }`, used only in a
    // bool guard position ⇒ must NOT gain E-REF-TYPE.
    let t = format!(
        "{HDR}state:\n  \
         scene.affect.marina: {{ type: int, default: 0 }}\n  \
         scene.choices.number: {{ type: string, default: \"\" }}\n\
         defs:\n  fond: {{ type: bool, cel: \"scene.affect.marina >= 1\" }}\n---\n## Shot 1.\n\
         <match subject=\"scene.choices.number\">\n\
         <when test=\"@fond\">@fixer: a\n</when>\n\
         <otherwise>@fixer: b\n</otherwise>\n\
         </match>\n"
    );
    assert!(
        !codes(&t).contains(&"E-REF-TYPE".to_string()),
        "marina's `fond: bool` in a bool guard must NOT flag E-REF-TYPE; got {:?}",
        codes(&t)
    );
}

// --- B whole-branch fix: plugin-exported defs (`snapshot.defs`) are declared
// `@refs` (dsl §8.1). `ctx.defs` must union inline frontmatter defs with plugin
// def names; otherwise a whole-slot `@pluginDef` is falsely `E-UNDECLARED-REF`
// and can never reach the `E-REF-TYPE` branch. These cases drive a SYNTHETIC
// in-memory `snapshot.defs` for isolation/convenience (no fixture I/O); the
// on-disk loader path (load_plugins_dir -> assemble_snapshot -> snapshot.defs)
// is covered end-to-end by `crates/lute-check/tests/plugin_defs_disk.rs`.

/// Like `codes`, but drives `check()` over a caller-supplied snapshot so a
/// plugin-exported def can be injected into `snap.defs`.
fn check_codes(text: &str, snap: CapabilitySnapshot) -> Vec<String> {
    let input = CheckInput::new(
        text.to_string(),
        "ref_type".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            snap,
            ProviderSet::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    );
    check(&input)
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect()
}

// Minimal valid scenes whose whole `<when test>` value is a bare plugin-def ref
// (a Condition slot ⇒ expected Bool). Only the `test=` ref differs.
const SCENE_WARMTH: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
    state:\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n\
    <match subject=\"scene.flag\">\n\
    <when test=\"@warmth\">@narrator: a\n</when>\n\
    <otherwise>@narrator: b\n</otherwise>\n\
    </match>\n";
const SCENE_COUNT: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
    state:\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n\
    <match subject=\"scene.flag\">\n\
    <when test=\"@count\">@narrator: a\n</when>\n\
    <otherwise>@narrator: b\n</otherwise>\n\
    </match>\n";

#[test]
fn plugin_def_ref_is_declared_and_type_checked() {
    // A plugin-exported BOOL def used whole-slot in a bool guard: NOT undeclared
    // (it is a declared def via `snapshot.defs`), NOT E-REF-TYPE (bool ~ bool).
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "warmth".into(),
        DefDecl {
            name: "warmth".into(),
            ty: Type::Bool,
            params: Default::default(),
            cel: "true".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let codes = check_codes(SCENE_WARMTH, snap);
    assert!(
        !codes.contains(&"E-UNDECLARED-REF".to_string()),
        "plugin def must be declared; got {codes:?}"
    );
    assert!(
        !codes.contains(&"E-REF-TYPE".to_string()),
        "bool def in bool guard is compatible; got {codes:?}"
    );
}

#[test]
fn plugin_def_ref_type_mismatch_flags() {
    // A plugin-exported NUMBER def used whole-slot in a bool guard: NOT
    // undeclared, but reaches E-REF-TYPE (number is not bool).
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "count".into(),
        DefDecl {
            name: "count".into(),
            ty: Type::Int,
            params: Default::default(),
            cel: "1".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let codes = check_codes(SCENE_COUNT, snap);
    assert!(
        !codes.contains(&"E-UNDECLARED-REF".to_string()),
        "got {codes:?}"
    );
    assert!(
        codes.contains(&"E-REF-TYPE".to_string()),
        "number def in bool guard must flag; got {codes:?}"
    );
}

#[test]
fn call_form_whole_slot_number_def_in_bool_guard_flags_ref_type() {
    // A parameterized-call def (`@name(args)`, dsl §8.1) whose produced type is
    // NUMBER, used whole-slot in a bool guard, must reach E-REF-TYPE exactly like
    // the bare `@name` form. `params` is empty here (DefParam lands in P2.3); the
    // whole-slot type check depends only on `ty` and the call being whole-slot.
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "countAtLeast".into(),
        DefDecl {
            name: "countAtLeast".into(),
            ty: Type::Int,
            params: Default::default(),
            cel: "1".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let scene = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n<when test=\"@countAtLeast(2)\">@narrator: a\n</when>\n<otherwise>@narrator: b\n</otherwise>\n</match>\n";
    let codes = check_codes(scene, snap);
    assert!(
        codes.contains(&"E-REF-TYPE".to_string()),
        "number-producing @call in a bool guard must flag; got {codes:?}"
    );
}

#[test]
fn compound_call_comparison_is_not_whole_slot() {
    // A compound comparison of two NUMBER-producing calls (`@toNum(x) == @toNum(y)`)
    // is a valid BOOL guard: the whole-slot value type is bool, and each `@call`
    // types only a subexpression. The def's produced NUMBER must NOT be compared
    // to the slot's expected bool — this must NOT flag E-REF-TYPE. Guards against
    // the string-prefix/suffix `is_whole_slot` false-positive (the first call's
    // `(` and the last call's `)` making the slot look like one `@name(...)`).
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "toNum".into(),
        DefDecl {
            name: "toNum".into(),
            ty: Type::Int,
            params: Default::default(),
            cel: "1".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let scene = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.n: { type: int, default: 0 }\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n<when test=\"@toNum(scene.n) == @toNum(2)\">@narrator: a\n</when>\n<otherwise>@narrator: b\n</otherwise>\n</match>\n";
    let codes = check_codes(scene, snap);
    assert!(
        !codes.contains(&"E-REF-TYPE".to_string()),
        "a number == number comparison is a valid bool guard; got {codes:?}"
    );
}

#[test]
fn arity_mismatch_flags() {
    // def `atLeast(n)` (1 param) called with 0 args (bare) -> E-REF-ARITY.
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "atLeast".into(),
        DefDecl {
            name: "atLeast".into(),
            ty: Type::Bool,
            params: vec![lute_manifest::schema::DefParam {
                name: "n".into(),
                ty: Type::Int,
            }],
            cel: "true".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let scene = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n<when test=\"@atLeast\">@narrator: a\n</when>\n<otherwise>@narrator: b\n</otherwise>\n</match>\n";
    assert!(check_codes(scene, snap).contains(&"E-REF-ARITY".to_string()));
}

#[test]
fn arity_match_is_clean() {
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "atLeast".into(),
        DefDecl {
            name: "atLeast".into(),
            ty: Type::Bool,
            params: vec![lute_manifest::schema::DefParam {
                name: "n".into(),
                ty: Type::Int,
            }],
            cel: "true".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let scene = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n<when test=\"@atLeast(2)\">@narrator: a\n</when>\n<otherwise>@narrator: b\n</otherwise>\n</match>\n";
    assert!(!check_codes(scene, snap).contains(&"E-REF-ARITY".to_string()));
}

#[test]
fn paramless_def_called_with_args_flags_arity() {
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "warm".into(),
        DefDecl {
            name: "warm".into(),
            ty: Type::Bool,
            params: Default::default(),
            cel: "true".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let scene = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n<when test=\"@warm(1)\">@narrator: a\n</when>\n<otherwise>@narrator: b\n</otherwise>\n</match>\n";
    assert!(check_codes(scene, snap).contains(&"E-REF-ARITY".to_string()));
}

#[test]
fn arg_type_mismatch_flags() {
    // def `atLeast(n: number)` called with a string literal -> E-REF-ARG-TYPE.
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "atLeast".into(),
        DefDecl {
            name: "atLeast".into(),
            ty: Type::Bool,
            params: vec![lute_manifest::schema::DefParam {
                name: "n".into(),
                ty: Type::Int,
            }],
            cel: "true".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let scene = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n<when test=\"@atLeast('hi')\">@narrator: a\n</when>\n<otherwise>@narrator: b\n</otherwise>\n</match>\n";
    assert!(check_codes(scene, snap).contains(&"E-REF-ARG-TYPE".to_string()));
}

#[test]
fn arg_type_match_is_clean() {
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "atLeast".into(),
        DefDecl {
            name: "atLeast".into(),
            ty: Type::Bool,
            params: vec![lute_manifest::schema::DefParam {
                name: "n".into(),
                ty: Type::Int,
            }],
            cel: "true".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let scene = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n<when test=\"@atLeast(2)\">@narrator: a\n</when>\n<otherwise>@narrator: b\n</otherwise>\n</match>\n";
    assert!(!check_codes(scene, snap).contains(&"E-REF-ARG-TYPE".to_string()));
}

#[test]
fn unresolvable_arg_is_not_flagged() {
    // a compound arg expression has no single statically-known type -> skip (no false positive).
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.defs.insert(
        "atLeast".into(),
        DefDecl {
            name: "atLeast".into(),
            ty: Type::Bool,
            params: vec![lute_manifest::schema::DefParam {
                name: "n".into(),
                ty: Type::Int,
            }],
            cel: "true".into(),
            min: None,
            max: None,
            values: None,
            host: false,
        },
    );
    let scene = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.n: { type: int, default: 0 }\n  scene.flag: { type: bool, default: false }\n---\n## Shot 1.\n<match subject=\"scene.flag\">\n<when test=\"@atLeast(scene.n + 1)\">@narrator: a\n</when>\n<otherwise>@narrator: b\n</otherwise>\n</match>\n";
    assert!(!check_codes(scene, snap).contains(&"E-REF-ARG-TYPE".to_string()));
}
