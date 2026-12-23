//! End-to-end rule tests (spec §10) — each core rule gets a fixture
//! document that fires it, and a control document that does not.
//!
//! These call the public [`lute_lint::lint`] entry point through
//! [`lute_syntax::parse`] the same way the CLI will, so any refactor of
//! the intermediate metric/eval layers is caught by contract-shape tests.

use std::path::PathBuf;

use lute_core_span::{Severity, Span};
use lute_lint::{LintConfig, LintDocInput, LintScope, lint};
use lute_manifest::provider::{IdStatus, ProviderSet, ProviderSnapshot};
use lute_syntax::parse;

fn empty_span() -> Span {
    Span {
        byte_start: 0,
        byte_end: 0,
        line: 1,
        column: 1,
        utf16_range: (0, 0),
    }
}

fn input(path: &str, text: &str) -> LintDocInput {
    let (doc, _diags) = parse(text);
    LintDocInput {
        path: PathBuf::from(path),
        doc,
        text: text.to_string(),
    }
}

fn codes(diags: &[(PathBuf, lute_core_span::Diagnostic)]) -> Vec<String> {
    diags.iter().map(|(_, d)| d.code.clone()).collect()
}

fn only_code(
    diags: &[(PathBuf, lute_core_span::Diagnostic)],
    code: &str,
) -> Vec<(PathBuf, lute_core_span::Diagnostic)> {
    diags
        .iter()
        .filter(|(_, d)| d.code == code)
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------
// dialogue-length (line)
// ---------------------------------------------------------------------------

#[test]
fn dialogue_length_fires_when_over_cap() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         @alice: hello\n\
         @bob: one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two twenty-three twenty-four twenty-five twenty-six twenty-seven twenty-eight twenty-nine thirty thirty-one thirty-two thirty-three thirty-four thirty-five thirty-six thirty-seven thirty-eight thirty-nine forty forty-one\n",
    );
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let dl = only_code(&out.diagnostics, "L-DIALOGUE-LENGTH");
    assert_eq!(dl.len(), 1, "codes: {:?}", codes(&out.diagnostics));
    assert!(dl[0].1.message.contains("41 words"), "{}", dl[0].1.message);
}

// ---------------------------------------------------------------------------
// dialogue-ratio (scene)
// ---------------------------------------------------------------------------

#[test]
fn dialogue_ratio_fires_when_below_floor() {
    // 11 body nodes: 1 dialogue, 10 directive lines → ratio 1/11 ≈ 0.09.
    let mut body = String::from(
        "---\nkind: scene\n---\n## Shot 1.\n\
        @alice: hello\n",
    );
    for i in 0..10 {
        body.push_str(&format!("::bg{{location=\"a{i}\"}}\n"));
    }
    let doc = input("scene.lute", &body);
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-DIALOGUE-RATIO");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out.diagnostics));
}

#[test]
fn dialogue_ratio_silent_below_min_nodes() {
    // 5 body nodes total → inert.
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         @alice: hi\n\
         ::bg{location=\"a\"}\n\
         ::bg{location=\"b\"}\n\
         ::bg{location=\"c\"}\n\
         ::bg{location=\"d\"}\n",
    );
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-DIALOGUE-RATIO");
    assert!(rows.is_empty(), "unexpected: {:?}", codes(&out.diagnostics));
}

// ---------------------------------------------------------------------------
// section-starts-with-background (shot)
// ---------------------------------------------------------------------------

#[test]
fn shot_starts_with_background_ok_when_first_is_bg() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         ::bg{location=\"a\"}\n@alice: hi\n",
    );
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-SECTION-STARTS-WITH-BACKGROUND");
    assert!(rows.is_empty(), "unexpected: {:?}", codes(&out.diagnostics));
}

#[test]
fn shot_starts_with_background_fires_when_first_is_not_bg() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         ::music{playback=\"start\"}\n@alice: hi\n",
    );
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-SECTION-STARTS-WITH-BACKGROUND");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out.diagnostics));
}

#[test]
fn shot_starts_with_background_fires_when_no_directives() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: hi\n",
    );
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-SECTION-STARTS-WITH-BACKGROUND");
    assert_eq!(rows.len(), 1);
}

// ---------------------------------------------------------------------------
// scene-length-spread (project)
// ---------------------------------------------------------------------------

#[test]
fn scene_length_spread_fires_over_ratio() {
    // Two scenes: 4 words vs 40+ words.
    let small = input(
        "a.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four\n",
    );
    let big = input(
        "b.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         @alice: one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two twenty-three twenty-four twenty-five twenty-six twenty-seven twenty-eight twenty-nine thirty\n",
    );
    let out = lint(
        &[small, big],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-SCENE-LENGTH-SPREAD");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out.diagnostics));
}

#[test]
fn scene_length_spread_inert_on_single_scene() {
    let doc = input("a.lute", "---\nkind: scene\n---\n## Shot 1.\n@alice: hi\n");
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-SCENE-LENGTH-SPREAD");
    assert!(rows.is_empty());
}

#[test]
fn scene_length_spread_ignores_components_and_quests() {
    // A tiny component and a quest would explode the spread ratio if they
    // counted as scenes; only the two comparable SCENE documents aggregate,
    // and their ratio is under the 3.0 cap.
    let component = input(
        "c.component.lute",
        "---\ncomponent: stinger\n---\n## Shot 1.\n@alice: hi\n",
    );
    let quest = input(
        "q.lute",
        "---\nkind: quest\n---\n## Shot 1.\n@alice: hi there\n",
    );
    let scene_a = input(
        "a.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four five six seven eight nine ten\n",
    );
    let scene_b = input(
        "b.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four five six seven eight nine ten eleven twelve\n",
    );
    let out = lint(
        &[component, quest, scene_a, scene_b],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-SCENE-LENGTH-SPREAD");
    assert!(rows.is_empty(), "codes: {:?}", codes(&out.diagnostics));
}

// ---------------------------------------------------------------------------
// scenes a manifest `chapters:` chain lists
// ---------------------------------------------------------------------------

/// A scene document desugared with `chapters:` (as every surface hands the
/// engine its documents).
fn chapter_input(
    path: &str,
    text: &str,
    defaults: &lute_manifest::project::MetaDefaults,
    occasions: &std::collections::BTreeMap<String, lute_manifest::schema::OccasionDecl>,
) -> LintDocInput {
    let mut doc = input(path, text);
    lute_check::chapters::apply_chapters(&mut doc.doc, defaults, occasions);
    doc
}

fn chapters(on: &str, scenes: &[&str]) -> lute_manifest::project::MetaDefaults {
    lute_manifest::project::MetaDefaults::default().with_chapters(vec![
        lute_manifest::project::Chain {
            on: on.to_string(),
            scenes: scenes
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
            applied: true,
        },
    ])
}

/// A scene that gets `on:` only from the chain is a beat, like one that
/// wrote `on:` itself: no background finding on its bare shot, and its short
/// body stays out of the scene-length spread.
#[test]
fn chain_derived_on_makes_a_beat() {
    let defaults = chapters("stageClear", &["c1s1", "c1s2"]);
    let occasions = std::collections::BTreeMap::new();
    let stage = chapter_input(
        "c1s1.lute",
        "---\nkind: scene\nid: c1s1\n---\n## After the fight\n@alice: one two\n",
        &defaults,
        &occasions,
    );
    let own_on = input(
        "c1s2.lute",
        "---\nkind: scene\nid: c1s2\non: stageClear\n---\n## Onward\n@alice: three four\n",
    );
    let long_a = input(
        "a.lute",
        "---\nkind: scene\n---\n## Shot 1.\n::bg{location=\"a\"}\n\
         @alice: one two three four five six seven eight nine ten\n",
    );
    let long_b = input(
        "b.lute",
        "---\nkind: scene\n---\n## Shot 1.\n::bg{location=\"b\"}\n\
         @alice: one two three four five six seven eight nine ten eleven twelve\n",
    );
    let out = lint_default(vec![stage, own_on, long_a, long_b]);
    assert!(
        only_code(&out, "L-SECTION-STARTS-WITH-BACKGROUND").is_empty(),
        "codes: {:?}",
        codes(&out)
    );
    assert!(
        only_code(&out, "L-SCENE-LENGTH-SPREAD").is_empty(),
        "codes: {:?}",
        codes(&out)
    );
}

/// On a `select: sequence` occasion a chain plays its scenes one after
/// another in one raise: the second continues on the stage the first set,
/// so it gets no background finding. A linear scene no chain lists still
/// does.
#[test]
fn sequence_chain_continuation_needs_no_background() {
    let defaults = chapters("inquest", &["board.hearing", "board.rail"]);
    let occasions = std::collections::BTreeMap::from([(
        "inquest".to_string(),
        lute_manifest::schema::OccasionDecl {
            name: "inquest".to_string(),
            select: lute_manifest::schema::OccasionSelect::Sequence,
            ..Default::default()
        },
    )]);
    let hearing = chapter_input(
        "hearing.lute",
        "---\nkind: scene\nid: board.hearing\n---\n## The Hearing Room\n\
         ::bg{location=\"board_room\"}\n@chair: The inquiry is open.\n",
        &defaults,
        &occasions,
    );
    let rail = chapter_input(
        "hearing-rail.lute",
        "---\nkind: scene\nid: board.rail\n---\n## The Hearing Room\n\
         @chair: The rail was reported unsafe.\n",
        &defaults,
        &occasions,
    );
    let loose = input(
        "loose.lute",
        "---\nkind: scene\nid: rock.night\n---\n## The Gallery\n@keeper: Salt again.\n",
    );
    let out = lint_default(vec![hearing, rail, loose]);
    let bg: Vec<_> = only_code(&out, "L-SECTION-STARTS-WITH-BACKGROUND")
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(
        bg,
        vec![PathBuf::from("loose.lute")],
        "codes: {:?}",
        codes(&out)
    );
}

/// dsl 0.19.0 §8: a lore document is excluded from scene metrics (its one
/// short entry would push the spread ratio to 12.0 if it counted as a
/// scene), yet its entry lines are still translatable lines that line rules
/// see (`dialogue-length` fires on the over-long entry line).
#[test]
fn lore_doc_is_not_a_scene_but_its_entry_lines_are_linted() {
    let long_line: String = (1..=41).map(|n| format!("w{n} ")).collect();
    let lore = input(
        "notes.lute",
        &format!(
            "---\nkind: lore\n---\n<entry id=\"a\">\n@narrator: one\n</entry>\n\
             <entry id=\"b\">\n@narrator: {long_line}\n</entry>\n"
        ),
    );
    let scene_a = input(
        "a.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four five six seven eight nine ten\n",
    );
    let scene_b = input(
        "b.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four five six seven eight nine ten eleven twelve\n",
    );
    let out = lint(
        &[lore, scene_a, scene_b],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    assert!(
        only_code(&out.diagnostics, "L-SCENE-LENGTH-SPREAD").is_empty(),
        "codes: {:?}",
        codes(&out.diagnostics)
    );
    let long = only_code(&out.diagnostics, "L-DIALOGUE-LENGTH");
    assert_eq!(long.len(), 1, "codes: {:?}", codes(&out.diagnostics));
    assert_eq!(long[0].0, PathBuf::from("notes.lute"));
}

/// dsl 0.23.0 §4: a lore document's `<beat>` bundle lines are translatable
/// lines that line rules see, like entry lines — `dialogue-length` fires on
/// the over-long beat line, including one nested in a branch choice.
#[test]
fn lore_bundle_beat_lines_are_linted() {
    let long_line: String = (1..=41).map(|n| format!("w{n} ")).collect();
    let lore = input(
        "notes.lute",
        &format!(
            "---\nid: ship.records\nkind: lore\n---\n\
             <beat id=\"dock\" on=\"talk\">\n@narrator: {long_line}\n\
             <branch id=\"ask\">\n<choice id=\"c\" text=\"C\">\n@narrator: {long_line}\n</choice>\n</branch>\n\
             </beat>\n"
        ),
    );
    let long = only_code(&lint_default(vec![lore]), "L-DIALOGUE-LENGTH");
    assert_eq!(long.len(), 2, "{long:?}");
    assert!(long.iter().all(|(p, _)| p == &PathBuf::from("notes.lute")));
}

fn lint_default(inputs: Vec<LintDocInput>) -> Vec<(PathBuf, lute_core_span::Diagnostic)> {
    lint(
        &inputs,
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    )
    .diagnostics
}

/// dsl 0.22.0 §13: beats (scenes with `on:`), components, quests and lore
/// are not linear episodes, so the linear-VN norms stay quiet on them — a
/// beat staged into the moment the engine already set up, a component
/// spliced into its host's staging, a quest body of narration.
#[test]
fn linear_vn_rules_skip_beats_components_quests_and_lore() {
    let mut quest_body = String::from(
        "---\nkind: quest\n---\n<quest id=\"q\" title=\"Q\">\n<on event=\"questComplete\">\n",
    );
    for i in 0..10 {
        quest_body.push_str(&format!("::set{{ run.n{i} = 1 }}\n"));
    }
    quest_body.push_str("@narrator: done\n</on>\n</quest>\n");
    let docs = vec![
        input(
            "beat.lute",
            "---\nkind: scene\nid: talk.a\non: talk\n---\n## Talk\n::accept{quest=\"q\"}\n@alice: hi\n",
        ),
        input(
            "beat-kindless.lute",
            "---\nid: talk.b\non: talk\n---\n## Talk\n::sfx{sound=\"door\"}\n@alice: hello again\n",
        ),
        input(
            "c.component.lute",
            "---\ncomponent: stinger\n---\n## Sting\n::use{component=\"other\"}\n@alice: hi\n",
        ),
        input("q.lute", &quest_body),
        input(
            "notes.lute",
            "---\nkind: lore\n---\n<entry id=\"a\">\n@narrator: one\n</entry>\n",
        ),
    ];
    let out = lint_default(docs);
    for code in [
        "L-SECTION-STARTS-WITH-BACKGROUND",
        "L-DIALOGUE-RATIO",
        "L-SCENE-LENGTH-SPREAD",
    ] {
        assert!(
            only_code(&out, code).is_empty(),
            "{code} fired on a non-linear document: {:?}",
            out.iter()
                .map(|(p, d)| format!("{}: {} {}", p.display(), d.code, d.message))
                .collect::<Vec<_>>()
        );
    }
}

/// A beat is excluded from the length spread: two comparable linear scenes
/// plus a two-word bark stay under the cap (the bark alone would make the
/// ratio 6.0).
#[test]
fn scene_length_spread_ignores_beats() {
    let bark = input(
        "bark.lute",
        "---\nid: bark\non: talk\n---\n## Bark\n@alice: hi there\n",
    );
    let scene_a = input(
        "a.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four five six seven eight nine ten\n",
    );
    let scene_b = input(
        "b.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four five six seven eight nine ten eleven twelve\n",
    );
    let out = lint_default(vec![bark, scene_a, scene_b]);
    assert!(
        only_code(&out, "L-SCENE-LENGTH-SPREAD").is_empty(),
        "codes: {:?}",
        codes(&out)
    );
}

/// Only staging directives open a shot: `::accept`/`::use`/`::label` before
/// the `::bg` do not make a linear scene's shot "start with" something else.
#[test]
fn shot_opening_skips_control_directives() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         ::accept{quest=\"q\"}\n::use{component=\"c\"}\n::label{name=\"top\"}\n\
         ::bg{location=\"a\"}\n@alice: hi\n",
    );
    let out = lint_default(vec![doc]);
    assert!(
        only_code(&out, "L-SECTION-STARTS-WITH-BACKGROUND").is_empty(),
        "codes: {:?}",
        codes(&out)
    );
}

/// Rendered ratios are rounded for the reader: 10 vs 34 words is a spread
/// of 3.4, and 3 vs 10 is 3.333… → `3.33`.
#[test]
fn scene_length_spread_message_rounds_the_ratio() {
    let small = input(
        "a.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three\n",
    );
    let big = input(
        "b.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four five six seven eight nine ten\n",
    );
    let out = lint_default(vec![small, big]);
    let rows = only_code(&out, "L-SCENE-LENGTH-SPREAD");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out));
    assert!(
        rows[0].1.message.contains("spread 3.33 "),
        "{}",
        rows[0].1.message
    );
}

// ---------------------------------------------------------------------------
// emotion-distribution (speaker) — upstream parity
// ---------------------------------------------------------------------------

#[test]
fn emotion_distribution_fires_when_run_exceeds_cap() {
    // Alice has 11 lines all with emotion=neutral → run=11 > 3, share=100%.
    let mut body = String::from("---\nkind: scene\n---\n## Shot 1.\n");
    for _ in 0..11 {
        body.push_str("@alice{emotion=\"neutral\"}: hi\n");
    }
    let doc = input("scene.lute", &body);
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-EMOTION-DISTRIBUTION");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out.diagnostics));
    assert!(
        rows[0].1.message.contains("emotion-run"),
        "{}",
        rows[0].1.message
    );
}

#[test]
fn emotion_distribution_skips_when_min_lines_not_met() {
    // 3 lines: below minLines (10), skip entirely.
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         @alice{emotion=\"neutral\"}: a\n\
         @alice{emotion=\"neutral\"}: b\n\
         @alice{emotion=\"neutral\"}: c\n",
    );
    let out = lint(
        &[doc],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-EMOTION-DISTRIBUTION");
    assert!(rows.is_empty(), "codes: {:?}", codes(&out.diagnostics));
}

/// ashen N6: a bundle's beats and a lore file's entries are never heard back
/// to back, so emotion streaks are measured per bundle beat and entries are
/// skipped — while one long beat is still judged on its own.
#[test]
fn emotion_distribution_measures_each_bundle_beat_alone_and_skips_entries() {
    let alternating =
        "@alice{emotion=\"happy\"}: a\n@alice{emotion=\"sad\"}: b\n@alice{emotion=\"happy\"}: c\n";
    let mut bundle = String::from("---\nkind: lore\nid: talk\n---\n\n");
    for i in 0..4 {
        bundle.push_str(&format!(
            "<beat id=\"b{i}\" on=\"talk\">\n{alternating}</beat>\n\n"
        ));
    }
    for i in 0..4 {
        bundle.push_str(&format!("<entry id=\"e{i}\">\n{alternating}</entry>\n\n"));
    }
    let mut long = String::from("<beat id=\"long\" on=\"talk\">\n");
    for _ in 0..11 {
        long.push_str("@bob{emotion=\"neutral\"}: hi\n");
    }
    long.push_str("</beat>\n");
    bundle.push_str(&long);
    let out = lint(
        &[input("lore/talk.lute", &bundle)],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-EMOTION-DISTRIBUTION");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out.diagnostics));
    assert!(
        rows[0].1.message.starts_with("speaker `bob`"),
        "{}",
        rows[0].1.message
    );
}

// ---------------------------------------------------------------------------
// variant-composition (speaker/group)
// ---------------------------------------------------------------------------

#[test]
fn variant_composition_group_fires_when_thin() {
    // groupBy variant: 10 "neutral", 1 "smile" → smile group under floor=2.
    let mut body = String::from("---\nkind: scene\n---\n## Shot 1.\n");
    for _ in 0..10 {
        body.push_str("@alice{variant=\"neutral\"}: a\n");
    }
    body.push_str("@alice{variant=\"smile\"}: b\n");
    let doc = input("scene.lute", &body);
    let mut cfg = LintConfig::default();
    cfg.rules.insert(
        "variant-composition".into(),
        lute_lint::RuleOverride {
            level: None,
            options: yaml_serde::from_str("groupBy: variant\nminPerGroup: 2\n").unwrap(),
        },
    );
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-VARIANT-COMPOSITION");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out.diagnostics));
}

#[test]
fn variant_composition_inert_when_attr_absent() {
    let mut body = String::from("---\nkind: scene\n---\n## Shot 1.\n");
    for _ in 0..12 {
        body.push_str("@alice: hi\n");
    }
    let doc = input("scene.lute", &body);
    let mut cfg = LintConfig::default();
    cfg.rules.insert(
        "variant-composition".into(),
        lute_lint::RuleOverride {
            level: None,
            options: yaml_serde::from_str("groupBy: variant\nminPerGroup: 2\n").unwrap(),
        },
    );
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-VARIANT-COMPOSITION");
    assert!(rows.is_empty());
}

// ---------------------------------------------------------------------------
// asset-exists
// ---------------------------------------------------------------------------

#[test]
fn asset_exists_fires_on_absent_id() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         ::bg{location=\"a\" assetId=\"ghost\"}\n@alice: hi\n",
    );
    let mut providers = ProviderSet::from_one(ProviderSnapshot {
        manifest_version: "v1".into(),
        provider_version: "1".into(),
        entries: [("bg-catalog".to_string(), vec!["known".to_string()])].into(),
        stale: false,
    });
    // Sanity check.
    assert_eq!(providers.contains("bg-catalog", "known"), IdStatus::Fresh);
    let _ = &mut providers;

    let mut cfg = LintConfig::default();
    cfg.rules.insert(
        "asset-exists".into(),
        lute_lint::RuleOverride {
            level: None,
            options: yaml_serde::from_str("providers: { bg: bg-catalog }\n").unwrap(),
        },
    );
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &providers,
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-ASSET-EXISTS");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.severity, Severity::Error);
}

#[test]
fn asset_exists_sentinel_skips() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         ::bg{location=\"a\" assetId=\"clear\"}\n@alice: hi\n",
    );
    let providers = ProviderSet::default();
    let mut cfg = LintConfig::default();
    cfg.rules.insert(
        "asset-exists".into(),
        lute_lint::RuleOverride {
            level: None,
            options: yaml_serde::from_str("providers: { bg: bg-catalog }\n").unwrap(),
        },
    );
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &providers,
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-ASSET-EXISTS");
    assert!(rows.is_empty());
}

#[test]
fn asset_exists_stale_downgrades_to_warning() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         ::bg{location=\"a\" assetId=\"ghost\"}\n@alice: hi\n",
    );
    let providers = ProviderSet::from_one(ProviderSnapshot {
        manifest_version: "v1".into(),
        provider_version: "1".into(),
        entries: [("bg-catalog".to_string(), vec!["known".to_string()])].into(),
        stale: true,
    });
    let mut cfg = LintConfig::default();
    cfg.rules.insert(
        "asset-exists".into(),
        lute_lint::RuleOverride {
            level: None,
            options: yaml_serde::from_str("providers: { bg: bg-catalog }\n").unwrap(),
        },
    );
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &providers,
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-ASSET-EXISTS");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.severity, Severity::Warning);
    assert!(rows[0].1.message.contains("stale"), "{}", rows[0].1.message);
}

// ---------------------------------------------------------------------------
// config: level=off disables a rule
// ---------------------------------------------------------------------------

#[test]
fn level_off_disables_rule() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n\
         ::music{playback=\"start\"}\n@alice: hi\n",
    );
    let mut cfg = LintConfig::default();
    cfg.rules.insert(
        "section-starts-with-background".into(),
        lute_lint::RuleOverride {
            level: Some(lute_manifest::lint::LintLevel::Off),
            options: Default::default(),
        },
    );
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-SECTION-STARTS-WITH-BACKGROUND");
    assert!(rows.is_empty());
}

// ---------------------------------------------------------------------------
// config: unknown rule id → E-LINT-CONFIG
// ---------------------------------------------------------------------------

#[test]
fn unknown_rule_id_is_config_error() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: hi\n",
    );
    let mut cfg = LintConfig::default();
    cfg.rules.insert(
        "does-not-exist".into(),
        lute_lint::RuleOverride {
            level: Some(lute_manifest::lint::LintLevel::Warn),
            options: Default::default(),
        },
    );
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let cfg_rows: Vec<&str> = out
        .config_diagnostics
        .iter()
        .map(|(_, d)| d.code.as_str())
        .collect();
    assert!(cfg_rows.contains(&"E-LINT-CONFIG"), "{cfg_rows:?}");
}

// ---------------------------------------------------------------------------
// deterministic ordering
// ---------------------------------------------------------------------------

#[test]
fn diagnostics_are_sorted_by_path_then_byte_then_code() {
    let a = input(
        "a.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two twenty-three twenty-four twenty-five twenty-six twenty-seven twenty-eight twenty-nine thirty thirty-one thirty-two thirty-three thirty-four thirty-five thirty-six thirty-seven thirty-eight thirty-nine forty forty-one\n",
    );
    let b = input("b.lute", "---\nkind: scene\n---\n## Shot 1.\n@bob: hi\n");
    let out = lint(
        &[b, a],
        &LintConfig::default(),
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    // The `a.lute` finding must precede `b.lute` regardless of input order.
    let paths: Vec<String> = out
        .diagnostics
        .iter()
        .map(|(p, _)| p.display().to_string())
        .collect();
    assert!(paths.first().is_some_and(|p| p == "a.lute"), "{paths:?}");
}

// ---------------------------------------------------------------------------
// custom rule: parses and fires
// ---------------------------------------------------------------------------

#[test]
fn custom_rule_fires() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: hi\n",
    );
    let cfg = lute_lint::parse_config(
        r#"
custom:
  - id: too-few-shots
    target: scene
    when: "scene.sections < options.min"
    level: warn
    message: "only {scene.sections} shots (need {options.min})"
    options: { min: 3 }
"#,
        empty_span(),
    )
    .unwrap()
    .0;
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "L-TOO-FEW-SHOTS");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out.diagnostics));
    assert!(
        rows[0].1.message.contains("only 1 shots"),
        "{}",
        rows[0].1.message
    );
}

// ---------------------------------------------------------------------------
// E-LINT-EXPR: unresolvable field
// ---------------------------------------------------------------------------

#[test]
fn e_lint_expr_on_bad_field_reference() {
    let doc = input(
        "scene.lute",
        "---\nkind: scene\n---\n## Shot 1.\n@alice: hi\n",
    );
    let cfg = lute_lint::parse_config(
        r#"
custom:
  - id: bad-rule
    target: scene
    when: "scene.doesNotExist > 0"
    level: warn
    message: "never seen"
"#,
        empty_span(),
    )
    .unwrap()
    .0;
    let out = lint(
        &[doc],
        &cfg,
        &[],
        &ProviderSet::default(),
        None,
        empty_span(),
        LintScope::Full,
    );
    let rows = only_code(&out.diagnostics, "E-LINT-EXPR");
    assert_eq!(rows.len(), 1, "codes: {:?}", codes(&out.diagnostics));
}
