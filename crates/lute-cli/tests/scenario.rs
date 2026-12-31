//! `lute scenario` acceptance (connectivity T14, dsl §5:571-584): the
//! project-wide, read-only reporting surface over everything §4 computes —
//! bare `lute scenario` prints the assembled topological graph, `reach
//! <nodeId>` reports a node's reachability verdict, and `envelope <nodeId>`
//! (or `envelope quest:<id>`) prints the Guaranteed/Possible tables plus the
//! `Possible \ Guaranteed` warning-grade reads T11 computes-and-drops from
//! default whole-project `check` (dsl §6). ALSO: a whole-project `check` regression
//! confirming the full §6 diagnostics table is wired (`E-CONN-UNKNOWN-NODE`
//! exits non-zero) — connectivity T14's "Also confirm" step.

use crate::support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn write(dir: &std::path::Path, rel: &str, text: &str) -> PathBuf {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, text).unwrap();
    path
}

fn run(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// A minimal valid core-only `lute.project.yaml` (mirrors
/// `check_project_multi.rs`'s own helper) — used by the cross-root
/// duplicate-node fixture to force TWO independently resolved project
/// roots under one walked directory.
fn core_only_project_yaml() -> String {
    "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n".to_string()
}

/// A scene doc setting `user.a` unconditionally on entry (no `after`) — the
/// upstream node the guaranteed-envelope test's `B` scene routes through.
fn scene_sets_user_a(character: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: {character}\nseason: 1\nepisode: 1\n\
         state:\n  user.a: {{ type: int }}\n---\n## Shot 1.\n::set{{user.a = 1}}\n"
    )
}

/// A scene doc declaring `after: visited(<after_key>)` with no reads of its
/// own — used for the bare-graph/reach/guaranteed-envelope fixtures.
fn scene_after(character: &str, after_key: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: {character}\nseason: 1\nepisode: 1\n\
         after: 'visited(\"{after_key}\")'\n---\n## Shot 1.\n@narrator: hi\n"
    )
}

/// A scene doc setting `user.z` unconditionally on entry (no `after`) — the
/// route that DOES set `user.z`, for the `Possible \ Guaranteed` fixture
/// (paired with a sibling route that never sets it).
fn scene_sets_user_z(character: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: {character}\nseason: 1\nepisode: 1\n\
         state:\n  user.z: {{ type: int }}\n---\n## Shot 1.\n::set{{user.z = 1}}\n"
    )
}

/// A scene doc declaring `after: visited(a) || visited(b)` that reads
/// `user.z` via a plain `::set` RHS — the entry-dependent read shape needed
/// to trigger a concrete `Possible \ Guaranteed` warning READ (contract #2),
/// mirrors `check_project.rs`'s own `scene_reading_user_z` fixture.
fn scene_reading_user_z_after_or(character: &str, a_key: &str, b_key: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: {character}\nseason: 1\nepisode: 1\n\
         after: 'visited(\"{a_key}\") || visited(\"{b_key}\")'\n\
         state:\n  user.z: {{ type: int }}\n  user.out: {{ type: int }}\n---\n\
         ## Shot 1.\n::set{{user.out = user.z}}\n"
    )
}

/// A self-contained, otherwise-CLEAN `kind: quest` doc declaring exactly one
/// quest id, with NO `after` attribute — mirrors `check_project.rs`'s own
/// `clean_quest_doc` helper.
fn quest_no_after(quest_id: &str) -> String {
    format!(
        "---\nkind: quest\nstate:\n  run.done: {{ type: bool, default: false }}\n---\n\
         <quest id=\"{quest_id}\">\n<objective id=\"o\" done=\"run.done\"/>\n</quest>\n"
    )
}

// --- brief Step 1 tests --------------------------------------------------

#[test]
fn scenario_envelope_reports_guaranteed_for_scene() {
    // A (entry, sets user.a unconditionally) <- B (after visited(A key)).
    // `user.a` is B's ONLY route's unconditional write, so `user.a ∈
    // Guaranteed(B)` — the envelope table must print it under a header
    // carrying the §2.6 "under your declared routes" qualifier.
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-guaranteed");
    write(&dir, "a.lute", &scene_sets_user_a("a"));
    write(&dir, "b.lute", &scene_after("b", "a.s01ep01"));

    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "b.s01ep01",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(out_text.contains("user.a"), "{out_text}");
    assert!(
        out_text.contains("under your declared routes"),
        "{out_text}"
    );
}

#[test]
fn scenario_envelope_quest_without_follows_shows_defaults_note() {
    // `someQuest` has no `start`: it is accept-driven, so `follows` would be
    // no entry route (dsl 0.53.0 §7.1) and the note must not recommend it.
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-quest-defaults");
    write(&dir, "q.lute", &quest_no_after("someQuest"));

    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "quest:someQuest",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(
        out_text.contains(
            "quest:someQuest is accept-driven, and an accept activates it whatever `follows` \
             says, so `follows` is never an entry route and would not enrich this table."
        ),
        "{out_text}"
    );
    assert!(
        !out_text.contains("would enrich this table with"),
        "{out_text}"
    );
}

/// A quest with a `start` takes a declared `follows` as its route, so the
/// note still says declaring one would enrich the table.
#[test]
fn scenario_envelope_started_quest_without_follows_recommends_follows() {
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-quest-started");
    write(
        &dir,
        "q.lute",
        "---\nkind: quest\nstate:\n  run.done: { type: bool, default: false }\n---\n\
         <quest id=\"startedQuest\" start=\"true\">\n<objective id=\"o\" done=\"run.done\"/>\n\
         </quest>\n",
    );

    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "quest:startedQuest",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(
        out_text.contains(
            "declaring `follows` on quest:startedQuest would enrich this table with the full \
             project-resolved envelope."
        ),
        "{out_text}"
    );
}

#[test]
fn scenario_envelope_scene_falls_back_to_dd_floor_when_graph_cycle_empties_envs() {
    // p <-> q form a prerequisite cycle -- both are cycle MEMBERS, so
    // `assemble_graph` excludes each from `topo_order` (per-node cycle
    // recovery, spec §4.1) and `envelope::propagate` never inserts an `Env`
    // for `p` (or `q`) into `envs`. `scenario envelope p.s01ep01` must fall
    // back to the D/D schema-default floor (mirrors T12's quest fallback),
    // never empty tables.
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-cycle-floor");
    let p = "---\nkind: scene\ncharacter: p\nseason: 1\nepisode: 1\n\
             after: 'visited(\"q.s01ep01\")'\nstate:\n  run.known: { type: int, default: 0 }\n\
             ---\n## Shot 1.\n@narrator: hi\n";
    let q = "---\nkind: scene\ncharacter: q\nseason: 1\nepisode: 1\n\
             after: 'visited(\"p.s01ep01\")'\n---\n## Shot 1.\n@narrator: hi\n";
    write(&dir, "p.lute", p);
    write(&dir, "q.lute", q);

    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "p.s01ep01",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    // Anchor on the actual table HEADINGS ("Guaranteed (safe to read" /
    // "Possible (set on"), not bare "Guaranteed"/"Possible" -- the prepended
    // E-CONN-CYCLE note now also contains the words "Guaranteed/Possible".
    let after_heading = out_text
        .split_once("Guaranteed (safe to read")
        .unwrap_or_else(|| panic!("no Guaranteed heading: {out_text}"))
        .1;
    let guaranteed_block = after_heading
        .split_once("Possible (set on")
        .unwrap_or_else(|| panic!("no Possible heading after Guaranteed: {out_text}"))
        .0;
    assert!(
        guaranteed_block.contains("run.known"),
        "a cycle-emptied envs entry must fall back to the D/D schema-default floor, not empty \
         tables, got Guaranteed block:\n{guaranteed_block}\nfull output:\n{out_text}"
    );
}

#[test]
fn scenario_envelope_cyclic_project_announces_e_conn_cycle_degraded() {
    // C-honesty (persona review): on a project WITH a prerequisite cycle,
    // `reach` already prints an explicit `E-CONN-CYCLE` verdict, but
    // `envelope` used to print only the D/D floor tables with NO indication
    // the emptiness/floor was CYCLE-caused -- silently indistinguishable
    // from a genuinely-empty envelope. `envelope` must now announce the
    // cycle-degraded state explicitly, mirroring `reach`'s wording, and
    // (like `reach`'s cyclic case) still exit 0.
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-cycle-announce");
    let p = "---\nkind: scene\ncharacter: p\nseason: 1\nepisode: 1\n\
             after: 'visited(\"q.s01ep01\")'\nstate:\n  run.known: { type: int, default: 0 }\n\
             ---\n## Shot 1.\n@narrator: hi\n";
    let q = "---\nkind: scene\ncharacter: q\nseason: 1\nepisode: 1\n\
             after: 'visited(\"p.s01ep01\")'\n---\n## Shot 1.\n@narrator: hi\n";
    write(&dir, "p.lute", p);
    write(&dir, "q.lute", q);

    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "p.s01ep01",
    ]);
    let out_text = stdout(&out);
    assert!(
        out.status.success(),
        "cyclic envelope must exit 0 like reach: {out_text}"
    );
    // The explicit cycle note, mirroring `reach`'s E-CONN-CYCLE wording.
    assert!(
        out_text.contains("E-CONN-CYCLE"),
        "envelope must name the cycle code: {out_text}"
    );
    assert!(
        out_text.contains("cycle"),
        "envelope must explain the emptiness is cycle-caused, not silently empty: {out_text}"
    );
    // Cross-check the same project's `reach` DOES announce the cycle, so the
    // two views are now consistent rather than reach-only.
    let reach_out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "p.s01ep01",
    ]);
    assert!(
        stdout(&reach_out).contains("E-CONN-CYCLE"),
        "{}",
        stdout(&reach_out)
    );
}

#[test]
fn scenario_envelope_plain_quest_on_cyclic_root_no_cycle_note() {
    // False-positive fix (cross-model review): a plain (after-less) quest's
    // envelope is the defaults-only D/D floor `quest_envelope` returns when
    // `q.after.is_none()` REGARDLESS of graph topology -- so that quest's
    // tables did NOT degrade because of the root's cycle. Printing the
    // E-CONN-CYCLE degradation note for it is factually wrong. The quest
    // cycle note must therefore be gated on the quest being graph-positioned
    // (`after.is_some()`); the cyclic SCENE case still announces the note
    // (sibling test `scenario_envelope_cyclic_project_announces_e_conn_cycle_degraded`).
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-plain-quest-cyclic-root");
    // p <-> q form a prerequisite cycle in this same resolved root.
    let p = "---\nkind: scene\ncharacter: p\nseason: 1\nepisode: 1\n\
             after: 'visited(\"q.s01ep01\")'\n---\n## Shot 1.\n@narrator: hi\n";
    let q = "---\nkind: scene\ncharacter: q\nseason: 1\nepisode: 1\n\
             after: 'visited(\"p.s01ep01\")'\n---\n## Shot 1.\n@narrator: hi\n";
    write(&dir, "p.lute", p);
    write(&dir, "q.lute", q);
    // A plain, after-less quest sharing this same resolved root.
    write(&dir, "quest.lute", &quest_no_after("plainQuest"));

    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "quest:plainQuest",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    // No cycle-degradation note for an after-less quest: its floor is
    // topology-independent, so the note would misattribute a non-degradation.
    assert!(
        !out_text.contains("E-CONN-CYCLE"),
        "a plain (after-less) quest's D/D floor does not degrade due to the root cycle, so no \
         cycle note must be printed: {out_text}"
    );
    // Its normal defaults-only tables still print (the enrichment note fires;
    // `plainQuest` is accept-driven, so the note names that).
    assert!(out_text.contains("Guaranteed (safe to read"), "{out_text}");
    assert!(
        out_text.contains("defaults-only `D` table; quest:plainQuest is accept-driven"),
        "{out_text}"
    );
}

#[test]
fn scenario_cycle_independent_scene_keeps_real_reach_and_envelope() {
    // Per-node cycle recovery (spec §4.1): a root containing a p <-> q
    // prerequisite cycle ALSO contains a cycle-INDEPENDENT entry scene `ind`.
    // The cycle degrades ONLY its own members -- `ind` reports its real
    // Reachable verdict and a real envelope with NO cycle note, while a cycle
    // MEMBER (p) still shows the Unknown / E-CONN-CYCLE per-node degradation.
    // This is the observable contract the whole-root blanking used to break:
    // before the fix, `ind` went dark (Unknown, cycle note) purely because a
    // SIBLING pair was cyclic.
    let dir = lute_scratch::ScratchDir::named("scenario-cycle-independent");
    let ind = "---\nkind: scene\ncharacter: ind\nseason: 1\nepisode: 1\n\
               state:\n  run.known: { type: int, default: 0 }\n---\n## Shot 1.\n@narrator: hi\n";
    let p = "---\nkind: scene\ncharacter: p\nseason: 1\nepisode: 1\n\
             after: 'visited(\"q.s01ep01\")'\n---\n## Shot 1.\n@narrator: hi\n";
    let q = "---\nkind: scene\ncharacter: q\nseason: 1\nepisode: 1\n\
             after: 'visited(\"p.s01ep01\")'\n---\n## Shot 1.\n@narrator: hi\n";
    write(&dir, "ind.lute", ind);
    write(&dir, "p.lute", p);
    write(&dir, "q.lute", q);

    // Independent node: real Reachable verdict, NO cycle wording.
    let reach_ind = stdout(&run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "ind.s01ep01",
    ]));
    assert!(
        reach_ind.contains("Reachable"),
        "cycle-independent scene must report its real Reachable verdict, not the cycle-Unknown \
         fallback: {reach_ind}"
    );
    assert!(
        !reach_ind.contains("E-CONN-CYCLE"),
        "cycle-independent scene's reach must not mention the sibling cycle: {reach_ind}"
    );

    // Independent node: real envelope, NO cycle note.
    let env_ind = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "ind.s01ep01",
    ]);
    let env_ind_text = stdout(&env_ind);
    assert!(env_ind.status.success(), "{env_ind_text}");
    assert!(
        !env_ind_text.contains("E-CONN-CYCLE"),
        "cycle-independent scene's envelope must have no cycle note: {env_ind_text}"
    );
    assert!(
        env_ind_text.contains("Guaranteed (safe to read"),
        "cycle-independent scene must still print its real envelope tables: {env_ind_text}"
    );
    // Its own schema-default `run.known` is genuinely guaranteed (entry node).
    let guaranteed_block = env_ind_text
        .split_once("Guaranteed (safe to read")
        .unwrap_or_else(|| panic!("no Guaranteed heading: {env_ind_text}"))
        .1
        .split_once("Possible (set on")
        .unwrap_or_else(|| panic!("no Possible heading: {env_ind_text}"))
        .0;
    assert!(guaranteed_block.contains("run.known"), "{env_ind_text}");

    // Contrast: a cycle MEMBER still degrades with the per-node cycle note in
    // BOTH views, and both still exit 0 (read-only surface, no NEW failure).
    let reach_p = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "p.s01ep01",
    ]);
    assert!(reach_p.status.success(), "{}", stdout(&reach_p));
    assert!(
        stdout(&reach_p).contains("E-CONN-CYCLE"),
        "cycle-member reach must still show the per-node cycle degradation: {}",
        stdout(&reach_p)
    );
    let env_p = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "p.s01ep01",
    ]);
    assert!(env_p.status.success(), "{}", stdout(&env_p));
    assert!(
        stdout(&env_p).contains("E-CONN-CYCLE"),
        "cycle-member envelope must still show the per-node cycle note: {}",
        stdout(&env_p)
    );
}

#[test]
fn scenario_envelope_header_carries_pre_entry_label() {
    // Persona review comprehension nit: the Guaranteed/Possible tables report
    // state available when control REACHES the node, BEFORE the node's own
    // writes -- both personas misread it as the node's own effects. The
    // header must carry an explicit pre-entry label.
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-pre-entry");
    write(&dir, "a.lute", &scene_sets_user_a("a"));
    write(&dir, "b.lute", &scene_after("b", "a.s01ep01"));

    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "b.s01ep01",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(
        out_text.contains("pre-entry"),
        "header must carry the pre-entry label: {out_text}"
    );
    assert!(
        out_text.contains("before its own writes"),
        "header must clarify the tables are before the node's own writes: {out_text}"
    );
}

#[test]
fn connectivity_t15_corpus_example_envelope_shows_guaranteed_cross_scene_read() {
    // Connectivity T15 grounding: docs/examples/connected-outro.lute
    // declares `after: visited("kestrel.s01ep01")` (connected-intro.lute's
    // canonical key) and reads `user.sawOverlook` -- a user-tier path with NO
    // schema default, guaranteed ONLY because the sole declared route
    // unconditionally `::set`s it. `lute scenario envelope` must report it
    // under the Guaranteed table, carrying the §2.6 declared-routes
    // qualifier.
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples");
    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        examples.to_str().unwrap(),
        "--node",
        "kestrel.s01ep02",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(
        out_text.contains("under your declared routes"),
        "{out_text}"
    );
    // Pin the path to the GUARANTEED section specifically -- the printer
    // always emits a "Guaranteed" heading and `user.sawOverlook` ALSO
    // appears in the (superset) "Possible" section regardless of whether
    // it is guaranteed, so a bare substring check on the whole output
    // would stay green even if the path dropped OUT of Guaranteed into
    // Possible-only. Slice the block between the "Guaranteed" heading and
    // the next ("Possible") heading and require the path inside THAT
    // slice.
    let after_heading = out_text
        .split_once("Guaranteed")
        .unwrap_or_else(|| panic!("no Guaranteed heading: {out_text}"))
        .1;
    let guaranteed_block = after_heading
        .split_once("Possible")
        .unwrap_or_else(|| panic!("no Possible heading after Guaranteed: {out_text}"))
        .0;
    assert!(
        guaranteed_block.contains("user.sawOverlook"),
        "user.sawOverlook must be listed WITHIN the Guaranteed section specifically \
         (cross-scene proof, not merely Possible), got Guaranteed block:\n{guaranteed_block}\n\
         full output:\n{out_text}"
    );
}

// --- additional T14 contract coverage ------------------------------------

#[test]
fn bare_scenario_prints_nonempty_topological_graph() {
    let dir = lute_scratch::ScratchDir::named("scenario-bare-graph");
    write(&dir, "a.lute", &scene_sets_user_a("a"));
    write(&dir, "b.lute", &scene_after("b", "a.s01ep01"));

    let out = run(&["scenario", "graph", "--project", dir.to_str().unwrap()]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(
        !out_text.trim().is_empty(),
        "bare scenario must print a nonempty graph"
    );
    assert!(out_text.contains("scene(a.s01ep01)"), "{out_text}");
    assert!(out_text.contains("scene(b.s01ep01)"), "{out_text}");
    // Topological ordering: A (no prerequisite) must be reported before B
    // (after visited(A)) — a real edge, not just node names dumped flat.
    let a_pos = out_text.find("scene(a.s01ep01)").unwrap();
    let b_pos = out_text.find("scene(b.s01ep01)").unwrap();
    assert!(
        a_pos < b_pos,
        "A must precede B in topological order: {out_text}"
    );
}

#[test]
fn scenario_reach_prints_reachability_verdict() {
    let dir = lute_scratch::ScratchDir::named("scenario-reach");
    write(&dir, "a.lute", &scene_sets_user_a("a"));
    write(&dir, "b.lute", &scene_after("b", "a.s01ep01"));

    let out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "b.s01ep01",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(out_text.contains("Reachable"), "{out_text}");
    // The reachability CLAIM itself carries the §2.6 declared-routes hedge.
    assert!(
        out_text.contains("under your declared routes"),
        "{out_text}"
    );
    // The declared prerequisite is shown structurally (not flattened away).
    assert!(out_text.contains("visited(\"a.s01ep01\")"), "{out_text}");
}

#[test]
fn scenario_envelope_explicitly_lists_possible_not_guaranteed_warning_read() {
    // Contract #2: T11 computes-and-drops the `Possible \ Guaranteed`
    // warning-grade read from default whole-project `check`; T14 must RE-derive
    // and print it explicitly for the requested node, not merely dump the
    // two sets and expect a diff. `a` unconditionally sets `user.z`, `b`
    // never does; `x after: visited(a) || visited(b)` reads `user.z`, so
    // `user.z ∈ Possible(x) \ Guaranteed(x)` — a concrete warning READ.
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-warning-read");
    write(&dir, "a.lute", &scene_sets_user_z("a"));
    write(
        &dir,
        "b.lute",
        "---\nkind: scene\ncharacter: b\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n",
    );
    write(
        &dir,
        "x.lute",
        &scene_reading_user_z_after_or("x", "a.s01ep01", "b.s01ep01"),
    );

    // Default whole-project `check` must NOT surface this warning grade at all
    // (T11's compute-and-drop default stays unchanged).
    let cp = run(&["check", "--project", dir.to_str().unwrap()]);
    assert!(cp.status.success(), "{}", stdout(&cp));
    let cp_text = stdout(&cp);
    assert!(!cp_text.contains("E-STATE-MAYBE-UNAVAILABLE"), "{cp_text}");

    // `lute scenario envelope` explicitly surfaces it for the requested node.
    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "x.s01ep01",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(out_text.contains("user.z"), "{out_text}");
    assert!(
        out_text.contains("not yet guaranteed") || out_text.contains("Possible"),
        "must explicitly name the Possible\\Guaranteed warning class: {out_text}"
    );
}

// --- "Also confirm" (Step 3): whole-project check's full §6 diagnostics table --

#[test]
fn check_project_unknown_node_exits_nonzero_with_e_conn_unknown_node() {
    let dir = lute_scratch::ScratchDir::named("scenario-check-project-unknown-node");
    write(&dir, "x.lute", &scene_after("x", "doesNotExist.s01ep01"));

    let out = run(&["check", "--project", dir.to_str().unwrap()]);
    let out_text = stdout(&out);
    assert!(
        !out.status.success(),
        "unknown node must exit non-zero: {out_text}"
    );
    assert!(out_text.contains("E-CONN-UNKNOWN-NODE"), "{out_text}");
}

// --- Main review fixes -----------------------------------------------

#[test]
fn scenario_reach_on_cross_root_duplicate_node_id_is_ambiguous_not_silently_picked() {
    // Two INDEPENDENT project roots (subA/subB, each its own
    // `lute.project.yaml`), each declaring a scene with the SAME
    // character/season/episode triad -- the SAME canonical scene key
    // `c.s01ep01` in both. A scene/quest id is only unique WITHIN one
    // resolved root (dsl §2.3/§6.3); `lute scenario` must reject this as
    // ambiguous rather than silently reporting only the first root.
    let dir = lute_scratch::ScratchDir::named("scenario-cross-root-dup");
    write(&dir, "lute.project.yaml", &core_only_project_yaml());
    write(&dir, "subA/lute.project.yaml", &core_only_project_yaml());
    write(&dir, "subA/scene.lute", &scene_sets_user_a("c"));
    write(&dir, "subB/lute.project.yaml", &core_only_project_yaml());
    write(&dir, "subB/scene.lute", &scene_sets_user_a("c"));
    let sub_a = dir.join("subA").to_string_lossy().into_owned();
    let sub_b = dir.join("subB").to_string_lossy().into_owned();

    let reach_out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "c.s01ep01",
    ]);
    assert!(!reach_out.status.success(), "{}", stdout(&reach_out));
    let reach_err = stderr(&reach_out);
    assert!(reach_err.contains("ambiguous"), "{reach_err}");
    assert!(
        reach_err.contains("2"),
        "must name the match count: {reach_err}"
    );
    // The fix's observable contract is naming EVERY matching root, not
    // merely a count -- assert BOTH root paths appear, not just one.
    assert!(
        reach_err.contains(&sub_a),
        "must name subA's root path: {reach_err}"
    );
    assert!(
        reach_err.contains(&sub_b),
        "must name subB's root path: {reach_err}"
    );

    let env_out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "c.s01ep01",
    ]);
    assert!(!env_out.status.success(), "{}", stdout(&env_out));
    let env_err = stderr(&env_out);
    assert!(env_err.contains("ambiguous"), "{env_err}");
    assert!(
        env_err.contains(&sub_a),
        "must name subA's root path: {env_err}"
    );
    assert!(
        env_err.contains(&sub_b),
        "must name subB's root path: {env_err}"
    );
}

#[test]
fn scenario_reach_referenced_undeclared_node_reports_unknown_not_reachable_or_cycle() {
    // `completed("missingQuest")` and `visited("missingScene")` target ids
    // that are NEVER declared anywhere in the project. Before the fix, the
    // referenced-node verdict list mislabeled an undeclared quest as a
    // "plain quest, reachable" and an undeclared scene as evidence of an
    // `E-CONN-CYCLE`. Both must instead read Unknown, consistent with
    // `E-CONN-UNKNOWN-NODE`.
    let dir = lute_scratch::ScratchDir::named("scenario-undeclared-reference");
    write(
        &dir,
        "x.lute",
        &scene_after("x", "__never_declared_scene__"),
    );
    // Rewrite `x.lute` to reference a quest instead via `completed(...)`
    // is covered by a separate doc so both atom kinds are exercised.
    write(
        &dir,
        "q.lute",
        "---\nkind: scene\ncharacter: q\nseason: 1\nepisode: 1\n\
         after: 'completed(\"missingQuest\")'\n---\n## Shot 1.\n@narrator: hi\n",
    );

    let out_scene = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "x.s01ep01",
    ]);
    let text_scene = stdout(&out_scene);
    assert!(out_scene.status.success(), "{text_scene}");
    assert!(
        text_scene.contains("scene(__never_declared_scene__)"),
        "{text_scene}"
    );
    let referenced_line_scene = text_scene
        .lines()
        .find(|l| l.contains("scene(__never_declared_scene__)"))
        .unwrap();
    assert!(
        referenced_line_scene.contains("Unknown"),
        "{referenced_line_scene}"
    );
    assert!(
        !referenced_line_scene.contains("E-CONN-CYCLE"),
        "{referenced_line_scene}"
    );

    let out_quest = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "q.s01ep01",
    ]);
    let text_quest = stdout(&out_quest);
    assert!(out_quest.status.success(), "{text_quest}");
    let referenced_line_quest = text_quest
        .lines()
        .find(|l| l.contains("quest(missingQuest)"))
        .unwrap();
    assert!(
        referenced_line_quest.contains("Unknown"),
        "{referenced_line_quest}"
    );
    assert!(
        !referenced_line_quest.contains("Reachable"),
        "{referenced_line_quest}"
    );
}

#[test]
fn scenario_envelope_labels_scene_and_quest_possible_guaranteed_differently() {
    // Scene envelope's Possible\Guaranteed section is the T11 warning-grade
    // READ-SITE class (suppressed by default in whole-project `check`); a quest
    // envelope's is plain SET-difference inventory (`check_envelope` is
    // scene-only, so there is no read-site data for a quest at all). The
    // two sections must NOT share the same "suppressed... warning-grade
    // reads" wording.
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-label-scene");
    write(&dir, "a.lute", &scene_sets_user_a("a"));
    write(&dir, "b.lute", &scene_after("b", "a.s01ep01"));
    let out_scene = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "b.s01ep01",
    ]);
    let text_scene = stdout(&out_scene);
    assert!(out_scene.status.success(), "{text_scene}");
    assert!(text_scene.contains("warning-grade reads"), "{text_scene}");

    let qdir = lute_scratch::ScratchDir::named("scenario-envelope-label-quest");
    write(&qdir, "q.lute", &quest_no_after("labelQuest"));
    let out_quest = run(&[
        "scenario",
        "envelope",
        "--project",
        qdir.to_str().unwrap(),
        "--node",
        "quest:labelQuest",
    ]);
    let text_quest = stdout(&out_quest);
    assert!(out_quest.status.success(), "{text_quest}");
    assert!(!text_quest.contains("warning-grade reads"), "{text_quest}");
    assert!(text_quest.contains("inventory only"), "{text_quest}");
    // #33 / T4.10: author-facing output must name nothing the author cannot
    // look up. `T11` is an internal task label and
    // `check_quest_guard_defassign` is a Rust function; neither appears
    // anywhere on the website. The DOC COMMENT above the printer keeps both
    // deliberately — that reader has the source open, which is exactly the
    // audience this message was wrongly addressed to.
    assert!(!text_quest.contains("T11"), "{text_quest}");
    assert!(
        !text_quest.contains("check_quest_guard_defassign"),
        "{text_quest}"
    );
}

#[test]
fn scenario_envelope_ambiguous_quest_id_prints_ambiguity_note_not_arbitrary_pick() {
    // Two `<quest id="dup">` declarations in ONE resolved root (distinct
    // files, no import edge -- already an `E-QUEST-ID-DUP` case elsewhere).
    // `envelope quest:dup` must not silently report either declaration's
    // envelope as if it were unambiguous.
    let dir = lute_scratch::ScratchDir::named("scenario-ambiguous-quest-envelope");
    write(
        &dir,
        "q1.lute",
        "---\nkind: quest\nstate:\n  run.a: { type: bool, default: false }\n---\n\
         <quest id=\"dup\">\n<objective id=\"o\" done=\"run.a\"/>\n</quest>\n",
    );
    write(
        &dir,
        "q2.lute",
        "---\nkind: quest\nstate:\n  run.b: { type: bool, default: false }\n---\n\
         <quest id=\"dup\">\n<objective id=\"o\" done=\"run.b\"/>\n</quest>\n",
    );

    let out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "quest:dup",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(out_text.contains("ambiguous"), "{out_text}");
    assert!(out_text.contains("E-QUEST-ID-DUP"), "{out_text}");
    // The exact regression this test guards against: printing the note
    // AFTER (or alongside) one declaration's envelope table would also
    // satisfy the two assertions above -- assert NO envelope table (either
    // declaration's `run.a`/`run.b` "Guaranteed" section) is shown at all.
    assert!(!out_text.contains("Guaranteed"), "{out_text}");
    assert!(
        !out_text.contains("run.a") && !out_text.contains("run.b"),
        "{out_text}"
    );
}

#[test]
fn scenario_reach_and_envelope_on_duplicate_scene_key_prints_ambiguity_note_not_arbitrary_pick() {
    // Symmetric to the duplicate-quest-id fix above: two scene documents
    // computing the SAME canonical key (`E-CONN-EPISODE-ID-DUP`, T3) within
    // ONE resolved root. `key_set[key]` internally anchors at the FIRST
    // occurrence (mirrors `assemble_graph`'s own precedent) -- but `lute
    // scenario` must never surface that internal pick to the user as if it
    // were the single authoritative answer; both `reach` and `envelope`
    // must refuse with an explicit ambiguity note instead.
    let dir = lute_scratch::ScratchDir::named("scenario-ambiguous-scene-key");
    write(
        &dir,
        "a1.lute",
        "---\nkind: scene\ncharacter: dup\nseason: 1\nepisode: 1\n\
         state:\n  run.x: { type: bool, default: false }\n---\n\
         ## Shot 1.\n::set{run.x = true}\n",
    );
    write(
        &dir,
        "a2.lute",
        "---\nkind: scene\ncharacter: dup\nseason: 1\nepisode: 1\n\
         state:\n  run.y: { type: bool, default: false }\n---\n\
         ## Shot 1.\n::set{run.y = true}\n",
    );

    let reach_out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "dup.s01ep01",
    ]);
    let reach_text = stdout(&reach_out);
    assert!(reach_out.status.success(), "{reach_text}");
    assert!(reach_text.contains("ambiguous"), "{reach_text}");
    assert!(reach_text.contains("E-CONN-EPISODE-ID-DUP"), "{reach_text}");
    // The exact regression this guards against: printing the note
    // AFTER/alongside the normal reach verdict/formula output would also
    // satisfy the assertions above -- assert neither appears at all.
    assert!(!reach_text.contains("verdict:"), "{reach_text}");
    assert!(!reach_text.contains("after:"), "{reach_text}");

    let env_out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "dup.s01ep01",
    ]);
    let env_text = stdout(&env_out);
    assert!(env_out.status.success(), "{env_text}");
    assert!(env_text.contains("ambiguous"), "{env_text}");
    assert!(env_text.contains("E-CONN-EPISODE-ID-DUP"), "{env_text}");
    // Neither file's own data (nor a normal envelope table at all) leaks
    // through as if it were authoritative -- the exact regression this
    // test is named to prevent.
    assert!(!env_text.contains("Guaranteed"), "{env_text}");
    assert!(
        !env_text.contains("run.x") && !env_text.contains("run.y"),
        "must not silently show one file's data: {env_text}"
    );
}

#[test]
fn scenario_reach_formula_rendering_escapes_embedded_quote_and_backslash() {
    // `format_prereq` renders the PARSED atom id back to CEL-like text
    // (Main review): a raw `format!("\"{id}\"")` interpolation would
    // render an id containing an embedded `"`/`\` verbatim, breaking the
    // printed structure's own quoting into something malformed/misleading
    // (`visited("has"quote\slash")` — the closing `"` after `has` looks
    // like the STRING'S OWN closing quote, not part of the id). The CEL
    // `after` value below is itself properly CEL-escaped
    // (`\"` -> `"`, `\\` -> `\`), so `parse_prereq` resolves the atom id to
    // the literal Rust string `has"quote\slash` — the rendered output must
    // re-escape it the same way, not leak it raw.
    let dir = lute_scratch::ScratchDir::named("scenario-formula-escaping");
    write(
        &dir,
        "x.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
         after: 'visited(\"has\\\"quote\\\\slash\")'\n---\n## Shot 1.\n@narrator: hi\n",
    );

    let out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "x.s01ep01",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    // Properly escaped: a backslash before the embedded quote, and a
    // doubled backslash for the literal backslash in the id.
    assert!(
        out_text.contains(r#"visited("has\"quote\\slash")"#),
        "must render the atom id properly escaped, not raw: {out_text}"
    );
}

// --- whole-branch review fix: `quest:` prefix / scene-key collision -------

#[test]
fn scene_key_beginning_with_quest_prefix_is_selectable_via_explicit_scene_prefix() {
    // A scene's canonical key (`{character}.{episodeId}`) is an
    // unvalidated, author-controlled string -- `character` accepts any
    // YAML scalar, no charset restriction -- so it CAN literally begin
    // with `quest:` (colliding with the CLI's OWN `quest:<id>` selector
    // syntax). `quest:<id>` stays authoritative for an explicit quest
    // lookup (never silently re-tried as a scene), so such a scene must
    // be reachable via the symmetric explicit `scene:<key>` prefix
    // instead -- never permanently unselectable.
    let dir = lute_scratch::ScratchDir::named("scenario-quest-prefix-scene-key");
    write(
        &dir,
        "x.lute",
        "---\nkind: scene\ncharacter: \"quest:zzz\"\nseason: 1\nepisode: 1\n\
         state:\n  run.known: { type: bool, default: true }\n---\n\
         ## Shot 1.\n@narrator: hi\n",
    );

    let reach_out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "scene:quest:zzz.s01ep01",
    ]);
    let reach_text = stdout(&reach_out);
    assert!(reach_out.status.success(), "{reach_text}");
    assert!(
        reach_text.contains("scene(quest:zzz.s01ep01)"),
        "{reach_text}"
    );
    assert!(reach_text.contains("Reachable"), "{reach_text}");

    let env_out = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "scene:quest:zzz.s01ep01",
    ]);
    let env_text = stdout(&env_out);
    assert!(env_out.status.success(), "{env_text}");
    assert!(env_text.contains("scene(quest:zzz.s01ep01)"), "{env_text}");
    assert!(env_text.contains("run.known"), "{env_text}");

    // Without the explicit `scene:` prefix, the SAME text is treated as
    // an authoritative (never-guessed) quest lookup -- and since no quest
    // `zzz.s01ep01` is declared, it must fail as unknown, NOT silently
    // fall through to the colliding scene.
    let bare_out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "quest:zzz.s01ep01",
    ]);
    assert!(!bare_out.status.success(), "{}", stdout(&bare_out));
    assert!(
        stderr(&bare_out).contains("unknown node"),
        "{}",
        stderr(&bare_out)
    );
}

#[test]
fn scenario_bare_nodeid_matching_both_scene_key_and_quest_id_is_rejected_as_ambiguous() {
    // A BARE (unprefixed) nodeId that matches BOTH a declared scene key
    // and a declared quest id in the same root is genuinely ambiguous --
    // neither kind is silently preferred; the user must disambiguate with
    // an explicit `scene:`/`quest:` prefix.
    let dir = lute_scratch::ScratchDir::named("scenario-bare-both-match");
    write(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: dup\nseason: 1\nepisode: 1\n---\n\
         ## Shot 1.\n@narrator: hi\n",
    );
    write(&dir, "q.lute", &quest_no_after("dup.s01ep01"));

    let out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "dup.s01ep01",
    ]);
    assert!(!out.status.success(), "{}", stdout(&out));
    let err = stderr(&out);
    assert!(err.contains("ambiguous"), "{err}");
    assert!(err.contains("scene:dup.s01ep01"), "{err}");
    assert!(err.contains("quest:dup.s01ep01"), "{err}");
}

/// Defect B propagation: `lute scenario reach` must ALSO report a quest
/// with a dead REQUIRED objective as `Unreachable` (both directly, and
/// transitively through a scene's `completed(Q)` gate) -- the exact
/// surface whole-project `check`'s own `E-CONN-UNREACHABLE` shares its
/// `reach`/`unreachable_quests` data with.
#[test]
fn scenario_reach_reports_unreachable_for_dead_required_objective_quest() {
    let dir = lute_scratch::ScratchDir::named("scenario-reach-dead-required-objective");
    write(
        &dir,
        "deadquest.lute",
        "---\nkind: quest\n---\n<quest id=\"deadQuest\" start=\"true\">\n\
         <objective id=\"o\" done=\"false\"/>\n</quest>\n",
    );
    write(
        &dir,
        "gated.lute",
        "---\nkind: scene\ncharacter: repro\nseason: 1\nepisode: 1\n\
         after: 'completed(\"deadQuest\")'\n---\n## Shot 1.\n@narrator: hi\n",
    );

    let out_quest = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "quest:deadQuest",
    ]);
    let text_quest = stdout(&out_quest);
    assert!(text_quest.contains("Unreachable"), "{text_quest}");
    assert!(
        text_quest.contains("E-OBJECTIVE-UNSATISFIABLE"),
        "{text_quest}"
    );

    let out_scene = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "scene:repro.s01ep01",
    ]);
    let text_scene = stdout(&out_scene);
    assert!(text_scene.contains("Unreachable"), "{text_scene}");
    assert!(
        text_scene.contains("E-CONN-UNREACHABLE"),
        "the gated scene's own verdict must be E-CONN-UNREACHABLE: {text_scene}"
    );
}

// --- lang 0.8.0: `active` vs `completed` edge kinds in the three views ---

/// One root carrying BOTH quest-lifecycle edge kinds plus a `visited` one:
/// `scene(a.s01ep01) --visited--> quest(gate)`, then `quest(gate)` fanning out
/// to `quest(viaActive)` via `active("gate")` and `quest(viaCompleted)` via
/// `completed("gate")`. The two lifecycle edges are structurally identical, so
/// only the reported KIND can tell them apart.
fn both_edge_kinds_fixture() -> (lute_scratch::ScratchDir, String) {
    let dir = lute_scratch::ScratchDir::named("scenario-edge-kinds");
    write(
        &dir,
        "a.lute",
        "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n",
    );
    write(
        &dir,
        "q.lute",
        "---\nkind: quest\nstate:\n  run.done: { type: bool, default: false }\n---\n\
         <quest id=\"gate\" follows=\"visited('a.s01ep01')\">\n\
         <objective id=\"o1\" done=\"run.done\"/>\n</quest>\n\
         <quest id=\"viaActive\" follows=\"active('gate')\">\n\
         <objective id=\"o2\" done=\"run.done\"/>\n</quest>\n\
         <quest id=\"viaCompleted\" follows=\"completed('gate')\">\n\
         <objective id=\"o3\" done=\"run.done\"/>\n</quest>\n",
    );
    let path = dir.to_str().unwrap().to_string();
    (dir, path)
}

#[test]
fn scenario_json_reports_each_edge_kind_distinguishably() {
    let (_dir, path) = both_edge_kinds_fixture();
    let out = run(&["scenario", "graph", "--project", &path, "--json"]);
    assert!(out.status.success(), "{}", stdout(&out));

    let v = support::data(&out);
    let edges = v["roots"][0]["edges"].as_array().expect("edges array");

    let kinds_of = |to: &str| -> Vec<String> {
        edges
            .iter()
            .find(|e| e["from"] == "quest(gate)" && e["to"] == to)
            .unwrap_or_else(|| panic!("missing edge to {to}: {v}"))["kinds"]
            .as_array()
            .expect("kinds array")
            .iter()
            .map(|k| k.as_str().expect("kind token").to_string())
            .collect()
    };
    assert_eq!(kinds_of("quest(viaActive)"), vec!["active".to_string()]);
    assert_eq!(
        kinds_of("quest(viaCompleted)"),
        vec!["completed".to_string()]
    );

    // The pre-existing `visited` edge keeps reporting its own kind — the field
    // is uniform, not an `active`-only annotation.
    let visited_edge = edges
        .iter()
        .find(|e| e["to"] == "quest(gate)")
        .unwrap_or_else(|| panic!("missing visited edge: {v}"));
    assert_eq!(visited_edge["kinds"], serde_json::json!(["visited"]));

    // Additive only: `from`/`to` are untouched.
    assert_eq!(visited_edge["from"], "scene(a.s01ep01)");
}

#[test]
fn scenario_text_graph_labels_each_edge_kind() {
    let (_dir, path) = both_edge_kinds_fixture();
    let out = run(&["scenario", "graph", "--project", &path]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(
        out_text.contains("quest(gate) -> quest(viaActive) [active]"),
        "the text view must name the `active` edge kind: {out_text}"
    );
    assert!(
        out_text.contains("quest(gate) -> quest(viaCompleted) [completed]"),
        "the text view must name the `completed` edge kind: {out_text}"
    );
    assert!(
        out_text.contains("scene(a.s01ep01) -> quest(gate) [visited]"),
        "the text view must name the `visited` edge kind: {out_text}"
    );
}

#[test]
fn scenario_dot_dashes_active_edges_only_and_is_deterministic() {
    let (_dir, path) = both_edge_kinds_fixture();
    let out = run(&["scenario", "graph", "--project", &path, "--format", "dot"]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(
        out_text.contains("\"quest(gate)\" -> \"quest(viaActive)\" [style=dashed];"),
        "an `active` edge must be dashed: {out_text}"
    );
    assert!(
        out_text.contains("\"quest(gate)\" -> \"quest(viaCompleted)\";"),
        "a `completed` edge must keep the plain solid style: {out_text}"
    );
    assert!(
        out_text.contains("\"scene(a.s01ep01)\" -> \"quest(gate)\";"),
        "a `visited` edge must keep the plain solid style: {out_text}"
    );

    let again = stdout(&run(&[
        "scenario",
        "graph",
        "--project",
        &path,
        "--format",
        "dot",
    ]));
    assert_eq!(
        out_text, again,
        "dot output must be byte-identical across runs"
    );
}

#[test]
fn scenario_reach_accepts_an_active_prerequisite() {
    // End-to-end: `active(…)` must survive the per-file grammar check
    // (no E-CONN-PROFILE) and resolve to a real, reachable verdict. The
    // quests start (`start="true"`): an accept-driven quest with nothing
    // accepting it has no route, its `follows` included (dsl 0.53.0 §7.1).
    let (dir, path) = both_edge_kinds_fixture();
    let q = dir.join("q.lute");
    let started = std::fs::read_to_string(&q)
        .unwrap()
        .replace(" follows=", " start=\"true\" follows=");
    std::fs::write(&q, started).unwrap();
    let out = run(&[
        "scenario",
        "reach",
        "--project",
        &path,
        "--node",
        "quest:viaActive",
    ]);
    let out_text = stdout(&out);
    assert!(out.status.success(), "{out_text}");
    assert!(out_text.contains("Reachable"), "{out_text}");
    assert!(
        out_text.contains("active(\"gate\")"),
        "the declared `after` structure must round-trip the `active` atom: {out_text}"
    );
}

/// dsl 0.10.0 §5.1: a `<quest start>` gated on a never-producible relation now
/// reads `Unreachable` in `scenario reach`, where it used to read `Reachable`.
/// The verdict text for the lifecycle cause already existed; the branch is what
/// makes it reachable. This test also pins the diagnostic's ANCHOR: it passes
/// only when the diagnostic carries `quest.span`, because
/// `unreachable_quest_ids` matches on exactly that.
#[test]
fn dead_relation_start_reads_unreachable() {
    let dir = lute_scratch::ScratchDir::named("reach_dead_start");
    write(&dir, "lute.project.yaml", &core_only_project_yaml());
    write(
        &dir,
        "q.lute",
        "---\nkind: quest\nentities:\n  crew: { members: [toma] }\nrelations:\n  \
         sealed: { args: [crew], tier: run }\nstate:\n  run.n: { type: int, default: 0 }\n\
         ---\n<quest id=\"deadStart\" start=\"holds('sealed', ['toma'])\">\n\
         <objective id=\"o\" done=\"run.n >= 1\"/>\n</quest>\n",
    );

    let out = run(&[
        "scenario",
        "reach",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "quest:deadStart",
    ]);
    let text = stdout(&out);
    assert!(
        text.contains("verdict: Unreachable"),
        "a start gated on a never-producible relation must read Unreachable: {text}"
    );
}

// --- #15 (T7.13, T8.4, T4.7, T9.14) — the envelope reports the COMPUTED
// layer. `--values` and T8.4's E-ARM-DEAD floor defer with #7 per D-A.

fn haven() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/haven")
}

/// #15 / T9.14: the envelope already computes which paths are written on
/// which routes and reports only the SET. Naming the writers is one join over
/// PerDocEffects, which `assemble_root_scenario` builds and drops.
#[test]
fn scene_envelope_names_the_writers_of_each_path() {
    let dir = lute_scratch::ScratchDir::named("envelope-writers");
    write(&dir, "lute.project.yaml", &core_only_project_yaml());
    write(&dir, "a.lute", &scene_sets_user_a("a"));
    write(&dir, "b.lute", &scene_after("b", "a.s01ep01"));
    let text = stdout(&run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "b.s01ep01",
    ]));
    assert!(text.contains("written by"), "{text}");
    assert!(
        text.contains("a.s01ep01"),
        "the writing scene must be named: {text}"
    );
}

/// #15 / T9.14's last verify bullet, the edge nobody could draw:
/// manifest-gap.lute's `<on event="questComplete">` runs
/// `::set{run.vesnaTrust += 1}` and what-vesna-carries.lute activates on
/// `run.vesnaTrust >= 2`. `writesOnComplete` is computed and dropped.
#[test]
fn quest_envelope_names_a_completion_handler_as_a_writer() {
    let root = haven();
    let text = stdout(&run(&[
        "scenario",
        "envelope",
        "--project",
        root.to_str().unwrap(),
        "--node",
        "quest:whatVesnaCarries",
    ]));
    let line = text
        .lines()
        .find(|l| l.contains("run.vesnaTrust"))
        .unwrap_or_else(|| panic!("no run.vesnaTrust row: {text}"));
    assert!(
        line.contains("quest(manifestGap)"),
        "the completion handler must be named as a writer: {line}"
    );
}

/// #15 / T4.7: at purser.lute, the scene whose every line is gated on who is
/// awake, the tool that exists to say what is true on arrival did not mention
/// the subject. Four declared relations, a Datalog rule, a `facts:` seed and
/// eleven ::asserts, and the envelope reported two scalar paths.
#[test]
fn envelope_reports_the_relational_layer_not_only_the_scalar_one() {
    let root = haven();
    let text = stdout(&run(&[
        "scenario",
        "envelope",
        "--project",
        root.to_str().unwrap(),
        "--node",
        "haven.s01ep06",
    ]));
    assert!(text.contains("Facts"), "{text}");
    for rel in ["awake", "knows", "found", "can_halt"] {
        assert!(
            text.contains(rel),
            "every declared relation must be listed ({rel}): {text}"
        );
    }
    let derived = text
        .lines()
        .find(|l| l.contains("can_halt"))
        .unwrap_or_else(|| panic!("no can_halt row: {text}"));
    assert!(
        derived.contains("derived"),
        "a `derive: true` relation must say so: {derived}"
    );
    // `awake` is BOTH `facts:`-seeded and ::asserted in the corpus; both
    // producers must be drawn or the section is decorative.
    let awake = text
        .lines()
        .find(|l| l.trim_start().starts_with("- awake/"))
        .unwrap_or_else(|| panic!("no awake row: {text}"));
    assert!(
        awake.contains("asserted by"),
        "the producer edge must be drawn: {awake}"
    );
    // T3-2: the envelope names producers in `scenario knowledge`'s words.
    assert!(
        awake.contains("seed facts awake("),
        "the seed is a producer too: {awake}"
    );
    assert!(
        awake.contains(".lute"),
        "the asserting document must be named: {awake}"
    );
    assert!(
        text.contains("can_halt(C) :- awake(C), knows(C, shed_sequence)"),
        "the rule that makes the derived relation true must be printed: {text}"
    );
}

/// #15: the two envelopes were byte-identical over an eleven-scene work. The
/// whole point is that the report renders what the checker COMPUTED.
#[test]
fn envelope_at_the_root_and_at_the_leaf_are_no_longer_identical() {
    let root = haven();
    let first = stdout(&run(&[
        "scenario",
        "envelope",
        "--project",
        root.to_str().unwrap(),
        "--node",
        "haven.s01ep01",
    ]));
    let last = stdout(&run(&[
        "scenario",
        "envelope",
        "--project",
        root.to_str().unwrap(),
        "--node",
        "haven.s01ep09",
    ]));
    let strip = |s: &str| {
        s.replace("haven.s01ep01", "N")
            .replace("haven.s01ep09", "N")
    };
    assert_ne!(
        strip(&first),
        strip(&last),
        "still byte-identical:\n{first}"
    );
    // Inequality alone would be satisfied by any per-node noise. What must
    // hold is the PRE-ENTRY claim: at the root nothing has run yet, and a
    // project-wide writer join — which is what the plan specified — would
    // have named scene(haven.s01ep09), eight scenes later, as a writer of a
    // path readable on arrival at haven.s01ep01.
    let head = |s: &str| {
        s.split_once("Possible (")
            .unwrap_or_else(|| panic!("no Possible heading: {s}"))
            .0
            .to_string()
    };
    assert!(
        head(&first).contains("nothing on a declared route reaching here"),
        "the root has no predecessor, so nothing can have written to it:\n{}",
        head(&first)
    );
    assert!(
        !head(&first).contains("written by: scene(haven.s01ep09)"),
        "a scene eight later cannot have written before the root:\n{}",
        head(&first)
    );
    assert!(
        head(&last).contains("written by: scene(haven.s01ep02)"),
        "a real upstream writer must be named at the leaf:\n{}",
        head(&last)
    );
}

/// dsl 0.20.0 §6: `scenario envelope` prints the facts guaranteed on arrival
/// beside the scalar tables, each naming where it is established — text and
/// JSON alike.
#[test]
fn scenario_envelope_reports_guaranteed_facts_on_arrival() {
    let vocab = "entities:\n  crew: { members: [vesna] }\n  topic: { members: [manifest] }\n\
                 relations:\n  knows: { args: [crew, topic], tier: user }\n";
    let dir = lute_scratch::ScratchDir::named("scenario-envelope-facts");
    write(
        &dir,
        "a.lute",
        &format!(
            "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n{vocab}---\n## Shot 1.\n\
             ::assert{{knows(vesna, manifest)}}\n@narrator: hi\n"
        ),
    );
    write(
        &dir,
        "b.lute",
        &format!(
            "---\nkind: scene\ncharacter: b\nseason: 1\nepisode: 1\n\
             after: 'visited(\"a.s01ep01\")'\n{vocab}---\n## Shot 1.\n@narrator: hi\n"
        ),
    );
    // The assert sits on line 13 of `a.lute` (5 metadata + 5 vocabulary lines).

    let text = stdout(&run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--node",
        "b.s01ep01",
    ]));
    let section = text
        .split("Guaranteed facts")
        .nth(1)
        .unwrap_or_else(|| panic!("no fact envelope: {text}"));
    assert!(section.contains("- knows(vesna, manifest) ("), "{text}");
    assert!(section.contains("a.lute:13)"), "{text}");

    let json = run(&[
        "scenario",
        "envelope",
        "--project",
        dir.to_str().unwrap(),
        "--json",
        "--node",
        "b.s01ep01",
    ]);
    let v = support::data(&json);
    let facts = v["envelope"]["guaranteedFacts"].as_array().unwrap();
    assert_eq!(facts.len(), 1, "{v}");
    assert_eq!(facts[0]["fact"], "knows(vesna, manifest)", "{v}");
    assert!(
        facts[0]["establishedBy"]
            .as_str()
            .unwrap()
            .ends_with("a.lute:13"),
        "{v}"
    );
}

// ── 0.21.0 §7a.5: a quest with no `follows=` is listed as unanchored ─────

/// One scene and one bare quest (`quest_no_after`): the quest is in no layer
/// and on no edge.
fn unanchored_fixture(tag: &str) -> (lute_scratch::ScratchDir, String) {
    let dir = lute_scratch::ScratchDir::named(tag);
    write(
        &dir,
        "a.lute",
        "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n",
    );
    write(&dir, "q.lute", &quest_no_after("loose"));
    let path = dir.to_str().unwrap().to_string();
    (dir, path)
}

#[test]
fn scenario_lists_a_bare_quest_as_unanchored_in_every_format() {
    let (_dir, path) = unanchored_fixture("scenario-unanchored");

    let text = stdout(&run(&["scenario", "graph", "--project", &path]));
    let tail = text
        .split("  unanchored (no `after` / `follows` — available from the start of play; no prerequisites in this graph):\n")
        .nth(1)
        .unwrap_or_else(|| panic!("no unanchored section: {text}"));
    assert_eq!(tail.lines().next(), Some("    quest(loose)"), "{text}");
    assert!(
        !text
            .split("unanchored")
            .next()
            .unwrap()
            .contains("quest(loose)"),
        "the bare quest sits in no layer and on no edge: {text}"
    );

    let out = run(&["scenario", "graph", "--project", &path, "--json"]);
    assert!(out.status.success(), "{}", stdout(&out));
    let v = support::data(&out);
    assert_eq!(
        v["roots"][0]["unanchored"],
        serde_json::json!(["quest(loose)"]),
        "{v}"
    );
    assert_eq!(
        v["roots"][0]["layers"],
        serde_json::json!([["scene(a.s01ep01)"]]),
        "{v}"
    );

    let dot = stdout(&run(&[
        "scenario",
        "graph",
        "--project",
        &path,
        "--format",
        "dot",
    ]));
    assert!(
        dot.contains(
            "\"quest(loose)\" [shape=ellipse, style=dashed, color=blue, \
             label=\"quest(loose) (unanchored)\"];"
        ),
        "{dot}"
    );
}

#[test]
fn scenario_json_omits_unanchored_when_every_quest_is_anchored() {
    let (_dir, path) = both_edge_kinds_fixture();
    let v = support::data(&run(&["scenario", "graph", "--project", &path, "--json"]));
    assert!(v["roots"][0].get("unanchored").is_none(), "{v}");
}

#[test]
fn scenario_reach_reports_a_bare_quest_as_unanchored() {
    let (_dir, path) = unanchored_fixture("scenario-reach-unanchored");

    let out = run(&[
        "scenario",
        "reach",
        "--project",
        &path,
        "--node",
        "quest:loose",
    ]);
    let text = stdout(&out);
    assert!(out.status.success(), "{text}{}", stderr(&out));
    assert!(
        text.contains(
            "  verdict: Unanchored — a quest with no declared `follows` edge: \
             available from the start of play;"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "  follows: (none declared) — unanchored: this quest is in no prerequisite graph \
             layer and on no edge; it is available from the start of play."
        ),
        "{text}"
    );

    let out = run(&[
        "scenario",
        "reach",
        "--project",
        &path,
        "--json",
        "--node",
        "quest:loose",
    ]);
    assert!(out.status.success(), "{}", stdout(&out));
    let v = support::data(&out);
    assert_eq!(v["reach"], "unanchored", "{v}");
    assert_eq!(v["evidence"], "proven", "{v}");
    assert_eq!(v["node"], "quest(loose)", "{v}");
}

/// dsl 0.25.0 §4 (ember N13): a quest tree and a start-driven root need no
/// `after=` — the root is anchored at the scene its `start` reads
/// (`[start]`), each child at its parent (`[subquest]`), and none is listed
/// as unanchored; `reach` names the anchors.
#[test]
fn scenario_draws_subquest_and_start_edges_without_after() {
    let dir = lute_scratch::ScratchDir::named("scenario-quest-tree");
    write(
        &dir,
        "depart.lute",
        "---\nkind: scene\nid: road.departure\n---\n## Shot 1.\n@narrator: hi\n",
    );
    write(
        &dir,
        "q.lute",
        "---\nkind: quest\nstate:\n  run.done: { type: bool, default: false }\n---\n\
         <quest id=\"emberRoad\" start=\"visited('road.departure') && !run.done\">\n\
         <objective id=\"b\" quest=\"openBridge\"/>\n</quest>\n\
         <quest id=\"openBridge\">\n<objective id=\"o\" done=\"run.done\"/>\n</quest>\n",
    );
    let path = dir.to_str().unwrap().to_string();
    let text = stdout(&run(&["scenario", "graph", "--project", &path]));
    assert!(
        text.contains("scene(road.departure) -> quest(emberRoad) [start]"),
        "{text}"
    );
    assert!(
        text.contains("quest(emberRoad) -> quest(openBridge) [subquest]"),
        "{text}"
    );
    assert!(!text.contains("unanchored"), "{text}");

    let out = run(&[
        "scenario",
        "reach",
        "--project",
        &path,
        "--json",
        "--node",
        "quest:openBridge",
    ]);
    assert!(out.status.success(), "{}", stdout(&out));
    let v = support::data(&out);
    assert_eq!(v["reach"], "reachable", "{v}");
    assert_eq!(v["evidence"], "proven", "{v}");
    assert_eq!(
        v["anchors"],
        serde_json::json!([{ "kind": "subquest", "from": ["quest(emberRoad)"] }]),
        "{v}"
    );
}

/// lamplight N8 / ashen N9: a bundle beat is a node of the scenario graph —
/// drawn in the layers, answerable by `reach`/`envelope` under its canonical
/// `<document id>.<beat id>` (bare or `beat:`-prefixed) — so moving a scene
/// into a bundle no longer erases it from the only structural view.
#[test]
fn scenario_draws_and_reaches_bundle_beats() {
    let dir = lute_scratch::ScratchDir::named("scenario-bundle-beat");
    write(&dir, "a.lute", &scene_sets_user_a("a"));
    write(
        &dir,
        "talk.lute",
        "---\nkind: lore\nid: talk\n---\n\n\
         <beat id=\"porter\" on=\"talk\" target=\"npc.porter\" when=\"visited('a.s01ep01')\">\n  \
         @porter: You again.\n</beat>\n",
    );
    let d = dir.to_str().unwrap();

    let graph = stdout(&run(&["scenario", "graph", "--project", d]));
    assert!(
        graph.contains("layer 0: scene(a.s01ep01), beat(talk.porter)"),
        "{graph}"
    );

    for arg in ["talk.porter", "beat:talk.porter"] {
        let out = run(&["scenario", "reach", "--project", d, "--node", arg]);
        let text = stdout(&out);
        assert!(out.status.success(), "{arg}: {}{text}", stderr(&out));
        assert!(text.contains("reach beat(talk.porter):"), "{text}");
        assert!(text.contains("verdict: Reachable"), "{text}");
        assert!(
            text.contains("  on: talk\n  target: npc.porter\n"),
            "{text}"
        );
        assert!(text.contains("  when: visited('a.s01ep01')"), "{text}");
    }

    let out = run(&[
        "scenario",
        "reach",
        "--project",
        d,
        "--json",
        "--node",
        "talk.porter",
    ]);
    let v = support::data(&out);
    assert_eq!(v["kind"], "beat", "{v}");
    assert_eq!(v["reach"], "reachable", "{v}");

    let env = run(&[
        "scenario",
        "envelope",
        "--project",
        d,
        "--node",
        "talk.porter",
    ]);
    assert!(env.status.success(), "{}", stderr(&env));
    assert!(
        stdout(&env).contains("envelope for beat(talk.porter)"),
        "{}",
        stdout(&env)
    );
}

/// dsl 0.25.0 §3: `reach` on a bundle beat with `after=` prints the formula
/// and the node it references, as for a scene's `after:` — not "declares no
/// `after`".
#[test]
fn scenario_reach_prints_a_bundle_beats_after() {
    let dir = lute_scratch::ScratchDir::named("scenario-bundle-after");
    write(&dir, "a.lute", &scene_sets_user_a("a"));
    write(
        &dir,
        "talk.lute",
        "---\nkind: lore\nid: talk\n---\n\n\
         <beat id=\"porter\" on=\"talk\" after=\"visited('a.s01ep01')\">\n  @porter: You again.\n</beat>\n",
    );
    let d = dir.to_str().unwrap();
    let out = run(&["scenario", "reach", "--project", d, "--node", "talk.porter"]);
    let text = stdout(&out);
    assert!(out.status.success(), "{}{text}", stderr(&out));
    assert!(text.contains("  after: visited(\"a.s01ep01\")"), "{text}");
    assert!(text.contains("    - scene(a.s01ep01): "), "{text}");
    assert!(!text.contains("declares no `after`"), "{text}");
    assert!(text.contains("  on: talk\n"), "{text}");
}

/// T3-20 (round-5 OT-F11): `reach --endings=<occasion>` gives one row per
/// beat answering the occasion with the `after:` verdict, the `when`
/// verdict whole-project `check` reaches, and who writes what a satisfiable `when`
/// reads; bare `--endings` keeps the beats whose content can run `::end`.
#[test]
fn scenario_reach_endings_lists_every_ending_with_its_verdicts() {
    let dir = lute_scratch::ScratchDir::named("reach-endings");
    write(&dir, "lute.project.yaml", &core_only_project_yaml());
    write(
        &dir,
        "a.lute",
        &scene_sets_user_a("a").replace("user.a", "run.a"),
    );
    write(
        &dir,
        "q.lute",
        "---\nkind: quest\nentities:\n  crew: { members: [toma] }\nrelations:\n  \
         sealed: { args: [crew], tier: run }\nstate:\n  run.n: { type: int, default: 0 }\n\
         ---\n<quest id=\"deadStart\" start=\"holds('sealed', ['toma'])\">\n\
         <objective id=\"o\" done=\"run.n >= 1\"/>\n</quest>\n",
    );
    write(
        &dir,
        "end.lute",
        "---\nkind: lore\nid: end\nstate:\n  run.lost: { type: int, default: 0 }\n  \
         run.mood: { type: { enum: [calm, wild] }, default: calm }\n---\n\n\
         <beat id=\"good\" on=\"finale\" after=\"visited('a.s01ep01')\" when=\"run.a == 1\">\n  \
         @narrator: Good.\n  ::end{reason=\"good\"}\n</beat>\n\n\
         <beat id=\"never\" on=\"finale\" when=\"run.a == 1 && run.a == 2\">\n  @narrator: Never.\n</beat>\n\n\
         <beat id=\"late\" on=\"finale\" after=\"completed('deadStart')\">\n  @narrator: Late.\n</beat>\n\n\
         <beat id=\"orphan\" on=\"finale\" when=\"run.lost == 3\">\n  @narrator: Orphan.\n</beat>\n\n\
         <beat id=\"typo\" on=\"finale\" when=\"run.mood == 'clam'\">\n  @narrator: Typo.\n</beat>\n",
    );
    let d = dir.to_str().unwrap();
    let out = run(&[
        "scenario",
        "reach",
        "--project",
        d,
        "--endings",
        "--occasion",
        "finale",
    ]);
    let text = stdout(&out);
    // OT-F-13: an unreachable ending fails the command, so CI can gate on it.
    assert_eq!(out.status.code(), Some(1), "{}{text}", stderr(&out));
    assert!(
        text.contains("  end.good (beat, end.lute): reachable\n"),
        "{text}"
    );
    assert!(
        text.contains("      run.a — written by scene `a.s01ep01`\n"),
        "{text}"
    );
    assert!(
        text.contains("  end.never (beat, end.lute): unreachable\n"),
        "{text}"
    );
    assert!(text.contains("never holds (E-BEAT-UNREACHABLE"), "{text}");
    assert!(
        text.contains("  end.late (beat, end.lute): unreachable\n"),
        "{text}"
    );
    assert!(text.contains("after: Unreachable"), "{text}");
    assert!(
        text.contains("      run.lost — nothing writes it — it keeps its declared default\n"),
        "{text}"
    );
    // OT-F-13: the row cites the typo the verdict follows from.
    assert!(
        text.contains("  end.typo (beat, end.lute): unreachable\n"),
        "{text}"
    );
    assert!(
        text.contains("never holds — caused by E-WHEN-LITERAL-DOMAIN at "),
        "{text}"
    );
    assert!(text.contains("did you mean `'calm'`?"), "{text}");
    assert!(
        text.contains("5 ending(s): 2 reachable, 3 unreachable, 0 unknown"),
        "{text}"
    );
    assert!(text.contains("lute test --coverage"), "{text}");

    // Bare: only the beat whose body runs `::end`.
    let out = run(&["scenario", "reach", "--project", d, "--endings"]);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(text.contains("end.good"), "{text}");
    assert!(!text.contains("end.never"), "{text}");
    assert!(text.contains("1 ending(s): 1 reachable"), "{text}");

    // OT-F-13: `--format` is accepted after the sub-view too.
    let out = run(&[
        "scenario",
        "reach",
        "--project",
        d,
        "--endings",
        "--occasion",
        "finale",
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    let v = support::data(&out);
    assert_eq!(v["roots"][0]["summary"]["unreachable"], 3, "{v}");
    assert_eq!(
        v["roots"][0]["endings"][1]["when"]["verdict"], "never-holds",
        "{v}"
    );
    let typo = v["roots"][0]["endings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "end.typo")
        .unwrap_or_else(|| panic!("{v}"));
    assert_eq!(typo["causes"][0]["code"], "E-WHEN-LITERAL-DOMAIN", "{v}");

    // A node and `--endings` together, or an occasion no beat answers: usage.
    assert_eq!(
        run(&[
            "scenario",
            "reach",
            "--project",
            d,
            "--node",
            "a.s01ep01",
            "--endings",
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        run(&[
            "scenario",
            "reach",
            "--project",
            d,
            "--endings",
            "--occasion",
            "nope"
        ])
        .status
        .code(),
        Some(2)
    );
}

/// A project where an ending is shadowed only once its per-file
/// `E-MAYBE-UNSET` is reconciled away: `y` sets `user.z`; `x` (after `y`,
/// on `dayEnd`) reads it and ends; `a`, earlier on `dayEnd`, is always
/// eligible and never spent.
fn shadowed_ending_project(tag: &str) -> lute_scratch::ScratchDir {
    let dir = lute_scratch::ScratchDir::named(tag);
    write(
        &dir,
        "y.lute",
        "---\nkind: scene\ncharacter: y\nseason: 1\nepisode: 1\nstate:\n  user.z: { type: int }\n\
         ---\n## Shot 1.\n::set{user.z = 1}\n",
    );
    write(
        &dir,
        "a.lute",
        "---\nkind: scene\ncharacter: a\nseason: 1\nepisode: 2\non: dayEnd\nonce: false\n---\n\
         ## Shot 1.\n@narrator: always\n",
    );
    write(
        &dir,
        "x.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 3\non: dayEnd\n\
         after: 'visited(\"y.s01ep01\")'\nstate:\n  user.z: { type: int }\n  user.out: { type: int }\n\
         ---\n## Shot 1.\n::set{user.out = user.z}\n::end\n",
    );
    dir
}

/// `reach --endings` cites the shadow `lute beats` reports for an ending
/// whose read the project envelope settles (0.52.0 behaviour; 0.53 L2's
/// first cut read the model's verdicts and called it reachable).
#[test]
fn endings_cite_a_shadow_found_after_reclassification() {
    let dir = shadowed_ending_project("endings-shadow-reclassified");
    let d = dir.to_str().unwrap();
    let beats = run(&["beats", "--project", d]);
    assert!(
        stdout(&beats).contains("shadowed by a.s01ep02"),
        "{}",
        stdout(&beats)
    );
    let out = run(&["scenario", "reach", "--project", d, "--endings"]);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}{}", stderr(&out));
    assert!(
        text.contains("x.s01ep03 (scene, x.lute): unreachable"),
        "{text}"
    );
    assert!(text.contains("when: never wins (W-BEAT-SHADOWED"), "{text}");
    let json = run(&["scenario", "reach", "--json", "--project", d, "--endings"]);
    assert_eq!(json.status.code(), Some(1), "{}", stdout(&json));
    let v = support::data(&json);
    assert_eq!(v["roots"][0]["summary"]["unreachable"], 1, "{v}");
}
