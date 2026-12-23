//! dsl 0.19.0 lore entries through the assembled `check()` / `fix_document` /
//! project passes: the `kind: lore` document, `<entry>` attribute shape
//! (`E-ENTRY-ATTR`), identity (`E-ENTRY-ID-DUP`, `E-ENTRY-SERIES-ORDER`),
//! grammar admission, the entry-body walk, the reserved `entry.<id>.read`
//! path, and the whole-project `check` passes (`W-ENTRY-REF-UNKNOWN`).

use std::path::PathBuf;

use lute_check::{
    CheckInput, CheckResult, Mode, ProjectDocs, SchemaImports, check, check_project_entry_ids,
    check_project_entry_refs, colliding_entry_occurrences, fix_document,
};
use lute_core_span::{Diagnostic, Severity};
use lute_manifest::provider::ProviderSet;

fn run(text: &str) -> CheckResult {
    check(&CheckInput::new(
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
    ))
}

fn diags(text: &str) -> Vec<Diagnostic> {
    run(text).diagnostics
}

fn codes(text: &str) -> Vec<String> {
    diags(text).into_iter().map(|d| d.code).collect()
}

fn with_code<'a>(ds: &'a [Diagnostic], code: &str) -> Vec<&'a Diagnostic> {
    ds.iter().filter(|d| d.code == code).collect()
}

/// The source text a diagnostic is anchored at.
fn anchored<'s>(src: &'s str, d: &Diagnostic) -> &'s str {
    &src[d.span.byte_start..d.span.byte_end]
}

const LORE_HDR: &str = "---\nkind: lore\ntitle: Ship's records\nentities:\n  \
    person: { members: [vesna] }\n  project: { members: [project_lumen] }\nrelations:\n  \
    knows: { args: [person, project], tier: run }\nstate:\n  \
    run.labBurned: { type: bool, default: false }\n---\n";

fn lore(body: &str) -> String {
    format!("{LORE_HDR}{body}")
}

/// One entry wrapping `body`.
fn entry(body: &str) -> String {
    lore(&format!("<entry id=\"e\">\n{body}\n</entry>\n"))
}

const SCENE_HDR: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n";

// --- the lore document -------------------------------------------------------

#[test]
fn valid_lore_document_checks_clean() {
    let src = lore(
        "<entry id=\"scientistLog1\" target=\"item.torn_note_1\" category=\"note\" \
         series=\"scientistLog\" order=\"1\" title=\"Research log, day 3\">\n\
         @scientist: Day three. Subject E does not respond to light.\n\
         ::assert{knows(vesna, project_lumen)}\n\
         </entry>\n\n\
         <entry id=\"scientistLog2\" series=\"scientistLog\" order=\"2\" \
         when=\"entry.scientistLog1.read\">\n\
         @scientist: Day four.\n\
         ::set{run.labBurned = true when=\"!entry.scientistLog2.read\"}\n\
         </entry>\n\n\
         <entry id=\"rustyKey\" target=\"item.rusty_key\" category=\"item\">\n\
         <match subject=\"run.labBurned\">\n\
         <when is=\"true\">\n@narrator: A scorched key.\n</when>\n\
         <otherwise>\n@narrator: A rusty key, stamped \"Research wing B2\".\n</otherwise>\n\
         </match>\n\
         <match subject=\"entry.rustyKey.read\">\n\
         <when is=\"true\">\n@narrator: You have seen this before.\n</when>\n\
         <when is=\"false\">\n@narrator: A key.\n</when>\n\
         </match>\n\
         </entry>\n",
    );
    let r = run(&src);
    assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
    assert!(r.resolved.is_some());
}

#[test]
fn unknown_kind_message_lists_lore() {
    let ds = diags("---\nkind: codex\n---\n");
    let d = with_code(&ds, "E-UNKNOWN-KIND");
    assert_eq!(d.len(), 1, "{ds:?}");
    assert!(d[0].message.contains("`lore`"), "{}", d[0].message);
}

#[test]
fn lore_takes_quest_frontmatter_keys() {
    // Scene-only keys are unknown on a lore doc, exactly as on a quest doc;
    // `extra:` (a root-kind key) is legal.
    let cs = codes(
        "---\nkind: lore\ncharacter: x\nextra:\n  arc: main\n---\n<entry id=\"e\">\n@n: hi\n</entry>\n",
    );
    assert_eq!(
        cs.iter().filter(|c| *c == "E-META-UNKNOWN-KEY").count(),
        1,
        "{cs:?}"
    );
}

// --- E-ENTRY-ATTR / E-UNKNOWN-ATTR -------------------------------------------

/// The `E-ENTRY-ATTR` diagnostics of a one-entry doc with `open` as its tag.
fn entry_attr_diags(open: &str) -> (String, Vec<Diagnostic>) {
    let src = lore(&format!("{open}\n@n: hi\n</entry>\n"));
    let ds = diags(&src)
        .into_iter()
        .filter(|d| d.code == "E-ENTRY-ATTR")
        .collect();
    (src, ds)
}

#[test]
fn missing_id_is_entry_attr() {
    let (src, ds) = entry_attr_diags("<entry category=\"note\">");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert!(ds[0].message.contains("no `id`"), "{}", ds[0].message);
    assert_eq!(ds[0].severity, Severity::Error);
    assert!(anchored(&src, &ds[0]).starts_with("<entry"));
}

#[test]
fn non_ident_id_is_entry_attr() {
    let (src, ds) = entry_attr_diags("<entry id=\"nine lives\">");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(anchored(&src, &ds[0]), "nine lives");
    // A leading digit or a `-` is a name.
    let (_, ds) = entry_attr_diags("<entry id=\"9-lives\">");
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn non_string_id_is_entry_attr_once() {
    let (src, ds) = entry_attr_diags("<entry id>");
    assert_eq!(
        ds.len(),
        1,
        "a bare `id` is one fault, not also `missing`: {ds:?}"
    );
    assert!(anchored(&src, &ds[0]).starts_with("id"));
}

/// An entry's `target` on an untargeted occasion is a dotted id of names
/// (`item.rusty-key`); only its shape is checked.
#[test]
fn malformed_target_is_entry_attr() {
    for bad in ["item..key", "-item.key", "item.", "item.rusty key"] {
        let (src, ds) = entry_attr_diags(&format!("<entry id=\"e\" target=\"{bad}\">"));
        assert_eq!(ds.len(), 1, "{bad}: {ds:?}");
        assert_eq!(anchored(&src, &ds[0]), bad);
    }
    for good in [
        "npc",
        "item.rusty_key",
        "item.rusty-key",
        "place.lab-b2",
        "item.9",
        "9item.key",
    ] {
        let (_, ds) = entry_attr_diags(&format!("<entry id=\"e\" target=\"{good}\">"));
        assert!(ds.is_empty(), "{good}: {ds:?}");
    }
}

#[test]
fn non_ident_category_and_series_are_entry_attr() {
    let (src, ds) = entry_attr_diags("<entry id=\"e\" category=\"field note\">");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(anchored(&src, &ds[0]), "field note");
    let (src, ds) = entry_attr_diags("<entry id=\"e\" series=\"log.1\">");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(anchored(&src, &ds[0]), "log.1");
    // A category and a series are names: `-` is legal.
    let (_, ds) = entry_attr_diags("<entry id=\"e\" category=\"field-note\">");
    assert!(ds.is_empty(), "{ds:?}");
    let (_, ds) = entry_attr_diags("<entry id=\"e\" series=\"field-log\">");
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn order_must_be_a_non_negative_integer() {
    for bad in ["-1", "1.5", "first", "", "99999999999"] {
        let (src, ds) = entry_attr_diags(&format!("<entry id=\"e\" series=\"s\" order=\"{bad}\">"));
        assert_eq!(ds.len(), 1, "{bad:?}: {ds:?}");
        assert_eq!(anchored(&src, &ds[0]), bad);
    }
    let (_, ds) = entry_attr_diags("<entry id=\"e\" series=\"s\" order=\"0\">");
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn order_without_series_is_entry_attr() {
    let (src, ds) = entry_attr_diags("<entry id=\"e\" order=\"1\">");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert!(
        ds[0].message.contains("requires `series`"),
        "{}",
        ds[0].message
    );
    assert_eq!(anchored(&src, &ds[0]), "1");
}

#[test]
fn unknown_entry_attr_is_unknown_attr() {
    let src = lore("<entry id=\"e\" anchor=\"item.key\">\n@n: hi\n</entry>\n");
    let ds = diags(&src);
    let u = with_code(&ds, "E-UNKNOWN-ATTR");
    assert_eq!(u.len(), 1, "{ds:?}");
    let m = &u[0].message;
    assert!(
        m.starts_with("`<entry>` has no attribute `anchor`; its attributes are "),
        "{m}"
    );
    assert!(m.contains("`id`") && m.contains("`when`"), "{m}");
    assert!(with_code(&ds, "E-ENTRY-ATTR").is_empty(), "{ds:?}");
}

#[test]
fn hyphenated_entry_id_is_a_name() {
    // `entry.<id>.read` reaches it as `entry["torn-note"].read`.
    let ds = diags(&lore("<entry id=\"torn-note\">\n@n: hi\n</entry>\n"));
    assert!(with_code(&ds, "E-PATH-IDENT").is_empty(), "{ds:?}");
    assert!(with_code(&ds, "E-ENTRY-ATTR").is_empty(), "{ds:?}");
}

// --- identity ----------------------------------------------------------------

#[test]
fn duplicate_entry_id_in_a_document() {
    let src = lore("<entry id=\"note\">\n@n: a\n</entry>\n<entry id=\"note\">\n@n: b\n</entry>\n");
    let ds = diags(&src);
    let dup = with_code(&ds, "E-ENTRY-ID-DUP");
    assert_eq!(dup.len(), 1, "{ds:?}");
    assert_eq!(anchored(&src, dup[0]), "note");
    assert!(
        dup[0].span.byte_start > src.find("<entry id=\"note\">\n@n: b").unwrap(),
        "the second occurrence is flagged"
    );
}

#[test]
fn duplicate_series_order_in_a_document() {
    let src = lore(
        "<entry id=\"a\" series=\"log\" order=\"1\">\n@n: a\n</entry>\n\
         <entry id=\"b\" series=\"log\" order=\"01\">\n@n: b\n</entry>\n\
         <entry id=\"c\" series=\"other\" order=\"1\">\n@n: c\n</entry>\n",
    );
    let ds = diags(&src);
    let dup = with_code(&ds, "E-ENTRY-SERIES-ORDER");
    assert_eq!(
        dup.len(),
        1,
        "`01` is position 1; another series is free: {ds:?}"
    );
    assert_eq!(anchored(&src, dup[0]), "01");
    assert!(
        dup[0].message.contains("`<entry id=\"a\">`"),
        "{}",
        dup[0].message
    );
}

// --- admission ---------------------------------------------------------------

fn not_admitted(text: &str) -> Vec<Diagnostic> {
    diags(text)
        .into_iter()
        .filter(|d| d.code == "E-GRAMMAR-NOT-ADMITTED")
        .collect()
}

#[test]
fn entry_body_rejects_played_constructs() {
    for body in [
        "<branch id=\"b\">\n<choice id=\"c\" text=\"Go\">\n@n: x\n</choice>\n</branch>",
        "<hub id=\"h\">\n<choice id=\"c\" text=\"Go\" exit>\n@n: x\n</choice>\n</hub>",
        "::bg{asset=\"room\"}",
        "::use{component=\"greet\"}",
        "<on event=\"questComplete\">\n@n: x\n</on>",
        "<objective id=\"o\" done=\"true\"/>",
        "<timeline duration=\"2s\">\n<clip at=\"0s\">\n::sfx{sound=\"a\"}\n</clip>\n</timeline>",
    ] {
        let ds = not_admitted(&entry(body));
        assert_eq!(ds.len(), 1, "{body}: {ds:#?}");
        // Both the generic reason and the directive-specific one (HW27-06)
        // say why: an entry is looked up, not played.
        assert!(
            ds[0].message.contains("looked up, not played"),
            "{}",
            ds[0].message
        );
    }
}

// --- per-entry identity scope and producer sites -------------------------------

#[test]
fn each_entry_is_its_own_line_code_scope() {
    // The same (speaker, code) in two entries is fine; twice in one is not.
    let two = lore(
        "<entry id=\"a\">\n@n{code=\"0010\"}: a\n</entry>\n\
         <entry id=\"b\">\n@n{code=\"0010\"}: b\n</entry>\n",
    );
    assert!(codes(&two).is_empty(), "{:?}", codes(&two));
    let one = entry("@n{code=\"0010\"}: a\n@n{code=\"0010\"}: b");
    assert!(codes(&one).contains(&"E-DUP-LINE-CODE".to_string()));
}

#[test]
fn tag_restarts_the_counter_per_entry() {
    let src = lore("<entry id=\"a\">\n@n: a\n@n: b\n</entry>\n<entry id=\"b\">\n@n: c\n</entry>\n");
    let out = lute_check::tag_document(&src, &std::collections::BTreeSet::new());
    assert_eq!(out.added, 3);
    assert!(
        out.text
            .contains("@n{code=\"0010\"}: a\n@n{code=\"0020\"}: b"),
        "{}",
        out.text
    );
    assert!(out.text.contains("@n{code=\"0010\"}: c"), "{}", out.text);
}

#[test]
fn entry_asserts_are_live_producer_sites() {
    // Lore documents are not graph nodes; an entry's `::assert` is never
    // proven unreachable, so it always seeds `producible()`.
    let src = entry("::assert{knows(vesna, project_lumen)}");
    let docs = parse_docs(&[("notes.lute", &src)]);
    let live = lute_check::connectivity::live_assert_relations(
        &docs.views(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
    );
    assert!(live.contains("knows"), "{live:?}");
}

#[test]
fn nested_match_keeps_entry_admission() {
    let ds = not_admitted(&entry(
        "<match subject=\"run.labBurned\">\n<when is=\"true\">\n::bg{asset=\"room\"}\n</when>\n\
         <otherwise>\n@n: x\n</otherwise>\n</match>",
    ));
    assert_eq!(ds.len(), 1, "{ds:#?}");
}

#[test]
fn entry_body_admits_lines_match_and_effects() {
    let ds = not_admitted(&entry(
        "@n: hi\n::set{run.labBurned = true}\n::assert{knows(vesna, project_lumen)}\n\
         ::retract{knows(vesna, project_lumen)}\n\
         <match subject=\"run.labBurned\">\n<when is=\"true\">\n@n: a\n</when>\n\
         <otherwise>\n::set{run.labBurned = false}\n</otherwise>\n</match>",
    ));
    assert!(ds.is_empty(), "{ds:#?}");
}

#[test]
fn lore_top_level_rejects_shot_and_quest() {
    let shot = not_admitted(&lore(
        "<entry id=\"e\">\n@n: hi\n</entry>\n## Shot 1.\n@n: x\n",
    ));
    assert_eq!(shot.len(), 1, "{shot:#?}");

    let quest = not_admitted(&lore(
        "<entry id=\"e\">\n@n: hi\n</entry>\n<quest id=\"q\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n",
    ));
    assert_eq!(quest.len(), 1, "{quest:#?}");
    assert!(
        quest[0].message.contains("<quest id=\"q\">"),
        "{}",
        quest[0].message
    );
}

#[test]
fn empty_lore_document_is_not_admitted() {
    let ds = not_admitted("---\nkind: lore\n---\n");
    assert_eq!(ds.len(), 1, "{ds:#?}");
    assert!(
        ds[0].message.contains("declares no `<entry>`"),
        "{}",
        ds[0].message
    );
}

#[test]
fn entry_in_scene_or_quest_document_is_not_admitted() {
    // Top level (before the first shot), where the parser takes a declaration
    // — the placement a misplaced `<quest>` in a scene document has too.
    let scene = not_admitted(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\
         <entry id=\"e\">\n@n: hi\n</entry>\n## Shot 1.\n@x: hi\n",
    );
    assert_eq!(scene.len(), 1, "{scene:#?}");
    assert!(
        scene[0].message.contains("scene document"),
        "{}",
        scene[0].message
    );

    let quest = not_admitted(
        "---\nkind: quest\n---\n<quest id=\"q\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n\
         <entry id=\"e\">\n@n: hi\n</entry>\n",
    );
    assert_eq!(quest.len(), 1, "{quest:#?}");
    assert!(
        quest[0].message.contains("quest document"),
        "{}",
        quest[0].message
    );
}

// --- the entry-body walk -------------------------------------------------------

#[test]
fn assert_errors_inside_an_entry_are_reported() {
    let cs = codes(&entry("::assert{knows(vesna)}"));
    assert!(cs.contains(&"E-RELATION-ARITY".to_string()), "{cs:?}");
    let cs = codes(&entry("::assert{knows(project_lumen, vesna)}"));
    assert!(cs.contains(&"E-FACT-DOMAIN".to_string()), "{cs:?}");
}

#[test]
fn entry_when_is_a_checked_condition_slot() {
    // An undeclared read in `when` is reported like one in `<quest start>`.
    let cs = codes(&lore(
        "<entry id=\"e\" when=\"run.ghost\">\n@n: hi\n</entry>\n",
    ));
    assert!(cs.contains(&"E-UNDECLARED".to_string()), "{cs:?}");
    // A maybe-unset read (no default) in `when` is E-MAYBE-UNSET.
    let cs = codes(
        "---\nkind: lore\nstate:\n  run.seen: { type: bool }\n---\n\
         <entry id=\"e\" when=\"run.seen\">\n@n: hi\n</entry>\n",
    );
    assert!(cs.contains(&"E-MAYBE-UNSET".to_string()), "{cs:?}");
}

// --- entry.<id>.read ---------------------------------------------------------

#[test]
fn entry_read_matches_exhaustively_in_a_scene() {
    // A foreign entry's flag: declared by shape, a finite bool domain, never
    // maybe-unset — `true`/`false` cover it without `<otherwise>`.
    let cs = codes(&format!(
        "{SCENE_HDR}<match subject=\"entry.scientistLog1.read\">\n\
         <when is=\"true\">\n@x: I know.\n</when>\n\
         <when is=\"false\">\n@x: I wonder.\n</when>\n</match>\n\
         @x{{when=\"entry.rustyKey.read && !entry.scientistLog1.read\"}}: Hm.\n"
    ));
    assert!(cs.is_empty(), "{cs:?}");
}

#[test]
fn entry_read_domain_is_bool() {
    let cs = codes(&format!(
        "{SCENE_HDR}<match subject=\"entry.note.read\">\n\
         <when is=\"yes\">\n@x: a\n</when>\n<otherwise>\n@x: b\n</otherwise>\n</match>\n"
    ));
    assert!(cs.contains(&"E-WHEN-LITERAL-DOMAIN".to_string()), "{cs:?}");
}

#[test]
fn other_entry_paths_are_undeclared() {
    let cs = codes(&format!("{SCENE_HDR}@x{{when=\"entry.note.seen\"}}: Hm.\n"));
    assert!(cs.contains(&"E-UNDECLARED".to_string()), "{cs:?}");
}

#[test]
fn writing_an_entry_path_is_rejected() {
    for target in ["entry.note.read", "entry.note.count"] {
        let ds = diags(&format!("{SCENE_HDR}::set{{{target} = true}}\n"));
        let w = with_code(&ds, "E-QUEST-RESERVED-WRITE");
        assert_eq!(w.len(), 1, "{target}: {ds:?}");
        assert!(w[0].message.contains(target), "{}", w[0].message);
        assert!(with_code(&ds, "E-UNDECLARED").is_empty(), "{ds:?}");
    }
    // Inside an entry too: content never writes its own read flag.
    let cs = codes(&entry("::set{entry.e.read = true}"));
    assert!(cs.contains(&"E-QUEST-RESERVED-WRITE".to_string()), "{cs:?}");
}

#[test]
fn entry_read_cannot_be_author_declared() {
    let cs = codes(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  \
         entry.note.read: { type: bool, default: false }\n---\n## Shot 1.\n@x: hi\n",
    );
    assert!(cs.contains(&"E-STATE-NAMESPACE".to_string()), "{cs:?}");
}

// --- W-WHEN-TEST-LITERAL / lute fix reach entry arms --------------------------

#[test]
fn when_test_literal_and_fix_reach_entry_arms() {
    let src = entry(
        "<match subject=\"run.labBurned\">\n<when test=\"$ == true\">\n@n: a\n</when>\n\
         <otherwise>\n@n: b\n</otherwise>\n</match>",
    );
    let ds = diags(&src);
    let w = with_code(&ds, "W-WHEN-TEST-LITERAL");
    assert_eq!(w.len(), 1, "{ds:?}");
    assert_eq!(anchored(&src, w[0]), "test=\"$ == true\"");

    let fixed = fix_document(&src, None);
    assert_eq!(fixed.changed, 1);
    assert!(fixed.text.contains("<when is=\"true\">"), "{}", fixed.text);
    assert!(codes(&fixed.text).is_empty(), "{:?}", codes(&fixed.text));
}

// --- whole-project check -------------------------------------------------------------

fn parse_docs(files: &[(&str, &str)]) -> ProjectDocs<'static> {
    let docs = files
        .iter()
        .map(|(p, t)| (PathBuf::from(p), lute_syntax::parse(t).0))
        .collect();
    ProjectDocs::parse(docs, lute_manifest::core::core_snapshot())
}

#[test]
fn project_entry_id_dup_across_files() {
    let a = lore("<entry id=\"note\">\n@n: a\n</entry>\n");
    let b = lore("<entry id=\"other\">\n@n: x\n</entry>\n<entry id=\"note\">\n@n: b\n</entry>\n");
    let docs = parse_docs(&[("a.lute", &a), ("b.lute", &b)]);
    let out = check_project_entry_ids(&docs.views());
    assert_eq!(out.len(), 1, "{out:?}");
    let (path, d) = &out[0];
    assert_eq!(path, &PathBuf::from("b.lute"));
    assert_eq!(d.code, "E-ENTRY-ID-DUP");
    assert_eq!(anchored(&b, d), "note");
    assert!(d.message.contains("a.lute"), "{}", d.message);

    // Both occurrences are covered, so whole-project check suppresses the per-file
    // copies of the same collision.
    let covered = colliding_entry_occurrences(&docs.views());
    assert_eq!(covered.len(), 2, "{covered:?}");
}

#[test]
fn project_series_order_dup_across_files() {
    let a = lore("<entry id=\"log1\" series=\"log\" order=\"1\">\n@n: a\n</entry>\n");
    let b = lore(
        "<entry id=\"log2\" series=\"log\" order=\"2\">\n@n: b\n</entry>\n\
         <entry id=\"log1b\" series=\"log\" order=\"1\">\n@n: c\n</entry>\n",
    );
    let docs = parse_docs(&[("a.lute", &a), ("b.lute", &b)]);
    let out = check_project_entry_ids(&docs.views());
    assert_eq!(out.len(), 1, "{out:?}");
    let (path, d) = &out[0];
    assert_eq!(path, &PathBuf::from("b.lute"));
    assert_eq!(d.code, "E-ENTRY-SERIES-ORDER");
    assert!(d.message.contains("`<entry id=\"log1\">`"), "{}", d.message);
    assert_eq!(anchored(&b, d), "1");
}

#[test]
fn project_entry_ref_unknown() {
    let notes = lore("<entry id=\"scientistLog1\">\n@n: a\n</entry>\n");
    let scene = format!(
        "{SCENE_HDR}<match subject=\"entry.scientistLog1.read\">\n\
         <when is=\"true\">\n@x: a\n</when>\n<when is=\"false\">\n@x: b\n</when>\n</match>\n\
         @x{{when=\"entry.scientistLog9.read\"}}: typo\n"
    );
    let docs = parse_docs(&[("notes.lute", &notes), ("scene.lute", &scene)]);
    let out = check_project_entry_refs(&docs.views());
    assert_eq!(out.len(), 1, "{out:?}");
    let (path, d) = &out[0];
    assert_eq!(path, &PathBuf::from("scene.lute"));
    assert_eq!(d.code, "W-ENTRY-REF-UNKNOWN");
    assert_eq!(d.severity, Severity::Warning);
    assert!(
        d.message.contains("entry.scientistLog9.read"),
        "{}",
        d.message
    );

    // Every read resolves once the entry is declared.
    let fixed = scene.replace("scientistLog9", "scientistLog1");
    let docs = parse_docs(&[("notes.lute", &notes), ("scene.lute", &fixed)]);
    assert!(check_project_entry_refs(&docs.views()).is_empty());
}

// --- §2.1 the document is the bundle ------------------------------------------

/// A lore document declaring `id:` and `series:` in its frontmatter.
fn bundle(frontmatter: &str, body: &str) -> String {
    format!("---\nkind: lore\n{frontmatter}---\n{body}")
}

#[test]
fn series_document_checks_clean_and_orders_by_position() {
    let src = bundle(
        "id: haven.captainsLog\ntitle: Captain's log\nseries: captainsLog\n",
        "<entry id=\"captainsLog1\" target=\"item.captains_log\" category=\"note\" title=\"Day 1\">\n\
         @captain: We cleared the dock at the third bell.\n</entry>\n\
         <entry id=\"captainsLog2\" target=\"item.captains_log\" category=\"note\" title=\"Day 2\" \
         when=\"entry.captainsLog1.read\">\n@captain: The manifest is wrong.\n</entry>\n",
    );
    let ds = diags(&src);
    assert!(ds.is_empty(), "{ds:#?}");
    let docs = parse_docs(&[("bundle.lute", &src)]);
    let views = docs.views();
    let series = lute_check::document_series(views[0].meta);
    let resolved: Vec<_> =
        lute_check::resolve_entry_series(series.as_deref(), &views[0].doc.entries)
            .iter()
            .map(|e| (e.series, e.order))
            .collect();
    assert_eq!(
        resolved,
        vec![
            (Some("captainsLog"), Some(1)),
            (Some("captainsLog"), Some(2))
        ]
    );
}

#[test]
fn entry_series_or_order_inside_a_series_document_is_entry_attr() {
    let src = bundle(
        "series: log\n",
        "<entry id=\"a\" order=\"1\">\n@n: a\n</entry>\n\
         <entry id=\"b\" series=\"log\">\n@n: b\n</entry>\n\
         <entry id=\"c\">\n@n: c\n</entry>\n",
    );
    let ds = diags(&src);
    let attr = with_code(&ds, "E-ENTRY-ATTR");
    assert_eq!(attr.len(), 2, "{ds:?}");
    assert_eq!(anchored(&src, attr[0]), "1");
    assert_eq!(anchored(&src, attr[1]), "log");
    assert_eq!(
        attr[0].message,
        "`<entry>` `order=\"1\"`: this document declares `series: log`; entries are ordered \
         by position in the file, so an entry carries no `series`/`order` of its own (dsl \
         0.19.0 §2.1)"
    );
    // Mixing is its own fault, never a position collision: `a`'s authored
    // `order="1"` does not duplicate its resolved position 1.
    assert!(with_code(&ds, "E-ENTRY-SERIES-ORDER").is_empty(), "{ds:?}");
}

#[test]
fn malformed_document_series_is_meta_value_and_orders_nothing() {
    let src = bundle(
        "series: 2nd log\n",
        "<entry id=\"a\" series=\"log\" order=\"1\">\n@n: a\n</entry>\n",
    );
    let ds = diags(&src);
    let bad = with_code(&ds, "E-META-VALUE");
    assert_eq!(bad.len(), 1, "{ds:?}");
    assert!(bad[0].message.contains("`2nd log`"), "{}", bad[0].message);
    // A rejected `series:` is not a document series: the entry's own
    // attributes stand and are not `E-ENTRY-ATTR`.
    assert!(with_code(&ds, "E-ENTRY-ATTR").is_empty(), "{ds:?}");
}

#[test]
fn lore_and_quest_document_id_shape() {
    let ok = codes(&bundle(
        "id: haven.captainsLog\n",
        "<entry id=\"e\">\n@n: hi\n</entry>\n",
    ));
    assert!(ok.is_empty(), "{ok:?}");
    let quest = |id: &str| format!("---\nkind: quest\nid: {id}\n---\n<quest id=\"q\">\n</quest>\n");
    assert!(codes(&quest("haven.mainChain")).is_empty());
    let src = quest("\"haven main\"");
    let ds = diags(&src);
    let bad = with_code(&ds, "E-META-ID");
    assert_eq!(bad.len(), 1, "{ds:?}");
    assert!(
        bad[0]
            .message
            .starts_with("document `id:` `haven main` is not a dotted id"),
        "{}",
        bad[0].message
    );
    assert_eq!(anchored(&src, bad[0]), "id");
    assert!(with_code(&ds, "E-META-UNKNOWN-KEY").is_empty(), "{ds:?}");
}

#[test]
fn series_is_a_lore_only_key() {
    let ds = diags("---\nkind: quest\nseries: log\n---\n<quest id=\"q\">\n</quest>\n");
    let unknown = with_code(&ds, "E-META-UNKNOWN-KEY");
    assert_eq!(unknown.len(), 1, "{ds:?}");
    assert!(
        unknown[0].message.contains("`series`"),
        "{}",
        unknown[0].message
    );
}

#[test]
fn document_series_collides_with_attribute_positions_project_wide() {
    // `a.lute` places `log1`/`log2` at positions 1/2 of `log` by file
    // order; `b.lute` hand-numbers `logB` at position 2 of the same series.
    let a = bundle(
        "series: log\n",
        "<entry id=\"log1\">\n@n: a\n</entry>\n<entry id=\"log2\">\n@n: b\n</entry>\n",
    );
    let b = lore("<entry id=\"logB\" series=\"log\" order=\"2\">\n@n: c\n</entry>\n");
    let docs = parse_docs(&[("a.lute", &a), ("b.lute", &b)]);
    let out = check_project_entry_ids(&docs.views());
    assert_eq!(out.len(), 1, "{out:?}");
    let (path, d) = &out[0];
    assert_eq!(path, &PathBuf::from("b.lute"));
    assert_eq!(d.code, "E-ENTRY-SERIES-ORDER");
    assert_eq!(
        d.message,
        "`<entry id=\"logB\">` repeats position 2 of series `log`, already held by \
         `<entry id=\"log2\">`; each position in a series names one entry (dsl 0.19.0 §2.1, \
         §3) — in `a.lute`"
    );
    assert_eq!(anchored(&b, d), "2");

    // Reversed file order: the document-series entry is the later
    // occurrence and anchors at its entry id (it authored no `order=`).
    let docs = parse_docs(&[("a.lute", &b), ("b.lute", &a)]);
    let out = check_project_entry_ids(&docs.views());
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(anchored(&a, &out[0].1), "log2");
    assert_eq!(colliding_entry_occurrences(&docs.views()).len(), 2);
}

/// dsl 0.26.0 §8 (T3-4): an entry beat without `once` is presented again by
/// every raise of its occasion, but its writes apply on the first read in a
/// run only — `W-ENTRY-WRITE-REREAD` at the first write (nested ones too).
/// A `once` entry beat, a lookup entry (it cannot take `once`; first-read
/// effects are its design) and an entry beat that writes nothing are clean.
#[test]
fn a_repeatable_entry_beat_that_writes_warns_at_its_first_write() {
    let src = lore(
        "<entry id=\"pay\" on=\"visit\">\n@n: Here.\n<match subject=\"run.labBurned\">\n\
         <when is=\"true\">\n::retract{knows(vesna, project_lumen)}\n</when>\n\
         <otherwise>\n@n: ok\n</otherwise>\n</match>\n::set{run.labBurned = true}\n</entry>\n",
    );
    let ds = diags(&src);
    let w = with_code(&ds, "W-ENTRY-WRITE-REREAD");
    assert_eq!(w.len(), 1, "{ds:#?}");
    assert_eq!(w[0].severity, Severity::Warning);
    assert!(
        anchored(&src, w[0]).contains("knows(vesna, project_lumen)"),
        "{:?}",
        anchored(&src, w[0])
    );
    assert!(
        w[0].message.contains("`<entry id=\"pay\">` has no `once`")
            && w[0]
                .message
                .contains("its `::retract` applies on the first read in a run only"),
        "{}",
        w[0].message
    );

    for clean in [
        "<entry id=\"pay\" on=\"visit\" once=\"run\">\n::set{run.labBurned = true}\n</entry>\n",
        "<entry id=\"bark\" on=\"visit\">\n@n: Hello again.\n</entry>\n",
        // An assert records a fact that holds for the rest of the run anyway.
        "<entry id=\"clue\" on=\"visit\">\n@n: A clue.\n::assert{knows(vesna, project_lumen)}\n</entry>\n",
    ] {
        let ds = diags(&lore(clean));
        assert!(
            with_code(&ds, "W-ENTRY-WRITE-REREAD").is_empty(),
            "{clean}\n{ds:#?}"
        );
    }
}

/// dsl 0.28.0 (T1-6): every entry that can be read again in a run warns
/// when it writes — a lookup entry, a `once` shorter than the run, a
/// `spentBy` entry — each with remedies that work for its shape; a write
/// guarded by `!entry.<id>.read` is first-read-only on purpose.
#[test]
fn every_rereadable_entry_that_writes_warns_with_a_working_remedy() {
    let warn = |body: &str| -> String {
        let ds = diags(&lore(body));
        let w = with_code(&ds, "W-ENTRY-WRITE-REREAD");
        assert_eq!(w.len(), 1, "{body}\n{ds:#?}");
        w[0].message.clone()
    };
    let lookup = warn("<entry id=\"note\">\n::set{run.labBurned = true}\n</entry>\n");
    assert!(
        lookup.contains("answers no occasion") && lookup.contains("!entry.note.read"),
        "{lookup}"
    );
    let day = warn(
        "<entry id=\"stamp\" on=\"visit\" once=\"day\">\n::set{run.labBurned = true}\n</entry>\n",
    );
    assert!(
        day.contains("applies on the first day only")
            && day.contains("`<beat on=\"visit\" once=\"day\">`")
            && day.contains("`once=\"run\"`"),
        "{day}"
    );
    let spent = warn(
        "<entry id=\"dial\" on=\"visit\" spentBy=\"run.labBurned\">\n::set{run.labBurned = true}\n</entry>\n",
    );
    assert!(
        spent.contains("`<beat on=\"visit\" spentBy=\"run.labBurned\">`")
            && !spent.contains("write `once=\"run\"`"),
        "{spent}"
    );
    // A `<beat>` without `once` is spent for the run, so the beat that
    // repeats a repeatable entry says `once="false"`.
    let repeat = warn("<entry id=\"tape\" on=\"visit\">\n::set{run.labBurned = true}\n</entry>\n");
    assert!(
        repeat.contains("`<beat on=\"visit\" once=\"false\">`"),
        "{repeat}"
    );
    for clean in [
        "<entry id=\"tape\" on=\"visit\">\n::set{run.labBurned = true when=\"!entry.tape.read\"}\n</entry>\n",
        "<entry id=\"tape\" on=\"visit\">\n<match subject=\"entry.tape.read\">\n<when is=\"false\">\n\
         ::set{run.labBurned = true}\n</when>\n<otherwise>\n@n: again\n</otherwise>\n</match>\n</entry>\n",
    ] {
        let ds = diags(&lore(clean));
        assert!(
            with_code(&ds, "W-ENTRY-WRITE-REREAD").is_empty(),
            "{clean}\n{ds:#?}"
        );
    }
}
