//! dsl 0.23.0 §4 beat bundles: a lore document's `<beat>` blocks are checked
//! like scene beats — shape (`E-BEAT-ATTR`), scene-body admission, the beat
//! `when` rules, reachability, the project beat passes, and `visited()`
//! resolution of the canonical `<document id>.<beat id>`.

use std::path::PathBuf;

use lute_check::connectivity::{quest_id_set, resolve_nodes, scene_key_set};
use lute_check::{
    CheckInput, CheckResult, Mode, ProjectDocs, SchemaImports, check, check_project_beats, fold_env,
};
use lute_core_span::Diagnostic;
use lute_manifest::provider::ProviderSet;

fn input(text: &str) -> CheckInput {
    CheckInput::new(
        text.to_string(),
        "lore".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            ProviderSet::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    )
}

fn run(text: &str) -> CheckResult {
    check(&input(text))
}

fn with_code(text: &str, code: &str) -> Vec<Diagnostic> {
    run(text)
        .diagnostics
        .into_iter()
        .filter(|d| d.code == code)
        .collect()
}

const HDR: &str =
    "---\nkind: lore\nid: interviews\nstate:\n  run.trust: { type: int, default: 0 }\n---\n";

fn doc(body: &str) -> String {
    format!("{HDR}{body}")
}

const PORTER: &str = "<beat id=\"porter\" on=\"talk\" target=\"npc.porter\" when=\"run.trust >= 0\">\n\
     @porter: You again.\n\
     <branch id=\"talk\">\n\
     <choice id=\"ask\" text=\"Ask\">\n@porter: Nothing.\n::set{run.trust += 1}\n</choice>\n\
     <choice id=\"leave\" text=\"Leave\">\n@porter: Good.\n</choice>\n\
     </branch>\n\
     <hub id=\"look\" prompt=\"Where do you look?\">\n\
     <choice id=\"lamp\" text=\"The lamp\" exit>\n::bg{location=\"station\"}\n</choice>\n\
     </hub>\n\
     </beat>\n";

#[test]
fn a_bundle_with_a_scene_body_checks_clean() {
    let r = run(&doc(PORTER));
    assert!(r.ok, "{:#?}", r.diagnostics);
}

#[test]
fn beat_shape_faults_are_beat_attr() {
    for (open, needle) in [
        ("<beat on=\"talk\">", "no `id`"),
        ("<beat id=\"a b\" on=\"talk\">", "is not a name"),
        ("<beat id=\"a\">", "names no occasion"),
        (
            "<beat id=\"a\" on=\"talk\" priority=\"high\">",
            "must be an integer",
        ),
        (
            "<beat id=\"a\" on=\"talk\" once=\"never\">",
            "`once=\"never\"`",
        ),
        (
            "<beat id=\"a\" on=\"talk\" target=\"npc..x\">",
            "must be a dotted id",
        ),
    ] {
        let ds = with_code(&doc(&format!("{open}\n@n: hi\n</beat>\n")), "E-BEAT-ATTR");
        assert!(
            ds.iter().any(|d| d.message.contains(needle)),
            "{open}: {ds:#?}"
        );
    }
    let ds = with_code(
        "---\nkind: lore\n---\n<beat id=\"a\" on=\"talk\">\n@n: hi\n</beat>\n",
        "E-BEAT-ATTR",
    );
    assert!(
        ds.iter().any(|d| d.message.contains("document `id:`")),
        "{ds:#?}"
    );
    let unknown = doc("<beat id=\"a\" on=\"talk\" series=\"s\">\n@n: hi\n</beat>\n");
    assert_eq!(with_code(&unknown, "E-UNKNOWN-ATTR").len(), 1);
}

/// A bundle beat id names one declaration of the document: a repeated
/// `<beat id>` and an `<entry id>` equal to a `<beat id>` (the beat's
/// canonical `<document id>.<id>` is the entry's alias too) are one
/// `E-BEAT-ID-DUP` each, at the later declaration.
#[test]
fn a_beat_id_shared_in_one_document_is_beat_id_dup() {
    let dup = doc(
        "<beat id=\"a\" on=\"talk\">\n@n: 1\n</beat>\n<beat id=\"a\" on=\"talk\">\n@n: 2\n</beat>\n",
    );
    let ds = with_code(&dup, "E-BEAT-ID-DUP");
    assert_eq!(ds.len(), 1, "{ds:#?}");
    assert!(
        ds[0]
            .message
            .contains("`<beat id=\"a\">` is already declared"),
        "{}",
        ds[0].message
    );
    assert!(with_code(&dup, "E-BEAT-ATTR").is_empty());

    let beat = "<beat id=\"meal\" on=\"talk\" target=\"npc.tavi\">\n@n: hot\n</beat>\n";
    let entry =
        "<entry id=\"meal\" on=\"talk\" target=\"npc.tavi\" once=\"run\">\n@n: bark\n</entry>\n";
    let ds = with_code(&doc(&format!("{beat}{entry}")), "E-BEAT-ID-DUP");
    assert_eq!(ds.len(), 1, "{ds:#?}");
    let m = &ds[0].message;
    assert!(
        m.starts_with("`<entry>` id `meal` is already declared by `<beat id=\"meal\">`")
            && m.contains("`interviews.meal`")
            && m.contains("expect: { winner: interviews.meal }"),
        "{m}"
    );
    // Reported at the later declaration, whichever kind it is.
    let ds = with_code(&doc(&format!("{entry}{beat}")), "E-BEAT-ID-DUP");
    assert_eq!(ds.len(), 1, "{ds:#?}");
    assert!(
        ds[0].message.starts_with("`<beat>` id `meal`"),
        "{}",
        ds[0].message
    );
    // Distinct ids are fine.
    let ok = doc(&format!("{beat}{}", entry.replace("\"meal\"", "\"snack\"")));
    assert!(with_code(&ok, "E-BEAT-ID-DUP").is_empty());
}

#[test]
fn beat_body_is_a_scene_body_and_beats_live_only_in_lore() {
    // A body construct only a quest admits is rejected; scene constructs pass.
    let on =
        doc("<beat id=\"a\" on=\"talk\">\n<on event=\"questStarted\">\n@n: x\n</on>\n</beat>\n");
    assert_eq!(with_code(&on, "E-GRAMMAR-NOT-ADMITTED").len(), 1);
    let scene = "---\nkind: scene\nid: s\n---\n<beat id=\"a\" on=\"talk\">\n@n: x\n</beat>\n## Shot 1.\n@n: y\n";
    assert!(
        with_code(scene, "E-GRAMMAR-NOT-ADMITTED")
            .iter()
            .any(|d| d.message.contains("<beat id=\"a\">"))
    );
}

#[test]
fn beat_when_follows_the_scene_beat_rules() {
    let dead = doc(
        "<beat id=\"a\" on=\"talk\" when=\"run.trust > 5 && run.trust < 3\">\n@n: hi\n</beat>\n",
    );
    let ds = with_code(&dead, "E-BEAT-UNREACHABLE");
    assert_eq!(ds.len(), 1, "{:#?}", run(&dead).diagnostics);
    assert!(ds[0].message.contains("interviews.a"), "{}", ds[0].message);
    // A numeric disjunction whose gap holds the conjunction's only value.
    let gap = doc(
        "<beat id=\"a\" on=\"talk\" when=\"run.trust == 3 && (run.trust > 3 || run.trust < 3)\">\n@n: hi\n</beat>\n",
    );
    assert_eq!(
        with_code(&gap, "E-BEAT-UNREACHABLE").len(),
        1,
        "{:#?}",
        run(&gap).diagnostics
    );
    let scene_read = doc("<beat id=\"a\" on=\"talk\" when=\"scene.x\">\n@n: hi\n</beat>\n");
    assert!(!with_code(&scene_read, "E-BEAT-ATTR").is_empty());
    let undeclared = doc("<beat id=\"a\" on=\"talk\" when=\"run.ghost\">\n@n: hi\n</beat>\n");
    assert!(!with_code(&undeclared, "E-UNDECLARED").is_empty());
}

fn project(files: &[(&str, &str)]) -> ProjectDocs<'static> {
    ProjectDocs::parse(
        files
            .iter()
            .map(|(p, t)| (PathBuf::from(p), lute_syntax::parse(t).0))
            .collect(),
        lute_manifest::core::core_snapshot(),
    )
}

#[test]
fn an_always_eligible_repeatable_beat_shadows_a_later_one() {
    let text = doc(
        "<beat id=\"first\" on=\"talk\" once=\"false\">\n@n: a\n</beat>\n\
         <beat id=\"second\" on=\"talk\">\n@n: b\n</beat>\n",
    );
    let owned = project(&[("interviews.lute", &text)]);
    let views = owned.views();
    let folded = fold_env(&owned.documents()[0].1, &input(&text)).0;
    let out = check_project_beats(
        &views,
        &[&folded],
        &lute_check::cast::fact_producers(&views, &Default::default()),
        None,
        &Default::default(),
    );
    let shadowed: Vec<_> = out
        .iter()
        .filter(|(_, d)| d.code == "W-BEAT-SHADOWED")
        .collect();
    assert_eq!(shadowed.len(), 1, "{out:#?}");
    assert!(
        shadowed[0].1.message.contains("beat `interviews.second`"),
        "{}",
        shadowed[0].1.message
    );
}

/// dsl 0.24.0 §2: a bundle beat is a graph node, so `visited()` resolves it
/// in an `after:` exactly as in a condition slot.
#[test]
fn visited_resolves_a_bundle_beat_in_a_condition_and_in_after() {
    let lore = doc(PORTER);
    let when = "---\nkind: scene\nid: next\non: talk\nwhen: \"visited('interviews.porter')\"\n---\n## Shot 1.\n@n: hi\n";
    let after = "---\nkind: scene\nid: later\nafter: \"visited('interviews.porter')\"\n---\n## Shot 1.\n@n: hi\n";
    let typo = "---\nkind: scene\nid: typo\non: talk\nwhen: \"visited('interviews.portr')\"\n---\n## Shot 1.\n@n: hi\n";
    let docs = project(&[
        ("i.lute", &lore),
        ("n.lute", when),
        ("l.lute", after),
        ("t.lute", typo),
    ]);
    let views = docs.views();
    let out = resolve_nodes(&views, &scene_key_set(&views), &quest_id_set(&views));
    let at = |file: &str| -> Vec<&Diagnostic> {
        out.iter()
            .filter(|(p, _)| p == &PathBuf::from(file))
            .map(|(_, d)| d)
            .collect()
    };
    assert!(at("n.lute").is_empty(), "{out:#?}");
    assert!(at("l.lute").is_empty(), "{out:#?}");
    assert!(
        at("t.lute")
            .iter()
            .any(|d| d.message.contains("did you mean `interviews.porter`")),
        "{out:#?}"
    );
}
