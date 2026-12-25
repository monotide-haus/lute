//! Canon feature `facts.tiers` (dsl 0.55.0): a `tier: scene` fact goes when its
//! presentation ends, and a `tier: quest` fact when every quest that wrote it
//! is reset.

use std::path::Path;

use lute_runtime::Runtime;
use lute_runtime::runtime::{Await, State};

use crate::support::{TempProject, run_cli};

const SCHEMA: &str = "entities:\n  person: { members: [ada, bo] }\n\
     relations:\n  here: { args: [person], tier: scene }\n  noted: { args: [person], tier: quest }\n\
     state:\n  run.go: { type: bool, default: false, owner: engine }\n  \
     run.open: { type: bool, default: false, owner: engine }\n  \
     run.wipe: { type: bool, default: false, owner: engine }\n  \
     run.resetA: { type: bool, default: false, owner: engine }\n  \
     run.resetB: { type: bool, default: false, owner: engine }\n";

const CORE: &str = "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n";

/// A project of `files` over `world.schema.yaml` = `SCHEMA` plus `schema`.
fn project(tag: &str, schema: &str, files: &[(&str, &str)]) -> TempProject {
    let dir = TempProject::new(tag);
    dir.write("lute.project.yaml", CORE);
    dir.write("world.schema.yaml", &format!("{SCHEMA}{schema}"));
    for (rel, text) in files {
        dir.write(rel, text);
    }
    dir
}

fn run_play(dir: &Path, script: &str) -> (bool, String) {
    let path = dir.join("s.play.yaml");
    std::fs::write(&path, script).unwrap();
    let out = run_cli([
        "play".as_ref(),
        "--project".as_ref(),
        dir.as_os_str(),
        "--script".as_ref(),
        path.as_os_str(),
    ]);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

/// `lute play` over `script` must fail; returns what it reports.
#[track_caller]
fn refused(dir: &Path, script: &str) -> String {
    let (ok, text) = run_play(dir, script);
    assert!(!ok, "{text}");
    text
}

/// `lute play` over `script`: every step `expect` must hold. Returns the
/// transcript.
#[track_caller]
fn play(dir: &Path, script: &str) -> String {
    let (ok, text) = run_play(dir, script);
    assert!(ok, "{text}");
    text
}

/// Quest `id`, started while `run.go` holds, rearmed by `rearm`, running
/// `body` when it completes at once.
fn quest(id: &str, attrs: &str, body: &str) -> String {
    format!(
        "<quest id=\"{id}\" title=\"Q\" start=\"run.go\" {attrs}>\n  \
         <objective id=\"o\" title=\"O\" done=\"true\">\n    {body}\n  </objective>\n</quest>\n"
    )
}

fn quests(quests: &[String]) -> String {
    format!(
        "---\nkind: quest\nid: qs\nuses: world.schema.yaml\n---\n\n{}",
        quests.join("\n")
    )
}

#[test]
fn facts_tiers_02_a_scene_fact_goes_with_its_scene_and_a_quest_fact_with_a_new_run() {
    let dir = project(
        "tiers-02",
        "",
        &[
            (
                "a.lute",
                "---\nkind: scene\nid: s.a\non: visit\nuses: world.schema.yaml\n---\n\n## S\n\n\
                 ::assert{here(ada)}\n@narrator{when=\"holds('here', ['ada'])\"}: STILL-HERE\n",
            ),
            (
                "q.lute",
                &quests(&[quest("audit", "tier=\"run\"", "::assert{noted(ada)}")]),
            ),
        ],
    );
    let out = play(
        &dir,
        "steps:\n  - engine: { state: { run.go: true } }\n    \
         expect: { facts: [noted(ada)] }\n  - occasion: visit\n    \
         expect: { facts: [noted(ada)], notFacts: [here(ada)] }\n  - newRun: true\n    \
         expect: { notFacts: [noted(ada)] }\n",
    );
    assert!(out.contains("STILL-HERE"), "{out}");
}

#[test]
fn facts_tiers_03_beat_and_entry_facts_go_when_each_ends() {
    let dir = project(
        "tiers-03",
        "",
        &[
            (
                "l.lute",
                "---\nkind: lore\nid: l\ntitle: L\nuses: world.schema.yaml\n---\n\
                 <beat id=\"b\" on=\"visit\">\n  ::assert{here(ada)}\n  @narrator: Beat.\n</beat>\n\
                 <entry id=\"e\" on=\"read\">\n  ::assert{here(bo)}\n  @narrator: Entry.\n</entry>\n",
            ),
            (
                "q.lute",
                "---\nkind: quest\nid: qs\nuses: world.schema.yaml\n---\n\n\
                 <quest id=\"saw\" title=\"Saw\" start=\"true\">\n  \
                 <objective id=\"o\" title=\"O\" done=\"holds('here', ['ada']) || holds('here', ['bo'])\"/>\n\
                 </quest>\n",
            ),
        ],
    );
    play(
        &dir,
        "steps:\n  - occasion: visit\n    \
         expect: { notFacts: [here(ada)], quests: { saw: active } }\n  - occasion: read\n    \
         expect: { notFacts: [here(bo)], quests: { saw: active } }\n",
    );
}

#[test]
fn facts_tiers_04_a_retracted_scene_seed_holds_again() {
    let dir = project(
        "tiers-04",
        "facts:\n  - here(bo)\n",
        &[(
            "a.lute",
            "---\nkind: scene\nid: s.a\non: visit\nuses: world.schema.yaml\n---\n\n## S\n\n\
             ::retract{here(bo)}\n@narrator{when=\"!holds('here', ['bo'])\"}: GONE\n",
        )],
    );
    let out = play(
        &dir,
        "steps:\n  - occasion: visit\n    expect: { facts: [here(bo)] }\n",
    );
    assert!(out.contains("GONE"), "{out}");
}

#[test]
fn facts_tiers_05_a_finished_quest_keeps_its_facts_until_rearmed_or_its_season_opens() {
    let dir = project(
        "tiers-05",
        "seasons:\n  harvest: { live: \"run.open\" }\n",
        &[(
            "q.lute",
            &quests(&[
                quest("again", "rearm=\"run.resetA\"", "::assert{noted(ada)}"),
                quest("yearly", "tier=\"season:harvest\"", "::assert{noted(bo)}"),
            ]),
        )],
    );
    play(
        &dir,
        "steps:\n  - engine: { state: { run.open: true, run.go: true } }\n    \
         expect: { quests: { again: complete, yearly: complete }, facts: [noted(ada), noted(bo)] }\n  \
         - engine: { state: { run.open: false, run.go: false } }\n    \
         expect: { facts: [noted(ada), noted(bo)] }\n  \
         - engine: { state: { run.resetA: true } }\n    \
         expect: { quests: { again: unset }, facts: [noted(bo)], notFacts: [noted(ada)] }\n  \
         - engine: { state: { run.open: true } }\n    \
         expect: { quests: { yearly: unset }, notFacts: [noted(bo)] }\n",
    );
}

#[test]
fn facts_tiers_06_a_user_tier_quest_keeps_its_facts_across_a_new_run() {
    let dir = project(
        "tiers-06",
        "",
        &[(
            "q.lute",
            &quests(&[
                quest("ever", "tier=\"user\"", "::assert{noted(ada)}"),
                quest("once", "tier=\"run\"", "::assert{noted(bo)}"),
            ]),
        )],
    );
    play(
        &dir,
        "steps:\n  - engine: { state: { run.go: true } }\n    \
         expect: { facts: [noted(ada), noted(bo)] }\n  - newRun: true\n    \
         expect: { quests: { ever: complete, once: unset }, facts: [noted(ada)], \
         notFacts: [noted(bo)] }\n",
    );
}

#[test]
fn facts_tiers_07_facts_from_reward_and_directive_effects_go_with_their_quest() {
    let dir = project(
        "tiers-07",
        "",
        &[
            (
                "plugins/acme/plugin.yaml",
                "id: acme\nversion: 0.1.0\nkind: capability\ndepends: [{ id: lute.core, range: \
                 \"^0.0.1\" }]\nexports:\n  rewardKinds: rewardkinds/\n  directives: directives/\n",
            ),
            (
                "plugins/acme/rewardkinds/kinds.yaml",
                "rewardKinds:\n  BADGE: { target: { entity: person, required: true }, effects: \
                 { asserts: [\"noted(@target)\"] } }\n",
            ),
            (
                "plugins/acme/directives/d.yaml",
                "directives:\n  - name: jot\n    attrs: []\n    effects: { asserts: \
                 [\"noted(bo)\"] }\n",
            ),
            (
                "q.lute",
                &quests(&[quest(
                    "audit",
                    "rearm=\"run.resetA\"",
                    "::jot{}\n    <reward kind=\"BADGE\" target=\"ada\"/>",
                )]),
            ),
        ],
    );
    dir.write(
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { acme: \
         true }\n",
    );
    play(
        &dir,
        "steps:\n  - engine: { state: { run.go: true } }\n    \
         expect: { facts: [noted(ada), noted(bo)] }\n  \
         - engine: { state: { run.go: false, run.resetA: true } }\n    \
         expect: { notFacts: [noted(ada), noted(bo)] }\n",
    );
}

#[test]
fn facts_tiers_08_two_owners_hold_a_fact_until_both_reset() {
    let dir = project(
        "tiers-08",
        "",
        &[(
            "q.lute",
            &quests(&[
                quest("a", "rearm=\"run.resetA\"", "::assert{noted(ada)}"),
                quest("b", "rearm=\"run.resetB\"", "::assert{noted(ada)}"),
                "<quest id=\"wipe\" title=\"W\" start=\"run.wipe\">\n  \
                 <objective id=\"o\" title=\"O\" done=\"true\">\n    ::retract{noted(ada)}\n  \
                 </objective>\n</quest>\n"
                    .to_string(),
            ]),
        )],
    );
    play(
        &dir,
        "steps:\n  - engine: { state: { run.go: true } }\n    \
         expect: { facts: [noted(ada)] }\n  \
         - engine: { state: { run.go: false, run.resetA: true } }\n    \
         expect: { quests: { a: unset }, facts: [noted(ada)] }\n  \
         - engine: { state: { run.resetB: true } }\n    \
         expect: { quests: { b: unset }, notFacts: [noted(ada)] }\n",
    );
    play(
        &dir,
        "steps:\n  - engine: { state: { run.go: true } }\n    \
         expect: { facts: [noted(ada)] }\n  - engine: { state: { run.wipe: true } }\n    \
         expect: { quests: { a: complete, b: complete }, notFacts: [noted(ada)] }\n",
    );
    // A `key:` replacement removes the fact for every owner too.
    let seat = |who: &str| format!("::assert{{seat(ada, {who})}}");
    let keyed = project(
        "tiers-08-key",
        "",
        &[(
            "q.lute",
            &quests(&[
                quest("a", "", &seat("ada")),
                quest("b", "", &seat("ada")),
                format!(
                    "<quest id=\"move\" title=\"M\" start=\"run.wipe\">\n  \
                     <objective id=\"o\" title=\"O\" done=\"true\">\n    {}\n  \
                     </objective>\n</quest>\n",
                    seat("bo")
                ),
            ]),
        )],
    );
    keyed.write(
        "world.schema.yaml",
        &schema_with(
            "  seat: { args: [person, person], tier: quest, key: [0] }\n",
            "",
        ),
    );
    play(
        &keyed,
        "steps:\n  - engine: { state: { run.go: true } }\n    \
         expect: { facts: [\"seat(ada, ada)\"] }\n  - engine: { state: { run.wipe: true } }\n    \
         expect: { facts: [\"seat(ada, bo)\"], notFacts: [\"seat(ada, ada)\"] }\n",
    );
}

#[test]
fn facts_tiers_09_a_handler_selected_before_its_quest_restarted_leaves_no_fact() {
    let dir = project(
        "tiers-09",
        "",
        &[
            (
                "plugins/acme/plugin.yaml",
                "id: acme\nversion: 0.1.0\nkind: capability\ndepends: [{ id: lute.core, range: \
                 \"^0.0.1\" }]\nexports:\n  occasions: occasions/\n",
            ),
            (
                "plugins/acme/occasions/o.yaml",
                "occasions:\n  chapterEnd: { select: first, judge: before }\n",
            ),
            (
                "again.lute",
                "---\nkind: scene\nid: s.again\non: chapterEnd\nuses: world.schema.yaml\n---\n\n\
                 ## S\n\n@narrator: Once more.\n::set{run.again=true}\n",
            ),
            (
                "q.lute",
                "---\nkind: quest\nid: qs\nuses: world.schema.yaml\n---\n\n\
                 <quest id=\"a\" title=\"A\" start=\"true\" rearm=\"run.again\">\n  \
                 <objective id=\"o\" title=\"O\" on=\"chapterEnd\" done=\"true\"/>\n  \
                 <on event=\"questComplete\">\n    ::assert{noted(ada)}\n    \
                 @narrator: LATE\n  </on>\n</quest>\n",
            ),
        ],
    );
    dir.write(
        "world.schema.yaml",
        &format!("{SCHEMA}  run.again: {{ type: bool, default: false }}\n"),
    );
    dir.write(
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { acme: \
         true }\n",
    );
    let out = play(
        &dir,
        "steps:\n  - occasion: chapterEnd\n    \
         expect: { quests: { a: active }, notFacts: [noted(ada)] }\n",
    );
    assert!(out.contains("LATE"), "{out}");
}

/// Quest `audit`, asserting `noted(ada)`, rearmed by `run.resetA`.
fn audit() -> String {
    quests(&[quest(
        "audit",
        "rearm=\"run.resetA\"",
        "::assert{noted(ada)}",
    )])
}

#[test]
fn facts_tiers_13_saved_quest_facts_come_back_with_their_owners() {
    let dir = project("tiers-13", "", &[("q.lute", &audit())]);
    play(
        &dir,
        "quests: { audit: complete }\nquestFacts: { \"noted(ada)\": [audit] }\nsteps:\n  \
         - engine: { state: { run.open: true } }\n    expect: { facts: [noted(ada)] }\n  \
         - engine: { state: { run.resetA: true } }\n    \
         expect: { quests: { audit: unset }, notFacts: [noted(ada)] }\n",
    );
}

#[test]
fn facts_tiers_14_a_saved_quest_fact_with_an_unknown_or_unset_owner_is_refused() {
    let dir = project("tiers-14", "", &[("q.lute", &audit())]);
    for (owner, why) in [("ghost", "is no quest"), ("audit", "which is `unset`")] {
        let text = refused(
            &dir,
            &format!(
                "questFacts: {{ \"noted(ada)\": [{owner}] }}\nsteps:\n  \
                 - engine: {{ state: {{ run.open: true }} }}\n"
            ),
        );
        assert!(
            text.contains("noted(ada)") && text.contains(owner) && text.contains(why),
            "{text}"
        );
    }
    // Two saved facts on one `key:` cannot both be live.
    dir.write(
        "world.schema.yaml",
        &schema_with("  seat: { args: [person, person], tier: quest, key: [0] }\n", ""),
    );
    let text = refused(
        &dir,
        "quests: { audit: complete }\n\
         questFacts: { \"seat(ada, ada)\": [audit], \"seat(ada, bo)\": [audit] }\n\
         steps:\n  - engine: { state: { run.open: true } }\n",
    );
    assert!(
        text.contains("seat(ada, ada)")
            && text.contains("seat(ada, bo)")
            && text.contains("share a `key:`"),
        "{text}"
    );
}

#[test]
fn facts_tiers_15_a_restored_snapshot_clears_quest_facts() {
    let dir = project("tiers-15", "", &[("q.lute", &audit())]);
    let script = dir.join("s.play.yaml");
    std::fs::write(
        &script,
        "steps:\n  - engine: { state: { run.go: true } }\n  \
         - engine: { state: { run.go: false, run.resetA: true } }\n",
    )
    .unwrap();
    let run = lute_cli::events::script_run(&dir, &script, false).unwrap();
    let runtime = &run.runtime;
    let state = runtime.begin(run.seed.clone()).unwrap().0;
    let (state, _) = runtime
        .step(state, run.inputs[0].clone())
        .unwrap_or_else(|(_, r)| panic!("{}", r.message));
    let text = serde_json::to_string(&runtime.snapshot(&state)).unwrap();
    assert!(
        text.contains("\"questFacts\":{\"noted(ada)\":[\"audit\"]}"),
        "{text}"
    );
    let restored = runtime
        .restore(lute_runtime::runtime::Snapshot::from_json(text.as_str()).unwrap())
        .unwrap();
    let (state, _) = runtime
        .step(restored, run.inputs[1].clone())
        .unwrap_or_else(|(_, r)| panic!("{}", r.message));
    let view = runtime.view(&state, true);
    assert!(view.quest_facts.is_empty(), "{:?}", view.quest_facts);
    assert!(!view.facts.contains("noted(ada)"), "{:?}", view.facts);
}

/// `input` must be rejected as `E-RUNTIME-INPUT` naming `tier`, and `state`
/// left as it was.
#[track_caller]
fn rejected(runtime: &Runtime, state: &State, input: serde_json::Value, tier: &str) {
    let snapshot = |s: &State| serde_json::to_string(&runtime.snapshot(s)).unwrap();
    let before = snapshot(state);
    let (after, why) = runtime
        .step(state.clone(), serde_json::from_value(input).unwrap())
        .unwrap_err();
    assert_eq!(why.code, "E-RUNTIME-INPUT", "{}", why.message);
    assert!(
        why.message.contains(&format!("`tier: {tier}`")),
        "{}",
        why.message
    );
    assert_eq!(snapshot(&after), before);
}

#[test]
fn facts_tiers_11_an_ownerless_host_write_or_starting_fact_is_refused() {
    let dir = project("tiers-11", "", &[("q.lute", &audit())]);
    let open = "engine: { state: { run.open: true } }";
    for (script, tier) in [
        (
            format!("facts: [\"here(ada)\"]\nsteps:\n  - {open}\n"),
            "scene",
        ),
        (
            format!("facts: [\"noted(ada)\"]\nsteps:\n  - {open}\n"),
            "quest",
        ),
        (
            "steps:\n  - engine: { facts: [\"noted(ada)\"] }\n".to_string(),
            "quest",
        ),
        (
            "steps:\n  - engine: { retract: [\"here(ada)\"] }\n".to_string(),
            "scene",
        ),
        (
            "steps:\n  - newRun: { facts: [\"here(ada)\"] }\n".to_string(),
            "scene",
        ),
    ] {
        let text = refused(&dir, &script);
        assert!(text.contains(&format!("`tier: {tier}`")), "{script}{text}");
    }
    let script = dir.join("s.play.yaml");
    std::fs::write(&script, format!("steps:\n  - {open}\n")).unwrap();
    let run = lute_cli::events::script_run(&dir, &script, false).unwrap();
    let mut seed = run.seed.clone();
    seed.facts.push("noted(ada)".to_string());
    let refusal = run.runtime.begin(seed).unwrap_err();
    assert_eq!(refusal.code, "E-RUNTIME-INPUT", "{}", refusal.message);
    assert!(refusal.message.contains("questFacts"), "{}", refusal.message);
    let state = run.runtime.begin(run.seed.clone()).unwrap().0;
    for (input, tier) in [
        (
            serde_json::json!({"type": "hostWrite", "writes": {"facts": ["here(ada)"]}}),
            "scene",
        ),
        (
            serde_json::json!({"type": "raiseOccasion", "occasion": "visit",
                "writes": {"facts": ["noted(ada)"]}}),
            "quest",
        ),
        (
            serde_json::json!({"type": "advanceClock", "by": 1,
                "writes": {"retract": ["here(ada)"]}}),
            "scene",
        ),
        (
            serde_json::json!({"type": "newRun", "writes": {"facts": ["noted(ada)"]}}),
            "quest",
        ),
    ] {
        rejected(&run.runtime, &state, input, tier);
    }
    let (_, output) = run
        .runtime
        .step(state, run.inputs[0].clone())
        .unwrap_or_else(|(_, r)| panic!("{}", r.message));
    assert!(
        matches!(output.await_, Await::Idle),
        "{:?}",
        output.await_
    );
}

/// A project whose `::ping` bridge call stands in scene `s.a` (`visit`) and in
/// quest `audit`'s body.
fn bridge_project(tag: &str) -> TempProject {
    let dir = project(
        tag,
        "",
        &[
            (
                "plugins/acme/plugin.yaml",
                "id: acme\nversion: 0.1.0\nkind: capability\ndepends: [{ id: lute.core, range: \
                 \"^0.0.1\" }]\nexports:\n  directives: directives/\n  bridge: bridge/\n",
            ),
            (
                "plugins/acme/directives/d.yaml",
                "directives:\n  - name: ping\n    layer: bridge\n    attrs:\n      \
                 - { name: resultKey, required: true, type: { slotId: { namespace: scene.ping } } }\n    \
                 semantics: [ \"writes.sceneState\", \"bridgeCall\" ]\n    state:\n      declares:\n        \
                 - { scope: scene, path: [ping, { fromAttr: { name: resultKey, slotType: localId } }], \
                 shape: pingResult }\n    effects:\n      writes:\n        \
                 - { scope: scene, path: [ping, { fromAttr: { name: resultKey } }, ok], \
                 value: { fromBridgeResult: ok } }\n    bridge: { service: acme, operation: ping }\n",
            ),
            (
                "plugins/acme/bridge/b.yaml",
                "bridgeCapabilities:\n  - service: acme\n    operation: ping\n    replay: recorded\n    \
                 result:\n      - { name: ok, type: bool }\n",
            ),
            (
                "a.lute",
                "---\nkind: scene\nid: s.a\non: visit\nuses: world.schema.yaml\nplugins:\n  acme: {}\n\
                 state:\n  scene.ping.a.ok: { type: bool, default: false }\n\
                 ---\n\n## S\n\n::ping{resultKey=\"a\"}\n\
                 @narrator: Asked.\n",
            ),
            (
                "q.lute",
                "---\nkind: quest\nid: qs\nuses: world.schema.yaml\nplugins:\n  acme: {}\n\
                 state:\n  scene.ping.b.ok: { type: bool, default: false }\n---\n\n\
                 <quest id=\"audit\" title=\"A\" start=\"run.go\" rearm=\"run.resetA\">\n  \
                 <objective id=\"o\" title=\"O\" done=\"true\">\n    ::ping{resultKey=\"b\"}\n  \
                 </objective>\n</quest>\n",
            ),
        ],
    );
    dir.write(
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { acme: \
         true }\n",
    );
    dir
}

#[test]
fn facts_tiers_12_a_bridge_answer_writes_what_its_call_can_hold() {
    let dir = bridge_project("tiers-12");
    let answer = |writes: &str| {
        format!(
            "bridges:\n  ping:\n    - {{ fields: {{ ok: true }}, writes: {{ facts: {writes} }} }}\n"
        )
    };
    let out = play(
        &dir,
        &format!(
            "{}steps:\n  - occasion: visit\n    expect: {{ notFacts: [here(ada)] }}\n",
            answer("[\"here(ada)\"]")
        ),
    );
    assert!(out.contains("assert here(ada)"), "{out}");
    play(
        &dir,
        &format!(
            "{}steps:\n  - engine: {{ state: {{ run.go: true }} }}\n    \
             expect: {{ facts: [noted(ada)] }}\n  \
             - engine: {{ state: {{ run.go: false, run.resetA: true }} }}\n    \
             expect: {{ notFacts: [noted(ada)] }}\n",
            answer("[\"noted(ada)\", \"here(bo)\"]")
        ),
    );
    let text = refused(
        &dir,
        &format!(
            "{}steps:\n  - occasion: visit\n",
            answer("[\"noted(ada)\"]")
        ),
    );
    assert!(text.contains("`tier: quest`"), "{text}");
    // `Runtime::step` rejects the same answer, keeps the await, and takes the
    // next one.
    let script = dir.join("s.play.yaml");
    std::fs::write(&script, "steps:\n  - occasion: visit\n").unwrap();
    let run = lute_cli::events::script_run(&dir, &script, false).unwrap();
    let state = run.runtime.begin(run.seed.clone()).unwrap().0;
    let (state, output) = run
        .runtime
        .step(state, run.inputs[0].clone())
        .unwrap_or_else(|(_, r)| panic!("{}", r.message));
    let Await::Bridge { request, .. } = output.await_ else {
        panic!("expected a bridge await, got {:?}", output.await_);
    };
    let reply = |writes: serde_json::Value| {
        serde_json::json!({"type": "bridgeResult", "request": request,
            "fields": {"ok": true}, "writes": writes})
    };
    for writes in [
        serde_json::json!({"facts": ["noted(ada)"]}),
        serde_json::json!({"retract": ["noted(ada)"]}),
    ] {
        rejected(&run.runtime, &state, reply(writes), "quest");
    }
    let good = serde_json::from_value(reply(serde_json::json!({"facts": ["here(ada)"]}))).unwrap();
    let (_, output) = run
        .runtime
        .step(state, good)
        .unwrap_or_else(|(_, r)| panic!("{}", r.message));
    assert!(
        matches!(output.await_, Await::Idle),
        "{:?}",
        output.await_
    );
}

/// `lute check --project` over `dir`.
fn check(dir: &Path) -> String {
    let out = run_cli(["check".as_ref(), "--project".as_ref(), dir.as_os_str()]);
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn facts_tiers_01_the_reported_project_is_refused_for_its_quest_write_in_a_scene() {
    let dir = project(
        "tiers-01",
        "",
        &[(
            "a.lute",
            "---\nkind: scene\nid: s1\non: visit\nuses: world.schema.yaml\n---\n\n## S\n\n\
             ::assert{here(ada)}\n::assert{noted(ada)}\n@narrator: Hi.\n",
        )],
    );
    let out = check(&dir);
    assert_eq!(out.matches("[E-FACT-TIER-WRITE]").count(), 1, "{out}");
    assert!(out.contains("`noted` is `quest`-tier"), "{out}");
}

#[test]
fn facts_tiers_10_a_quest_write_outside_a_quest_is_refused() {
    let dir = project(
        "tiers-10",
        "facts:\n  - noted(bo)\n",
        &[
            (
                "l.lute",
                "---\nkind: lore\nid: l\ntitle: L\nuses: world.schema.yaml\n---\n\
                 <beat id=\"b\" on=\"visit\">\n  ::retract{noted(ada)}\n  @narrator: Beat.\n</beat>\n\
                 <entry id=\"e\" on=\"read\">\n  ::assert{noted(ada)}\n  @narrator: Entry.\n</entry>\n",
            ),
            (
                "q.lute",
                &quests(&[quest("audit", "tier=\"run\"", "::assert{noted(ada)}")]),
            ),
        ],
    );
    let out = check(&dir);
    let refused: Vec<&str> = out
        .lines()
        .filter(|l| l.contains("[E-FACT-TIER-WRITE]"))
        .collect();
    assert!(!refused.iter().any(|l| l.contains("q.lute")), "{out}");
    assert_eq!(
        refused.iter().filter(|l| l.contains("l.lute")).count(),
        2,
        "{out}"
    );
    assert!(out.contains("seed fact `noted(bo)`"), "{out}");
    // A directive's declared effect and a component's write, in a scene; the
    // quest may `::use` the component.
    let dir = project(
        "tiers-10-use",
        "",
        &[
            (
                "plugins/acme/plugin.yaml",
                "id: acme\nversion: 0.1.0\nkind: capability\ndepends: [{ id: lute.core, range: \
                 \"^0.0.1\" }]\nexports:\n  directives: directives/\n",
            ),
            (
                "plugins/acme/directives/d.yaml",
                "directives:\n  - name: jot\n    attrs: []\n    effects: { asserts: \
                 [\"noted(bo)\"] }\n",
            ),
            (
                "components/note.component.lute",
                "---\ncomponent: note\neffects: true\n---\n\n## Note\n\n\
                 ::assert{noted(ada)}\n@narrator: Noted.\n",
            ),
            (
                "a.lute",
                "---\nkind: scene\nid: s.a\non: visit\nuses: world.schema.yaml\n---\n\n## S\n\n\
                 ::jot{}\n::use{component=\"note\"}\n",
            ),
            (
                "q.lute",
                &quests(&[quest(
                    "audit",
                    "tier=\"run\"",
                    "::use{component=\"note\"}",
                )]),
            ),
        ],
    );
    dir.write(
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { acme: \
         true }\ndefaults:\n  components: [components/note.component.lute]\n",
    );
    let out = check(&dir);
    let refused: Vec<&str> = out
        .lines()
        .filter(|l| l.contains("[E-FACT-TIER-WRITE]"))
        .collect();
    assert!(!refused.iter().any(|l| l.contains("q.lute")), "{out}");
    assert_eq!(
        refused.iter().filter(|l| l.contains("a.lute")).count(),
        2,
        "{out}"
    );
}

#[test]
fn facts_tiers_18_two_beats_told_apart_by_a_scene_fact_do_not_tie() {
    let beat = |id: &str, when: &str| {
        format!(
            "---\nkind: scene\nid: {id}\non: visit\nuses: world.schema.yaml\n{when}---\n\n## S\n\n\
             @narrator: {id}.\n"
        )
    };
    let dir = project(
        "tiers-18",
        "",
        &[
            ("a.lute", &beat("s.a", "when: \"holds('here', ['ada'])\"\n")),
            ("b.lute", &beat("s.b", "")),
            (
                "c.lute",
                "---\nkind: scene\nid: s.c\non: other\nuses: world.schema.yaml\n---\n\n## S\n\n\
                 ::assert{here(ada)}\n@narrator: C.\n",
            ),
        ],
    );
    let out = check(&dir);
    assert!(!out.contains("W-BEAT-PRIORITY-TIE"), "{out}");
}

/// `SCHEMA` with `relations` added to its `relations:` and `rest` appended.
fn schema_with(relations: &str, rest: &str) -> String {
    format!(
        "{}{rest}",
        SCHEMA.replace("relations:\n", &format!("relations:\n{relations}"))
    )
}

#[test]
fn facts_tiers_16_a_deferred_handler_guard_assumes_no_quest_fact() {
    let dir = project(
        "tiers-16",
        "  run.seen: { type: bool, default: false }\n",
        &[(
            "q.lute",
            "---\nkind: quest\nid: qs\nuses: world.schema.yaml\n---\n\n\
             <quest id=\"writer\" title=\"W\" tier=\"run\" start=\"run.go\">\n  \
             <objective id=\"o\" title=\"O\" done=\"true\">\n    ::assert{noted(ada)}\n  \
             </objective>\n</quest>\n\n\
             <quest id=\"a\" title=\"A\" tier=\"run\" start=\"run.go\">\n  \
             <objective id=\"o\" title=\"O\" done=\"run.open\"/>\n  \
             <on event=\"questComplete\" when=\"holds('noted', ['ada'])\">\n    <match>\n      \
             <when test=\"holds('noted', ['ada'])\">\n        ::set{run.seen=true}\n      \
             </when>\n      <otherwise>\n        ::set{run.seen=false}\n      </otherwise>\n    \
             </match>\n  </on>\n</quest>\n",
        )],
    );
    let out = check(&dir);
    assert!(
        out.contains("(1 file(s)")
            && !out.contains("W-FACT-GUARANTEED")
            && !out.contains("E-ARM-DEAD"),
        "{out}"
    );
}

#[test]
fn facts_tiers_17_a_speakers_absence_assumes_no_scene_fact_at_the_start() {
    let scene = |id: &str, on: &str, body: &str| {
        format!("---\nkind: scene\nid: {id}\non: {on}\nuses: world.schema.yaml\n---\n\n## S\n\n{body}")
    };
    let dir = project(
        "tiers-17",
        "",
        &[
            ("a.lute", &scene("s.a", "visit", "@ada: Hi.\n")),
            ("b.lute", &scene("s.b", "greet", "@bo: Yo.\n")),
            (
                "c.lute",
                &scene("s.c", "other", "::assert{here(ada)}\n@narrator: C.\n"),
            ),
        ],
    );
    // `here(ada)` is another scene's; `drawn(bo)` is reserved and no content's.
    dir.write(
        "world.schema.yaml",
        &schema_with(
            "  drawn: { args: [person], tier: scene, reserved: true }\n",
            "cast:\n  ada: { name: Ada, present: \"holds('here', ['ada'])\" }\n  \
             bo: { name: Bo, present: \"holds('drawn', ['bo'])\" }\n",
        ),
    );
    let out = check(&dir);
    for file in ["a.lute", "b.lute"] {
        assert!(
            out.lines()
                .any(|l| l.contains(file) && l.contains("W-CAST-ABSENT")),
            "{file}: {out}"
        );
    }
    // `drawn(bo)` is absent at the start, and a call with a bridge result may
    // write it: only the line after the call is warned.
    let answered = bridge_project("tiers-17-answered");
    answered.write(
        "world.schema.yaml",
        &schema_with(
            "  drawn: { args: [person], tier: scene, reserved: true }\n",
            "cast:\n  bo: { name: Bo, present: \"!holds('drawn', ['bo'])\" }\n",
        ),
    );
    answered.write(
        "a.lute",
        "---\nkind: scene\nid: s.a\non: visit\nuses: world.schema.yaml\nplugins:\n  acme: {}\n\
         state:\n  scene.ping.a.ok: { type: bool, default: false }\n---\n\n## S\n\n\
         @bo: Hi.\n::ping{resultKey=\"a\"}\n@bo: Yo.\n",
    );
    let out = check(&answered);
    assert_eq!(out.matches("[W-CAST-ABSENT]").count(), 1, "{out}");
    assert!(out.contains("a.lute:16:"), "{out}");
}

#[test]
fn facts_tiers_19_a_guard_on_a_reserved_relation_nothing_fills_is_dead() {
    let schema = schema_with(
        "  drawn: { args: [person], tier: scene, reserved: true }\n",
        "",
    );
    let reader = "---\nkind: scene\nid: s.r\non: greet\nuses: world.schema.yaml\n---\n\n## S\n\n\
                  @narrator{when=\"holds('drawn', ['ada'])\"}: Drawn.\n";
    let unfilled = project("tiers-19-unfilled", "", &[("r.lute", reader)]);
    unfilled.write("world.schema.yaml", &schema);
    let out = check(&unfilled);
    assert!(out.contains("E-ARM-DEAD"), "{out}");
    // A scene's `::ping` answer may write it.
    let filled = bridge_project("tiers-19-filled");
    filled.write("world.schema.yaml", &schema);
    filled.write("r.lute", reader);
    let out = check(&filled);
    assert!(!out.contains("E-ARM-DEAD"), "{out}");
}
