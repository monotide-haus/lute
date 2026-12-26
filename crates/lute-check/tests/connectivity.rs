//! Integration tests for the connectivity layer's `after` surface (Task 2):
//! the scene `after:` frontmatter key and the `<quest follows="…">` attribute,
//! each validated LOCALLY (grammar only, via `prereq::parse_prereq`) by the
//! single-file `check()` entrypoint. Node existence (whether the referenced
//! `visited`/`completed` id actually exists in the project) is NOT resolved
//! here — that is whole-project `check`'s job (Task 3+).
#![expect(
    clippy::disallowed_methods,
    reason = "a test reads the fixtures it wrote; no cache is involved"
)]

use lute_check::{CheckInput, EMPTY_SNAPSHOT, Mode, ProjectDocs, SchemaImports, check};
use lute_manifest::provider::ProviderSet;

fn permissive_providers() -> ProviderSet {
    ProviderSet::default()
}

fn input_for(text: &str) -> CheckInput {
    CheckInput::new(
        text.to_string(),
        "test".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            permissive_providers(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    )
}

#[test]
fn scene_after_key_is_parsed_and_validated() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nafter: 'visited(\"y.s01ep01\")'\n---\n## Shot 1.\n@a: hi\n";
    let res = check(&input_for(text));
    // A well-formed after against an (unknown, single-file) node must NOT raise E-CONN-PROFILE.
    assert!(!res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"));
}

#[test]
fn scene_after_malformed_raises_profile_error() {
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nafter: '!visited(\"y\")'\n---\n## Shot 1.\n@a: hi\n";
    let res = check(&input_for(text));
    assert!(res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"));
}

#[test]
fn quest_after_attribute_is_parsed_and_validated() {
    let text = "---\nkind: quest\n---\n<quest id=\"q\" start=\"true\" follows=\"visited('y.s01ep01')\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let res = check(&input_for(text));
    assert!(!res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"));
}

#[test]
fn quest_after_malformed_raises_profile_error() {
    let text = "---\nkind: quest\n---\n<quest id=\"q\" start=\"true\" follows=\"!visited('x')\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let res = check(&input_for(text));
    assert!(res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"));
}

#[test]
fn scene_after_exact_empty_raises_no_profile_error() {
    // Spec §4.1: an EXACT empty `after` is a graph entry point, same as an
    // absent key -- `check()` must never feed it to `parse_prereq` (which
    // would previously panic on blank CEL text) and must never raise
    // E-CONN-PROFILE for it.
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nafter: ''\n---\n## Shot 1.\n@a: hi\n";
    let res = check(&input_for(text));
    assert!(
        !res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"),
        "exact-empty `after` must be accepted as an entry node: {:?}",
        res.diagnostics
    );
}

#[test]
fn scene_after_whitespace_only_raises_profile_error_without_panic() {
    // A whitespace-only `after` is PRESENT and non-empty -- it reaches
    // `parse_prereq`, which must reject it (not panic) as E-CONN-PROFILE.
    let text = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nafter: '   '\n---\n## Shot 1.\n@a: hi\n";
    let res = check(&input_for(text));
    assert!(res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"));
}

#[test]
fn quest_after_exact_empty_raises_no_profile_error() {
    let text = "---\nkind: quest\n---\n<quest id=\"q\" start=\"true\" follows=\"\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let res = check(&input_for(text));
    assert!(
        !res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"),
        "exact-empty quest `after` must be accepted as an entry node: {:?}",
        res.diagnostics
    );
}

#[test]
fn quest_after_whitespace_only_raises_profile_error_without_panic() {
    let text = "---\nkind: quest\n---\n<quest id=\"q\" start=\"true\" follows=\"   \">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let res = check(&input_for(text));
    assert!(res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"));
}

#[test]
fn quest_frontmatter_after_key_is_not_a_prereq_surface() {
    // §2.1: frontmatter `after:` is a SCENE-ONLY prerequisite surface. A
    // quest pack declares its prerequisite via the per-`<quest>` `after`
    // attribute instead — a malformed `after:` in a quest doc's FRONTMATTER
    // must NOT be fed to `prereq::parse_prereq`; it must still raise the
    // ordinary unknown-meta-key diagnostic because frontmatter `after:` is a
    // scene-only placement key.
    let text = "---\nkind: quest\nafter: '!visited(\"x\")'\n---\n<quest id=\"q\" start=\"true\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let res = check(&input_for(text));
    assert!(!res.diagnostics.iter().any(|d| d.code == "E-CONN-PROFILE"));
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "E-META-UNKNOWN-KEY" && d.message.contains("after")),
        "quest-pack frontmatter `after:` must be flagged as an unknown meta key (scene-only placement); got {:?}",
        res.diagnostics
    );
}

// --- Task 4: `E-CONN-UNKNOWN-NODE` node resolution (both `after` surfaces) ---

use lute_check::connectivity::{quest_id_set, resolve_nodes, scene_key_set};
use std::path::PathBuf;

fn docs_for(texts: &[(&str, &str)]) -> ProjectDocs<'static> {
    let docs = texts
        .iter()
        .map(|(path, text)| {
            let (doc, _) = lute_syntax::parse(text);
            (PathBuf::from(*path), doc)
        })
        .collect();
    ProjectDocs::parse(docs, &EMPTY_SNAPSHOT)
}

#[test]
fn unknown_visited_key_is_flagged() {
    // Scene `a` declares `after: visited("nope.s99ep99")`; no such episode
    // key exists anywhere in the project.
    let text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: 'visited(\"nope.s99ep99\")'\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let res = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    assert!(
        res.iter().any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "expected E-CONN-UNKNOWN-NODE, got {res:?}"
    );
}

#[test]
fn known_visited_key_resolves_clean() {
    // Scene `a` references scene `b`'s real canonical key `b.s01ep01`; both
    // exist in the same project walk.
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: 'visited(\"b.s01ep01\")'\n---\n## Shot 1.\n@a: hi\n";
    let text_b = "---\nkind: scene\ncharacter: b\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@b: hi\n";
    let docs = docs_for(&[("a.lute", text_a), ("b.lute", text_b)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let res = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    assert!(
        !res.iter().any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "unexpected E-CONN-UNKNOWN-NODE for a known key, got {res:?}"
    );
}

#[test]
fn known_completed_quest_attribute_resolves_clean() {
    // `q2`'s `after="completed('q1')"` references `q1`, a real declared
    // quest id in the same doc.
    let text = "---\nkind: quest\n---\n<quest id=\"q1\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n<quest id=\"q2\" start=\"true\" follows=\"completed('q1')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let res = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    assert!(
        !res.iter().any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "unexpected E-CONN-UNKNOWN-NODE for a known quest id, got {res:?}"
    );
}

#[test]
fn unknown_completed_quest_attribute_is_flagged_and_anchored_on_quest_after() {
    // `q2`'s `after="completed('ghost')"` references a quest id that is
    // declared nowhere in the project — must be flagged, and anchored on
    // `q2`'s OWN `after` attribute span (not any scene's `after:` span; this
    // doc has no scene at all).
    let text = "---\nkind: quest\n---\n<quest id=\"q1\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n<quest id=\"q2\" start=\"true\" follows=\"completed('ghost')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let res = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    let hit = res
        .iter()
        .find(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE")
        .unwrap_or_else(|| panic!("expected E-CONN-UNKNOWN-NODE, got {res:?}"));
    let q2 = &docs.documents()[0].1.quests[1];
    assert_eq!(q2.id, "q2");
    assert_eq!(
        hit.1.span, q2.follows_span,
        "unknown-node diagnostic for a quest-sourced formula must anchor on that quest's follows_span"
    );
}

// --- 0.15.0 §2: authored `id:` canonical key set + `E-CONN-EPISODE-ID-DUP` ---

#[test]
fn authored_id_and_derived_key_collide_in_one_namespace() {
    // The authored `id: harbor.night` shares one canonical-key namespace with
    // a derived `harbor.night` (character `harbor` + episodeId `night`) —
    // exactly one `E-CONN-EPISODE-ID-DUP` fires and its message names the
    // document id (dsl 0.15.0 §2 D-B / dsl 0.19.0 §2.1: code kept, wording
    // generalised).
    let text_authored = "---\nkind: scene\nid: harbor.night\n---\n## Shot 1.\n@x: hi\n";
    let text_derived = "---\nkind: scene\ncharacter: harbor\nseason: 1\nepisode: 1\nepisodeId: night\n---\n## Shot 1.\n@y: hi\n";
    let docs = docs_for(&[
        ("authored.lute", text_authored),
        ("derived.lute", text_derived),
    ]);
    let dups = lute_check::connectivity::check_conn_episode_dup(&docs.views());
    let hits: Vec<_> = dups
        .iter()
        .filter(|(_, d)| d.code == "E-CONN-EPISODE-ID-DUP")
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "one dup diagnostic across the two docs: {dups:?}"
    );
    assert!(
        hits[0].1.message.contains("document id"),
        "message must name the document id (dsl 0.19.0 §2.1): {}",
        hits[0].1.message
    );
    assert!(
        hits[0].1.message.contains("harbor.night"),
        "message must name the colliding key: {}",
        hits[0].1.message
    );
}

#[test]
fn authored_id_occurrence_anchors_at_id_key() {
    // Two authored ids collide; the second occurrence anchors at that
    // scene's own `id:` line, not at any `character:` span (there is none).
    let text_a = "---\nkind: scene\nid: harbor.night\n---\n## Shot 1.\n@a: hi\n";
    let text_b = "---\ntitle: pilot\nkind: scene\nid: harbor.night\n---\n## Shot 1.\n@b: hi\n";
    let docs = docs_for(&[("a.lute", text_a), ("b.lute", text_b)]);
    let dups = lute_check::connectivity::check_conn_episode_dup(&docs.views());
    let hit = dups
        .iter()
        .find(|(_, d)| d.code == "E-CONN-EPISODE-ID-DUP")
        .unwrap_or_else(|| panic!("expected a dup, got {dups:?}"));
    let (path_b, doc_b) = &docs.documents()[1];
    assert_eq!(&hit.0, path_b, "reported on the later occurrence");
    // The second doc's `id:` starts on line 3 (0-indexed byte offset). Verify
    // the diagnostic span points at exactly the `id` needle in the second doc.
    let raw = &doc_b.meta.raw_yaml;
    let base = doc_b.meta.span.byte_start + 4; // "---\n" opener; envelope shape
    let id_start = base + raw.find("id:").unwrap();
    assert_eq!(
        hit.1.span.byte_start, id_start,
        "anchor at the `id:` key line"
    );
}

// --- 0.19.0 §2.1: quest / lore document ids join the scene-id namespace ------

#[test]
fn quest_document_id_collides_with_a_scene_id() {
    // A scene first, a quest bundle second: the quest's `id:` is the later
    // occurrence and anchors at its own `id:` line.
    let scene = "---\nkind: scene\nid: haven.mainChain\n---\n## Shot 1.\n@a: hi\n";
    let quest = "---\nkind: quest\nid: haven.mainChain\n---\n<quest id=\"q\">\n</quest>\n";
    let docs = docs_for(&[("a.lute", scene), ("b.lute", quest)]);
    let dups = lute_check::connectivity::check_conn_episode_dup(&docs.views());
    assert_eq!(dups.len(), 1, "{dups:?}");
    let (path, d) = &dups[0];
    assert_eq!(path, &PathBuf::from("b.lute"));
    assert_eq!(d.code, "E-CONN-EPISODE-ID-DUP");
    assert!(
        d.message
            .contains("duplicate document id `haven.mainChain`")
            && d.message.contains("a.lute"),
        "{}",
        d.message
    );
    let doc_b = &docs.documents()[1].1;
    let id_start = doc_b.meta.span.byte_start + 4 + doc_b.meta.raw_yaml.find("id:").unwrap();
    assert_eq!(
        d.span.byte_start, id_start,
        "anchor at the quest's `id:` key"
    );

    // A bundle id is not a scene node: `visited('haven.mainChain')` resolves
    // only against scene keys.
    let quest_only = docs_for(&[("b.lute", quest)]);
    assert!(scene_key_set(&quest_only.views()).is_empty());
}

#[test]
fn lore_document_ids_collide_and_unauthored_bundles_do_not() {
    let lore = |id: &str, entry: &str| {
        format!("---\nkind: lore\n{id}---\n<entry id=\"{entry}\">\n@n: hi\n</entry>\n")
    };
    let a = lore("id: haven.captainsLog\n", "log1");
    let b = lore("id: haven.captainsLog\n", "log2");
    let dups = lute_check::connectivity::check_conn_episode_dup(
        &docs_for(&[("a.lute", &a), ("b.lute", &b)]).views(),
    );
    assert_eq!(dups.len(), 1, "{dups:?}");
    assert_eq!(dups[0].0, PathBuf::from("b.lute"));

    // Without an authored `id:` a bundle's index key (its first entry id)
    // is not a document id: an entry named like a scene key collides with
    // nothing.
    let scene = "---\nkind: scene\nid: log1\n---\n## Shot 1.\n@a: hi\n";
    let unauthored = lore("", "log1");
    assert!(
        lute_check::connectivity::check_conn_episode_dup(
            &docs_for(&[("a.lute", scene), ("b.lute", &unauthored),]).views()
        )
        .is_empty()
    );
}

#[test]
fn visited_resolves_against_authored_id() {
    // A third doc's `after: visited('harbor.night')` resolves clean against
    // an authored-id scene of the same key — no unknown-node diagnostic.
    let text_authored = "---\nkind: scene\nid: harbor.night\n---\n## Shot 1.\n@x: hi\n";
    let text_ref = "---\nkind: scene\nid: seq.two\nafter: 'visited(\"harbor.night\")'\n---\n## Shot 1.\n@y: hi\n";
    let docs = docs_for(&[("harbor.lute", text_authored), ("ref.lute", text_ref)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let res = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    assert!(
        !res.iter().any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "authored id must resolve `visited(...)` clean: {res:?}"
    );
}

#[test]
fn unknown_visited_suggestion_includes_authored_id() {
    // Typo `harbour.night` (u) with a real authored id `harbor.night` (no u):
    // suggestion candidate set includes authored ids alongside derived keys,
    // so the did-you-mean names it.
    let text_authored = "---\nkind: scene\nid: harbor.night\n---\n## Shot 1.\n@x: hi\n";
    let text_typo = "---\nkind: scene\nid: seq.two\nafter: 'visited(\"harbour.night\")'\n---\n## Shot 1.\n@y: hi\n";
    let docs = docs_for(&[("harbor.lute", text_authored), ("typo.lute", text_typo)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let res = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    let hit = res
        .iter()
        .find(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE")
        .unwrap_or_else(|| panic!("expected unknown-node for typo, got {res:?}"));
    assert!(
        hit.1.message.contains("harbor.night"),
        "did-you-mean must name the authored id: {}",
        hit.1.message
    );
}

// --- Task 5: topological-precedence DAG + `E-CONN-CYCLE` (typed `NodeId`) ---

use lute_check::connectivity::{EdgeKind, NodeId, PrereqState, assemble_graph};

#[test]
fn two_node_cycle_is_flagged() {
    // A after visited(B's key); B after visited(A's key).
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: 'visited(\"b.s01ep01\")'\n---\n## Shot 1.\n@a: hi\n";
    let text_b = "---\nkind: scene\ncharacter: b\nseason: 1\nepisode: 1\nafter: 'visited(\"a.s01ep01\")'\n---\n## Shot 1.\n@b: hi\n";
    let docs = docs_for(&[("a.lute", text_a), ("b.lute", text_b)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (_g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(
        diags.iter().any(|(_p, d)| d.code == "E-CONN-CYCLE"),
        "expected E-CONN-CYCLE, got {diags:?}"
    );
}

#[test]
fn three_node_cycle_is_flagged() {
    // X after visited(Y); Y after visited(Z); Z after visited(X).
    let text_x = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nafter: 'visited(\"y.s01ep01\")'\n---\n## Shot 1.\n@x: hi\n";
    let text_y = "---\nkind: scene\ncharacter: y\nseason: 1\nepisode: 1\nafter: 'visited(\"z.s01ep01\")'\n---\n## Shot 1.\n@y: hi\n";
    let text_z = "---\nkind: scene\ncharacter: z\nseason: 1\nepisode: 1\nafter: 'visited(\"x.s01ep01\")'\n---\n## Shot 1.\n@z: hi\n";
    let docs = docs_for(&[("x.lute", text_x), ("y.lute", text_y), ("z.lute", text_z)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (_g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(
        diags.iter().any(|(_p, d)| d.code == "E-CONN-CYCLE"),
        "expected E-CONN-CYCLE for a 3-node cycle, got {diags:?}"
    );
}

#[test]
fn acyclic_graph_has_no_cycle_and_topo_order() {
    // A is an entry (no `after`); B after A; C after B.
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@a: hi\n";
    let text_b = "---\nkind: scene\ncharacter: b\nseason: 1\nepisode: 1\nafter: 'visited(\"a.s01ep01\")'\n---\n## Shot 1.\n@b: hi\n";
    let text_c = "---\nkind: scene\ncharacter: c\nseason: 1\nepisode: 1\nafter: 'visited(\"b.s01ep01\")'\n---\n## Shot 1.\n@c: hi\n";
    let docs = docs_for(&[("a.lute", text_a), ("b.lute", text_b), ("c.lute", text_c)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");
    assert_eq!(g.topo_order.len(), 3, "topo_order: {:?}", g.topo_order);
    assert_eq!(
        g.topo_order,
        vec![
            NodeId::Scene("a.s01ep01".to_string()),
            NodeId::Scene("b.s01ep01".to_string()),
            NodeId::Scene("c.s01ep01".to_string()),
        ],
        "prerequisite must precede dependent in topo_order"
    );
}

#[test]
fn independent_chain_survives_cycle() {
    // Per-node cycle recovery (spec §4.1): an independent acyclic chain
    // A (entry) -> B coexists with a SEPARATE 2-node cycle p <-> q. The cycle
    // is still diagnosed, but ONLY its own members degrade -- A and B keep
    // their topo_order slots; p and q (never reaching in-degree 0 in Kahn's)
    // are the only nodes excluded.
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@a: hi\n";
    let text_b = "---\nkind: scene\ncharacter: b\nseason: 1\nepisode: 1\nafter: 'visited(\"a.s01ep01\")'\n---\n## Shot 1.\n@b: hi\n";
    let text_p = "---\nkind: scene\ncharacter: p\nseason: 1\nepisode: 1\nafter: 'visited(\"q.s01ep01\")'\n---\n## Shot 1.\n@p: hi\n";
    let text_q = "---\nkind: scene\ncharacter: q\nseason: 1\nepisode: 1\nafter: 'visited(\"p.s01ep01\")'\n---\n## Shot 1.\n@q: hi\n";
    let docs = docs_for(&[
        ("a.lute", text_a),
        ("b.lute", text_b),
        ("p.lute", text_p),
        ("q.lute", text_q),
    ]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(
        diags.iter().any(|(_p, d)| d.code == "E-CONN-CYCLE"),
        "cycle must still be diagnosed, got {diags:?}"
    );
    let a = NodeId::Scene("a.s01ep01".to_string());
    let b = NodeId::Scene("b.s01ep01".to_string());
    let p = NodeId::Scene("p.s01ep01".to_string());
    let q = NodeId::Scene("q.s01ep01".to_string());
    assert!(
        g.topo_order.contains(&a),
        "independent entry A must survive the cycle: {:?}",
        g.topo_order
    );
    assert!(
        g.topo_order.contains(&b),
        "independent dependent B must survive the cycle: {:?}",
        g.topo_order
    );
    assert!(
        !g.topo_order.contains(&p),
        "cycle member p must be excluded: {:?}",
        g.topo_order
    );
    assert!(
        !g.topo_order.contains(&q),
        "cycle member q must be excluded: {:?}",
        g.topo_order
    );
}

#[test]
fn downstream_of_cycle_excluded() {
    // D declares `after: visited(p)` where p is inside a p <-> q cycle. Kahn's
    // never frees p, so D's own in-degree from p never decrements: D is
    // transitively DOWNSTREAM of the cycle and must be excluded from
    // topo_order too, even though D is not itself a cycle member. An
    // INDEPENDENT entry E survives alongside.
    let text_e = "---\nkind: scene\ncharacter: e\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@e: hi\n";
    let text_p = "---\nkind: scene\ncharacter: p\nseason: 1\nepisode: 1\nafter: 'visited(\"q.s01ep01\")'\n---\n## Shot 1.\n@p: hi\n";
    let text_q = "---\nkind: scene\ncharacter: q\nseason: 1\nepisode: 1\nafter: 'visited(\"p.s01ep01\")'\n---\n## Shot 1.\n@q: hi\n";
    let text_d = "---\nkind: scene\ncharacter: d\nseason: 1\nepisode: 1\nafter: 'visited(\"p.s01ep01\")'\n---\n## Shot 1.\n@d: hi\n";
    let docs = docs_for(&[
        ("e.lute", text_e),
        ("p.lute", text_p),
        ("q.lute", text_q),
        ("d.lute", text_d),
    ]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(
        diags.iter().any(|(_p, d)| d.code == "E-CONN-CYCLE"),
        "cycle must still be diagnosed, got {diags:?}"
    );
    let e = NodeId::Scene("e.s01ep01".to_string());
    let d = NodeId::Scene("d.s01ep01".to_string());
    let p = NodeId::Scene("p.s01ep01".to_string());
    assert!(
        g.topo_order.contains(&e),
        "independent entry E must survive the cycle: {:?}",
        g.topo_order
    );
    assert!(
        !g.topo_order.contains(&p),
        "cycle member p must be excluded: {:?}",
        g.topo_order
    );
    assert!(
        !g.topo_order.contains(&d),
        "downstream-of-cycle D must be excluded: {:?}",
        g.topo_order
    );
}

#[test]
fn scene_and_quest_sharing_a_string_are_distinct_nodes() {
    // Scene canonical key "shared.key" (character=shared, episodeId=key) and
    // quest id "shared.key" are the SAME string but SEPARATE namespaces --
    // both must exist as distinct graph nodes, and each incoming reference
    // must resolve to the correctly-typed node.
    let text_shared = "---\nkind: scene\ncharacter: shared\nseason: 1\nepisode: 1\nepisodeId: key\n---\n## Shot 1.\n@a: hi\n";
    let text_referencer = "---\nkind: scene\ncharacter: referencer\nseason: 1\nepisode: 1\nafter: 'visited(\"shared.key\")'\n---\n## Shot 1.\n@a: hi\n";
    let text_quests = "---\nkind: quest\n---\n<quest id=\"shared.key\" start=\"true\" follows=\"completed('placeholder')\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n<quest id=\"consumer\" start=\"true\" follows=\"completed('shared.key')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[
        ("shared.lute", text_shared),
        ("referencer.lute", text_referencer),
        ("quests.lute", text_quests),
    ]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let scene_node = NodeId::Scene("shared.key".to_string());
    let quest_node = NodeId::Quest("shared.key".to_string());
    assert!(
        g.nodes.contains_key(&scene_node),
        "scene node missing: {:?}",
        g.nodes.keys().collect::<Vec<_>>()
    );
    assert!(
        g.nodes.contains_key(&quest_node),
        "quest node missing: {:?}",
        g.nodes.keys().collect::<Vec<_>>()
    );

    let referencer_node = NodeId::Scene("referencer.s01ep01".to_string());
    let consumer_node = NodeId::Quest("consumer".to_string());

    let scene_edges = g.edges.get(&scene_node).cloned().unwrap_or_default();
    assert!(
        scene_edges.contains(&referencer_node),
        "visited(\"shared.key\") must edge to the SCENE node: {scene_edges:?}"
    );
    assert!(
        !scene_edges.contains(&consumer_node),
        "the scene node must never edge to a quest-namespace node: {scene_edges:?}"
    );

    let quest_edges = g.edges.get(&quest_node).cloned().unwrap_or_default();
    assert!(
        quest_edges.contains(&consumer_node),
        "completed(\"shared.key\") must edge to the QUEST node: {quest_edges:?}"
    );
    assert!(
        !quest_edges.contains(&referencer_node),
        "the quest node must never edge to a scene-namespace node: {quest_edges:?}"
    );
}

#[test]
fn completed_on_a_plain_after_less_quest_is_a_leaf_not_an_edge() {
    // `plain` declares no `after` -- it is NEVER a graph node. `dependent`'s
    // `completed('plain')` must therefore contribute NO edge at all (a leaf
    // dependency, resolved by Task 6's quest-lifecycle signal, not the DAG).
    let text = "---\nkind: quest\n---\n<quest id=\"plain\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n<quest id=\"dependent\" start=\"true\" follows=\"completed('plain')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let plain_node = NodeId::Quest("plain".to_string());
    let dependent_node = NodeId::Quest("dependent".to_string());
    assert!(
        !g.nodes.contains_key(&plain_node),
        "a no-`after` quest must never be a graph node: {:?}",
        g.nodes.keys().collect::<Vec<_>>()
    );
    assert!(
        g.nodes.contains_key(&dependent_node),
        "the after-declaring quest must be a node"
    );
    assert!(
        !g.edges.contains_key(&plain_node),
        "no edge may originate from a non-node target: {:?}",
        g.edges
    );
    assert!(
        g.edges
            .values()
            .all(|targets| !targets.contains(&dependent_node)),
        "dependent must have no incoming edge -- its only atom target isn't a graph node"
    );
    assert_eq!(
        g.topo_order,
        vec![dependent_node],
        "only the node-worthy quest appears in topo_order"
    );
}

#[test]
fn absent_after_scene_prereq_is_absent() {
    // No `after:` key at all -- a valid entry node, `PrereqState::Absent`.
    let text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let node = NodeId::Scene("a.s01ep01".to_string());
    let info = g.nodes.get(&node).expect("scene node must exist");
    assert!(
        matches!(info.prereq, PrereqState::Absent),
        "an absent `after` must resolve to PrereqState::Absent, got {:?}",
        info.prereq
    );
}

#[test]
fn malformed_after_scene_prereq_is_invalid_not_absent() {
    // `after:` present but out-of-profile (negation is unsupported) --
    // `parse_prereq` returns `None`. This MUST resolve to
    // `PrereqState::Invalid`, distinct from an absent `after` -- T6/T10
    // reachability/envelope passes rely on telling the two apart, never
    // treating a malformed doc as a clean entry node.
    let text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: '!visited(\"x\")'\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let node = NodeId::Scene("a.s01ep01".to_string());
    let info = g
        .nodes
        .get(&node)
        .expect("malformed-after scene must still be a node");
    assert!(
        matches!(info.prereq, PrereqState::Invalid),
        "a malformed `after` must resolve to PrereqState::Invalid, got {:?}",
        info.prereq
    );
    assert!(
        g.edges.values().all(|targets| !targets.contains(&node)),
        "an Invalid prereq must contribute no outgoing edge: {:?}",
        g.edges
    );
}

#[test]
fn nonstring_after_scene_prereq_is_invalid_not_absent() {
    // `after:` present but its YAML value is NOT a string (`42`, not
    // `'42'`) -- `.as_str()`-based extraction used to collapse this with an
    // absent key into `None`, wrongly classifying a malformed doc as a
    // clean entry node (review-2). MUST resolve to `PrereqState::Invalid`
    // and contribute no outgoing edge.
    let text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: 42\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let node = NodeId::Scene("a.s01ep01".to_string());
    let info = g
        .nodes
        .get(&node)
        .expect("non-string-after scene must still be a node");
    assert!(
        matches!(info.prereq, PrereqState::Invalid),
        "a present non-string `after` must resolve to PrereqState::Invalid, got {:?}",
        info.prereq
    );
    assert!(
        g.edges.values().all(|targets| !targets.contains(&node)),
        "an Invalid prereq must contribute no outgoing edge: {:?}",
        g.edges
    );
}

#[test]
fn empty_string_after_scene_prereq_is_absent() {
    // `after: ''` -- present, a string, but empty. Spec §4.1: absent OR
    // empty `after` is a graph entry point, so this is `Absent`, NOT
    // `Invalid` (empty CEL text fails to parse but is not malformed here).
    let text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: ''\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let node = NodeId::Scene("a.s01ep01".to_string());
    let info = g
        .nodes
        .get(&node)
        .expect("empty-after scene must still be a node");
    assert!(
        matches!(info.prereq, PrereqState::Absent),
        "an empty-string `after` must resolve to PrereqState::Absent, got {:?}",
        info.prereq
    );
}

#[test]
fn whitespace_only_after_scene_prereq_is_invalid_not_absent() {
    // `after: '   '` -- present, a string, non-empty (whitespace only).
    // NOT the Absent entry case (that is reserved for the EXACT empty
    // string); a whitespace-only value is a present, malformed CEL string
    // that `parse_prereq` rejects, so it MUST resolve to
    // `PrereqState::Invalid`.
    let text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: '   '\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let node = NodeId::Scene("a.s01ep01".to_string());
    let info = g
        .nodes
        .get(&node)
        .expect("whitespace-only-after scene must still be a node");
    assert!(
        matches!(info.prereq, PrereqState::Invalid),
        "a whitespace-only `after` must resolve to PrereqState::Invalid, got {:?}",
        info.prereq
    );
}

#[test]
fn quest_admitted_regardless_of_stale_quest_ids_set() {
    // Review fix (RevT5): a nonempty-`after`-declaring quest MUST become a
    // graph node even when the caller-supplied `quest_ids` set does not
    // contain it (stale/filtered relative to `docs`) -- admission depends
    // ONLY on the quest itself declaring a nonempty `after`.
    let text = "---\nkind: quest\n---\n<quest id=\"q\" start=\"true\" follows=\"completed('other')\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n<quest id=\"other\" start=\"true\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let stale_quest_ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &stale_quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let q_node = NodeId::Quest("q".to_string());
    assert!(
        g.nodes.contains_key(&q_node),
        "an after-declaring quest must be admitted even when absent from `quest_ids`: {:?}",
        g.nodes.keys().collect::<Vec<_>>()
    );
}

// --- Task 6: `E-CONN-UNREACHABLE` structural reachability + `E-CONN-FORMULA-TOO-COMPLEX` ---

use lute_check::connectivity::{
    Reachability, ambiguous_quest_ids, check_reachability, unreachable_quest_ids,
};
use std::collections::BTreeSet;

#[test]
fn entry_scene_is_reachable() {
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text_a)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let (reach, r_diags) = check_reachability(&g, &quest_ids, &BTreeSet::new(), &BTreeSet::new());
    let node = NodeId::Scene("a.s01ep01".to_string());
    assert_eq!(reach.get(&node), Some(&Reachability::Reachable));
    assert!(
        r_diags.is_empty(),
        "an entry node must never earn a reachability diagnostic: {r_diags:?}"
    );
}

#[test]
fn node_behind_unreachable_completed_quest_is_unreachable() {
    // `a` gates on `completed("deadQ")`; `deadQ` is injected into the
    // synthetic `unreachable_quests` set (T6's own reviewable core -- the
    // real project-wide extraction is `unreachable_quest_ids` below).
    // `deadQ` is NOT declared anywhere here -- since it is still consulted
    // via `unreachable_quests` directly, wire it into `quest_ids` too (T6
    // review's step-1 "undeclared" precedence would otherwise shadow it).
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: 'completed(\"deadQ\")'\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text_a)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let unreachable_quests: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (reach, r_diags) =
        check_reachability(&g, &quest_ids, &BTreeSet::new(), &unreachable_quests);
    let node = NodeId::Scene("a.s01ep01".to_string());
    assert_eq!(reach.get(&node), Some(&Reachability::Unreachable));
    let hit = r_diags
        .iter()
        .find(|(_, d)| d.code == "E-CONN-UNREACHABLE")
        .unwrap_or_else(|| panic!("expected E-CONN-UNREACHABLE, got {r_diags:?}"));
    assert!(
        !hit.1.message.contains("declared routes"),
        "E-CONN-UNREACHABLE is exempt from the declared-routes hedge (design spec §2.6): {}",
        hit.1.message
    );
}

#[test]
fn transitive_unreachability_propagates() {
    // `a` gates on the dead quest; `b` gates on `visited(a)`. Both must
    // resolve Unreachable -- the taint propagates one memoized hop.
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: 'completed(\"deadQ\")'\n---\n## Shot 1.\n@a: hi\n";
    let text_b = "---\nkind: scene\ncharacter: b\nseason: 1\nepisode: 1\nafter: 'visited(\"a.s01ep01\")'\n---\n## Shot 1.\n@b: hi\n";
    let docs = docs_for(&[("a.lute", text_a), ("b.lute", text_b)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let unreachable_quests: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (reach, r_diags) =
        check_reachability(&g, &quest_ids, &BTreeSet::new(), &unreachable_quests);
    assert_eq!(
        reach.get(&NodeId::Scene("a.s01ep01".to_string())),
        Some(&Reachability::Unreachable)
    );
    assert_eq!(
        reach.get(&NodeId::Scene("b.s01ep01".to_string())),
        Some(&Reachability::Unreachable)
    );
    assert_eq!(
        r_diags
            .iter()
            .filter(|(_, d)| d.code == "E-CONN-UNREACHABLE")
            .count(),
        2,
        "both a and b must each earn their own E-CONN-UNREACHABLE: {r_diags:?}"
    );
}

#[test]
fn or_arm_still_reachable_keeps_node_reachable() {
    // `gated` gates on `completed(deadQ) || visited(alive)` -- one live arm
    // is enough (Or's dominance rule): the dead quest must NOT poison it.
    let text_alive =
        "---\nkind: scene\ncharacter: alive\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@alive: hi\n";
    let text_gated = "---\nkind: scene\ncharacter: gated\nseason: 1\nepisode: 1\nafter: 'completed(\"deadQ\") || visited(\"alive.s01ep01\")'\n---\n## Shot 1.\n@gated: hi\n";
    let docs = docs_for(&[("alive.lute", text_alive), ("gated.lute", text_gated)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let unreachable_quests: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (reach, r_diags) =
        check_reachability(&g, &quest_ids, &BTreeSet::new(), &unreachable_quests);
    let node = NodeId::Scene("gated.s01ep01".to_string());
    assert_eq!(reach.get(&node), Some(&Reachability::Reachable));
    assert!(
        !r_diags.iter().any(|(_, d)| d.code == "E-CONN-UNREACHABLE"),
        "a node with one live Or arm must never be flagged: {r_diags:?}"
    );
}

#[test]
fn invalid_formula_is_unknown_not_flagged() {
    // Out-of-profile `after` (negation) resolves to PrereqState::Invalid --
    // must be Unknown, never guessed reachable/unreachable.
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: '!visited(\"x\")'\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text_a)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let (reach, r_diags) = check_reachability(&g, &quest_ids, &BTreeSet::new(), &BTreeSet::new());
    let node = NodeId::Scene("a.s01ep01".to_string());
    assert_eq!(reach.get(&node), Some(&Reachability::Unknown));
    assert!(
        !r_diags.iter().any(|(_, d)| d.code == "E-CONN-UNREACHABLE"),
        "an Invalid formula must never earn E-CONN-UNREACHABLE (provable-only): {r_diags:?}"
    );
}

#[test]
fn unknown_visited_ref_does_not_cascade_to_false() {
    // `a` references a nonexistent scene key -- E-CONN-UNKNOWN-NODE (T4)
    // fires separately, but reachability must stay Unknown, never cascade
    // into a false E-CONN-UNREACHABLE.
    let text_a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: 'visited(\"nonexistent.s99ep99\")'\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text_a)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());

    let unknown_diags = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    assert!(
        unknown_diags
            .iter()
            .any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "fixture must trigger E-CONN-UNKNOWN-NODE (T4): {unknown_diags:?}"
    );

    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let (reach, r_diags) = check_reachability(&g, &quest_ids, &BTreeSet::new(), &BTreeSet::new());
    let node = NodeId::Scene("a.s01ep01".to_string());
    assert_eq!(reach.get(&node), Some(&Reachability::Unknown));
    assert!(
        !r_diags.iter().any(|(_, d)| d.code == "E-CONN-UNREACHABLE"),
        "an unresolved atom must never cascade to a false E-CONN-UNREACHABLE: {r_diags:?}"
    );
}

#[test]
fn completed_on_known_quest_node_defaults_reachable() {
    // `q1` declares a present-but-empty `after` (admitted as a node,
    // PrereqState::Absent); `q2` gates on `completed('q1')`. `q1` is a
    // known graph node and NOT in `unreachable_quests` -> Reachable.
    let text = "---\nkind: quest\n---\n<quest id=\"q1\" start=\"true\" follows=\"\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n<quest id=\"q2\" start=\"true\" follows=\"completed('q1')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let (reach, r_diags) = check_reachability(&g, &quest_ids, &BTreeSet::new(), &BTreeSet::new());
    assert_eq!(
        reach.get(&NodeId::Quest("q1".to_string())),
        Some(&Reachability::Reachable)
    );
    assert_eq!(
        reach.get(&NodeId::Quest("q2".to_string())),
        Some(&Reachability::Reachable)
    );
    assert!(r_diags.is_empty(), "unexpected diags: {r_diags:?}");
}

#[test]
fn oversized_formula_is_capped() {
    // 300 Or-chained atoms, over the 256-atom cap.
    let clauses: Vec<String> = (0..300)
        .map(|i| format!("visited(\"k{i}.s01ep01\")"))
        .collect();
    let formula = clauses.join(" || ");
    let text_a = format!(
        "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: '{formula}'\n---\n## Shot 1.\n@a: hi\n"
    );
    let docs = docs_for(&[("a.lute", &text_a)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let (reach, r_diags) = check_reachability(&g, &quest_ids, &BTreeSet::new(), &BTreeSet::new());
    assert!(
        r_diags
            .iter()
            .any(|(_, d)| d.code == "E-CONN-FORMULA-TOO-COMPLEX"),
        "expected E-CONN-FORMULA-TOO-COMPLEX for a 300-atom formula: {r_diags:?}"
    );
    let node = NodeId::Scene("a.s01ep01".to_string());
    assert_eq!(
        reach.get(&node),
        Some(&Reachability::Unknown),
        "an over-cap formula must not be evaluated"
    );
}

#[test]
fn declared_plain_alive_quest_via_completed_is_reachable() {
    // `plainQ` declares no `after` at all -- never a graph node -- but IS a
    // declared quest. `completed("plainQ")` from a scene must read
    // Reachable, NOT Unknown (T6 review: `completed(Q)` must consult the
    // FULL declared quest-id set, independent of `after`-opt-in).
    let quest_text = "---\nkind: quest\n---\n<quest id=\"plainQ\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n";
    let scene_text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nafter: 'completed(\"plainQ\")'\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("quests.lute", quest_text), ("scene.lute", scene_text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let (reach, r_diags) = check_reachability(&g, &quest_ids, &BTreeSet::new(), &BTreeSet::new());
    let node = NodeId::Scene("a.s01ep01".to_string());
    assert_eq!(
        reach.get(&node),
        Some(&Reachability::Reachable),
        "a declared plain alive quest must be Reachable, not Unknown"
    );
    assert!(r_diags.is_empty(), "unexpected diags: {r_diags:?}");
}

#[test]
fn or_and_over_plain_and_dead_completed_quests() {
    // `plainAliveQ` is a declared, plain (no-`after`), alive quest;
    // `deadQ` is synthetically injected into `unreachable_quests`. Or
    // dominance keeps the Or-scene Reachable; And requires both, so the
    // And-scene is Unreachable.
    let quest_text = "---\nkind: quest\n---\n<quest id=\"plainAliveQ\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n<quest id=\"deadQ\" start=\"true\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let or_text = "---\nkind: scene\ncharacter: orScene\nseason: 1\nepisode: 1\nafter: 'completed(\"plainAliveQ\") || completed(\"deadQ\")'\n---\n## Shot 1.\n@orScene: hi\n";
    let and_text = "---\nkind: scene\ncharacter: andScene\nseason: 1\nepisode: 1\nafter: 'completed(\"plainAliveQ\") && completed(\"deadQ\")'\n---\n## Shot 1.\n@andScene: hi\n";
    let docs = docs_for(&[
        ("quests.lute", quest_text),
        ("or.lute", or_text),
        ("and.lute", and_text),
    ]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let unreachable_quests: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (reach, r_diags) =
        check_reachability(&g, &quest_ids, &BTreeSet::new(), &unreachable_quests);
    let or_node = NodeId::Scene("orScene.s01ep01".to_string());
    let and_node = NodeId::Scene("andScene.s01ep01".to_string());
    assert_eq!(reach.get(&or_node), Some(&Reachability::Reachable));
    assert_eq!(reach.get(&and_node), Some(&Reachability::Unreachable));
    assert_eq!(
        r_diags
            .iter()
            .filter(|(_, d)| d.code == "E-CONN-UNREACHABLE")
            .count(),
        1,
        "only the And scene may earn E-CONN-UNREACHABLE, never the Or scene: {r_diags:?}"
    );
}

#[test]
fn transitive_unreachable_through_opted_in_quest_completed() {
    // `deadQ` (plain, synthetically dead) taints `qOpt`, an `after`-opted-in
    // quest gating on `completed('deadQ')`. `s` gates on `completed("qOpt")`
    // -- both `qOpt`'s own node and `s` must resolve Unreachable (T6
    // review's step-3/4 transitivity through a memoized graph node).
    let quest_text = "---\nkind: quest\n---\n<quest id=\"deadQ\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n<quest id=\"qOpt\" start=\"true\" follows=\"completed('deadQ')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let scene_text = "---\nkind: scene\ncharacter: s\nseason: 1\nepisode: 1\nafter: 'completed(\"qOpt\")'\n---\n## Shot 1.\n@s: hi\n";
    let docs = docs_for(&[("quests.lute", quest_text), ("scene.lute", scene_text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let unreachable_quests: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (reach, r_diags) =
        check_reachability(&g, &quest_ids, &BTreeSet::new(), &unreachable_quests);
    let scene_node = NodeId::Scene("s.s01ep01".to_string());
    let qopt_node = NodeId::Quest("qOpt".to_string());
    assert_eq!(reach.get(&qopt_node), Some(&Reachability::Unreachable));
    assert_eq!(reach.get(&scene_node), Some(&Reachability::Unreachable));
    assert_eq!(
        r_diags
            .iter()
            .filter(|(_, d)| d.code == "E-CONN-UNREACHABLE")
            .count(),
        2,
        "both qOpt and s must each earn their own E-CONN-UNREACHABLE: {r_diags:?}"
    );
}

#[test]
fn unreachable_quest_ids_extracts_by_span_match() {
    // `deadQ`'s dead `start` earns E-QUEST-UNREACHABLE from the per-file
    // `check()` pass; `aliveQ` is clean. The helper must extract exactly
    // `deadQ`, matched by `Quest.span`, never by id text alone.
    let text = "---\nkind: quest\n---\n<quest id=\"deadQ\" start=\"1 > 2\">\n\
         <objective id=\"o\" done=\"true\"/>\n</quest>\n\
         <quest id=\"aliveQ\" start=\"true\">\n\
         <objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let result = check(&input_for(text));
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "E-QUEST-UNREACHABLE"),
        "fixture must trigger E-QUEST-UNREACHABLE: {:?}",
        result.diagnostics
    );
    let file_results = vec![(PathBuf::from("quests.lute"), result)];
    let ids = unreachable_quest_ids(&docs.views(), &file_results);
    assert_eq!(
        ids,
        ["deadQ".to_string()].into_iter().collect::<BTreeSet<_>>()
    );
}

#[test]
fn unreachable_quest_ids_ignores_paths_with_no_matching_result() {
    // A doc with no corresponding entry in `file_results` contributes
    // nothing -- never a panic.
    let text = "---\nkind: quest\n---\n<quest id=\"deadQ\" start=\"1 > 2\">\n\
         <objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let ids = unreachable_quest_ids(&docs.views(), &[]);
    assert!(ids.is_empty());
}

#[test]
fn duplicate_quest_id_is_omitted_from_unreachable_set() {
    // `dupQ` is declared TWICE: one dead (`start="1 > 2"`), one alive. The
    // shared id must be OMITTED entirely from `unreachable_quest_ids` --
    // never provably Unreachable when a DIFFERENT declaration is alive
    // (T6 review: provable-only, ambiguous -> Unknown, never a guess).
    let text = "---\nkind: quest\n---\n<quest id=\"dupQ\" start=\"1 > 2\">\n\
         <objective id=\"o1\" done=\"true\"/>\n</quest>\n\
         <quest id=\"dupQ\" start=\"true\">\n\
         <objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let result = check(&input_for(text));
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "E-QUEST-UNREACHABLE"),
        "fixture must trigger E-QUEST-UNREACHABLE on the dead declaration: {:?}",
        result.diagnostics
    );
    let file_results = vec![(PathBuf::from("quests.lute"), result)];

    assert_eq!(
        ambiguous_quest_ids(&docs.views()),
        ["dupQ".to_string()].into_iter().collect::<BTreeSet<_>>()
    );

    let unreachable = unreachable_quest_ids(&docs.views(), &file_results);
    assert!(
        !unreachable.contains("dupQ"),
        "a duplicate quest id must never be provably Unreachable: {unreachable:?}"
    );
}

#[test]
fn duplicate_quest_id_local_dead_completed_is_unknown() {
    // Both `dupQ` declarations are plain (no `after`); one is locally dead
    // (E-QUEST-UNREACHABLE), the other alive. A scene's `completed("dupQ")`
    // must resolve Unknown -- WITHOUT the ambiguous-id precedence check
    // (T6 review-2), it would wrongly fall through to the plain-quest
    // default and read Reachable, since `unreachable_quest_ids` already
    // omits the ambiguous id from its own output.
    let quest_text = "---\nkind: quest\n---\n<quest id=\"dupQ\" start=\"1 > 2\">\n\
         <objective id=\"o1\" done=\"true\"/>\n</quest>\n\
         <quest id=\"dupQ\" start=\"true\">\n\
         <objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let scene_text = "---\nkind: scene\ncharacter: s\nseason: 1\nepisode: 1\nafter: 'completed(\"dupQ\")'\n---\n## Shot 1.\n@s: hi\n";
    let docs = docs_for(&[("quests.lute", quest_text), ("scene.lute", scene_text)]);
    let result = check(&input_for(quest_text));
    let file_results = vec![(PathBuf::from("quests.lute"), result)];
    let unreachable_quests = unreachable_quest_ids(&docs.views(), &file_results);
    assert!(!unreachable_quests.contains("dupQ"));

    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let ambiguous = ambiguous_quest_ids(&docs.views());
    assert!(ambiguous.contains("dupQ"));
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let (reach, r_diags) = check_reachability(&g, &quest_ids, &ambiguous, &unreachable_quests);
    let scene_node = NodeId::Scene("s.s01ep01".to_string());
    assert_eq!(
        reach.get(&scene_node),
        Some(&Reachability::Unknown),
        "completed() on a duplicate id must be Unknown, never guessed Reachable/Unreachable"
    );
    assert!(
        !r_diags.iter().any(|(_, d)| d.code == "E-CONN-UNREACHABLE"),
        "unexpected diags: {r_diags:?}"
    );
}

#[test]
fn duplicate_quest_id_graph_dead_completed_is_unknown() {
    // `dupQ` is declared twice: once `after`-opted-in gating on the
    // synthetically dead `deadQ` (so its OWN graph-node reachability is
    // structurally Unreachable), once plain and alive. A scene's
    // `completed("dupQ")` must still resolve Unknown -- the ambiguous-id
    // precedence (checked BEFORE the graph-node lookup) must dominate even
    // a genuinely Unreachable memoized node for one of the id's own
    // declarations.
    let quest_text = "---\nkind: quest\n---\n<quest id=\"deadQ\" start=\"true\">\n\
         <objective id=\"o0\" done=\"true\"/>\n</quest>\n\
         <quest id=\"dupQ\" start=\"true\" follows=\"completed('deadQ')\">\n\
         <objective id=\"o1\" done=\"true\"/>\n</quest>\n\
         <quest id=\"dupQ\" start=\"true\">\n\
         <objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let scene_text = "---\nkind: scene\ncharacter: s\nseason: 1\nepisode: 1\nafter: 'completed(\"dupQ\")'\n---\n## Shot 1.\n@s: hi\n";
    let docs = docs_for(&[("quests.lute", quest_text), ("scene.lute", scene_text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let ambiguous = ambiguous_quest_ids(&docs.views());
    assert_eq!(
        ambiguous,
        ["dupQ".to_string()].into_iter().collect::<BTreeSet<_>>()
    );
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");

    let unreachable_quests: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (reach, r_diags) = check_reachability(&g, &quest_ids, &ambiguous, &unreachable_quests);

    // `dupQ`'s own opted-in graph node IS genuinely Unreachable structurally.
    assert_eq!(
        reach.get(&NodeId::Quest("dupQ".to_string())),
        Some(&Reachability::Unreachable)
    );
    // But a DIFFERENT formula's `completed("dupQ")` reference must still
    // read Unknown -- the ambiguity dominates over the graph-node lookup.
    let scene_node = NodeId::Scene("s.s01ep01".to_string());
    assert_eq!(
        reach.get(&scene_node),
        Some(&Reachability::Unknown),
        "an ambiguous id's completed() reference must stay Unknown even when its OWN node is graph-dead"
    );
    assert_eq!(
        r_diags
            .iter()
            .filter(|(_, d)| d.code == "E-CONN-UNREACHABLE")
            .count(),
        1,
        "only dupQ's own opted-in node may earn E-CONN-UNREACHABLE, never the scene: {r_diags:?}"
    );
}

// ---------------------------------------------------------------------
// T7 / dsl 0.20.0: the fact envelope + relational guard pass (dsl 0.4.0
// §4.2/§B, 0.20.0 §3/§5) -- wired into the SAME by_root pipeline
// `lute-cli::run_check_project` runs (reachability -> `live_assert_sites`
// -> `MaySet` -> `compute_must` -> `check_fact_guards`), reproduced here so the connectivity
// layer's own test suite covers the full project-wide wiring without
// depending on the `lute-cli` binary.
// ---------------------------------------------------------------------

use lute_check::{CheckResult, fold_env, resolve_components, resolve_imports};
use lute_core_span::{Diagnostic, Span};
use lute_manifest::project::{load_project, project_providers, resolve_document_snapshot};
use lute_manifest::snapshot::CapabilitySnapshot;
use std::collections::BTreeMap;

/// Build a `CheckInput` for a REAL file on disk, resolving `uses:`/
/// `extends:`/`components:` against its own directory and (optionally) a
/// project root -- mirrors `lute-cli`'s `build_input` exactly (project +
/// provider + import resolution), the ONLY way to exercise a genuine
/// schema-imported `RelVocab` (a plain in-memory `docs_for` never resolves
/// `uses:`).
fn build_project_input(file: &PathBuf, project_dir: Option<&std::path::Path>) -> CheckInput {
    let text =
        std::fs::read_to_string(file).unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
    let project = project_dir.and_then(|d| load_project(d).ok().flatten());
    let providers = project_providers(project.as_ref());
    let (doc, _) = lute_syntax::parse(&text);
    let (meta0, _) = parse_meta(&doc.meta, &CapabilitySnapshot::default());
    let (snapshot, _rdiags) =
        resolve_document_snapshot(project.as_ref(), meta0.profile.as_deref(), &meta0.plugins);
    let base = file.parent().unwrap_or_else(|| std::path::Path::new("."));
    let imports = resolve_imports(base, &meta0.uses, &meta0.extends, doc.meta.span);
    let components = resolve_components(base, &meta0.components, doc.meta.span);
    CheckInput::new(
        text,
        file.display().to_string(),
        Mode::Ci,
        lute_check::InputSources::from_parts(
            snapshot,
            providers,
            imports,
            components,
            Default::default(),
        ),
    )
}

fn parse_meta(
    meta: &lute_syntax::ast::Meta,
    snapshot: &CapabilitySnapshot,
) -> (lute_check::TypedMeta, Vec<Diagnostic>) {
    lute_check::parse_meta(meta, snapshot)
}

/// Reproduce `run_check_project`'s by_root T3-T7 pipeline over an explicit
/// `(path, CheckInput)` list (all ONE resolved root) and return the
/// project-wide diagnostics the fact-envelope guard pass and the scalar
/// envelope contribute.
fn run_producible_pipeline(files: Vec<(PathBuf, CheckInput)>) -> Vec<(PathBuf, Diagnostic)> {
    let mut raw_docs: Vec<(PathBuf, lute_syntax::ast::Document)> = Vec::new();
    let mut foldeds: Vec<lute_check::FoldedEnv> = Vec::new();
    let mut file_results: Vec<(PathBuf, CheckResult)> = Vec::new();
    for (path, input) in &files {
        let (doc, _) = lute_syntax::parse(&input.text);
        let (folded, _, _) = fold_env(&doc, input);
        foldeds.push(folded);
        let result = check(input);
        file_results.push((path.clone(), result));
        raw_docs.push((path.clone(), doc));
    }
    let docs = ProjectDocs::parse(raw_docs, &EMPTY_SNAPSHOT);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (conn_graph, _cycle_diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    let unreachable_quests = unreachable_quest_ids(&docs.views(), &file_results);
    let ambiguous_quests = ambiguous_quest_ids(&docs.views());
    let (reach, _reach_diags) = check_reachability(
        &conn_graph,
        &quest_ids,
        &ambiguous_quests,
        &unreachable_quests,
    );
    let mut root_vocab = lute_check::RootVocab::default();
    for folded in &foldeds {
        root_vocab.add(&folded.env.rel_vocab, &folded.env.domains);
    }
    let doc_views = docs.views();
    let live_facts = lute_check::connectivity::live_assert_sites(
        &doc_views,
        &reach,
        &ambiguous_quests,
        &unreachable_quests,
        &Default::default(),
    )
    .into_iter()
    .flat_map(|(_, a)| root_vocab.asserted_facts(&a));
    let may = lute_check::MaySet::build(
        &root_vocab,
        live_facts,
        &lute_check::stable_seeds(&docs.views(), &root_vocab),
    );
    let folded_refs: Vec<&lute_check::FoldedEnv> = foldeds.iter().collect();
    let must =
        lute_check::compute_must(&docs.views(), &folded_refs, &conn_graph, &root_vocab, &may);
    let fact_env = lute_check::FactEnv::new(may, must.slots);
    let views = docs.views();
    let between = lute_check::gates::Interleaving::of(&views, &folded_refs);
    let mut out = Vec::new();
    for (idx, (path, doc)) in docs.documents().iter().enumerate() {
        let reported = &file_results[idx].1.diagnostics;
        let guards =
            lute_check::check_fact_guards(path, doc, &foldeds[idx], &fact_env, &between, reported);
        for d in guards {
            out.push((path.clone(), d));
        }
    }

    // T8-T11: connectivity envelope (dsl §4.3), wired the SAME way T11
    // wires it into `lute-cli::run_check_project`'s by_root loop --
    // `PerDocEffects` populated from T8 (per-scene guaranteed/
    // possible_writes, recomputed here from THIS root's own docs+resolved
    // schema) and T9 (per-quest writes_on_complete, EVERY resolved quest
    // incl. empty-write, ambiguous ids omitted); `d` = project-resolved
    // `run.*`/`user.*` schema-default set; `propagate` -> `check_envelope`.
    let mut per_doc = lute_check::envelope::PerDocEffects::default();
    let mut d: BTreeSet<String> = BTreeSet::new();
    let mut reads_per_scene: BTreeMap<String, Vec<(String, Span)>> = BTreeMap::new();
    for (idx, (_path, doc)) in docs.documents().iter().enumerate() {
        let folded = &foldeds[idx];
        d.extend(lute_check::envelope::schema_defaults(&folded.env.state));
        for quest in &doc.quests {
            if quest.id.is_empty() || ambiguous_quests.contains(&quest.id) {
                continue;
            }
            per_doc.quest_writes_on_complete.insert(
                quest.id.clone(),
                lute_check::envelope::writes_on_complete(quest, &folded.env.state),
            );
            if let Some((tier, _)) = &quest.tier {
                per_doc.quest_tiers.insert(quest.id.clone(), tier.clone());
            }
        }
    }
    for (key, occurrences) in &key_set {
        let Some((scene_path, _)) = occurrences.first() else {
            continue;
        };
        let Some(idx) = docs.documents().iter().position(|(p, _)| p == scene_path) else {
            continue;
        };
        let (_, doc) = &docs.documents()[idx];
        let folded = &foldeds[idx];
        let all_nodes: Vec<lute_syntax::ast::Node> = doc
            .sections
            .iter()
            .flat_map(|s| s.body.iter().cloned())
            .collect();
        let scope = lute_check::defassign::Scope::of(folded);
        let beat_when = folded.typed.beat.as_ref().and_then(|b| b.when.as_ref());
        let (_diags, assigned, reads) =
            lute_check::check_definite_assignment(&all_nodes, &scope, beat_when);
        // T4.4/T4.6 carry-forward parity (dsl §7 soundness invariant), same
        // fix as `lute-cli::run_check_project`'s T11 wiring: a read whose
        // span is a domain-exhaustive `<match>` subject never earns a
        // per-file `E-MAYBE-UNSET` standalone (`check.rs`'s
        // `suppress_exhaustive_subject_reads`), so it must never be
        // reclassified as entry-dependent here either.
        let exhaustive_spans =
            lute_check::defassign::exhaustive_match_subject_spans(&all_nodes, &scope);
        let reads: Vec<(String, Span)> = reads
            .into_iter()
            .filter(|(_, span)| {
                !exhaustive_spans
                    .iter()
                    .any(|s| s.byte_start == span.byte_start && s.byte_end == span.byte_end)
            })
            .collect();
        per_doc.scene.insert(
            key.clone(),
            (
                lute_check::envelope::guaranteed(&assigned),
                lute_check::envelope::possible_writes(&all_nodes),
            ),
        );
        reads_per_scene.insert(key.clone(), reads);
    }
    let (envs, tainted) = lute_check::envelope::propagate(&conn_graph, &per_doc);
    for (path, diag) in lute_check::envelope::check_envelope(
        &conn_graph,
        &envs,
        &d,
        &tainted,
        &reads_per_scene,
        &Default::default(),
        &Default::default(),
    ) {
        out.push((path, diag));
    }

    out
}

/// Real files on disk under `project_dir` (real `uses:` resolution).
fn check_project_on_corpus(paths: &[&str], project_dir: &str) -> Vec<(PathBuf, Diagnostic)> {
    let project_dir = std::path::Path::new(project_dir);
    let files = paths
        .iter()
        .map(|p| {
            let path = PathBuf::from(*p);
            let input = build_project_input(&path, Some(project_dir));
            (path, input)
        })
        .collect();
    run_producible_pipeline(files)
}

/// In-memory fixture text, no project/`uses:` resolution (inline
/// `entities:`/`relations:`/`facts:`/`rules:` only) -- mirrors this file's
/// top-of-file `input_for` helper.
fn check_project_fixture(texts: &[(&str, &str)]) -> Vec<(PathBuf, Diagnostic)> {
    let files = texts
        .iter()
        .map(|(path, text)| (PathBuf::from(*path), input_for(text)))
        .collect();
    run_producible_pipeline(files)
}

// Canonical false-positive guard (spec §4.2's own worked counterexample):
// `docs/examples/quest-rescue-halsin.lute:31` gates
// `done="holds('canReach', ['player', 'grove'])"`; `canReach` is `derive: true`
// (`act1.schema.yaml:14`), derived from `atLocation`/`connected`, BOTH
// unconditionally `facts:`-seeded -- producible from load, independent of
// any episode. A naive `::assert`-site-only search would falsely kill this
// shipped, correct example (spec §4.2's own stated failure mode); the
// rule-dependency walk must not.
#[test]
fn derived_relation_seeded_via_facts_is_producible_no_false_positive() {
    let diags = check_project_on_corpus(
        &["../../docs/examples/quest-rescue-halsin.lute"],
        "../../docs/examples",
    );
    assert!(
        !diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "canReach is structurally producible (facts-seeded atLocation/connected feed its rule \
         closure) -- the halsin corpus objective must NEVER be flagged dead: {diags:?}"
    );
}

// The synthetic positive: a derived relation whose ONLY rule body needs a
// base relation with no `facts:` seed, not `reserved`, and no `::assert`
// site anywhere in the project -- structurally never producible, so an
// objective gated on it IS flagged.
#[test]
fn objective_on_never_producible_relation_is_dead() {
    let text = "---\nkind: quest\nentities:\n  c: { members: [ana] }\nrelations:\n  \
                neverSeeded: { args: [c], tier: run }\n  dead: { args: [c], derive: true }\n\
                rules:\n  - \"dead(X) :- neverSeeded(X)\"\n---\n\
                <quest id=\"q\" start=\"true\">\n\
                <objective id=\"o\" done=\"holds('dead', ['ana'])\"/>\n</quest>\n";
    let diags = check_project_fixture(&[("dead.lute", text)]);
    let hit = diags
        .iter()
        .find(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE");
    assert!(
        hit.is_some(),
        "an objective gated on a relation with no facts seed/reserved tier/assert site \
         anywhere in the project must be flagged provably dead: {diags:?}"
    );
    assert!(
        hit.unwrap()
            .1
            .message
            .contains("under your declared routes"),
        "a §4.2 diagnostic message MUST carry the verbatim declared-routes hedge (§2.6): {}",
        hit.unwrap().1.message
    );
}

// A relation with a `facts:` seed IS producible even with zero rules using
// it (base case (a), unconditional) -- an objective gated on it must NOT be
// flagged.
#[test]
fn objective_on_facts_seeded_base_relation_is_not_dead() {
    let text = "---\nkind: quest\nentities:\n  c: { members: [ana] }\nrelations:\n  \
                seeded: { args: [c], tier: run }\n\
                facts:\n  - \"seeded(ana)\"\n---\n\
                <quest id=\"q\" start=\"true\">\n\
                <objective id=\"o\" done=\"holds('seeded', ['ana'])\"/>\n</quest>\n";
    let diags = check_project_fixture(&[("seeded.lute", text)]);
    assert!(
        !diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "a facts:-seeded base relation is unconditionally producible: {diags:?}"
    );
}

// Reachability-gated assert-site base case (c): an `::assert{R(…)}` inside a
// node this root's own T6 pass PROVES `Unreachable` must NOT seed
// producibility -- that assert can never fire.
#[test]
fn assert_in_provably_unreachable_node_does_not_seed_producibility() {
    let text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n\
                ## Shot 1.\n::assert{ seen(a) }\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text)]);
    let mut reach = BTreeMap::new();
    reach.insert(
        NodeId::Scene("a.s01ep01".to_string()),
        Reachability::Unreachable,
    );
    let live = lute_check::connectivity::live_assert_relations(
        &docs.views(),
        &reach,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &Default::default(),
    );
    assert!(
        !live.contains("seen"),
        "an assert inside a PROVABLY Unreachable node must never seed producibility: {live:?}"
    );
}

// The critical corollary: an `Unknown` node (this pass cannot prove EITHER
// way) MUST still seed -- provable-only means only a PROVEN `Unreachable`
// excludes; excluding `Unknown` would risk a false-dead claim on a node
// that may well be reachable at runtime.
#[test]
fn assert_in_unknown_node_still_seeds_producibility() {
    let text = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n\
                ## Shot 1.\n::assert{ seen(a) }\n@a: hi\n";
    let docs = docs_for(&[("a.lute", text)]);
    let mut reach = BTreeMap::new();
    reach.insert(
        NodeId::Scene("a.s01ep01".to_string()),
        Reachability::Unknown,
    );
    let live = lute_check::connectivity::live_assert_relations(
        &docs.views(),
        &reach,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &Default::default(),
    );
    assert!(
        live.contains("seen"),
        "an assert inside an Unknown node must still seed producibility (provable-only, never a \
         false-dead claim): {live:?}"
    );
}

// A quest-body `::assert` mirrors the same reachability gate through the
// quest-lifecycle `unreachable_quests` set, not the graph `reach` map.
#[test]
fn assert_in_lifecycle_unreachable_quest_does_not_seed_producibility() {
    let text = "---\nkind: quest\n---\n<quest id=\"q\" start=\"true\">\n\
                <on event=\"questActive\">\n::assert{ seen(a) }\n</on>\n\
                <objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("q.lute", text)]);
    let unreachable: BTreeSet<String> = ["q".to_string()].into_iter().collect();
    let live = lute_check::connectivity::live_assert_relations(
        &docs.views(),
        &BTreeMap::new(),
        &BTreeSet::new(),
        &unreachable,
        &Default::default(),
    );
    assert!(
        !live.contains("seen"),
        "an assert inside a quest-lifecycle-dead (E-QUEST-UNREACHABLE) quest must never seed \
         producibility: {live:?}"
    );
}

// ---------------------------------------------------------------------
// Relational verdicts compose through the EXISTING decide() R1-R5 (a
// never-producible fact query decides `false`/`0` under the fact envelope)
// -- NOT a top-level-only or naive nested-scan match. Each case below is a
// worked example from the algorithm's own contract.
// ---------------------------------------------------------------------

fn dead_relation_fixture(done: &str) -> String {
    format!(
        "---\nkind: quest\nentities:\n  c: {{ members: [ana] }}\nrelations:\n  \
         neverSeeded: {{ args: [c], tier: run }}\n  live: {{ args: [c], tier: run }}\n\
         facts:\n  - \"live(ana)\"\n---\n\
         <quest id=\"q\" start=\"true\">\n\
         <objective id=\"o\" done=\"{done}\"/>\n</quest>\n"
    )
}

// `count('deadR', ['_']) > 0` -- decides to `0 > 0` -- decides false -- DEAD.
// A top-level-only match would MISS this (the top-level node is `_>_`, not
// a bare fact-query call).
#[test]
fn count_comparison_greater_than_zero_over_dead_relation_is_dead() {
    let text = dead_relation_fixture("count('neverSeeded', ['ana']) > 0");
    let diags = check_project_fixture(&[("count_gt.lute", text.as_str())]);
    assert!(
        diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "count('deadR', ['_']) > 0 decides to 0 > 0 -- provably false -- must be flagged: {diags:?}"
    );
}

// `count('deadR', ['_']) >= 0` -- decides to `0 >= 0` -- decides TRUE -- the
// SAME dead relation, a DIFFERENT comparison, is fine: never flagged. This
// is exactly why deciding through `decide()` (not a nested "any dead call" scan)
// is required for soundness.
#[test]
fn count_comparison_greater_equal_zero_over_dead_relation_is_not_dead() {
    let text = dead_relation_fixture("count('neverSeeded', ['ana']) >= 0");
    let diags = check_project_fixture(&[("count_gte.lute", text.as_str())]);
    assert!(
        !diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "count('deadR', ['_']) >= 0 decides to 0 >= 0 -- provably TRUE, not dead: {diags:?}"
    );
}

// `holds('deadR', ['_']) && x` -- AND short-circuits to false regardless of `x` --
// DEAD.
#[test]
fn and_with_dead_relation_short_circuits_dead() {
    let text = dead_relation_fixture("holds('neverSeeded', ['ana']) && holds('live', ['ana'])");
    let diags = check_project_fixture(&[("and_dead.lute", text.as_str())]);
    assert!(
        diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "holds('deadR', ['_']) && holds('live', ['_']) decides to false && Undecided -- AND short-circuits \
         to false -- must be flagged: {diags:?}"
    );
}

// `holds('deadR', ['_']) || holds('live', ['_'])` -- OR never proves false from one dead
// arm -- NOT dead. The naive "any nested dead call" scan would wrongly
// flag this.
#[test]
fn or_with_one_live_relation_is_not_dead() {
    let text = dead_relation_fixture("holds('neverSeeded', ['ana']) || holds('live', ['ana'])");
    let diags = check_project_fixture(&[("or_live.lute", text.as_str())]);
    assert!(
        !diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "holds('deadR', ['_']) || holds('live', ['_']) decides to false || Undecided -- OR never proves \
         false from one dead arm -- must NOT be flagged: {diags:?}"
    );
}

// `holds('deadR', ['_']) || holds('unknownR', ['_'])` -- `unknownR` is UNDECLARED (never
// decided, stays Undecided per R5) -- OR still can't prove false -- NOT
// dead.
#[test]
fn or_with_one_undeclared_relation_is_not_dead() {
    let text = dead_relation_fixture("holds('neverSeeded', ['ana']) || holds('unknownR', ['ana'])");
    let diags = check_project_fixture(&[("or_unknown.lute", text.as_str())]);
    assert!(
        !diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "holds('deadR', ['_']) || holds('unknownR', ['_']) -- unknownR stays Undecided -- OR can't prove false: \
         {diags:?}"
    );
}

// ---------------------------------------------------------------------
// Relational-cause emission gating (connectivity T7 review, RevT7 P2): the
// project guard pass (`check_fact_guards`) emits a relational
// `E-OBJECTIVE-UNSATISFIABLE` ONLY when the fact envelope is LOAD-BEARING
// for the false result -- the guard does not ALREADY decide false without
// it. Otherwise a non-relational cause (or nothing at all) owns the
// objective and the relational cause must stay silent (dsl 0.4.0 §5.3/§4.2:
// one diagnostic per objective, naming whichever standalone cause holds --
// never a duplicate).
// ---------------------------------------------------------------------

// `done="false"` has NO fact-query anywhere in it -- it decides false with
// or without the fact envelope, so the relational pass must stay silent
// (the ordinary per-file reachability pass already owns dead-literal
// `done`, out of scope for `check_project_fixture`, which only collects
// project-pass output).
#[test]
fn literal_false_done_has_no_dead_relation_liveness_scan_stays_silent() {
    let text = dead_relation_fixture("false");
    let diags = check_project_fixture(&[("literal_false.lute", text.as_str())]);
    assert!(
        !diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "done=\"false\" has no fact-query -- the per-file pass owns it, the relational pass \
         must not emit a duplicate: {diags:?}"
    );
}

// `done="0 > 1"` -- same shape as above with a numeric comparison instead
// of a bare literal: still no fact-query anywhere.
#[test]
fn numeric_literal_comparison_done_has_no_dead_relation_liveness_scan_stays_silent() {
    let text = dead_relation_fixture("0 > 1");
    let diags = check_project_fixture(&[("numeric_false.lute", text.as_str())]);
    assert!(
        !diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "done=\"0 > 1\" has no fact-query -- the per-file pass owns it, the relational pass \
         must not emit a duplicate: {diags:?}"
    );
}

// `done="holds('deadR', ['_'])"` alone -- without the fact envelope `decide()` is
// `Undecided` (R5); with it the query decides false. The envelope is the
// ONLY reason the guard flips to false -- load-bearing -- and the pass must
// emit.
#[test]
fn pure_dead_relation_guard_is_load_bearing_and_emits() {
    let text = dead_relation_fixture("holds('neverSeeded', ['ana'])");
    let diags = check_project_fixture(&[("pure_dead.lute", text.as_str())]);
    assert!(
        diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "holds('deadR', ['_']) alone -- Undecided without facts, false with them -- the fact envelope is \
         load-bearing -- must be flagged: {diags:?}"
    );
}

// `done="false && holds('deadR', ['_'])"` -- the literal `false` alone already
// decides the guard false via AND short-circuit (`decide()`'s R4) without
// the fact envelope -- the dead relation is NOT load-bearing. The relational
// pass must stay silent; the ordinary per-file reachability pass
// (`check_objective_reach`) already proves the SAME objective dead for the
// non-relational reason. Exactly ONE unsatisfiable-family diagnostic must
// land on this objective total -- never a relational duplicate.
#[test]
fn false_and_dead_relation_relational_cause_suppressed_non_relational_owns_it() {
    let text = dead_relation_fixture("false && holds('neverSeeded', ['ana'])");
    let ordinary = check(&input_for(&text)).diagnostics;
    let liveness = check_project_fixture(&[("false_and_dead.lute", text.as_str())]);
    let ordinary_unsat = ordinary
        .iter()
        .filter(|d| d.code == "E-OBJECTIVE-UNSATISFIABLE")
        .count();
    let liveness_unsat = liveness
        .iter()
        .filter(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE")
        .count();
    assert_eq!(
        ordinary_unsat, 1,
        "the ordinary per-file reachability pass must independently prove `false && holds('deadR', ['_'])` \
         dead via decide_slot's AND short-circuit on the raw guard: {ordinary:?}"
    );
    assert_eq!(
        liveness_unsat, 0,
        "the relational pass must stay silent here -- the guard already decides false without \
         the fact envelope via the `false` literal, so the relational cause is NOT \
         load-bearing: {liveness:?}"
    );
    assert_eq!(
        ordinary_unsat + liveness_unsat,
        1,
        "exactly ONE unsatisfiable-family diagnostic total on this objective -- never a \
         relational duplicate of the non-relational cause: {ordinary:?} / {liveness:?}"
    );
}

// ---------------------------------------------------------------------
// `producible()` positive-atom soundness (RevT7-missed false positive): a
// derived rule's body atom naming an ENTITY KIND (not a declared relation)
// must be treated as conservatively SATISFIABLE, same discipline as
// `Neg`/`Guard`/`Cmp`. `datalog_check::predicate_edges` deliberately
// excludes entity-kind (and undeclared) body predicates from the
// dependency graph (spec §7.2) -- `producible()` must mirror that
// exclusion, never silently treat an absent-from-`result` kind atom as
// `false`.
// ---------------------------------------------------------------------

fn kind_bodied_rule_fixture(done: &str) -> String {
    format!(
        "---\nkind: quest\nentities:\n  c: {{ members: [ana] }}\nrelations:\n  \
         viaKind: {{ args: [c], derive: true }}\nrules:\n  - \"viaKind(X) :- c(X)\"\n---\n\
         <quest id=\"q\" start=\"true\">\n\
         <objective id=\"o\" done=\"{done}\"/>\n</quest>\n"
    )
}

// `viaKind(X) :- c(X)` -- `c` is an ENTITY KIND, never a declared relation,
// so it is never seeded into `producible()`'s fixpoint `result` map. Before
// the fix, `result.get("c").unwrap_or(false)` silently defaulted to
// `false`, making the clause unsatisfiable and `viaKind` permanently
// non-producible -- a real false positive (a kind can have runtime
// members with no author-side "producer" signal at all). An
// `<objective done="holds('viaKind', ['ana'])">` must NOT be flagged dead.
#[test]
fn entity_kind_bodied_rule_relation_is_producible_no_false_positive() {
    let text = kind_bodied_rule_fixture("holds('viaKind', ['ana'])");
    let diags = check_project_fixture(&[("kind_rule.lute", text.as_str())]);
    assert!(
        !diags
            .iter()
            .any(|(_, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE"),
        "viaKind(X) :- c(X) with `c` an entity KIND (not a relation) must not be treated as a \
         dead body atom -- producible() must default an undeclared-as-relation positive atom \
         (kind or unknown) to conservatively-satisfiable, never false: {diags:?}"
    );
}

// ---------------------------------------------------------------------
// Connectivity T11: `E-STATE-MAYBE-UNAVAILABLE` envelope diagnostic (dsl
// §4.3) -- wired into the SAME `run_producible_pipeline` T8-T11 block
// above (PerDocEffects from T8/T9, `propagate`, `check_envelope`).
// ---------------------------------------------------------------------

use lute_check::envelope::E_STATE_MAYBE_UNAVAILABLE;
use lute_core_span::Severity;

#[test]
fn read_never_set_on_any_route_errors() {
    // `x` declares `after: visited("y.s01ep01")`; `y` (the ONLY predecessor
    // route) never sets `run.z` anywhere, and `run.z` carries no schema
    // default -- no declared route ever sets it before `x`, so the read
    // must earn `E-STATE-MAYBE-UNAVAILABLE` at ERROR grade, by default.
    let y =
        "---\nkind: scene\ncharacter: y\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n";
    let x = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nafter: 'visited(\"y.s01ep01\")'\nstate:\n  run.z: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n::set{run.out = run.z}\n";
    let res = check_project_fixture(&[("y.lute", y), ("x.lute", x)]);
    let (_p, d) = res
        .iter()
        .find(|(_p, d)| d.code == E_STATE_MAYBE_UNAVAILABLE)
        .unwrap_or_else(|| panic!("expected E-STATE-MAYBE-UNAVAILABLE, got {res:?}"));
    assert_eq!(d.severity, Severity::Error);
    assert!(
        d.message.contains("under your declared routes"),
        "message must carry the qualifier verbatim, got: {}",
        d.message
    );
    // No route writes it, so a new run is not why; each fix named keeps it.
    for fix in ["`has(run.z)`", "`default:`", "completed('<quest>')"] {
        assert!(d.message.contains(fix), "{fix}: {}", d.message);
    }
    assert!(!d.message.contains("new run"), "{}", d.message);
}

/// dsl 0.27.0 (round-5 T3-21): the project envelope's error names the fix.
#[test]
fn maybe_unavailable_names_after_as_the_fix() {
    let y =
        "---\nkind: scene\ncharacter: yf\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n";
    let x = "---\nkind: scene\ncharacter: xf\nseason: 1\nepisode: 1\nafter: 'visited(\"yf.s01ep01\")'\nstate:\n  user.z: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n::set{run.out = user.z}\n";
    let res = check_project_fixture(&[("yf.lute", y), ("xf.lute", x)]);
    let (_p, d) = res
        .iter()
        .find(|(_p, d)| d.code == E_STATE_MAYBE_UNAVAILABLE)
        .unwrap_or_else(|| panic!("expected E-STATE-MAYBE-UNAVAILABLE, got {res:?}"));
    assert!(d.message.contains("add an `after:`"), "{}", d.message);
}

/// dsl 0.27.0 (round-5 T3-21): single-file `check` cannot see the scene an
/// `after:` orders before this one, so its `E-MAYBE-UNSET` on a `run.*`
/// path this file never sets says whole-project `check` decides it. A file with
/// no `after:`/`on:`, or one that sets the path itself, gets no such hint.
#[test]
fn single_file_maybe_unset_points_at_whole_project_check_for_ordered_scenes() {
    let hint = "whole-project `lute check`";
    let scene = |meta: &str, body: &str| {
        format!(
            "---\nkind: scene\nid: late\n{meta}state:\n  user.exam: {{ type: {{ enum: [passed, failed] }} }}\n\
             ---\n## Shot 1.\n{body}@narrator: You {{{{user.exam}}}}.\n"
        )
    };
    let maybe_unset = |text: &str| -> Vec<String> {
        check(&input_for(text))
            .diagnostics
            .into_iter()
            .filter(|d| d.code == "E-MAYBE-UNSET")
            .map(|d| d.message)
            .collect()
    };
    for meta in ["after: \"visited('early')\"\n", "on: chapter\n"] {
        let msgs = maybe_unset(&scene(meta, ""));
        assert_eq!(msgs.len(), 1, "{meta}: {msgs:?}");
        assert!(msgs[0].contains(hint), "{meta}: {}", msgs[0]);
    }
    let msgs = maybe_unset(&scene("", ""));
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(!msgs[0].contains(hint), "no `after:`/`on:`: {}", msgs[0]);
    // Set here on one route only: still maybe-unset, but a local matter.
    let branch = "<branch id=\"b\">\n<choice id=\"p\" text=\"Pass\">\n\
                  ::set{user.exam = 'passed'}\n</choice>\n\
                  <choice id=\"q\" text=\"Quit\">\n@narrator: no.\n</choice>\n</branch>\n";
    let msgs = maybe_unset(&scene("after: \"visited('early')\"\n", branch));
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(!msgs[0].contains(hint), "written in this file: {}", msgs[0]);
    // A `run.*` path no `after:` scene can guarantee: a new run clears it.
    let run = scene("after: \"visited('early')\"\n", "").replace("user.exam", "run.exam");
    let msgs = maybe_unset(&run);
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(!msgs[0].contains(hint), "{}", msgs[0]);
}

#[test]
fn read_set_on_all_routes_is_clean() {
    // Same shape as above, but `y` (the ONLY predecessor route)
    // unconditionally sets `user.z` -- `user.z` is guaranteed at `x`, so the
    // read must be clean.
    let y = "---\nkind: scene\ncharacter: y2\nseason: 1\nepisode: 1\nstate:\n  user.z: { type: int }\n---\n## Shot 1.\n::set{user.z = 1}\n";
    let x = "---\nkind: scene\ncharacter: x2\nseason: 1\nepisode: 1\nafter: 'visited(\"y2.s01ep01\")'\nstate:\n  user.z: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n::set{run.out = user.z}\n";
    let res = check_project_fixture(&[("y2.lute", y), ("x2.lute", x)]);
    assert!(
        !res.iter()
            .any(|(_p, d)| d.code == E_STATE_MAYBE_UNAVAILABLE),
        "user.z is guaranteed on the only declared route, must not flag: {res:?}"
    );
}

#[test]
fn standalone_clean_file_not_newly_errored() {
    // Soundness invariant (dsl §7): `x3` LOCALLY writes `run.q` before
    // reading it -- `check_definite_assignment` proves it assigned, so
    // single-file `check()` is clean. The declared `after` route (`y3`,
    // which never sets `run.q`) would make `run.q` unavailable from the
    // PROJECT's entry-state perspective -- but that read is satisfied
    // LOCALLY, so it must never be reclassified against `x3`'s `Env` at
    // project scope. whole-project `check` must NOT newly error a file
    // single-file `check` reports clean.
    let y3 =
        "---\nkind: scene\ncharacter: y3\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n";
    let x3_text = "---\nkind: scene\ncharacter: x3\nseason: 1\nepisode: 1\nafter: 'visited(\"y3.s01ep01\")'\nstate:\n  run.q: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n::set{run.q = 5}\n::set{run.out = run.q}\n";

    let single = check(&input_for(x3_text));
    assert!(
        single
            .diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "x3 must check clean standalone: {:?}",
        single.diagnostics
    );

    let proj = check_project_fixture(&[("y3.lute", y3), ("x3.lute", x3_text)]);
    assert!(
        !proj
            .iter()
            .any(|(_p, d)| d.code == E_STATE_MAYBE_UNAVAILABLE),
        "a locally-proven read must never be reclassified against the project envelope: {proj:?}"
    );
}

#[test]
fn tainted_node_via_unresolvable_visited_target_skips_envelope_diagnostic() {
    // `x4`'s `after` references `visited("ghost.s01ep01")` -- no such scene
    // exists anywhere in the project, so `x4` is TAINTED (`propagate`'s own
    // taint set: an unresolvable atom target). `run.z` is never set
    // anywhere and carries no default -- a clear "unavailable" read if
    // `x4` had a trustworthy `Env` -- but a tainted node's `Env` is a
    // `D`/`D` placeholder, never a real bound: `check_envelope` MUST emit
    // NO diagnostic for reads at a tainted node, provable-only.
    let x4 = "---\nkind: scene\ncharacter: x4\nseason: 1\nepisode: 1\nafter: 'visited(\"ghost.s01ep01\")'\nstate:\n  run.z: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n::set{run.out = run.z}\n";
    let res = check_project_fixture(&[("x4.lute", x4)]);
    assert!(
        !res.iter()
            .any(|(_p, d)| d.code == E_STATE_MAYBE_UNAVAILABLE),
        "a tainted node's unreliable Env must never seed E-STATE-MAYBE-UNAVAILABLE: {res:?}"
    );
}

#[test]
fn possible_not_guaranteed_is_warning_grade_and_worded() {
    // `x5`'s `after` is `visited("a.s01ep01") || visited("b.s01ep01")`: `a`
    // unconditionally sets `user.z`, `b` never does -- `user.z` is POSSIBLE
    // (set on some declared route) but NOT GUARANTEED (not on every route)
    // at `x5`. Warning grade, still carries the wording qualifier verbatim
    // (dsl §2.6/§7) even though it is default-suppressed from the errors
    // surface.
    let a = "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\nstate:\n  user.z: { type: int }\n---\n## Shot 1.\n::set{user.z = 1}\n";
    let b =
        "---\nkind: scene\ncharacter: b\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n";
    let x5 = "---\nkind: scene\ncharacter: x5\nseason: 1\nepisode: 1\nafter: 'visited(\"a.s01ep01\") || visited(\"b.s01ep01\")'\nstate:\n  user.z: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n::set{run.out = user.z}\n";
    let res = check_project_fixture(&[("a.lute", a), ("b.lute", b), ("x5.lute", x5)]);
    let (_p, d) = res
        .iter()
        .find(|(_p, d)| d.code == E_STATE_MAYBE_UNAVAILABLE)
        .unwrap_or_else(|| {
            panic!("expected a warning-grade E-STATE-MAYBE-UNAVAILABLE, got {res:?}")
        });
    assert_eq!(
        d.severity,
        Severity::Warning,
        "set on some but not all routes must be warning grade"
    );
    assert!(
        d.message.contains("under your declared routes"),
        "warning-grade message must carry the qualifier verbatim too, got: {}",
        d.message
    );
}

// ---------------------------------------------------------------------
// Connectivity T15 (dsl §7): soundness-invariant regression for the
// T4.4/T4.6 "domain-exhaustive `<match>` subject" exemption -- the exact
// real bug this task's corpus grounding surfaced and fixed
// (`docs/examples/showcase/episode01.lute`'s `run.sofaOutcome` read).
// `defassign::exhaustive_match_subject_spans` is now the SINGLE traversal
// BOTH `check.rs`'s `suppress_exhaustive_subject_reads` (standalone
// `check()`) AND connectivity T11/T14's project-envelope wiring
// (`lute-cli::main.rs::run_check_project`/`assemble_root_scenario`, and
// this file's own `run_producible_pipeline` above) consume -- one
// `is_exhaustive` determination, never two parallel Walker traversals
// that could drift.
// ---------------------------------------------------------------------

fn parsed_scene(text: &str) -> (Vec<lute_syntax::ast::Node>, lute_check::FoldedEnv) {
    let input = input_for(text);
    let (doc, _) = lute_syntax::parse(&input.text);
    let (folded, _, _) = fold_env(&doc, &input);
    let nodes: Vec<lute_syntax::ast::Node> = doc
        .sections
        .iter()
        .flat_map(|s| s.body.iter().cloned())
        .collect();
    (nodes, folded)
}

fn parsed_quest(text: &str) -> (Vec<lute_syntax::ast::Node>, lute_check::FoldedEnv) {
    let input = input_for(text);
    let (doc, _) = lute_syntax::parse(&input.text);
    let (folded, _, _) = fold_env(&doc, &input);
    let nodes: Vec<lute_syntax::ast::Node> = doc
        .quests
        .iter()
        .flat_map(|q| q.body.iter().cloned())
        .collect();
    (nodes, folded)
}

#[test]
fn exhaustive_match_subject_spans_recurses_into_nested_constructs() {
    // Each fixture plants exactly ONE domain-exhaustive `<match subject="run.x">`
    // (finite enum + `<otherwise>`) at increasing nesting depth -- proving
    // the span-collector recurses through every construct `check.rs`'s own
    // (former) `Walker::walk` traversal did, never a shallower one that
    // would silently reintroduce the soundness bug for a nested case.
    let m = "<match subject=\"run.x\">\n<when test=\"$ == 'a'\">\n@narrator: a\n</when>\n\
             <otherwise>\n@narrator: b\n</otherwise>\n</match>";

    let scene_of = |body: String| -> String {
        format!(
            "---\nkind: scene\ncharacter: nest\nseason: 1\nepisode: 1\nstate:\n  \
             run.x: {{ type: {{ enum: [a, b] }} }}\n---\n## Shot 1.\n{body}\n"
        )
    };
    let quest_of = |body: String| -> String {
        format!(
            "---\nkind: quest\nstate:\n  run.x: {{ type: {{ enum: [a, b] }} }}\n---\n\
             <quest id=\"q\">\n{body}\n</quest>\n"
        )
    };

    let top_level = scene_of(m.to_string());
    let in_branch = scene_of(format!(
        "<branch id=\"br\">\n<choice id=\"c\" text=\"go\">\n{m}\n</choice>\n</branch>"
    ));
    let in_hub = scene_of(format!(
        "<hub id=\"h\">\n<choice id=\"c\" text=\"go\">\n{m}\n</choice>\n</hub>"
    ));
    let in_on = quest_of(format!("<on event=\"questComplete\">\n{m}\n</on>"));
    let in_objective = quest_of(format!(
        "<objective id=\"o\" done=\"true\">\n{m}\n</objective>"
    ));

    for (label, nodes, folded) in [
        (
            "top-level",
            parsed_scene(&top_level).0,
            parsed_scene(&top_level).1,
        ),
        (
            "branch",
            parsed_scene(&in_branch).0,
            parsed_scene(&in_branch).1,
        ),
        ("hub", parsed_scene(&in_hub).0, parsed_scene(&in_hub).1),
        ("on", parsed_quest(&in_on).0, parsed_quest(&in_on).1),
        (
            "objective",
            parsed_quest(&in_objective).0,
            parsed_quest(&in_objective).1,
        ),
    ] {
        let spans = lute_check::defassign::exhaustive_match_subject_spans(
            &nodes,
            &lute_check::defassign::Scope::of(&folded),
        );
        assert_eq!(
            spans.len(),
            1,
            "{label}: expected exactly one exhaustive match subject span, got {spans:?}"
        );
    }
}

#[test]
fn envelope_soundness_exhaustive_match_subject_after_choice_record_stays_clean() {
    // The EXACT bug shape this task's corpus grounding found and fixed
    // (`showcase/episode01.lute`'s `run.sofaOutcome`), distinct from
    // `standalone_clean_file_not_newly_errored` above (which covers an
    // UNCONDITIONAL local `::set` before the read -- proven by
    // `intersect_all` directly, never touching the exhaustive-match
    // exemption at all): `x6` writes `run.pick` on ONLY ONE of two
    // unconditional `<branch>` choices via `into="run.pick"` (0.6.0 §2 record sugar)
    // (so `intersect_all` does NOT prove it guaranteed -- the OTHER choice
    // never writes it), then reads it as the subject of a
    // domain-exhaustive `<match subject="run.pick">` with `<otherwise>`
    // covering the unset case. `run.pick` has no schema default and is not
    // locally proven -- yet `check()`'s own T4.4/T4.6 exemption
    // (`suppress_exhaustive_subject_reads`, now sourced from
    // `exhaustive_match_subject_spans`) proves the match-consumed read
    // safe, so single-file `check` MUST be clean, and whole-project `check` MUST
    // NOT newly error it either (dsl §7 soundness invariant).
    let x6 = "---\nkind: scene\ncharacter: x6\nseason: 1\nepisode: 1\nstate:\n  \
              run.pick: { type: { enum: [warm, cold] } }\n---\n## Shot 1.\n\
              <branch id=\"br\">\n\
              <choice id=\"a\" text=\"warm\" into=\"run.pick\" value=\"warm\">\n\
              @narrator: chose warm\n\
              </choice>\n\
              <choice id=\"b\" text=\"skip\">\n\
              @narrator: skipped\n\
              </choice>\n\
              </branch>\n\
              <match subject=\"run.pick\">\n\
              <when test=\"$ == 'warm'\">\n\
              @narrator: warm result\n\
              </when>\n\
              <otherwise>\n\
              @narrator: no pick\n\
              </otherwise>\n\
              </match>\n";

    let single = check(&input_for(x6));
    assert!(
        single
            .diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "x6 must check clean standalone (T4.4/T4.6 exhaustive-match-subject exemption): {:?}",
        single.diagnostics
    );

    let proj = check_project_fixture(&[("x6.lute", x6)]);
    assert!(
        !proj
            .iter()
            .any(|(_p, d)| d.code == E_STATE_MAYBE_UNAVAILABLE),
        "a `<choice into>`-written path consumed by an exhaustive `<match>` subject must \
         never be reclassified against the project envelope: {proj:?}"
    );
}

// ---------------------------------------------------------------------
// Connectivity T15: wording lint (dsl §2.6:254-262). The verbatim "under
// your declared routes" qualifier is REQUIRED on §4.2/§4.3 route-class
// diagnostics -- `E-STATE-MAYBE-UNAVAILABLE` (§4.3, both severity grades)
// and the relational-liveness cause on `E-OBJECTIVE-UNSATISFIABLE` (§4.2)
// -- and is the SOLE named EXCEPTION for `E-CONN-UNREACHABLE` (§4.1,
// §2.6:260-262): a pure fact about the authored graph's own
// self-consistency, never a runtime claim, so it must carry NO hedge.
// ---------------------------------------------------------------------

#[test]
fn route_class_diagnostics_carry_declared_routes_qualifier_except_conn_unreachable() {
    // (1) E-STATE-MAYBE-UNAVAILABLE, error grade: `run.z` never set on the
    // only declared route.
    let y =
        "---\nkind: scene\ncharacter: wy\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n";
    let x = "---\nkind: scene\ncharacter: wx\nseason: 1\nepisode: 1\nafter: 'visited(\"wy.s01ep01\")'\nstate:\n  run.z: { type: int }\n  run.out: { type: int }\n---\n## Shot 1.\n::set{run.out = run.z}\n";
    let state_unavailable = check_project_fixture(&[("wy.lute", y), ("wx.lute", x)]);
    let state_diag = state_unavailable
        .iter()
        .find(|(_p, d)| d.code == E_STATE_MAYBE_UNAVAILABLE)
        .unwrap_or_else(|| panic!("expected E-STATE-MAYBE-UNAVAILABLE, got {state_unavailable:?}"));

    // (2) the relational-liveness cause on E-OBJECTIVE-UNSATISFIABLE: a
    // `holds('deadR', ['_'])` guard whose dead-relation substitution is load-bearing
    // (reused from `pure_dead_relation_guard_is_load_bearing_and_emits`'s
    // fixture shape).
    let relational_text = dead_relation_fixture("holds('neverSeeded', ['ana'])");
    let relational = check_project_fixture(&[("wrel.lute", relational_text.as_str())]);
    let relational_diag = relational
        .iter()
        .find(|(_p, d)| d.code == "E-OBJECTIVE-UNSATISFIABLE")
        .unwrap_or_else(|| {
            panic!("expected relational E-OBJECTIVE-UNSATISFIABLE, got {relational:?}")
        });

    // (3) E-CONN-UNREACHABLE: a node gated on a provably-dead quest --
    // §4.1, the SOLE hedge exception.
    let text_a = "---\nkind: scene\ncharacter: wa\nseason: 1\nepisode: 1\nafter: 'completed(\"deadQ\")'\n---\n## Shot 1.\n@narrator: hi\n";
    let docs = docs_for(&[("wa.lute", text_a)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (g, cycle_diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(cycle_diags.is_empty(), "unexpected diags: {cycle_diags:?}");
    let unreachable_quests: BTreeSet<String> = ["deadQ".to_string()].into_iter().collect();
    let (_reach, unreachable_diags) =
        check_reachability(&g, &quest_ids, &BTreeSet::new(), &unreachable_quests);
    let unreachable_diag = unreachable_diags
        .iter()
        .find(|(_, d)| d.code == "E-CONN-UNREACHABLE")
        .unwrap_or_else(|| panic!("expected E-CONN-UNREACHABLE, got {unreachable_diags:?}"));

    for (code, msg) in [
        (state_diag.1.code.as_str(), state_diag.1.message.as_str()),
        (
            relational_diag.1.code.as_str(),
            relational_diag.1.message.as_str(),
        ),
    ] {
        assert!(
            msg.contains("under your declared routes"),
            "{code} is a §4.2/§4.3 route-class diagnostic and MUST carry the verbatim \
             qualifier (dsl §2.6): {msg}"
        );
    }
    assert!(
        !unreachable_diag
            .1
            .message
            .contains("under your declared routes"),
        "E-CONN-UNREACHABLE is the SOLE named §2.6 exception -- it must NOT carry the hedge: {}",
        unreachable_diag.1.message
    );
    // Negative check (Part B, task brief): its wording must also never
    // read as an unconditional runtime claim -- it names only the
    // AUTHORED graph's own self-consistency.
    assert!(
        !unreachable_diag
            .1
            .message
            .to_lowercase()
            .contains("at runtime"),
        "E-CONN-UNREACHABLE must never phrase itself as a runtime claim: {}",
        unreachable_diag.1.message
    );
}

// --- lang 0.8.0: the `active(Q)` prerequisite atom ---

/// `q1` (plain, always-startable) -> `q2` gated on `active("q1")` -> `q3`
/// gated on `active("q2")`. `q2`/`q3` are graph nodes (they declare `after`);
/// `q1` is a plain leaf dependency. Every link is an `active` edge, and the
/// whole chain must come out `Reachable` with no diagnostic — an `active`
/// edge carries exactly the reachability weight a `completed` edge does.
#[test]
fn active_gated_three_node_chain_is_reachable() {
    let text = "---\nkind: quest\n---\n\
        <quest id=\"q1\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n\
        <quest id=\"q2\" start=\"true\" follows=\"active('q1')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n\
        <quest id=\"q3\" start=\"true\" follows=\"active('q2')\">\n<objective id=\"o3\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());

    let resolve = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    assert!(
        !resolve.iter().any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "every `active` target is a declared quest: {resolve:?}"
    );

    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(
        diags.is_empty(),
        "an acyclic active chain must be clean: {diags:?}"
    );

    let q2 = NodeId::Quest("q2".to_string());
    let q3 = NodeId::Quest("q3".to_string());
    assert_eq!(
        g.edges.get(&q2).cloned().unwrap_or_default(),
        [q3.clone()].into_iter().collect(),
        "active(\"q2\") must edge q2 -> q3 exactly as completed would"
    );
    assert_eq!(
        g.edge_kinds_for(&q2, &q3)
            .map(|k| k.iter().copied().collect::<Vec<_>>()),
        Some(vec![EdgeKind::Active]),
        "the q2 -> q3 edge must be tagged `active`"
    );

    let (reach, r_diags) = check_reachability(&g, &quest_ids, &BTreeSet::new(), &BTreeSet::new());
    assert_eq!(reach.get(&q2), Some(&Reachability::Reachable));
    assert_eq!(reach.get(&q3), Some(&Reachability::Reachable));
    assert!(
        r_diags.is_empty(),
        "unexpected reachability diags: {r_diags:?}"
    );
}

/// `pa` requires `active("pb")` and `pb` requires `active("pa")` — a cycle
/// running entirely through `active` edges. Cycle detection must be exactly
/// as strong as it is for `completed`/`visited`: `E-CONN-CYCLE`, and both
/// members dropped from `topo_order`.
#[test]
fn cycle_through_active_edges_is_conn_cycle() {
    let text = "---\nkind: quest\n---\n\
        <quest id=\"pa\" start=\"true\" follows=\"active('pb')\">\n<objective id=\"oa\" done=\"true\"/>\n</quest>\n\
        <quest id=\"pb\" start=\"true\" follows=\"active('pa')\">\n<objective id=\"ob\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(
        diags.iter().any(|(_, d)| d.code == "E-CONN-CYCLE"),
        "an `active`-only cycle must still be E-CONN-CYCLE: {diags:?}"
    );
    assert!(
        !g.topo_order.contains(&NodeId::Quest("pa".to_string()))
            && !g.topo_order.contains(&NodeId::Quest("pb".to_string())),
        "both cycle members must be excluded from topo_order: {:?}",
        g.topo_order
    );
}

/// `active` shares `completed`'s node namespace and its existence
/// requirement: an undeclared target is `E-CONN-UNKNOWN-NODE`, named as an
/// `active` reference (never mislabeled `completed`).
#[test]
fn active_on_an_undeclared_quest_is_unknown_node() {
    let text = "---\nkind: quest\n---\n\
        <quest id=\"q1\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n\
        <quest id=\"q2\" start=\"true\" follows=\"active('nope')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let res = resolve_nodes(&docs.views(), &key_set, &quest_ids);
    let hit = res
        .iter()
        .find(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE")
        .unwrap_or_else(|| panic!("expected E-CONN-UNKNOWN-NODE, got {res:?}"));
    assert!(
        hit.1.message.contains("`active`") && hit.1.message.contains("`nope`"),
        "the diagnostic must name the `active` atom and its target: {}",
        hit.1.message
    );
}

/// `active("q")` and `completed("q")` in ONE formula both land on the same
/// `NodeId::Quest("q")` — the edge must record BOTH kinds rather than
/// collapsing to whichever atom was flattened last.
#[test]
fn active_and_completed_on_one_target_record_both_edge_kinds() {
    let text = "---\nkind: quest\n---\n\
        <quest id=\"src\" start=\"true\" follows=\"active('leaf')\">\n<objective id=\"o0\" done=\"true\"/>\n</quest>\n\
        <quest id=\"leaf\" start=\"true\">\n<objective id=\"o1\" done=\"true\"/>\n</quest>\n\
        <quest id=\"dep\" start=\"true\" follows=\"active('src') || completed('src')\">\n<objective id=\"o2\" done=\"true\"/>\n</quest>\n";
    let docs = docs_for(&[("quests.lute", text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "unexpected diags: {diags:?}");
    let src = NodeId::Quest("src".to_string());
    let dep = NodeId::Quest("dep".to_string());
    assert_eq!(
        g.edge_kinds_for(&src, &dep)
            .map(|k| k.iter().copied().collect::<Vec<_>>()),
        Some(vec![EdgeKind::Completed, EdgeKind::Active]),
        "both atoms must be recorded on the single src -> dep edge"
    );
}

/// The envelope split (dsl §4.3, lang 0.8.0): after `completed(Q)` a consumer
/// may assume `Q`'s completion writes landed, so they are GUARANTEED; after
/// `active(Q)` only that `Q` started, so the SAME writes are merely POSSIBLE.
#[test]
fn active_envelope_is_strictly_weaker_than_completed() {
    use lute_check::connectivity::NodeInfo;
    use lute_check::envelope::{PerDocEffects, propagate};
    use lute_manifest::semantics::prereq::PrereqFormula;

    fn quest_node(id: &str, f: PrereqFormula) -> NodeInfo {
        NodeInfo {
            id: NodeId::Quest(id.to_string()),
            path: PathBuf::from("t.lute"),
            follows: lute_check::connectivity::FollowsDecl::Valid(f.clone()),
            prereq: PrereqState::Valid(f),
            span: Span {
                byte_start: 0,
                byte_end: 0,
                line: 1,
                column: 1,
                utf16_range: (0, 0),
            },
        }
    }

    let after_completed = quest_node("afterCompleted", PrereqFormula::Completed("w".to_string()));
    let after_active = quest_node("afterActive", PrereqFormula::Active("w".to_string()));
    let order = vec![after_completed.id.clone(), after_active.id.clone()];
    let g = lute_check::connectivity::ConnGraph {
        nodes: [after_completed, after_active]
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect(),
        topo_order: order,
        ..Default::default()
    };

    let mut per_doc = PerDocEffects::default();
    per_doc.quest_writes_on_complete.insert(
        "w".to_string(),
        ["run.flag".to_string()].into_iter().collect(),
    );
    // A run quest: a new run makes `completed(w)` false where it clears
    // `run.flag`, so the write stays guaranteed (0.50.0 §5.4).
    per_doc
        .quest_tiers
        .insert("w".to_string(), "run".to_string());

    let (envs, tainted) = propagate(&g, &per_doc);
    assert!(
        tainted.is_empty(),
        "both quest atoms resolve, so nothing may taint: {tainted:?}"
    );

    let strong = envs
        .get(&NodeId::Quest("afterCompleted".to_string()))
        .expect("memoized");
    assert!(
        strong.guaranteed.contains("run.flag"),
        "completed(Q) guarantees Q's completion writes"
    );
    assert!(strong.possible.contains("run.flag"));

    let weak = envs
        .get(&NodeId::Quest("afterActive".to_string()))
        .expect("memoized");
    assert!(
        !weak.guaranteed.contains("run.flag"),
        "active(Q) must NOT guarantee Q's completion writes: {:?}",
        weak.guaranteed
    );
    assert!(
        weak.possible.contains("run.flag"),
        "active(Q) must still admit Q's completion writes as POSSIBLE: {:?}",
        weak.possible
    );
}

/// The `MAX_FORMULA_ATOMS` guard counts `active` atoms exactly like the
/// others — widening the grammar must not open a hole in the complexity cap.
#[test]
fn oversized_active_only_formula_is_capped() {
    let clauses: Vec<String> = (0..300).map(|i| format!("active('q{i}')")).collect();
    let formula = clauses.join(" || ");
    let text = format!(
        "---\nkind: quest\n---\n<quest id=\"big\" start=\"true\" follows=\"{formula}\">\n\
         <objective id=\"o\" done=\"true\"/>\n</quest>\n"
    );
    let docs = docs_for(&[("quests.lute", &text)]);
    let key_set = scene_key_set(&docs.views());
    let quest_ids = quest_id_set(&docs.views());
    let (g, _diags) = assemble_graph(
        &docs.views(),
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    let (reach, r_diags) = check_reachability(&g, &quest_ids, &BTreeSet::new(), &BTreeSet::new());
    assert!(
        r_diags
            .iter()
            .any(|(_, d)| d.code == "E-CONN-FORMULA-TOO-COMPLEX"),
        "300 `active` atoms must trip the same cap: {r_diags:?}"
    );
    assert_eq!(
        reach.get(&NodeId::Quest("big".to_string())),
        Some(&Reachability::Unknown),
        "an over-cap formula must not be evaluated"
    );
}

/// 0.21.1 T3-8 (seven F3): one document whose frontmatter does not parse has
/// an unreadable id, so a `visited(K)` elsewhere cannot be judged unknown — it
/// may name that very document. The broken file already fails with
/// `E-META-PARSE`; the reference in a healthy file must not cascade into an
/// `E-CONN-UNKNOWN-NODE`. The control (same reference, every frontmatter
/// readable) still errors.
#[test]
fn an_unreadable_frontmatter_does_not_cascade_unknown_node_into_other_files() {
    let broken = "---\nkind: scene\nid: probe.bad\nwhen: 'run.day == 4 && run.slot == 'night''\n---\n## Shot 1.\n@a: hi\n";
    let referrer = "---\nkind: scene\nid: probe.ref\nafter: 'visited(\"probe.bad\")'\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("bad.lute", broken), ("ref.lute", referrer)]);
    let res = resolve_nodes(
        &docs.views(),
        &scene_key_set(&docs.views()),
        &quest_id_set(&docs.views()),
    );
    assert!(
        !res.iter().any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "no cascade from an unreadable frontmatter: {res:?}"
    );

    let docs = docs_for(&[("ref.lute", referrer)]);
    let res = resolve_nodes(
        &docs.views(),
        &scene_key_set(&docs.views()),
        &quest_id_set(&docs.views()),
    );
    assert!(
        res.iter().any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "with every id readable the miss is real: {res:?}"
    );
}

/// The per-file half of T3-8: after `E-META-PARSE` the document has no
/// environment, so its body is not semantically checked — no
/// `E-DOMAIN-UNKNOWN`/`E-UNDECLARED` consequences of the one real error.
#[test]
fn meta_parse_failure_stops_semantic_checks() {
    let text = "---\nkind: scene\nid: probe.bad\nwhen: 'run.day == 4 && run.slot == 'night''\n---\n\
                ## Shot 1.\n@ann{emotion=\"nonsense\"}: hi.\n::set{run.n = 1}\n";
    let codes: Vec<String> = check(&input_for(text))
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, vec!["E-META-PARSE".to_string()], "{codes:?}");
}

/// Round-5 T3-2: `E-META-PARSE` sat at `1:1` and quoted yaml_serde's line,
/// counted from the line after `---` (one short). It now anchors at the
/// offending character's real file line and column, and the two common
/// causes carry their fix: a quote nested in a same-quoted value, and a tab
/// in the indentation.
#[test]
fn meta_parse_error_is_anchored_at_the_file_line_with_a_fix() {
    let parse_error = |text: &str| {
        let ds = check(&input_for(text)).diagnostics;
        let d = ds
            .iter()
            .find(|d| d.code == "E-META-PARSE")
            .unwrap_or_else(|| panic!("{ds:?}"))
            .clone();
        (d.span.line, d.span.column, d.message)
    };

    let (line, col, msg) = parse_error(
        "---\nkind: scene\nid: s\ntitle: A title\npov: wren\n\
         when: \"run.suspicion == \"ruben\"\"\n---\n## One\n@narrator: Hello.\n",
    );
    assert_eq!((line, col), (6, 26), "{msg}");
    assert!(
        msg.contains(
            "use single quotes inside a double-quoted value — `when: \"run.suspicion == 'ruben'\"`"
        ),
        "{msg}"
    );
    assert!(
        !msg.contains("line 5"),
        "yaml_serde's own line is gone: {msg}"
    );

    let (line, _, msg) = parse_error(
        "---\nkind: scene\nid: probe.bad\nwhen: 'run.day == 4 && run.slot == 'night''\n---\n\
         ## Shot 1.\n@x: hi.\n",
    );
    assert_eq!(line, 4, "{msg}");
    assert!(
        msg.contains("`when: \"run.day == 4 && run.slot == 'night'\"`"),
        "{msg}"
    );

    let (line, col, msg) =
        parse_error("---\nkind: scene\nid: s\n\ttitle: A\n---\n## One\n@narrator: Hello.\n");
    assert_eq!((line, col), (4, 1), "{msg}");
    assert!(msg.contains("YAML indents with spaces, not tabs"), "{msg}");
}

/// FS-F15: an unterminated quote and `key:value` surface as a YAML error on
/// the NEXT line; the diagnostic sits at the slip itself and names the fix.
#[test]
fn meta_parse_error_names_a_slip_on_an_earlier_line() {
    let parse_error = |text: &str| {
        let ds = check(&input_for(text)).diagnostics;
        let d = ds
            .iter()
            .find(|d| d.code == "E-META-PARSE")
            .unwrap_or_else(|| panic!("{ds:?}"))
            .clone();
        (d.span.line, d.span.column, d.message)
    };
    let (line, col, msg) = parse_error(
        "---\nkind: scene\nid: s\nwhen: \"run.accused == 'ruben'\nafter: 'visited(\"a\")'\n\
         ---\n## One\n@narrator: Hello.\n",
    );
    assert_eq!((line, col), (4, 7), "{msg}");
    assert!(
        msg.contains("the `\"` that opens `when:`'s value is never closed"),
        "{msg}"
    );
    let (line, col, msg) = parse_error(
        "---\nkind: scene\nid: s\npov:wren\ntitle: A\n---\n## One\n@narrator: Hello.\n",
    );
    assert_eq!((line, col), (4, 4), "{msg}");
    assert!(
        msg.contains("a key needs a space after its colon — `pov: wren`"),
        "{msg}"
    );
}

// ── dsl 0.24.0 §2 (T2-13): bundle beats as predecessors, accept anchors ──

const CAMP_TALKS: &str = "---\nkind: lore\nid: camp.talks\n---\n\
    <beat id=\"corvinScheme\" on=\"talk\">\n@corvin: Listen.\n</beat>\n";

fn accepting_scene(id: &str, after: &str, quest: &str) -> String {
    format!(
        "---\nkind: scene\nid: {id}\n{after}---\n## Shot 1.\n::accept{{quest=\"{quest}\"}}\n@a: hi\n"
    )
}

fn graph_of(docs: &[lute_check::ProjectDoc<'_>]) -> lute_check::connectivity::ConnGraph {
    let (g, diags) = assemble_graph(
        docs,
        &scene_key_set(docs),
        &quest_id_set(docs),
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(diags.is_empty(), "{diags:?}");
    g
}

fn kinds(
    g: &lute_check::connectivity::ConnGraph,
    from: &NodeId,
    to: &NodeId,
) -> Option<Vec<EdgeKind>> {
    g.edge_kinds_for(from, to)
        .map(|k| k.iter().copied().collect())
}

#[test]
fn a_bundle_beat_is_a_legal_after_predecessor_of_a_quest_and_a_scene() {
    let quest = "---\nkind: quest\n---\n<quest id=\"scheme\" start=\"true\" \
                 follows=\"visited('camp.talks.corvinScheme')\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let scene = "---\nkind: scene\nid: camp.after\nafter: \"visited('camp.talks.corvinScheme')\"\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[
        ("camp.lute", CAMP_TALKS),
        ("q.lute", quest),
        ("s.lute", scene),
    ]);
    let res = resolve_nodes(
        &docs.views(),
        &scene_key_set(&docs.views()),
        &quest_id_set(&docs.views()),
    );
    assert!(
        !res.iter().any(|(_, d)| d.code == "E-CONN-UNKNOWN-NODE"),
        "a bundle beat resolves in `after`: {res:?}"
    );

    let g = graph_of(&docs.views());
    let beat = NodeId::Beat("camp.talks.corvinScheme".into());
    let q = NodeId::Quest("scheme".into());
    let s = NodeId::Scene("camp.after".into());
    assert_eq!(kinds(&g, &beat, &q), Some(vec![EdgeKind::Visited]), "{g:?}");
    assert_eq!(kinds(&g, &beat, &s), Some(vec![EdgeKind::Visited]), "{g:?}");
    let (reach, diags) = check_reachability(
        &g,
        &quest_id_set(&docs.views()),
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(reach.get(&q), Some(&Reachability::Reachable));
    assert_eq!(reach.get(&s), Some(&Reachability::Reachable));
}

#[test]
fn an_accept_driven_quest_is_anchored_at_every_accepting_node() {
    let quest = "---\nkind: quest\n---\n\
        <quest id=\"helpVesna\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n\
        <quest id=\"main\" start=\"true\" follows=\"\">\n\
        <on event=\"questActive\">\n::accept{quest=\"helpVesna\"}\n</on>\n\
        <objective id=\"m\" done=\"true\"/>\n</quest>\n";
    let lore = "---\nkind: lore\nid: camp.talks\n---\n\
        <beat id=\"corvinScheme\" on=\"talk\">\n::accept{quest=\"helpVesna\"}\n@corvin: Listen.\n</beat>\n";
    let scene = accepting_scene("camp.night", "", "helpVesna");
    let docs = docs_for(&[("q.lute", quest), ("camp.lute", lore), ("s.lute", &scene)]);
    let g = graph_of(&docs.views());
    let q = NodeId::Quest("helpVesna".into());
    let info = g.nodes.get(&q).expect("the accepted quest is a node");
    let PrereqState::Anchored(anchors) = &info.prereq else {
        panic!("{:?}", info.prereq);
    };
    assert_eq!(
        anchors.len(),
        1,
        "one accept anchor, three sources: {anchors:?}"
    );
    assert_eq!(anchors[0].kind, EdgeKind::Accept);
    for anchor in [
        NodeId::Scene("camp.night".into()),
        NodeId::Beat("camp.talks.corvinScheme".into()),
        NodeId::Quest("main".into()),
    ] {
        assert_eq!(
            kinds(&g, &anchor, &q),
            Some(vec![EdgeKind::Accept]),
            "{anchor}: {g:?}"
        );
    }
    let (reach, _) = check_reachability(
        &g,
        &quest_id_set(&docs.views()),
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    assert_eq!(reach.get(&q), Some(&Reachability::Reachable));
}

#[test]
fn every_subquest_child_hangs_off_its_parent_and_an_accept_child_also_off_its_accepts() {
    let quest = "---\nkind: quest\n---\n\
        <quest id=\"main\" start=\"true\">\n\
        <objective id=\"a\" quest=\"side\"/>\n<objective id=\"b\" quest=\"auto\"/>\n</quest>\n\
        <quest id=\"side\" activate=\"accept\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n\
        <quest id=\"auto\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n";
    let scene = "---\nkind: scene\nid: camp.night\n---\n## Shot 1.\n\
        ::accept{quest=\"side\"}\n::accept{quest=\"auto\"}\n@a: hi\n";
    let docs = docs_for(&[("q.lute", quest), ("s.lute", scene)]);
    let g = graph_of(&docs.views());
    let (main, side, auto) = (
        NodeId::Quest("main".into()),
        NodeId::Quest("side".into()),
        NodeId::Quest("auto".into()),
    );
    let night = NodeId::Scene("camp.night".into());
    // dsl 0.25.0 §4: the parent is on the graph (an entry point), each
    // child hangs off it; only the accept child is anchored at its accept.
    assert!(
        matches!(g.nodes[&main].prereq, PrereqState::Absent),
        "{g:?}"
    );
    assert_eq!(kinds(&g, &main, &side), Some(vec![EdgeKind::Subquest]));
    assert_eq!(kinds(&g, &main, &auto), Some(vec![EdgeKind::Subquest]));
    assert_eq!(kinds(&g, &night, &side), Some(vec![EdgeKind::Accept]));
    assert_eq!(
        kinds(&g, &night, &auto),
        None,
        "an auto child is not accept-driven: {g:?}"
    );
    let (reach, _) = check_reachability(
        &g,
        &quest_id_set(&docs.views()),
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    assert_eq!(reach.get(&auto), Some(&Reachability::Reachable));
    assert_eq!(reach.get(&side), Some(&Reachability::Reachable));
}

#[test]
fn an_accept_anchor_reads_the_anchor_reachability_but_never_proves_the_quest_dead() {
    let quest = "---\nkind: quest\n---\n<quest id=\"helpVesna\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n\
        <quest id=\"deadQ\" start=\"true\">\n<objective id=\"o\" done=\"true\"/>\n</quest>\n";
    let scene = accepting_scene("camp.night", "after: \"completed('deadQ')\"\n", "helpVesna");
    let docs = docs_for(&[("q.lute", quest), ("s.lute", &scene)]);
    let g = graph_of(&docs.views());
    let dead = BTreeSet::from(["deadQ".to_string()]);
    let (reach, diags) =
        check_reachability(&g, &quest_id_set(&docs.views()), &BTreeSet::new(), &dead);
    assert_eq!(
        reach.get(&NodeId::Scene("camp.night".into())),
        Some(&Reachability::Unreachable)
    );
    let q = NodeId::Quest("helpVesna".into());
    assert_eq!(
        reach.get(&q),
        Some(&Reachability::Unknown),
        "the engine may accept it elsewhere"
    );
    assert_eq!(
        diags.len(),
        1,
        "only the dead scene is E-CONN-UNREACHABLE: {diags:?}"
    );
}

#[test]
fn a_quest_with_an_explicit_after_keeps_its_declared_edges_beside_its_accept_anchor() {
    // dsl 0.53.0 §7.1: an in-script accept activates the quest whatever its
    // `follows` says, so the accept anchor is built beside the declaration
    // (0.52 dropped it); the declaration keeps its edge.
    let quest = "---\nkind: quest\n---\n<quest id=\"helpVesna\" follows=\"visited('camp.day')\">\n\
        <objective id=\"o\" done=\"run.d\"/>\n</quest>\n";
    let day = "---\nkind: scene\nid: camp.day\n---\n## Shot 1.\n@a: hi\n";
    let night = accepting_scene("camp.night", "", "helpVesna");
    let docs = docs_for(&[("q.lute", quest), ("d.lute", day), ("n.lute", &night)]);
    let g = graph_of(&docs.views());
    let q = NodeId::Quest("helpVesna".into());
    assert!(matches!(
        g.nodes[&q].follows,
        lute_check::connectivity::FollowsDecl::Valid(_)
    ));
    let PrereqState::Anchored(anchors) = &g.nodes[&q].prereq else {
        panic!("{g:?}");
    };
    assert_eq!(anchors.len(), 1, "{anchors:?}");
    assert_eq!(anchors[0].kind, EdgeKind::Accept);
    assert_eq!(anchors[0].from, [NodeId::Scene("camp.night".into())]);
    assert_eq!(
        kinds(&g, &NodeId::Scene("camp.day".into()), &q),
        Some(vec![EdgeKind::Visited])
    );
    assert_eq!(
        kinds(&g, &NodeId::Scene("camp.night".into()), &q),
        Some(vec![EdgeKind::Accept]),
        "{g:?}"
    );
}

#[test]
fn an_accept_anchor_that_would_close_a_cycle_is_not_drawn() {
    // The accepting scene itself waits on the quest: the anchor cannot be the
    // quest's way in, and an anchor is no `after` clause for E-CONN-CYCLE.
    let quest = "---\nkind: quest\n---\n<quest id=\"helpVesna\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n";
    let scene = accepting_scene(
        "camp.night",
        "after: \"active('helpVesna')\"\n",
        "helpVesna",
    );
    let docs = docs_for(&[("q.lute", quest), ("s.lute", &scene)]);
    let g = graph_of(&docs.views());
    let q = NodeId::Quest("helpVesna".into());
    let night = NodeId::Scene("camp.night".into());
    assert_eq!(kinds(&g, &q, &night), Some(vec![EdgeKind::Active]));
    assert_eq!(kinds(&g, &night, &q), None, "{g:?}");
    assert!(
        g.topo_order.contains(&q) && g.topo_order.contains(&night),
        "{g:?}"
    );
}

#[test]
fn an_unresolvable_quest_after_suggests_dropping_after_not_when() {
    let quest = "---\nkind: quest\n---\n<quest id=\"scheme\" follows=\"visited('camp.talks.nope')\">\n\
        <objective id=\"o\" done=\"run.d\"/>\n</quest>\n";
    let docs = docs_for(&[("camp.lute", CAMP_TALKS), ("q.lute", quest)]);
    let res = resolve_nodes(
        &docs.views(),
        &scene_key_set(&docs.views()),
        &quest_id_set(&docs.views()),
    );
    let [(_, d)] = res.as_slice() else {
        panic!("one miss: {res:?}")
    };
    assert_eq!(d.code, "E-CONN-UNKNOWN-NODE");
    assert!(d.message.contains("drop `follows=`"), "{}", d.message);
    assert!(!d.message.contains("`when`"), "{}", d.message);
}

// ── dsl 0.25.0 §4: subquest and `start` edges ───────────────────────────────

const DEPARTURE: &str = "---\nkind: scene\nid: road.departure\n---\n## Shot 1.\n@a: hi\n";
const LOG: &str = "---\nkind: lore\nid: lore.log\n---\n<entry id=\"keeperLog\" title=\"Log\">\n@narrator: Ink.\n</entry>\n";

fn quest_with_start(id: &str, start: &str) -> String {
    format!(
        "---\nkind: quest\n---\n<quest id=\"{id}\" start=\"{start}\">\n\
         <objective id=\"o\" done=\"run.d\"/>\n</quest>\n"
    )
}

#[test]
fn start_conjuncts_that_read_a_node_anchor_the_quest() {
    let road = quest_with_start(
        "emberRoad",
        "visited('road.departure') && entry.keeperLog.everRead && quest.prologue.state == 'complete' && run.day > 1",
    );
    let prologue = quest_with_start("prologue", "true");
    let docs = docs_for(&[
        ("s.lute", DEPARTURE),
        ("l.lute", LOG),
        ("q.lute", &road),
        ("p.lute", &prologue),
    ]);
    let g = graph_of(&docs.views());
    let q = NodeId::Quest("emberRoad".into());
    let (scene, entry, pro) = (
        NodeId::Scene("road.departure".into()),
        NodeId::Entry("keeperLog".into()),
        NodeId::Quest("prologue".into()),
    );
    for from in [&scene, &entry, &pro] {
        assert_eq!(
            kinds(&g, from, &q),
            Some(vec![EdgeKind::Start]),
            "{from}: {g:?}"
        );
    }
    let PrereqState::Anchored(anchors) = &g.nodes[&q].prereq else {
        panic!("{:?}", g.nodes[&q].prereq);
    };
    assert_eq!(
        anchors.len(),
        3,
        "`run.day > 1` gates but anchors nothing: {anchors:?}"
    );
    // The sources join the graph as entry points, the entry at its declaration.
    assert!(matches!(g.nodes[&entry].prereq, PrereqState::Absent));
    assert_eq!(g.nodes[&entry].path, PathBuf::from("l.lute"));
    assert!(matches!(g.nodes[&pro].prereq, PrereqState::Absent));
    let (reach, _) = check_reachability(
        &g,
        &quest_id_set(&docs.views()),
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    assert_eq!(reach.get(&q), Some(&Reachability::Reachable));
}

#[test]
fn only_top_level_conjuncts_and_disjunctions_of_reads_anchor() {
    let ford = "---\nkind: scene\nid: road.ford\n---\n## Shot 1.\n@a: hi\n";
    // An `||` of two reads is one anchor with both sources.
    let either = quest_with_start(
        "either",
        "visited('road.departure') || visited('road.ford')",
    );
    // Negated, mixed with a non-read, or naming `unset`: no anchor.
    let none = quest_with_start(
        "none",
        "!visited('road.departure') && (visited('road.ford') || run.d) && quest.either.state == 'unset'",
    );
    let docs = docs_for(&[
        ("s.lute", DEPARTURE),
        ("f.lute", ford),
        ("q.lute", &either),
        ("n.lute", &none),
    ]);
    let g = graph_of(&docs.views());
    let PrereqState::Anchored(anchors) = &g.nodes[&NodeId::Quest("either".into())].prereq else {
        panic!("{g:?}");
    };
    assert_eq!(
        anchors[0].from,
        vec![
            NodeId::Scene("road.departure".into()),
            NodeId::Scene("road.ford".into())
        ]
    );
    assert!(
        !g.nodes.contains_key(&NodeId::Quest("none".into())),
        "{g:?}"
    );
}

#[test]
fn an_explicit_after_replaces_start_anchors_but_keeps_the_subquest_edge() {
    let quest = "---\nkind: quest\n---\n\
        <quest id=\"main\" start=\"true\">\n<objective id=\"c\" quest=\"child\"/>\n</quest>\n\
        <quest id=\"child\" follows=\"visited('road.ford')\">\n<objective id=\"o\" done=\"run.d\"/>\n</quest>\n\
        <quest id=\"road\" start=\"visited('road.departure')\" follows=\"visited('road.ford')\">\n\
        <objective id=\"o\" done=\"run.d\"/>\n</quest>\n";
    let ford = "---\nkind: scene\nid: road.ford\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("s.lute", DEPARTURE), ("f.lute", ford), ("q.lute", quest)]);
    let g = graph_of(&docs.views());
    let road = NodeId::Quest("road".into());
    assert_eq!(
        kinds(&g, &NodeId::Scene("road.departure".into()), &road),
        None,
        "{g:?}"
    );
    assert_eq!(
        kinds(&g, &NodeId::Scene("road.ford".into()), &road),
        Some(vec![EdgeKind::Visited])
    );
    let child = NodeId::Quest("child".into());
    assert!(matches!(g.nodes[&child].prereq, PrereqState::Valid(_)));
    assert_eq!(
        kinds(&g, &NodeId::Quest("main".into()), &child),
        Some(vec![EdgeKind::Subquest])
    );
}

#[test]
fn a_start_anchor_never_proves_the_quest_dead_nor_closes_a_cycle() {
    // The scene the quest starts on waits on the quest itself: the anchor
    // cannot be its way in. dsl 0.49.0 §6.1: it is drawn as a back edge,
    // which orders nothing, and nothing is a cycle.
    let road = quest_with_start("road", "visited('road.departure')");
    let looped = "---\nkind: scene\nid: road.departure\nafter: \"active('road')\"\n---\n## Shot 1.\n@a: hi\n";
    let docs = docs_for(&[("s.lute", looped), ("q.lute", &road)]);
    let (g, cycle_diags) = assemble_graph(
        &docs.views(),
        &scene_key_set(&docs.views()),
        &quest_id_set(&docs.views()),
        &lute_check::raises::RaiseAnchors::default(),
    );
    assert!(cycle_diags.is_empty(), "{cycle_diags:?}");
    let (q, s) = (
        NodeId::Quest("road".into()),
        NodeId::Scene("road.departure".into()),
    );
    assert_eq!(kinds(&g, &q, &s), Some(vec![EdgeKind::Active]));
    assert_eq!(kinds(&g, &s, &q), Some(vec![EdgeKind::Start]), "{g:?}");
    assert!(!g.orders(&s, &q) && g.orders(&q, &s), "{g:?}");
    assert_eq!(g.topo_order.len(), 2, "{g:?}");

    // A start on a provably dead scene reads Unknown, never E-CONN-UNREACHABLE.
    let dead = "---\nkind: scene\nid: road.departure\nafter: \"completed('deadQ')\"\n---\n## Shot 1.\n@a: hi\n";
    let dead_q = quest_with_start("deadQ", "true");
    let docs = docs_for(&[("s.lute", dead), ("q.lute", &road), ("d.lute", &dead_q)]);
    let g = graph_of(&docs.views());
    let dead_ids = BTreeSet::from(["deadQ".to_string()]);
    let (reach, diags) = check_reachability(
        &g,
        &quest_id_set(&docs.views()),
        &BTreeSet::new(),
        &dead_ids,
    );
    assert_eq!(reach.get(&s), Some(&Reachability::Unreachable));
    assert_eq!(reach.get(&q), Some(&Reachability::Unknown));
    assert_eq!(diags.len(), 1, "only the dead scene: {diags:?}");
}
