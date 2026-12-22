//! Task 6 (dsl 0.4.0 §6.1/§6.2) — param-scoped `<match>` admission inside a
//! component body, plus the purity contract's own code `E-COMPONENT-STATE`
//! (narrowing `E-COMPONENT-BODY`). Scenes + component files are written to a
//! temp dir, resolved via `resolve_components` (the SAME resolver the
//! CLI/LSP call), and validated through the assembled `check()` — mirrors
//! `tests/components_use.rs`'s harness.
use lute_check::{check, parse_meta, resolve_components, CheckInput, Mode};
use lute_manifest::provider::ProviderSet;
use lute_manifest::schema::{AttrDecl, DirectiveDecl, DirectiveState, Lowering, SlotDecl};
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::{PathSegment, Type};
use lute_test_vocab::vocab_snapshot;
use std::path::Path;

fn write_lute(dir: &Path, name: &str, body: &str) {
    std::fs::write(dir.join(name), body).unwrap();
}

fn scene(components: &str, body: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncomponents: [{components}]\n---\n## Shot 1.\n{body}\n"
    )
}

/// A `scene()` variant taking extra frontmatter lines (e.g. `state:`/`defs:`),
/// inserted before the closing `---`.
fn scene_with(components: &str, extra_frontmatter: &str, body: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\ncomponents: [{components}]\n{extra_frontmatter}---\n## Shot 1.\n{body}\n"
    )
}

/// Resolve `components:` from `dir` and run the assembled `check()` over the
/// scene text against a CUSTOM capability snapshot; return every diagnostic
/// code (mirrors the CLI/LSP wiring).
fn codes_with_snapshot(dir: &Path, scene: &str, snapshot: CapabilitySnapshot) -> Vec<String> {
    let (doc, _) = lute_syntax::parse(scene);
    let (meta0, _) = parse_meta(&doc.meta, &CapabilitySnapshot::default());
    let components = resolve_components(dir, &meta0.components, doc.meta.span);
    let input = CheckInput::new(
        scene.to_string(),
        "scene".into(),
        Mode::Ci,
        lute_check::InputSources::from_parts(
            snapshot,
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

/// The vocabulary-baseline convenience: no synthetic directive is in play.
fn codes(dir: &Path, scene: &str) -> Vec<String> {
    codes_with_snapshot(dir, scene, vocab_snapshot())
}

/// Register a synthetic directive on a CLONE of the vocabulary snapshot
/// (mirrors `tests/domains.rs`'s `codes_with_domain_attr_against` idiom).
fn snapshot_with_directive(decl: DirectiveDecl) -> CapabilitySnapshot {
    let mut snap = vocab_snapshot();
    snap.directives.insert(decl.name.clone(), decl);
    snap
}

/// The §6.5 worked example, verbatim (spec `docs/proposals/scenario-dsl/0.4.0.md`
/// §6.5): a `tier`-enum param dispatching a three-arm reaction, no `<otherwise>`
/// (exhaustiveness is Task 7 — not checked here).
const REACTION: &str = "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"fond\">\n@marina{emotion=\"delighted\"}: You remembered! You actually remembered.\n</when>\n\
<when is=\"warm\">\n@marina{emotion=\"content\"}: Not bad at all, Mr. Fixer.\n</when>\n\
<when is=\"cold\">\n@marina{emotion=\"neutral\"}: ...Shall we begin?\n</when>\n\
</match>\n";

#[test]
fn param_match_is_admitted() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(&dir, "reaction.lute", REACTION);
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        !cs.contains(&"E-COMPONENT-BODY".to_string()),
        "the §6.5 reaction body (a `<match subject=\"@tier\">`) must NOT flag E-COMPONENT-BODY; got {cs:?}"
    );
    assert!(
        !cs.contains(&"E-COMPONENT-STATE".to_string()),
        "a pure param dispatch must NOT flag E-COMPONENT-STATE; got {cs:?}"
    );
}

#[test]
fn ambient_test_is_component_state() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "reaction.lute",
        "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when test=\"run.affection > 1\">\n@marina: hi\n</when>\n\
<otherwise>\n@marina: bye\n</otherwise>\n\
</match>\n",
    );
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-STATE".to_string()),
        "an arm `test=` reading ambient `run.*` state inside an admitted param match must flag E-COMPONENT-STATE; got {cs:?}"
    );
}

#[test]
fn state_subject_is_component_state() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "logic.lute",
        "---\ncomponent: logic\n---\n## Scene 1.\n\
<match subject=\"scene.affect.marina\">\n\
<when test=\"$ >= 1\">\n@narrator: hi\n</when>\n\
<otherwise>\n@narrator: bye\n</otherwise>\n\
</match>\n",
    );
    let s = scene("logic.lute", "::use{component=\"logic\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-STATE".to_string()),
        "a `<match subject=\"scene....\">` subject reads ambient state and must flag E-COMPONENT-STATE; got {cs:?}"
    );
    assert!(
        !cs.contains(&"E-COMPONENT-BODY".to_string()),
        "an ambient-state subject is E-COMPONENT-STATE, not E-COMPONENT-BODY; got {cs:?}"
    );
}

#[test]
fn literal_subject_is_component_body() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "logic.lute",
        "---\ncomponent: logic\n---\n## Scene 1.\n\
<match subject=\"'fond'\">\n\
<when is=\"fond\">\n@narrator: hi\n</when>\n\
<otherwise>\n@narrator: bye\n</otherwise>\n\
</match>\n",
    );
    let s = scene("logic.lute", "::use{component=\"logic\"}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-BODY".to_string()),
        "a literal `<match subject=\"'fond'\">` subject is not an admitted form and must flag E-COMPONENT-BODY; got {cs:?}"
    );
    assert!(
        !cs.contains(&"E-COMPONENT-STATE".to_string()),
        "a literal subject reads no ambient state — must NOT flag E-COMPONENT-STATE; got {cs:?}"
    );
}

#[test]
fn fact_query_and_now_flag() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "reaction.lute",
        "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when test=\"holds('inParty', ['x'])\">\n@marina: hi\n</when>\n\
<when test=\"now() < run.t\">\n@marina: yo\n</when>\n\
<otherwise>\n@marina: bye\n</otherwise>\n\
</match>\n",
    );
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-STATE".to_string()),
        "a fact query (`holds(...)`) and `now()` inside an admitted match's arm tests must flag E-COMPONENT-STATE; got {cs:?}"
    );
}

#[test]
fn ambient_interp_is_component_state() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "reaction.lute",
        "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"fond\">\n@marina: you have {{run.tip}}\n</when>\n\
<otherwise>\n@marina: bye\n</otherwise>\n\
</match>\n",
    );
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-COMPONENT-STATE".to_string()),
        "a `{{{{run.tip}}}}` interpolation in a body line must flag E-COMPONENT-STATE; got {cs:?}"
    );
    assert!(
        !cs.contains(&"E-UNDECLARED".to_string()),
        "the ambient interpolation must NOT surface as the incidental E-UNDECLARED; got {cs:?}"
    );
}

#[test]
fn writing_directive_is_component_state() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "c.lute",
        "---\ncomponent: c\n---\n## Scene 1.\n::checkstate{x=true}\n",
    );
    let s = scene("c.lute", "::use{component=\"c\"}");
    let decl = DirectiveDecl {
        name: "checkstate".to_string(),
        layer: None,
        attrs: vec![AttrDecl {
            name: "x".to_string(),
            required: false,
            ty: Type::Bool,
            default: None,
            description: None,
        }],
        semantics: Vec::new(),
        state: Some(DirectiveState {
            declares: vec![SlotDecl {
                scope: "run".to_string(),
                path: vec![PathSegment::Literal("result".to_string())],
                shape: "number".to_string(),
            }],
        }),
        effects: None,
        bridge: None,
        lower: Lowering::Builtin {
            kind: "builtin".to_string(),
            name: "noop".to_string(),
        },
        description: None,
        example: None,
        component: None,
    };
    let snapshot = snapshot_with_directive(decl);
    let cs = codes_with_snapshot(&dir, &s, snapshot);
    assert!(
        cs.contains(&"E-COMPONENT-STATE".to_string()),
        "a directive whose resolved decl declares `state.declares` writes must flag E-COMPONENT-STATE (D7); got {cs:?}"
    );
}

#[test]
fn effectless_directive_stays_admitted() {
    let dir = lute_scratch::ScratchDir::new();
    // `sfx` (lute.core staging.yaml) declares no `state:`/`effects:` — a plain
    // presentational staging directive.
    write_lute(
        &dir,
        "c.lute",
        "---\ncomponent: c\n---\n## Scene 1.\n::sfx{sound=\"drip\" assetId=\"a\"}\n",
    );
    let s = scene("c.lute", "::use{component=\"c\"}");
    let cs = codes(&dir, &s);
    assert!(
        !cs.iter().any(|c| c.starts_with("E-")),
        "an effectless staging directive in a component body must stay clean/admitted; got {cs:?}"
    );
}

#[test]
fn set_branch_hub_stay_component_body() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "c.lute",
        "---\ncomponent: c\n---\n## Scene 1.\n\
::set{scene.x = 1}\n\
<branch id=\"b\">\n<choice id=\"c1\" text=\"C1\">\n@narrator: hi\n</choice>\n</branch>\n\
<hub id=\"h\">\n<choice id=\"c2\" text=\"C2\" exit>\n@narrator: hey\n</choice>\n</hub>\n",
    );
    let s = scene("c.lute", "::use{component=\"c\"}");
    let cs = codes(&dir, &s);
    let body_count = cs
        .iter()
        .filter(|c| c.as_str() == "E-COMPONENT-BODY")
        .count();
    assert!(
        body_count >= 3,
        "`::set`/`<branch>`/`<hub>` in a component body must ALL still flag E-COMPONENT-BODY (unadmitted constructs, dsl §6.2); got {cs:?}"
    );
}

#[test]
fn param_forwarding_use_is_clean() {
    // (a) A forwarded declared param inside an admitted match arm is clean.
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "inner.lute",
        "---\ncomponent: inner\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n@narrator: inner {{@tier}}\n",
    );
    write_lute(
        &dir,
        "outer.lute",
        "---\ncomponent: outer\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"fond\">\n::use{component=\"inner\" tier=@tier}\n</when>\n\
<otherwise>\n@narrator: nothing\n</otherwise>\n\
</match>\n",
    );
    let s = scene(
        "inner.lute, outer.lute",
        "::use{component=\"outer\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        !cs.iter().any(|c| c.starts_with("E-")),
        "a `::use` forwarding a declared param (`tier=@tier`) inside an admitted match arm must be clean; got {cs:?}"
    );

    // (b) The SAME nested-`::use`-inside-a-match shape still detects a cycle.
    let dir2 = lute_scratch::ScratchDir::new();
    write_lute(
        &dir2,
        "a.lute",
        "---\ncomponent: a\nparams:\n  tier: { enum: [x, y] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"x\">\n::use{component=\"b\" tier=@tier}\n</when>\n\
<otherwise>\n@narrator: hi\n</otherwise>\n\
</match>\n",
    );
    write_lute(
        &dir2,
        "b.lute",
        "---\ncomponent: b\nparams:\n  tier: { enum: [x, y] }\n---\n\
## Scene 1.\n::use{component=\"a\" tier=@tier}\n",
    );
    let s2 = scene("a.lute, b.lute", "::use{component=\"a\" tier=\"x\"}");
    let cs2 = codes(&dir2, &s2);
    assert!(
        cs2.contains(&"E-COMPONENT-CYCLE".to_string()),
        "a `::use` expansion cycle reached through a param-scoped match arm must still flag E-COMPONENT-CYCLE; got {cs2:?}"
    );
}

#[test]
fn caller_side_state_binding_is_legal() {
    let dir = lute_scratch::ScratchDir::new();
    write_lute(&dir, "reaction.lute", REACTION);
    // The CALLER scene owns its own state; binding a state-derived def to the
    // param is exactly the §6.2 invocation surface (the component body itself
    // never reads it — only the caller's `@currentTier` def does).
    let s = scene_with(
        "reaction.lute",
        "state:\n  scene.tier: { type: { enum: [cold, warm, fond] }, default: cold }\n\
defs:\n  currentTier: { type: { enum: [cold, warm, fond] }, cel: \"scene.tier\" }\n",
        "::use{component=\"reaction\" tier=@currentTier}",
    );
    let cs = codes(&dir, &s);
    assert!(
        !cs.iter().any(|c| c.starts_with("E-")),
        "a caller-side state-derived def bound to a component param is legal (§6.2 invocation surface); got {cs:?}"
    );
}

// ---------------------------------------------------------------------------
// Task 7 (dsl 0.4.0 §6.3) — exhaustiveness over a param domain + §5
// reachability inside component bodies. `REACTION` (above) is the §6.5
// worked example: a `tier`-enum param, three `<when is>` arms covering the
// whole declared domain, no `<otherwise>`.
// ---------------------------------------------------------------------------

#[test]
fn enum_param_covered_is_clean() {
    // The §6.5 worked example: 3 arms cover [cold, warm, fond], no
    // `<otherwise>` — a param is never `unset` (§6.3), so this must be
    // fully clean: no `E-NONEXHAUSTIVE` AND no `E-UNSET-UNCOVERED` (the
    // latter is structurally unreachable for a param domain — this test is
    // the assertion of that invariant).
    let dir = lute_scratch::ScratchDir::new();
    write_lute(&dir, "reaction.lute", REACTION);
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        !cs.iter().any(|c| c.starts_with("E-")),
        "an enum param match covering its whole domain must be fully clean; got {cs:?}"
    );
}

#[test]
fn missing_member_is_nonexhaustive() {
    // Drop the `cold` arm from the §6.5 example: `E-NONEXHAUSTIVE` (the same
    // reused code, §6.3's table).
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "reaction.lute",
        "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"fond\">\n@marina: hi\n</when>\n\
<when is=\"warm\">\n@marina: hey\n</when>\n\
</match>\n",
    );
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-NONEXHAUSTIVE".to_string()),
        "dropping the `cold` arm must flag E-NONEXHAUSTIVE; got {cs:?}"
    );
}

#[test]
fn number_param_requires_otherwise() {
    // `int`/`string` params have an INFINITE domain (§6.3's table):
    // `is`-arms alone can never prove coverage, so `<otherwise>` is
    // REQUIRED even though every listed `is` value is itself in-range.
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "gauge.lute",
        "---\ncomponent: gauge\nparams:\n  budget: int\n---\n\
## Scene 1.\n\
<match subject=\"@budget\">\n\
<when is=\"1\">\n@narrator: one\n</when>\n\
<when is=\"2\">\n@narrator: two\n</when>\n\
</match>\n",
    );
    let s = scene("gauge.lute", "::use{component=\"gauge\" budget=1}");
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-NONEXHAUSTIVE".to_string()),
        "an int param `<match>` with only `is` arms and no `<otherwise>` must flag \
         E-NONEXHAUSTIVE; got {cs:?}"
    );
}

#[test]
fn unset_on_param_is_literal_domain() {
    // A param is NEVER `unset` (§6.3): `is="unset"` on a param subject is
    // `E-WHEN-LITERAL-DOMAIN`, not coverage.
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "reaction.lute",
        "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"unset\">\n@narrator: x\n</when>\n\
<otherwise>\n@narrator: y\n</otherwise>\n\
</match>\n",
    );
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-WHEN-LITERAL-DOMAIN".to_string()),
        "`is=\"unset\"` on a param subject must flag E-WHEN-LITERAL-DOMAIN (a param is never \
         unset, §6.3); got {cs:?}"
    );
}

#[test]
fn foreign_member_on_param_flags() {
    // `is="blazing"` is not a member of `tier`'s declared enum
    // `[cold, warm, fond]` — a foreign literal, `E-WHEN-LITERAL-DOMAIN`.
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "reaction.lute",
        "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"blazing\">\n@narrator: x\n</when>\n\
<otherwise>\n@narrator: y\n</otherwise>\n\
</match>\n",
    );
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-WHEN-LITERAL-DOMAIN".to_string()),
        "a foreign enum member `is=\"blazing\"` must flag E-WHEN-LITERAL-DOMAIN; got {cs:?}"
    );
}

#[test]
fn subsumed_param_arm_is_dead() {
    // `is="fond|warm"` already covers `warm`; the later `is="warm"` arm can
    // never fire (first-match-wins) — `E-ARM-DEAD` (Task 4's reachability
    // engine, reused inside the component body, §6.3).
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "reaction.lute",
        "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"fond|warm\">\n@narrator: x\n</when>\n\
<when is=\"warm\">\n@narrator: y\n</when>\n\
<when is=\"cold\">\n@narrator: z\n</when>\n\
</match>\n",
    );
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-ARM-DEAD".to_string()),
        "an `is=\"warm\"` arm subsumed by an earlier unguarded `is=\"fond|warm\"` arm must flag \
         E-ARM-DEAD inside the component body; got {cs:?}"
    );
}

#[test]
fn dup_otherwise_and_overlap_apply() {
    // A second `<otherwise>` (`E-MATCH-DUP-OTHERWISE`) plus a `test=`
    // guard that provably overlaps an earlier unguarded `is` arm's literal
    // (`W-OVERLAP-ARMS`) — both codes are exhaustiveness-engine output
    // (`check_param_match`), applying inside a component body exactly as
    // at scene level (§6.3).
    let dir = lute_scratch::ScratchDir::new();
    write_lute(
        &dir,
        "reaction.lute",
        "---\ncomponent: reaction\nparams:\n  tier: { enum: [cold, warm, fond] }\n---\n\
## Scene 1.\n\
<match subject=\"@tier\">\n\
<when is=\"warm\">\n@narrator: a\n</when>\n\
<when test=\"$ == 'warm'\">\n@narrator: b\n</when>\n\
<otherwise>\n@narrator: c\n</otherwise>\n\
<otherwise>\n@narrator: d\n</otherwise>\n\
</match>\n",
    );
    let s = scene(
        "reaction.lute",
        "::use{component=\"reaction\" tier=\"fond\"}",
    );
    let cs = codes(&dir, &s);
    assert!(
        cs.contains(&"E-MATCH-DUP-OTHERWISE".to_string()),
        "a second `<otherwise>` inside a component body must flag E-MATCH-DUP-OTHERWISE; got {cs:?}"
    );
    assert!(
        cs.contains(&"W-OVERLAP-ARMS".to_string()),
        "a `test=` guard provably overlapping an earlier unguarded `is` literal inside a \
         component body must flag W-OVERLAP-ARMS; got {cs:?}"
    );
}

#[test]
fn param_guard_test_decides() {
    // `test="@budget > 5"` reads an undecided (Infinite-domain) param
    // value — R3 needs BOTH operands decided, and a bare param ref never
    // is — so it stays undecided/clean. `test="1 > 2"` is a decided-false
    // ground guard (§5.1 R3), so `check_match_reach`'s cause 1 flags
    // `E-ARM-DEAD` even inside a component body.
    let gauge = |test: &str| {
        format!(
            "---\ncomponent: gauge\nparams:\n  budget: int\n---\n\
## Scene 1.\n\
<match subject=\"@budget\">\n\
<when test=\"{test}\">\n@narrator: high\n</when>\n\
<otherwise>\n@narrator: low\n</otherwise>\n\
</match>\n"
        )
    };

    let dir_clean = lute_scratch::ScratchDir::new();
    write_lute(&dir_clean, "gauge.lute", &gauge("@budget > 5"));
    let s_clean = scene("gauge.lute", "::use{component=\"gauge\" budget=1}");
    let cs_clean = codes(&dir_clean, &s_clean);
    assert!(
        !cs_clean.contains(&"E-ARM-DEAD".to_string()),
        "`test=\"@budget > 5\"` reads an undecided param value and must NOT flag E-ARM-DEAD; \
         got {cs_clean:?}"
    );

    let dir_dead = lute_scratch::ScratchDir::new();
    write_lute(&dir_dead, "gauge.lute", &gauge("1 > 2"));
    let s_dead = scene("gauge.lute", "::use{component=\"gauge\" budget=1}");
    let cs_dead = codes(&dir_dead, &s_dead);
    assert!(
        cs_dead.contains(&"E-ARM-DEAD".to_string()),
        "a decided-false ground guard `test=\"1 > 2\"` must flag E-ARM-DEAD inside a component \
         body; got {cs_dead:?}"
    );
}
