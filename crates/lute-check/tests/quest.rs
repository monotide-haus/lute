//! Real quest-kind checking semantics (dsl 0.2.0 §3.1, §5, §6): the `kind:`
//! discriminator, the `quest.*` state tier, `check_quest`/`check_objective`
//! folded reserved decls, grammar admission, and the reserved-write policy.
//!
//! Replaces Plan A's transitional `E-QUEST-UNSUPPORTED` gate
//! (`tests/quest_transitional.rs`, deleted here).

use lute_check::{check, CheckInput, CheckResult, Mode, SchemaImports};
use lute_manifest::provider::ProviderSet;

fn run(text: &str) -> CheckResult {
    let input = CheckInput::new(
        text.to_string(),
        "quest".into(),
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
}

fn codes(text: &str) -> Vec<String> {
    run(text).diagnostics.into_iter().map(|d| d.code).collect()
}

// --- Task 1: `kind:` discriminator (E-KIND-MISSING / E-UNKNOWN-KIND) -------

#[test]
fn scene_kind_missing_errors() {
    // a doc with the scene triad but no `kind:` -> E-KIND-MISSING.
    assert!(
        codes("---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@x: hi\n")
            .contains(&"E-KIND-MISSING".to_string())
    );
}

#[test]
fn unknown_kind_errors() {
    assert!(codes("---\nkind: reward\n---\n").contains(&"E-UNKNOWN-KIND".to_string()));
}

#[test]
fn kind_scene_is_clean_discriminator() {
    // explicit kind: scene + triad -> no E-KIND-MISSING/E-UNKNOWN-KIND.
    let cs =
        codes("---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@x: hi\n");
    assert!(
        !cs.iter()
            .any(|c| c == "E-KIND-MISSING" || c == "E-UNKNOWN-KIND"),
        "{cs:?}"
    );
}

// --- Task 2: MetaKind::Quest + kind-scoped frontmatter keys ----------------

#[test]
fn quest_needs_no_scene_triad() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n",
    );
    assert!(!cs.iter().any(|c| c == "E-META-MISSING"), "{cs:?}");
}

#[test]
fn quest_rejects_scene_triad_key() {
    let cs = codes("---\nkind: quest\ncharacter: x\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n</quest>\n");
    assert!(cs.contains(&"E-META-UNKNOWN-KEY".to_string()), "{cs:?}");
}

// --- Task 3: quest.* state tier ---------------------------------------------

#[test]
fn quest_scratch_path_is_a_declared_tier() {
    // declaring quest.q.count in state: and reading it must NOT be E-STATE-NAMESPACE / E-UNDECLARED.
    let cs = codes("---\nkind: quest\nstate:\n  quest.q.count: { type: int, default: 0 }\n---\n\
                    <quest id=\"q\">\n<objective id=\"o\" done=\"quest.q.count >= 1\"/>\n</quest>\n");
    assert!(
        !cs.iter()
            .any(|c| c == "E-STATE-NAMESPACE" || c == "E-UNDECLARED"),
        "{cs:?}"
    );
}

// --- Task 4: check_quest/check_objective — folded reserved decls -----------

#[test]
fn duplicate_quest_id_errors() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n</quest>\n\
                    <quest id=\"q\">\n<objective id=\"o2\" done=\"b\"/>\n</quest>\n",
    );
    assert!(cs.contains(&"E-QUEST-ID-DUP".to_string()), "{cs:?}");
}

#[test]
fn duplicate_objective_id_in_quest_errors() {
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n<objective id=\"o\" done=\"b\"/>\n</quest>\n");
    assert!(cs.contains(&"E-OBJECTIVE-ID-DUP".to_string()), "{cs:?}");
}

#[test]
fn objective_missing_done_errors() {
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\"/>\n</quest>\n");
    assert!(
        cs.contains(&"E-OBJECTIVE-MISSING-DONE".to_string()),
        "{cs:?}"
    );
}

/// A misspelt `done=` is one report: the unknown attribute naming `done`,
/// not also "has no `done`".
#[test]
fn objective_misspelt_done_is_one_error() {
    for key in ["complete", "doen"] {
        let cs = codes(&format!(
            "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" {key}=\"true\"/>\n</quest>\n"
        ));
        assert_eq!(cs, ["E-UNKNOWN-ATTR"], "{key}: {cs:?}");
    }
}

#[test]
fn quest_state_readable_in_match() {
    // quest.q.state is an implicitly-declared enum; a match over it covering unset is clean.
    let cs = codes(
        "---\nkind: quest\nstate:\n  run.d: { type: bool, default: false }\n---\n\
                    <quest id=\"q\">\n<objective id=\"o\" done=\"run.d\"/>\n\
                    <on event=\"questComplete\">\n<match subject=\"quest.q.state\">\n\
                    <when is=\"complete\">\n@x: done\n</when>\n<otherwise>\n@x: -\n</otherwise>\n\
                    </match>\n</on>\n</quest>\n",
    );
    assert!(!cs.iter().any(|c| c == "E-UNDECLARED"), "{cs:?}");
}

// --- D-quest-paths: reserved `quest.<id>.*` reads/decls in a SCENE that has
// no local `<quest id>` (docs/proposals/scenario-dsl/0.2.0.md:215-245: the
// reserved sub-namespaces are implicitly declared regardless of which
// document folds the owning `<quest>`; content MAY read them, MUST NOT
// author-declare them) -------------------------------------------------------

#[test]
fn foreign_quest_state_and_objective_done_reads_are_not_undeclared() {
    // A scene with NO local `<quest foo>` reads quest.foo.state (match
    // subject, unset-covered by `<otherwise>`, dsl 0.2.0 §5.2/§9.4: no
    // `default`, so `unset` coverage is what proves it) and
    // quest.foo.objectives.bar.done (an UNGUARDED `<when test>` arm read) --
    // neither is a byproduct of folding this document's own `<quest>`.
    //
    // `objectives.<oid>.done: bool` carries `default: false` in the SAME
    // synthetic decl `check_quest` folds for a local quest (dsl
    // 0.2.0.md:246-247, match_check::check_quest) -- a foreign read must
    // mirror that default, so it is DEFINITE even unguarded: the whole
    // match must be fully clean, not merely free of `E-UNDECLARED`.
    let cs = codes(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n\
         <match subject=\"quest.foo.state\">\n\
         <when is=\"active\" test=\"quest.foo.objectives.bar.done\">\n@x: a\n</when>\n\
         <when is=\"complete | failed\">\n@x: b\n</when>\n\
         <otherwise>\n@x: c\n</otherwise>\n\
         </match>\n",
    );
    assert!(!cs.iter().any(|c| c == "E-UNDECLARED"), "{cs:?}");
    assert!(!cs.iter().any(|c| c == "E-MAYBE-UNSET"), "{cs:?}");
}

#[test]
fn foreign_quest_state_declared_in_state_block_errors() {
    // An author `state:` block declaring the reserved `quest.foo.state` path
    // with NO local `<quest foo>` must still be rejected -- the reserved
    // shape is implicitly declared project-wide, not merely a fold-order
    // byproduct of THIS document owning the quest.
    let cs = codes(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
         state:\n  quest.foo.state: { type: string }\n---\n## Shot 1.\n@x: hi\n",
    );
    assert!(cs.contains(&"E-QUEST-RESERVED-DECL".to_string()), "{cs:?}");
}

#[test]
fn foreign_quest_objective_done_declared_in_state_block_errors() {
    let cs = codes(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
         state:\n  quest.foo.objectives.bar.done: { type: bool }\n---\n## Shot 1.\n@x: hi\n",
    );
    assert!(cs.contains(&"E-QUEST-RESERVED-DECL".to_string()), "{cs:?}");
}

// --- Task 5: table-driven grammar admission ---------------------------------

#[test]
fn scene_rejects_on_and_objective_and_quest() {
    let cs = codes(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n\
                    <on event=\"questComplete\">\n@x: hi\n</on>\n",
    );
    assert!(cs.contains(&"E-GRAMMAR-NOT-ADMITTED".to_string()), "{cs:?}");
}

#[test]
fn quest_rejects_hub_timeline_and_headings() {
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n\
                    <hub id=\"h\">\n<choice id=\"c\" text=\"L\" exit>\n@x: bye\n</choice>\n</hub>\n</quest>\n");
    assert!(cs.contains(&"E-GRAMMAR-NOT-ADMITTED".to_string()), "{cs:?}");
}

#[test]
fn quest_doc_with_shot_heading_is_not_admitted() {
    let cs = codes("---\nkind: quest\n---\n## Shot 1.\n@x: hi\n");
    assert!(cs.contains(&"E-GRAMMAR-NOT-ADMITTED".to_string()), "{cs:?}");
}

#[test]
fn nested_objective_inside_on_arm_not_admitted() {
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n\
                    <on event=\"questActive\">\n<objective id=\"bad\" done=\"b\"/>\n</on>\n</quest>\n");
    assert!(cs.contains(&"E-GRAMMAR-NOT-ADMITTED".to_string()), "{cs:?}");
}

#[test]
fn quest_body_admits_objective_on_match_branch_set_content() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"run.d\"/>\n\
                    <on event=\"questComplete\">\n::set{run.x = 1}\n@x: hi\n</on>\n</quest>\n",
    );
    assert!(
        !cs.contains(&"E-GRAMMAR-NOT-ADMITTED".to_string()),
        "{cs:?}"
    );
}

// --- Task 6: <on> semantics + write-policy ----------------------------------

#[test]
fn set_to_reserved_quest_state_errors() {
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"run.d\"/>\n\
                    <on event=\"questActive\">\n::set{quest.q.state = \"complete\"}\n</on>\n</quest>\n");
    assert!(cs.contains(&"E-QUEST-RESERVED-WRITE".to_string()), "{cs:?}");
}

#[test]
fn set_to_objective_done_errors() {
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"run.d\"/>\n\
                    <on event=\"questActive\">\n::set{quest.q.objectives.o.done = true}\n</on>\n</quest>\n");
    assert!(cs.contains(&"E-QUEST-RESERVED-WRITE".to_string()), "{cs:?}");
}

#[test]
fn no_more_quest_unsupported() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n",
    );
    assert!(!cs.contains(&"E-QUEST-UNSUPPORTED".to_string()), "{cs:?}");
}

// --- Task 7: quest lineId identity ------------------------------------------

#[test]
fn duplicate_line_code_within_a_quest_errors() {
    // two lines with the same speaker+code inside one quest -> E-DUP-LINE-CODE.
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n\
                    <on event=\"questActive\">\n@x{code=\"0010\"}: one\n@x{code=\"0010\"}: two\n</on>\n</quest>\n");
    assert!(cs.contains(&"E-DUP-LINE-CODE".to_string()), "{cs:?}");
}

// --- Review Finding 1: quest branch folding (fold_branches over doc.quests) -

#[test]
fn quest_branch_duplicate_choice_ids_errors() {
    // A <branch> living directly in a <quest> body was never folded by the
    // scene-only fold_branches pre-pass, so its E-CHOICE-DUP dup-detection
    // never ran (and its implicit scene.choices.<id> decl was never folded).
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"run.d\"/>\n\
         <branch id=\"b\">\n<choice id=\"c\" text=\"A\">\n@x: hi\n</choice>\n\
         <choice id=\"c\" text=\"B\">\n@x: bye\n</choice>\n</branch>\n</quest>\n",
    );
    assert!(cs.contains(&"E-CHOICE-DUP".to_string()), "{cs:?}");
}

// --- Review Finding 2: quest directive-slot expansion (fold_directive_slots
// over doc.quests) ---------------------------------------------------------

/// Same synthetic `::minigame` directive as `tests/directive_slots.rs` (the
/// core snapshot carries no directive with declared state slots).
fn snapshot_with_minigame() -> lute_manifest::snapshot::CapabilitySnapshot {
    use lute_manifest::schema::*;
    use lute_manifest::types::{Field, FromAttr, Literal as Lit, PathSegment, Type};
    let mut snap = lute_manifest::core::load_core_snapshot();
    snap.state_shapes.insert(
        "minigameResult".into(),
        StateShape {
            name: "minigameResult".into(),
            fields: vec![Field {
                name: "rank".into(),
                ty: Type::Enum(vec![
                    "fail".into(),
                    "bronze".into(),
                    "silver".into(),
                    "gold".into(),
                ]),
                default: Some(Lit::Str("fail".into())),
                required: false,
                shape: None,
            }],
        },
    );
    snap.directives.insert(
        "minigame".into(),
        DirectiveDecl {
            name: "minigame".into(),
            layer: Some("bridge".into()),
            attrs: vec![
                AttrDecl {
                    name: "kind".into(),
                    required: true,
                    ty: Type::Str,
                    default: None,
                    description: None,
                },
                AttrDecl {
                    name: "id".into(),
                    required: true,
                    ty: Type::Str,
                    default: None,
                    description: None,
                },
                AttrDecl {
                    name: "resultKey".into(),
                    required: true,
                    ty: Type::SlotId {
                        namespace: "scene.minigame".into(),
                    },
                    default: None,
                    description: None,
                },
                AttrDecl {
                    name: "wait".into(),
                    required: false,
                    ty: Type::Bool,
                    default: Some(Lit::Bool(true)),
                    description: None,
                },
            ],
            semantics: vec![],
            state: Some(DirectiveState {
                declares: vec![SlotDecl {
                    scope: "scene".into(),
                    path: vec![
                        PathSegment::Literal("minigame".into()),
                        PathSegment::FromAttr {
                            from_attr: FromAttr {
                                name: "resultKey".into(),
                                slot_type: Some("localId".into()),
                            },
                        },
                    ],
                    shape: "minigameResult".into(),
                }],
            }),
            effects: None,
            bridge: None,
            lower: Lowering::Builtin {
                kind: "builtin".into(),
                name: "bridgeMinigame".into(),
            },
            description: None,
            example: None,
            component: None,
        },
    );
    snap
}

fn codes_with(text: &str, snap: lute_manifest::snapshot::CapabilitySnapshot) -> Vec<String> {
    let input = CheckInput::new(
        text.into(),
        "quest".into(),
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

#[test]
fn quest_on_directive_slot_opens_scene_path() {
    // `fold_directive_slots` roots only in doc.shots; a quest `<on>` body's
    // `::minigame` never opened `scene.minigame.service01.rank`, so a valid
    // read of it wrongly reported E-UNDECLARED.
    let text = "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"true\"/>\n\
                <on event=\"questActive\">\n\
                ::minigame{kind=\"rhythm\" id=\"x\" resultKey=\"service01\" wait=\"true\"}\n\
                <match subject=\"scene.minigame.service01.rank\">\n\
                <when test=\"$ == 'gold'\">\n@x: hi\n</when>\n\
                <otherwise>\n@x: bye\n</otherwise>\n\
                </match>\n</on>\n</quest>\n";
    let cs = codes_with(text, snapshot_with_minigame());
    assert!(!cs.contains(&"E-UNDECLARED".to_string()), "{cs:?}");
}

// --- Review Finding 3: quest/objective id CelIdent validation (§8.4) -------

#[test]
fn quest_id_with_space_errors() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"bad id\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n",
    );
    assert!(cs.contains(&"E-PATH-IDENT".to_string()), "{cs:?}");
}

/// A `.` would split the quest id into more path segments, so no
/// `quest.<id>.state` read could name it — rejected where it is declared.
#[test]
fn quest_id_with_dot_errors_at_declaration() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"isolation.hush\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n",
    );
    assert!(cs.contains(&"E-PATH-IDENT".to_string()), "{cs:?}");
}

#[test]
fn objective_id_with_space_errors() {
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"bad oid\" done=\"run.d\"/>\n</quest>\n",
    );
    assert!(cs.contains(&"E-PATH-IDENT".to_string()), "{cs:?}");
}

// --- Review Finding 4: quest start/fail definite-assignment (§9.4) ---------

#[test]
fn quest_start_guard_maybe_unset_without_default() {
    let text = "---\nkind: quest\nstate:\n  run.ready: { type: bool }\n---\n\
                <quest id=\"q\" start=\"run.ready\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let cs = codes(text);
    assert!(cs.contains(&"E-MAYBE-UNSET".to_string()), "{cs:?}");
}

#[test]
fn quest_start_guard_clean_with_default() {
    let text = "---\nkind: quest\nstate:\n  run.ready: { type: bool, default: false }\n---\n\
                <quest id=\"q\" start=\"run.ready\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let cs = codes(text);
    assert!(!cs.contains(&"E-MAYBE-UNSET".to_string()), "{cs:?}");
}

// --- CheckFix F6/F7: `<quest id>`/`<objective id>` required (§6.3/§6.4) -----

#[test]
fn quest_missing_id_errors() {
    let cs = codes("---\nkind: quest\n---\n<quest>\n<objective id=\"o\" done=\"a\"/>\n</quest>\n");
    assert!(cs.contains(&"E-QUEST-ID-MISSING".to_string()), "{cs:?}");
}

#[test]
fn objective_missing_id_errors() {
    let cs = codes("---\nkind: quest\n---\n<quest id=\"q\">\n<objective done=\"x\"/>\n</quest>\n");
    assert!(cs.contains(&"E-OBJECTIVE-ID-MISSING".to_string()), "{cs:?}");
}

// --- CheckFix F2/F3: quest-doc admission (§6.2) -----------------------------

#[test]
fn quest_doc_with_no_quests_is_not_admitted() {
    // §6.2: `QuestDoc ::= Meta QuestDecl+` requires >= 1 `<quest>`.
    let cs = codes("---\nkind: quest\n---\n");
    assert!(cs.contains(&"E-GRAMMAR-NOT-ADMITTED".to_string()), "{cs:?}");
}

// --- CheckFix F8: author-declared reserved `quest.<id>.*` path (§5.2/§9.3) -

#[test]
fn inline_declaration_of_reserved_quest_state_errors() {
    // §5.2/§9.3: quest.<id>.state is implicitly declared and MUST NOT be
    // author-declared; the fold must flag the collision, not silently
    // overwrite the author's decl with the reserved one.
    let cs = codes(
        "---\nkind: quest\nstate:\n  quest.q.state: { type: string }\n---\n\
         <quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n</quest>\n",
    );
    assert!(cs.contains(&"E-QUEST-RESERVED-DECL".to_string()), "{cs:?}");
}

#[test]
fn inline_declaration_of_reserved_objective_done_errors() {
    let cs = codes(
        "---\nkind: quest\nstate:\n  quest.q.objectives.o.done: { type: string }\n---\n\
         <quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n</quest>\n",
    );
    assert!(cs.contains(&"E-QUEST-RESERVED-DECL".to_string()), "{cs:?}");
}

#[test]
fn duplicate_quest_id_does_not_spuriously_flag_reserved_decl() {
    // Two <quest id="q"> (already E-QUEST-ID-DUP) fold the IDENTICAL
    // reserved quest.q.state decl twice; the second fold must not ALSO
    // report E-QUEST-RESERVED-DECL (the pre-existing-state snapshot is
    // frozen before the quest loop starts, not updated as it runs).
    let cs = codes(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n</quest>\n\
         <quest id=\"q\">\n<objective id=\"o2\" done=\"b\"/>\n</quest>\n",
    );
    assert!(cs.contains(&"E-QUEST-ID-DUP".to_string()), "{cs:?}");
    assert!(!cs.contains(&"E-QUEST-RESERVED-DECL".to_string()), "{cs:?}");
}

// --- CheckFix F4: project-wide `<quest id>` uniqueness via the import graph
// (dsl 0.2.0 §6.3) -----------------------------------------------------------

fn codes_with_imports(text: &str, imports: SchemaImports) -> Vec<String> {
    let input = CheckInput::new(
        text.to_string(),
        "quest".into(),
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
fn redeclaring_an_import_reachable_quest_id_errors() {
    // doc A `uses` B; B declares `<quest id="q">` (captured by the import
    // resolver into `imported_quest_ids`). A ALSO declares its own
    // `<quest id="q">` -> E-QUEST-ID-DUP, project-wide (dsl 0.2.0 §6.3), even
    // though A never repeats the id WITHIN its own document.
    let mut imports = SchemaImports::default();
    imports
        .imported_quest_ids
        .insert("q".to_string(), std::path::PathBuf::from("b.lute"));
    let cs = codes_with_imports(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n</quest>\n",
        imports,
    );
    assert!(cs.contains(&"E-QUEST-ID-DUP".to_string()), "{cs:?}");
}

#[test]
fn no_import_reachable_collision_is_clean() {
    let mut imports = SchemaImports::default();
    imports
        .imported_quest_ids
        .insert("other".to_string(), std::path::PathBuf::from("b.lute"));
    let cs = codes_with_imports(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"a\"/>\n</quest>\n",
        imports,
    );
    assert!(!cs.contains(&"E-QUEST-ID-DUP".to_string()), "{cs:?}");
}

// --- 0.10.0 backlog #11 / T9.1: E-META-UNKNOWN-KEY did-you-mean ------------

/// `codes()`'s sibling: the (code, message) pairs, for the tests below that
/// assert on suggestion TEXT rather than on which code fired.
fn diagnostics(text: &str) -> Vec<(String, String)> {
    run(text)
        .diagnostics
        .into_iter()
        .map(|d| (d.code, d.message))
        .collect()
}

/// #11 / T9.1: `after:` in QUEST frontmatter is `E-META-UNKNOWN-KEY` spanning
/// the whole meta block at 1:1, while `follows=` is legal two lines below in the
/// same file. The checker holds both candidates: `after` is a core key on the
/// sibling kind, and `follows` a legal attribute in this one — so the generic
/// edit-distance suggestion (distance 0 against a key that is not in this
/// kind's candidate set) says nothing at all. Name the attribute form.
#[test]
fn meta_unknown_key_after_on_a_quest_suggests_the_attribute_form() {
    let src = "---\nkind: quest\nafter: 'visited(\"x.s01ep01\")'\n---\n\
               \n<quest id=\"q\" title=\"Q\" start=\"true\">\n\
               <objective id=\"o\" title=\"O\" done=\"true\"/>\n</quest>\n";
    let (_, msg) = diagnostics(src)
        .into_iter()
        .find(|(c, _)| c == "E-META-UNKNOWN-KEY")
        .expect("`after:` is not a quest frontmatter key");
    assert!(
        msg.contains("`follows=`"),
        "the attribute form must be named: {msg}"
    );
    assert!(msg.contains("<quest"), "and the element it goes on: {msg}");
}

/// The generic case keeps the ordinary edit-distance suggestion, so the
/// `after` arm is a special case on top of a rule, not instead of one.
#[test]
fn meta_unknown_key_near_a_core_key_suggests_that_key() {
    let src = "---\nkind: quest\nplugin: [x]\n---\n\
               \n<quest id=\"q\" title=\"Q\" start=\"true\">\n\
               <objective id=\"o\" title=\"O\" done=\"true\"/>\n</quest>\n";
    let (_, msg) = diagnostics(src)
        .into_iter()
        .find(|(c, _)| c == "E-META-UNKNOWN-KEY")
        .expect("`plugin` is not a core key");
    assert!(msg.contains("did you mean `plugins`"), "{}", msg);
}

/// And a scene's candidate set includes the scene-only keys, so a typo'd
/// `episode` is suggested there.
#[test]
fn meta_unknown_key_near_a_scene_only_key_suggests_that_key() {
    let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisod: 1\n---\n\
               \n## One\n\n@narrator: hi.\n";
    let (_, msg) = diagnostics(src)
        .into_iter()
        .find(|(c, _)| c == "E-META-UNKNOWN-KEY")
        .expect("`episod` is not a core key");
    assert!(msg.contains("did you mean `episode`"), "{}", msg);
}

/// A wrong suggestion is worse than none: a key nothing is close to draws the
/// bare message. The suggestion is advisory, never invented.
#[test]
fn meta_unknown_key_far_from_every_core_key_suggests_nothing() {
    let src = "---\nkind: quest\ncartography: 1\n---\n\
               \n<quest id=\"q\" title=\"Q\" start=\"true\">\n\
               <objective id=\"o\" title=\"O\" done=\"true\"/>\n</quest>\n";
    let (_, msg) = diagnostics(src)
        .into_iter()
        .find(|(c, _)| c == "E-META-UNKNOWN-KEY")
        .expect("`cartography` is not a core key");
    assert!(
        !msg.contains("did you mean"),
        "nothing is within two edits of `cartography`: {msg}"
    );
}

/// The `after` arm is QUEST-only in both directions: `after:` is a legal
/// SCENE frontmatter key and must draw no diagnostic at all there.
#[test]
fn after_stays_a_legal_scene_frontmatter_key() {
    let src = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
               after: 'visited(\"x.s01ep01\")'\n---\n\n## One\n\n@narrator: hi.\n";
    let cs = codes(src);
    assert!(!cs.contains(&"E-META-UNKNOWN-KEY".to_string()), "{cs:?}");
}

/// And a scene-only key that is NOT `after` still gets the plain rejection on
/// a quest — the arm does not leak onto its neighbours.
#[test]
fn meta_unknown_key_scene_triad_on_a_quest_names_no_attribute() {
    let src = "---\nkind: quest\ncharacter: x\n---\n\
               \n<quest id=\"q\" title=\"Q\" start=\"true\">\n\
               <objective id=\"o\" title=\"O\" done=\"true\"/>\n</quest>\n";
    let (_, msg) = diagnostics(src)
        .into_iter()
        .find(|(c, _)| c == "E-META-UNKNOWN-KEY")
        .expect("`character` is scene-only");
    assert!(!msg.contains("`after=`"), "{}", msg);
}

// --- 0.21.1 T1-1: `quest.<id>.state` is an always-assigned lifecycle enum ---

const T11_SCENE: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n";

/// Reads — including `== 'unset'` — were `E-MAYBE-UNSET` (with a message
/// about `::set`), and `== 'unset'` also `E-UNSET-LITERAL`: the checker was
/// the only tool that did not treat `unset` as a state. Now all clean.
#[test]
fn quest_state_reads_and_unset_comparison_are_clean() {
    let cs = codes(&format!(
        "{T11_SCENE}@x{{when=\"quest.qq.state == 'complete'\"}}: done\n\
         @x{{when=\"quest.qq.state == 'unset'\"}}: not yet\n\
         @x{{when=\"quest.qq.state != 'unset'\"}}: taken\n"
    ));
    assert!(cs.is_empty(), "{cs:?}");
}

/// `has(quest.X.state)` is always true (the engine writes `unset`), so the
/// guard the checker used to recommend is now `W-QUEST-STATE-HAS`.
#[test]
fn has_on_quest_state_warns() {
    let r = run(&format!(
        "{T11_SCENE}@x{{when=\"!has(quest.qq.state)\"}}: not yet\n"
    ));
    let w: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.code == "W-QUEST-STATE-HAS")
        .collect();
    assert_eq!(w.len(), 1, "{:?}", r.diagnostics);
    assert!(w[0].message.contains("== 'unset'"), "{}", w[0].message);
    assert!(
        r.diagnostics.iter().all(|d| d.code == "W-QUEST-STATE-HAS"),
        "{:?}",
        r.diagnostics
    );
}

/// `<when is="unset">` on a quest state names the MEMBER: a match over all
/// four states is exhaustive, and one missing `unset` is not.
#[test]
fn quest_state_match_covers_unset_as_a_member() {
    let full = codes(&format!(
        "{T11_SCENE}<match subject=\"quest.qq.state\">\n<when is=\"unset\">\n@x: u\n</when>\n\
         <when is=\"active\">\n@x: a\n</when>\n<when is=\"complete | failed\">\n@x: c\n</when>\n\
         </match>\n"
    ));
    assert!(full.is_empty(), "{full:?}");
    let missing = codes(&format!(
        "{T11_SCENE}<match subject=\"quest.qq.state\">\n<when is=\"active\">\n@x: a\n</when>\n\
         <when is=\"complete | failed\">\n@x: c\n</when>\n</match>\n"
    ));
    assert!(
        missing.contains(&"E-NONEXHAUSTIVE".to_string()),
        "{missing:?}"
    );
}
