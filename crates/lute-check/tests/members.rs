//! `occasion.target` in kind and `for=` beats: each beat reads it typed by
//! its own members, and a member its `when` can never hold for — with the
//! project's facts in scope — needs no `<match>` arm and keeps no beat alive.

use std::path::{Path, PathBuf};

use lute_check::connectivity::{
    ambiguous_quest_ids, assemble_graph, check_reachability, live_assert_sites, quest_id_set,
    scene_key_set, unreachable_quest_ids,
};
use lute_check::gates::Interleaving;
use lute_check::{
    CheckInput, FactEnv, FoldedEnv, MaySet, Mode, ProjectDocs, RootVocab, SchemaImports, check,
    check_fact_guards, check_project_beats, compute_must, fold_env, stable_seeds,
};
use lute_core_span::{Diagnostic, Severity};
use lute_manifest::schema::{
    OccasionDecl, OccasionJudge, OccasionSelect, OccasionTarget, RewardKindDecl,
};

fn input(text: &str) -> CheckInput {
    gated_input(text, None)
}

/// [`input`] with the `talk` occasion raised only when `gate` holds.
fn gated_input(text: &str, gate: Option<&str>) -> CheckInput {
    talk_input(text, gate, OccasionSelect::First, OccasionJudge::After)
}

fn talk_input(
    text: &str,
    gate: Option<&str>,
    select: OccasionSelect,
    judge: OccasionJudge,
) -> CheckInput {
    let mut snapshot = lute_manifest::core::load_core_snapshot();
    // A reward that retracts `locked(door)`.
    snapshot.reward_kinds.insert(
        "gift".into(),
        RewardKindDecl {
            name: "gift".into(),
            effects: Some(
                yaml_serde::from_str("{ retracts: [\"locked(door)\"] }").expect("effects"),
            ),
            ..Default::default()
        },
    );
    for (name, entity) in [("talk", "villager"), ("landed", "fish"), ("visit", "place")] {
        snapshot.occasions.insert(
            name.into(),
            OccasionDecl {
                name: name.into(),
                select: if name == "talk" {
                    select
                } else {
                    OccasionSelect::First
                },
                judge: if name == "talk" {
                    judge
                } else {
                    OccasionJudge::After
                },
                target: OccasionTarget::Domain {
                    prefix: entity.into(),
                    entity: entity.into(),
                    members: None,
                },
                raised_when: gate.filter(|_| name == "talk").map(str::to_string),
                ..Default::default()
            },
        );
    }
    snapshot.occasions.insert(
        "hour".into(),
        OccasionDecl {
            name: "hour".into(),
            select: OccasionSelect::Sequence,
            ..Default::default()
        },
    );
    CheckInput::new(
        text.to_string(),
        "members".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            snapshot,
            Default::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    )
}

/// `mara` is seeded on the deck and the roof, and nothing asserts `at` or
/// `found`: `at(mara, radio)` and every `found(…)` can never hold.
const VOCAB: &str = "entities:\n  villager: { members: [mara, tomas] }\n  \
                     fish: { members: [cod, eel] }\n  \
                     place: { members: [deck, roof, radio] }\n\
                     relations:\n  at: { args: [villager, place], tier: run }\n  \
                     found: { args: [villager], tier: run }\n\
                     facts:\n  - \"at(mara, deck)\"\n  - \"at(mara, roof)\"\n";

fn lore(body: &str) -> String {
    format!("---\nkind: lore\nid: town\ntitle: Town\n{VOCAB}---\n{body}")
}

fn errors(text: &str) -> Vec<(String, String)> {
    check(&input(text))
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.code, d.message))
        .collect()
}

/// One lore document analyzed the way whole-project `check` analyzes it: the
/// per-file report (reconciled with the facts) and the project pass's.
struct Project {
    per_file: Vec<Diagnostic>,
    project: Vec<Diagnostic>,
    /// The project beat passes' report.
    beats: Vec<Diagnostic>,
}

fn project(text: &str) -> Project {
    analyze(&input(text))
}

fn analyze(input: &CheckInput) -> Project {
    analyze_beside(input, &[])
}

/// [`analyze`] with the documents `others` in the same project.
fn analyze_beside(input: &CheckInput, others: &[&str]) -> Project {
    let path = PathBuf::from("lore/town.lute");
    let (doc, _) = lute_syntax::parse(&input.text);
    let (folded, _, _) = fold_env(&doc, input);
    let result = check(input);
    let mut per_file = result.diagnostics.clone();
    let mut parsed = vec![(path.clone(), doc)];
    let mut folds = vec![folded];
    let mut results = vec![(path.clone(), result)];
    for (i, text) in others.iter().enumerate() {
        let path = PathBuf::from(format!("quests/{i}.lute"));
        let input = self::input(text);
        let (doc, _) = lute_syntax::parse(&input.text);
        folds.push(fold_env(&doc, &input).0);
        results.push((path.clone(), check(&input)));
        parsed.push((path, doc));
    }
    let docs = ProjectDocs::parse(parsed, input.snapshot());
    let views = docs.views();
    let key_set = scene_key_set(&views);
    let quest_ids = quest_id_set(&views);
    let (graph, _) = assemble_graph(
        &views,
        &key_set,
        &quest_ids,
        &lute_check::raises::RaiseAnchors::default(),
    );
    let lifecycle = unreachable_quest_ids(&views, &results);
    let ambiguous = ambiguous_quest_ids(&views);
    let (reach, _) = check_reachability(&graph, &quest_ids, &ambiguous, &lifecycle);
    let mut vocab = RootVocab::default();
    for folded in &folds {
        vocab.add(&folded.env.rel_vocab, &folded.env.domains);
    }
    vocab.note_documents(&views);
    let facts = live_assert_sites(&views, &reach, &ambiguous, &lifecycle, &Default::default())
        .into_iter()
        .flat_map(|(_, a)| vocab.asserted_facts(&a));
    let may = MaySet::build(&vocab, facts, &stable_seeds(&views, &vocab));
    let foldeds: Vec<&FoldedEnv> = folds.iter().collect();
    let must = compute_must(&views, &foldeds, &graph, &vocab, &may);
    let env = FactEnv::new(may, must.slots);
    let doc = &docs.documents()[0].1;
    let between = Interleaving::of(&views, &foldeds);
    let project = check_fact_guards(Path::new(&path), doc, foldeds[0], &env, &between, &per_file);
    lute_check::fact_check::reconcile_member_matches(&mut per_file, &path, doc, foldeds[0], &env);
    let beats = check_project_beats(
        &views,
        &foldeds,
        &lute_check::cast::fact_producers(&views, &Default::default()),
        Some(&env),
        &Default::default(),
    )
    .into_iter()
    .map(|(_, d)| d)
    .collect();
    Project {
        per_file,
        project,
        beats,
    }
}

fn coded<'a>(ds: &'a [Diagnostic], code: &str) -> Vec<&'a Diagnostic> {
    ds.iter().filter(|d| d.code == code).collect()
}

#[test]
fn each_kind_beat_matches_only_its_own_members() {
    let errs = errors(&lore(
        "<beat id=\"nod\" on=\"talk\" target=\"kind:villager\" once=\"false\">\n  \
         @narrator: {{occasion.target}} nods.\n</beat>\n\n\
         <beat id=\"land\" on=\"landed\" target=\"kind:fish\" once=\"false\">\n  \
         <match subject=\"occasion.target\">\n    <when is=\"cod\">\n      @narrator: A cod.\n    \
         </when>\n    <when is=\"eel\">\n      @narrator: An eel.\n    </when>\n  </match>\n\
         </beat>\n",
    ));
    assert!(errs.is_empty(), "{errs:?}");
}

#[test]
fn a_member_of_another_kind_beat_is_outside_the_domain() {
    let errs = errors(&lore(
        "<beat id=\"nod\" on=\"talk\" target=\"kind:villager\" once=\"false\">\n  \
         @narrator: {{occasion.target}} nods.\n</beat>\n\n\
         <beat id=\"land\" on=\"landed\" target=\"kind:fish\" once=\"false\" \
         when=\"occasion.target == 'mara'\">\n  @narrator: A catch.\n</beat>\n",
    ));
    let domain: Vec<_> = errs
        .iter()
        .filter(|(c, _)| c == "E-WHEN-LITERAL-DOMAIN")
        .collect();
    assert_eq!(domain.len(), 1, "{errs:?}");
    assert!(
        domain[0].1.contains("[cod, eel]") && !domain[0].1.contains("tomas"),
        "{errs:?}"
    );
    assert!(
        !errs.iter().any(|(c, _)| c == "E-BEAT-UNREACHABLE"),
        "{errs:?}"
    );
}

#[test]
fn a_match_needs_no_arm_for_a_member_the_when_rules_out() {
    let errs = errors(&lore(
        "<beat id=\"land\" on=\"landed\" target=\"kind:fish\" once=\"false\" \
         when=\"occasion.target != 'eel'\">\n  <match subject=\"occasion.target\">\n    \
         <when is=\"cod\">\n      @narrator: A cod.\n    </when>\n  </match>\n</beat>\n",
    ));
    assert!(errs.is_empty(), "{errs:?}");
}

#[test]
fn a_match_needs_no_arm_for_a_member_the_facts_rule_out() {
    let body = |arms: &str| {
        lore(&format!(
            "<beat id=\"warm\" on=\"visit\" target=\"kind:place\" once=\"false\" \
             when=\"holds('at', ['mara', occasion.target])\">\n  <match subject=\"occasion.target\">\n\
             {arms}  </match>\n</beat>\n"
        ))
    };
    let arm = |m: &str| format!("    <when is=\"{m}\">\n      @narrator: {m}.\n    </when>\n");
    // `radio` is never where `mara` is: its arm is not needed…
    let p = project(&body(&(arm("deck") + &arm("roof"))));
    assert!(
        coded(&p.per_file, "E-NONEXHAUSTIVE").is_empty(),
        "{:?}",
        p.per_file
    );
    assert!(p.project.is_empty(), "{:?}", p.project);
    // …and an arm for it can never fire.
    let p = project(&body(&(arm("deck") + &arm("roof") + &arm("radio"))));
    let dead = coded(&p.project, "E-ARM-DEAD");
    assert_eq!(dead.len(), 1, "{:?}", p.project);
    assert!(dead[0].message.contains("`radio`"), "{:?}", dead[0]);
    // A member the facts leave possible still needs its arm.
    let p = project(&body(&arm("deck")));
    let open = coded(&p.per_file, "E-NONEXHAUSTIVE");
    assert_eq!(open.len(), 1, "{:?}", p.per_file);
    assert!(
        open[0].message.contains("`roof`") && !open[0].message.contains("radio"),
        "{:?}",
        open[0]
    );
}

#[test]
fn a_for_beat_whose_when_holds_for_no_member_is_unreachable() {
    let p = project(&lore(
        "<beat id=\"lost\" on=\"hour\" for=\"kind:villager\" once=\"false\" \
         when=\"holds('found', [occasion.target])\">\n  @narrator: {{occasion.target}} is found.\n\
         </beat>\n",
    ));
    let dead = coded(&p.project, "E-BEAT-UNREACHABLE");
    assert_eq!(dead.len(), 1, "{:?}", p.project);
    let m = &dead[0].message;
    assert!(
        m.contains("town.lost") && m.contains("`mara`, `tomas`") && !m.contains("terminal"),
        "{m}"
    );
}

/// Only `tomas` is `busy`.
fn rota(relations: &str, body: &str) -> String {
    format!(
        "---\nkind: lore\nid: town\ntitle: Town\nentities:\n  villager: {{ members: [mara, tomas] }}\n\
         relations:\n  busy: {{ args: [villager], tier: run }}\n{relations}\
         facts:\n  - \"busy(tomas)\"\n---\n{body}"
    )
}

fn diagnostics(p: &Project) -> Vec<(&str, &str)> {
    p.per_file
        .iter()
        .chain(&p.project)
        .map(|d| (d.code.as_str(), d.message.as_str()))
        .collect()
}

/// `mara` satisfies every condition below; each was refuted by taking
/// `occasion.target` for "some member", a different one per condition.
#[test]
fn a_member_bound_condition_is_judged_whole_for_one_member() {
    let p = project(&rota(
        "",
        "<beat id=\"free\" on=\"hour\" for=\"kind:villager\" once=\"false\" \
         when=\"!holds('busy', [occasion.target])\">\n  \
         @narrator{when=\"!holds('busy', [occasion.target])\"}: free\n  \
         @narrator{when=\"holds('busy', [occasion.target])\"}: busy\n</beat>\n\n\
         <beat id=\"spare\" on=\"hour\" for=\"kind:villager\" once=\"false\" \
         when=\"holds('busy', ['_']) && !holds('busy', [occasion.target])\">\n  \
         @narrator: spare\n</beat>\n\n\
         <entry id=\"note\" on=\"talk\" target=\"kind:villager\" \
         when=\"holds('busy', [occasion.target])\">\n  @narrator: busy\n</entry>\n",
    ));
    assert!(diagnostics(&p).is_empty(), "{:?}", diagnostics(&p));
}

#[test]
fn a_body_guard_false_for_every_member_is_still_dead() {
    let p = project(&rota(
        "  gone: { args: [villager], tier: run }\n",
        "<beat id=\"free\" on=\"hour\" for=\"kind:villager\" once=\"false\">\n  \
         @narrator{when=\"holds('gone', [occasion.target])\"}: gone\n</beat>\n",
    ));
    let dead = coded(&p.project, "E-ARM-DEAD");
    assert_eq!(dead.len(), 1, "{:?}", p.project);
    let m = &dead[0].message;
    assert!(m.contains("`mara`, `tomas`") && m.contains("`gone`"), "{m}");
}

#[test]
fn kind_beats_both_eligible_for_one_member_tie() {
    let beat = |id: &str| {
        format!(
            "<beat id=\"{id}\" on=\"talk\" target=\"kind:villager\" once=\"false\" \
             when=\"!holds('busy', [occasion.target])\">\n  @narrator: {id}\n</beat>\n\n"
        )
    };
    let p = project(&rota("", &(beat("a") + &beat("b"))));
    assert_eq!(
        coded(&p.beats, "W-BEAT-PRIORITY-TIE").len(),
        1,
        "{:?}",
        p.beats
    );
}

/// A verdict that leans on a stored relation's `facts:` names it and the way
/// to say the engine writes it too; a relation content asserts is not one.
#[test]
fn a_dead_verdict_names_the_relations_it_took_as_closed() {
    let text = |tier: &str| {
        rota(
            &format!(
                "  duty: {{ args: [villager], tier: run{tier} }}\n  \
                 met: {{ args: [villager], tier: run }}\n  \
                 can: {{ args: [villager], derive: true }}\n\
                 rules:\n  - \"can(V) :- met(V), duty(V), not busy(V)\"\n"
            ),
            "<beat id=\"work\" on=\"hour\" once=\"false\" when=\"holds('can', ['mara'])\">\n  \
             @narrator: work\n</beat>\n\n\
             <beat id=\"meet\" on=\"hour\" once=\"false\">\n  ::assert{met(mara)}\n  \
             @narrator: met\n</beat>\n",
        )
    };
    let p = project(&text(""));
    let dead = coded(&p.project, "E-BEAT-UNREACHABLE");
    assert_eq!(dead.len(), 1, "{:?}", p.project);
    let m = &dead[0].message;
    // `met` is asserted, and reserving `busy`, which only denies, revives
    // nothing.
    assert!(
        m.contains("takes `duty` as closed") && m.contains("`reserved: true`"),
        "{m}"
    );
    let p = project(&text(", reserved: true"));
    assert!(p.project.is_empty(), "{:?}", p.project);
}

/// `open` is the engine's: it may or may not hold, for anyone.
const SHUT: &str = "  open: { args: [villager], tier: run, reserved: true }\n";

fn for_beat(id: &str, when: &str) -> String {
    format!(
        "<beat id=\"{id}\" on=\"hour\" for=\"kind:villager\" once=\"false\" when=\"{when}\">\n  \
         @narrator: {id}\n</beat>\n\n"
    )
}

fn kind_beat(id: &str, when: &str) -> String {
    format!(
        "<beat id=\"{id}\" on=\"talk\" target=\"kind:villager\" once=\"false\" when=\"{when}\">\n  \
         @narrator: {id}\n</beat>\n\n"
    )
}

/// The member's fact is some member's fact; its count is at most theirs.
#[test]
fn needing_the_members_fact_and_no_members_fact_is_dead() {
    let dead = |when: &str| {
        let p = project(&rota(SHUT, &for_beat("never", when)));
        coded(&p.per_file, "E-BEAT-UNREACHABLE").len()
    };
    assert_eq!(
        dead("holds('open', [occasion.target]) && !holds('open', ['_'])"),
        1
    );
    assert_eq!(
        dead("count('open', [occasion.target]) >= 1 && count('open', ['_']) < 1"),
        1
    );
    // Never the reverse: some member's says nothing of this one's.
    assert_eq!(
        dead("holds('open', ['_']) && !holds('open', [occasion.target])"),
        0
    );
    assert_eq!(
        dead("count('open', ['_']) >= 1 && count('open', [occasion.target]) < 1"),
        0
    );
}

/// The same where the two sit in different beats, and only the normal form
/// can separate them: each side is a disjunction.
#[test]
fn beats_split_by_the_members_fact_and_no_members_fact_do_not_tie() {
    let relations = format!("{SHUT}  lit: {{ args: [villager], tier: run, reserved: true }}\n");
    let p = project(&rota(
        &relations,
        &(kind_beat(
            "a",
            "holds('open', [occasion.target]) || holds('lit', [occasion.target])",
        ) + &kind_beat("b", "!holds('open', ['_']) && !holds('lit', ['_'])")),
    ));
    assert!(
        coded(&p.beats, "W-BEAT-PRIORITY-TIE").is_empty(),
        "{:?}",
        p.beats
    );
}

#[test]
fn a_query_guaranteed_for_every_member_is_still_redundant() {
    let p = project(&rota(
        "  shop: { args: [villager], tier: run }\n",
        "<beat id=\"w\" on=\"hour\" for=\"kind:villager\" once=\"false\">\n  \
         ::assert{shop(mara)}\n  ::assert{shop(tomas)}\n  \
         @narrator{when=\"holds('shop', [occasion.target])\"}: here\n</beat>\n\n\
         <entry id=\"e\" on=\"talk\" target=\"kind:villager\" \
         when=\"holds('busy', ['tomas']) && holds('shop', [occasion.target])\">\n  \
         @narrator: there\n</entry>\n",
    ));
    let redundant: Vec<&str> = coded(&p.project, "W-FACT-GUARANTEED")
        .into_iter()
        .map(|d| d.message.as_str())
        .collect();
    assert!(
        redundant
            .iter()
            .any(|m| m.contains("`holds('shop', ['mara'])`")
                && m.contains("`holds('shop', ['tomas'])`")),
        "{redundant:?}"
    );
    // The entry's query about no member is guaranteed whoever the member is;
    // the one about the member is not.
    let entry: Vec<&&str> = redundant
        .iter()
        .filter(|m| m.contains("`when` guard"))
        .collect();
    assert!(
        entry.len() == 1
            && entry[0].contains("`holds('busy'")
            && !entry[0].contains("`holds('shop'"),
        "{redundant:?}"
    );
}

/// `reserved: true` would refuse a `::retract` or a reward's write, and an
/// `::assert` that never runs is still content writing.
#[test]
fn a_relation_content_writes_is_never_suggested_as_reserved() {
    let text = |writer: &str| {
        format!(
            "---\nkind: lore\nid: town\ntitle: Town\nentities:\n  \
             place: {{ members: [door, hatch] }}\nrelations:\n  \
             locked: {{ args: [place], tier: run }}\nfacts:\n  - \"locked(door)\"\n---\n\
             <beat id=\"b\" on=\"hour\" once=\"false\" when=\"holds('locked', ['hatch'])\">\n  \
             @narrator: hatch\n</beat>\n{writer}"
        )
    };
    let reason = |writer: &str| {
        let p = project(&text(writer));
        coded(&p.project, "E-BEAT-UNREACHABLE")[0].message.clone()
    };
    assert!(reason("").contains("takes `locked` as closed"));
    let retract = "<beat id=\"w\" on=\"hour\" once=\"false\">\n  ::retract{locked(door)}\n  \
                   @narrator: open\n</beat>\n";
    let never_runs = "<beat id=\"w\" on=\"hour\" once=\"false\" when=\"false\">\n  \
                      ::assert{locked(door)}\n  @narrator: shut\n</beat>\n";
    for writer in [retract, never_runs] {
        let m = reason(writer);
        assert!(!m.contains("reserved"), "{m}");
    }
    let quest = "---\nkind: quest\nid: town\nentities:\n  place: { members: [door, hatch] }\n\
                 relations:\n  locked: { args: [place], tier: run }\nfacts:\n  \
                 - \"locked(door)\"\n---\n\
                 <quest id=\"q\" start=\"holds('locked', ['hatch'])\">\n\
                 <objective id=\"o\" done=\"holds('locked', ['door'])\"/>\n\
                 <reward kind=\"gift\"/>\n</quest>\n";
    let p = project(quest);
    let m = &coded(&p.project, "E-QUEST-UNREACHABLE")[0].message;
    assert!(!m.contains("reserved"), "{m}");
}

/// A query that already holds, and a relation with no seed, say nothing
/// about seeds.
#[test]
fn only_what_could_revive_the_beat_is_named() {
    let p = project(&rota(
        "  gone: { args: [villager], tier: run }\n",
        &for_beat(
            "never",
            "holds('busy', ['tomas']) && holds('gone', [occasion.target])",
        ),
    ));
    let m = &coded(&p.project, "E-BEAT-UNREACHABLE")[0].message;
    assert!(
        m.contains("takes `gone` as closed") && !m.contains("seeds write"),
        "{m}"
    );
}

/// `lute beats` and the tie check ask this of a beat: a `when` that reads the
/// member, written out or through a `@def`, holds for none of them — each
/// lacks one of the two facts, though some member has either.
#[test]
fn a_when_dead_for_each_member_is_provably_false_also_through_a_def() {
    let both = "holds('busy', [occasion.target]) && holds('gone', [occasion.target])";
    let text = format!(
        "---\nkind: lore\nid: town\ntitle: Town\nentities:\n  \
         villager: {{ members: [mara, tomas] }}\nrelations:\n  \
         busy: {{ args: [villager], tier: run }}\n  gone: {{ args: [villager], tier: run }}\n  \
         open: {{ args: [villager], tier: run, reserved: true }}\n\
         facts:\n  - \"busy(mara)\"\n  - \"gone(tomas)\"\ndefs:\n  never: \"{both}\"\n---\n{}",
        kind_beat("a", "@never")
    );
    let input = input(&text);
    let (doc, _) = lute_syntax::parse(&input.text);
    let (folded, _, _) = fold_env(&doc, &input);
    let mut vocab = RootVocab::default();
    vocab.add(&folded.env.rel_vocab, &folded.env.domains);
    let env = FactEnv::new(
        MaySet::build(&vocab, [], &Default::default()),
        Default::default(),
    );
    let at = doc.beats[0].when.as_ref().expect("a when").span;
    let dead = |cond: &str| {
        lute_check::gates::provably_false(
            cond,
            &folded,
            Some((&env, Path::new("lore/town.lute"), at)),
        )
    };
    assert!(dead(both));
    assert!(dead("@never"));
    assert!(!dead("holds('busy', [occasion.target])"));
    // No member by itself is ruled out here: `open` is the engine's, and
    // `open(mara)` with no `open(_)` are two queries once `mara` is bound.
    // The condition read whole is what no member can meet.
    assert!(dead(
        "holds('open', [occasion.target]) && !holds('open', ['_'])"
    ));
}

/// A gate reading the member and a `when` reading it through a `@def` are
/// bound to the same member.
#[test]
fn a_gate_and_a_def_are_judged_for_the_same_member() {
    let text = "---\nkind: lore\nid: town\ntitle: Town\nentities:\n  \
                villager: { members: [mara, tomas] }\nrelations:\n  \
                open: { args: [villager], tier: run }\n  busy: { args: [villager], tier: run }\n\
                facts:\n  - \"open(tomas)\"\n  - \"busy(tomas)\"\n\
                defs:\n  free: \"!holds('busy', [occasion.target])\"\n---\n";
    let p = analyze(&gated_input(
        &format!("{text}{}", kind_beat("a", "@free")),
        Some("holds('open', [occasion.target])"),
    ));
    assert_eq!(
        coded(&p.project, "E-BEAT-UNREACHABLE").len(),
        1,
        "{:?}",
        p.project
    );
}

/// Two kind beats tie only on a target both answer: here `tomas`, where the
/// first is never eligible.
#[test]
fn kind_beats_tie_only_where_their_shared_targets_allow_both() {
    let text = |busy: &str| {
        let beat = |id: &str, kind: &str, when: &str| {
            format!(
                "<beat id=\"{id}\" on=\"talk\" target=\"kind:{kind}\" once=\"false\"{when}>\n  \
                 @narrator: {id}\n</beat>\n\n"
            )
        };
        format!(
            "---\nkind: lore\nid: town\ntitle: Town\nentities:\n  \
             villager: {{ members: [mara, tomas, eli] }}\n  \
             tall: {{ subsetOf: villager, members: [mara, tomas] }}\n  \
             angry: {{ subsetOf: villager, members: [tomas, eli] }}\nrelations:\n  \
             busy: {{ args: [villager], tier: run }}\nfacts:\n  - \"busy({busy})\"\n---\n{}{}",
            beat("a", "tall", " when=\"!holds('busy', [occasion.target])\""),
            beat("b", "angry", "")
        )
    };
    let ties = |busy: &str| coded(&project(&text(busy)).beats, "W-BEAT-PRIORITY-TIE").len();
    assert_eq!(ties("tomas"), 0);
    assert_eq!(ties("mara"), 1);
}

/// A count compared with a count records each query once, decided or not:
/// `mara`'s comparison is decided, `tomas`'s is not, and the query after it is
/// still the same one for both.
#[test]
fn counts_compared_with_counts_keep_the_members_queries_in_line() {
    let p = project(&rota(
        "  met: { args: [villager], tier: run }\n",
        "<beat id=\"m\" on=\"hour\" once=\"false\">\n  ::assert{met(tomas)}\n  \
         @narrator: met\n</beat>\n\n\
         <beat id=\"w\" on=\"hour\" for=\"kind:villager\" once=\"false\">\n  \
         @narrator{when=\"count('met', [occasion.target]) < count('busy', ['_']) \
         && holds('busy', ['tomas'])\"}: here\n</beat>\n",
    ));
    assert!(
        p.per_file.iter().all(|d| d.severity != Severity::Error),
        "{:?}",
        p.per_file
    );
    let redundant = coded(&p.project, "W-FACT-GUARANTEED");
    assert!(
        redundant.len() == 1 && redundant[0].message.contains("`holds('busy', ['tomas'])`"),
        "{:?}",
        p.project
    );
}

/// The beat passes' `W-BEAT-PRIORITY-TIE`s over the documents `texts`.
fn ties_across(texts: &[String]) -> usize {
    let inputs: Vec<CheckInput> = texts.iter().map(|t| input(t)).collect();
    let parsed = inputs
        .iter()
        .enumerate()
        .map(|(i, input)| {
            let (doc, _) = lute_syntax::parse(&input.text);
            (PathBuf::from(format!("lore/{i}.lute")), doc)
        })
        .collect();
    let docs = ProjectDocs::parse(parsed, inputs[0].snapshot());
    let views = docs.views();
    let foldeds: Vec<FoldedEnv> = docs
        .documents()
        .iter()
        .zip(&inputs)
        .map(|((_, doc), input)| fold_env(doc, input).0)
        .collect();
    let refs: Vec<&FoldedEnv> = foldeds.iter().collect();
    check_project_beats(
        &views,
        &refs,
        &lute_check::cast::fact_producers(&views, &Default::default()),
        None,
        &Default::default(),
    )
    .iter()
    .filter(|(_, d)| d.code == "W-BEAT-PRIORITY-TIE")
    .count()
}

/// Each beat's condition means what its own document's defs say, also once
/// the two are joined: `b`'s `free` is not `a`'s. The conditional beat comes
/// first, or the unconditional one would shadow it and no tie be asked about.
#[test]
fn a_def_of_one_document_does_not_settle_the_other_beats_condition() {
    let text = |id: &str, free: &str, when: &str| {
        format!(
            "---\nkind: lore\nid: {id}\ntitle: {id}\nentities:\n  \
             villager: {{ members: [mara, tomas] }}\nrelations:\n  \
             busy: {{ args: [villager], tier: run }}\ndefs:\n  free: \"{free}\"\n---\n\
             <beat id=\"{id}\" on=\"talk\" target=\"kind:villager\" once=\"false\"{when}>\n  \
             @narrator: {id}\n</beat>\n"
        )
    };
    let ties = ties_across(&[
        text("a", "holds('busy', ['mara'])", " when=\"@free\""),
        text("b", "false", ""),
    ]);
    assert_eq!(ties, 1);
}

/// #446: the occasion's gate and the beat's `when` are one condition, also
/// when one reads the member and the other any member.
#[test]
fn a_gate_and_a_when_are_one_condition_where_nothing_runs_between_them() {
    use OccasionJudge::{After, Before};
    use OccasionSelect::{All, First, Sequence};
    const MINE: &str = "holds('open', [occasion.target])";
    const ANY: &str = "holds('open', ['_'])";
    const NOT_MINE: &str = "!holds('open', [occasion.target])";
    const NOT_ANY: &str = "!holds('open', ['_'])";
    let dead = |select, judge, target: &str, gate: &str, when: &str| {
        let text = rota(
            &format!("{SHUT}  gone: {{ args: [villager], tier: run }}\n"),
            &format!(
                "<beat id=\"a\" on=\"talk\" target=\"{target}\" once=\"false\" \
                 when=\"{when}\">\n  @narrator: a\n</beat>\n"
            ),
        );
        let p = analyze(&talk_input(&text, Some(gate), select, judge));
        coded(&p.per_file, "E-BEAT-UNREACHABLE").len()
            + coded(&p.project, "E-BEAT-UNREACHABLE").len()
    };
    let all = "kind:villager";
    assert_eq!(dead(First, After, all, MINE, NOT_ANY), 1);
    assert_eq!(dead(All, After, all, MINE, NOT_ANY), 1);
    assert_eq!(dead(First, After, "villager.mara", MINE, NOT_ANY), 1);
    // A value read beside the query is judged for the member too.
    let but_tomas = "holds('open', [occasion.target]) && occasion.target != 'tomas'";
    assert_eq!(dead(First, After, all, but_tomas, NOT_ANY), 1);
    // A single-target beat reads its own member, whatever another beat's
    // members type `occasion.target` with in the document.
    let p = analyze(&gated_input(
        &lore(
            "<beat id=\"hi\" on=\"talk\" target=\"villager.mara\" once=\"false\">\n  \
             @narrator: hi\n</beat>\n\n\
             <beat id=\"land\" on=\"landed\" target=\"kind:fish\" once=\"false\">\n  \
             @narrator: a fish\n</beat>\n",
        ),
        Some("occasion.target == 'mara' && !holds('found', [occasion.target])"),
    ));
    let dead_beats = [&p.per_file, &p.project].map(|ds| coded(ds, "E-BEAT-UNREACHABLE").len());
    assert_eq!(dead_beats, [0, 0], "{:?}", diagnostics(&p));
    // The other way round: the gate reads any member, the `when` this one.
    assert_eq!(dead(First, After, all, NOT_ANY, MINE), 1);
    // Some member's fact says nothing of this one's.
    assert_eq!(dead(First, After, all, ANY, NOT_MINE), 0);
    // Judged after the raise, with nothing that can have run since.
    assert_eq!(dead(Sequence, After, all, MINE, NOT_ANY), 1);
    assert_eq!(dead(First, Before, all, MINE, NOT_ANY), 1);
    assert_eq!(dead(Sequence, Before, all, MINE, NOT_MINE), 1);
    // A gate no member can pass is certain however the beats are judged.
    assert_eq!(
        dead(
            Sequence,
            After,
            all,
            "holds('gone', [occasion.target])",
            "true"
        ),
        1
    );
}

/// Where something can run between the raise and the `when` — another beat of
/// a `sequence` raise, a quest with an objective there under `judge: before` —
/// a fact may have changed, and only what the gate says by itself is certain.
/// Only the project pass knows whether anything can.
#[test]
fn a_when_is_apart_from_the_gate_only_where_something_can_run_between_them() {
    use OccasionJudge::{After, Before};
    use OccasionSelect::{First, Sequence};
    let beat = |id: &str, target: &str, when: &str| {
        format!(
            "<beat id=\"{id}\" on=\"talk\" target=\"{target}\" once=\"false\" \
             when=\"{when}\">\n  @narrator: {id}\n</beat>\n\n"
        )
    };
    // [per-file, project] reports of the gate's member needing nobody open.
    let dead = |select, judge, target: &str, more: &str, quests: &[&str]| {
        let text = rota(SHUT, &(beat("a", target, "!holds('open', ['_'])") + more));
        let gate = Some("holds('open', [occasion.target])");
        let p = analyze_beside(&talk_input(&text, gate, select, judge), quests);
        [&p.per_file, &p.project].map(|ds| coded(ds, "E-BEAT-UNREACHABLE").len())
    };
    let all = "kind:villager";
    let mara = "villager.mara";
    assert_eq!(dead(Sequence, After, all, "", &[]), [0, 1]);
    assert_eq!(dead(First, Before, all, "", &[]), [0, 1]);
    // Another beat answering the same raise may be presented first.
    let second = beat("b", mara, "true");
    assert_eq!(dead(Sequence, After, all, &second, &[]), [0, 0]);
    // One for another member answers no raise the first does.
    let other = beat("b", "villager.tomas", "true");
    assert_eq!(dead(Sequence, After, mara, &other, &[]), [0, 1]);
    // A second beat is nothing to `judge: before`, a quest nothing to `sequence`.
    assert_eq!(dead(First, Before, all, &second, &[]), [0, 1]);
    let quest = |body: &str| {
        format!(
            "---\nkind: quest\nid: qs\n---\n\n<quest id=\"watch\" title=\"Watch\" \
             start=\"true\">\n  {body}\n</quest>\n"
        )
    };
    let objective = |on: &str| {
        quest(&format!(
            "<objective id=\"o\" title=\"O\" on=\"{on}\" done=\"true\"/>"
        ))
    };
    let listening = objective("talk");
    assert_eq!(dead(First, Before, all, "", &[&listening]), [0, 0]);
    assert_eq!(dead(Sequence, After, all, "", &[&listening]), [0, 1]);
    assert_eq!(
        dead(First, Before, all, "", &[&objective("landed")]),
        [0, 1]
    );
    // #457: an `<on>` handler runs after the beats, so it changes nothing
    // their `when`s read.
    let handler = quest("<on event=\"talk\">\n    @narrator: Heard.\n  </on>");
    assert_eq!(dead(First, Before, all, "", &[&handler]), [0, 1]);
}

/// The project pass, too, reads the gate's member as some member where only
/// its facts decide the `when`: nothing ever makes `gone` hold.
#[test]
fn the_project_pass_judges_a_gate_and_a_when_for_some_member() {
    let text = rota(
        &format!("{SHUT}  gone: {{ args: [villager], tier: run }}\n"),
        &kind_beat("a", "holds('open', ['_']) == holds('gone', ['_'])"),
    );
    let p = analyze(&gated_input(
        &text,
        Some("holds('open', [occasion.target])"),
    ));
    let dead = [&p.per_file, &p.project].map(|ds| coded(ds, "E-BEAT-UNREACHABLE").len());
    assert_eq!(dead, [0, 1], "{:?}", diagnostics(&p));
}

/// Two beats that exclude each other only under the gate do not tie under
/// `judge: before`, unless a quest may change the state before their `when`s.
#[test]
fn beats_exclusive_under_the_gate_tie_only_where_a_quest_may_run_between() {
    let text = rota(
        "state:\n  run.mood: { type: { enum: [calm, angry, sad] }, default: calm }\n",
        &(kind_beat("a", "run.mood != 'calm'") + &kind_beat("b", "run.mood != 'angry'")),
    );
    let ties = |quests: &[&str]| {
        let input = talk_input(
            &text,
            Some("run.mood != 'sad'"),
            OccasionSelect::First,
            OccasionJudge::Before,
        );
        let p = analyze_beside(&input, quests);
        coded(&p.beats, "W-BEAT-PRIORITY-TIE").len()
    };
    assert_eq!(ties(&[]), 0);
    assert_eq!(
        ties(&[
            "---\nkind: quest\nid: qs\n---\n\n<quest id=\"watch\" title=\"Watch\" \
                start=\"true\">\n  <objective id=\"o\" title=\"O\" on=\"talk\" done=\"true\"/>\n\
                </quest>\n"
        ]),
        1
    );
}
