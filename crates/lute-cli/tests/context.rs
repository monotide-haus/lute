//! `lute context` (dsl 0.22.0 §13): besides the capability snapshot, the
//! authoring surface lists the document's defs (type, params, body), relation
//! tiers and `reserved`, `owner: engine` state paths, component signatures,
//! the built-in directives, occasion target domains and descriptions, and
//! every scene / quest / entry id in the project.

use crate::support;

use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn write_at(dir: &Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn project() -> lute_scratch::ScratchDir {
    let proj = lute_scratch::ScratchDir::named("surface");
    write_at(
        &proj,
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { demo.occasions: true }\n\
         defaults:\n  uses: [world.schema.yaml]\n",
    );
    write_at(
        &proj,
        "plugins/demo.occasions/plugin.yaml",
        "id: demo.occasions\nversion: 0.1.0\nkind: capability\ndepends: [ { id: lute.core, range: \"^0.0.1\" } ]\nexports:\n  occasions: occasions/\n",
    );
    write_at(
        &proj,
        "plugins/demo.occasions/occasions/game.yaml",
        "occasions:\n  talk: { select: first, target: { prefix: npc, entity: person }, description: The player talks to someone }\n",
    );
    write_at(
        &proj,
        "world.schema.yaml",
        "state:\n  run.day: { type: int, default: 1, owner: engine }\n  user.bond: { type: int, default: 0 }\n\
         entities:\n  person: { members: [mara, tomas] }\n\
         relations:\n  met: { args: [person], tier: user }\n  slew: { args: [person], tier: run, reserved: true }\n\
         defs:\n  trusted: \"user.bond >= 2\"\n  atLeast: { type: bool, params: { n: int }, cel: \"user.bond >= 1\" }\n",
    );
    write_at(
        &proj,
        "components/nod.component.lute",
        "---\ncomponent: nod\nparams:\n  who: string\n  mood: { enum: [warm, cold] }\n---\n\n## Nod\n\n@narrator: A nod.\n",
    );
    write_at(
        &proj,
        "scenes/mara.lute",
        "---\nkind: scene\nid: mara.first\non: talk\ntarget: npc.mara\ncomponents: [../components/nod.component.lute]\n---\n\n## Mara\n\n@mara: Hello.\n",
    );
    write_at(
        &proj,
        "quests/help.lute",
        "---\nkind: quest\nid: quest.help\n---\n\n<quest id=\"helpMara\" title=\"Help\">\n  <objective id=\"talk\" title=\"Talk\" done=\"user.bond >= 1\"/>\n</quest>\n",
    );
    write_at(
        &proj,
        "lore/notes.lute",
        "---\nkind: lore\nid: lore.notes\n---\n\n<entry id=\"lampNote\" target=\"item.lamp\" category=\"note\">\n  @narrator: A note.\n</entry>\n",
    );
    proj
}

fn context(proj: &Path, json: bool) -> std::process::Output {
    let mut cmd = Command::new(BIN);
    cmd.arg("context").arg(proj.join("scenes/mara.lute"));
    if json {
        cmd.arg("--json");
    }
    let out = cmd.arg("--project").arg(proj).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    out
}

fn context_json(proj: &Path) -> serde_json::Value {
    support::data(&context(proj, true))
}

fn context_text(proj: &Path) -> String {
    String::from_utf8_lossy(&context(proj, false).stdout).to_string()
}

#[test]
fn context_json_lists_defs_ownership_tiers_builtins_and_ids() {
    let proj = project();
    let v = context_json(&proj);

    let def = |name: &str| {
        v["defs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name)
            .unwrap_or_else(|| panic!("no def {name}: {}", v["defs"]))
            .clone()
    };
    assert_eq!(
        def("trusted"),
        serde_json::json!({ "name": "trusted", "type": "bool", "params": [], "body": "user.bond >= 2" })
    );
    assert_eq!(
        def("atLeast")["params"],
        serde_json::json!([{ "name": "n", "type": "int" }])
    );

    let state = |path: &str| {
        v["stateSchema"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["path"] == path)
            .unwrap()
            .clone()
    };
    assert_eq!(state("run.day")["owner"], "engine");
    assert!(state("user.bond").get("owner").is_none());

    let rel = |name: &str| {
        v["relations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (rel("met")["tier"].clone(), rel("met")["reserved"].clone()),
        ("user".into(), false.into())
    );
    assert_eq!(
        (rel("slew")["tier"].clone(), rel("slew")["reserved"].clone()),
        ("run".into(), true.into())
    );

    let builtins: Vec<&str> = v["builtinDirectives"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["name"].as_str())
        .collect();
    assert_eq!(
        builtins,
        [
            "set", "assert", "retract", "accept", "use", "body", "jump", "label", "end", "clear"
        ]
    );
    let jump = v["builtinDirectives"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "jump")
        .unwrap();
    // dsl 0.51.0 §3.5: the syntax is read from the core declaration, which
    // gained `max`; the meaning names the bounded backward jump.
    assert_eq!(
        jump["syntax"],
        "::jump{to=\"<string>\" [when=\"<condition>\"] [max=\"<int>\"]}"
    );
    assert_eq!(
        jump["meaning"],
        "jump to the `::label` named by `to` — forward, or back to an earlier label at most \
         `max` times (only while `when` holds)"
    );

    // The quest's reserved paths are listed whether or not this document
    // reads them, typed as the checker types them.
    let reserved: Vec<(&str, Option<Vec<&str>>)> = v["reservedQuestPaths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["path"].as_str().unwrap(),
                p["domain"]
                    .as_array()
                    .map(|d| d.iter().filter_map(|x| x.as_str()).collect()),
            )
        })
        .collect();
    assert!(
        reserved.contains(&(
            "quest.helpMara.state",
            Some(vec!["active", "complete", "failed", "unset"])
        )),
        "{reserved:?}"
    );
    for path in [
        "quest.helpMara.failedBy",
        "quest.helpMara.activatedAt",
        "quest.helpMara.objectives.talk.done",
        "quest.helpMara.objectives.talk.failed",
    ] {
        assert!(
            reserved.iter().any(|(p, _)| *p == path),
            "{path}: {reserved:?}"
        );
    }
    let shapes: Vec<&str> = v["enginePaths"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["shape"].as_str())
        .collect();
    for shape in [
        "entry.<entry>.read",
        "entry.<entry>.everRead",
        "occasion.target",
        "occasion.payload.<field>",
        "scene.choices.<branch>",
        "scene.visited.<hub>.<choice>",
    ] {
        assert!(shapes.contains(&shape), "{shape}: {shapes:?}");
    }

    assert_eq!(
        v["ids"],
        serde_json::json!({ "scenes": ["mara.first"], "quests": ["helpMara"], "entries": ["lampNote"] })
    );
}

#[test]
fn context_outline_shows_the_new_sections() {
    let proj = project();
    let text = context_text(&proj);
    for expected in [
        "  talk (select: first, target: npc.<person>) — The player talks to someone",
        "  run.day: int (owner: engine)",
        "  met/1(person) [user]",
        "  slew/1(person) [run, reserved]",
        "  nod(who: string, mood: enum[warm, cold])",
        "  @atLeast(n: int): bool = user.bond >= 1",
        "  @trusted: bool = user.bond >= 2",
        "  ::accept{quest=\"<questId>\" [at=\"nextRun\"] [when=\"<condition>\"]} — accept a quest that has no `start` condition; `at=\"nextRun\"` queues it until after the next new run",
        "  ::body — in a component with a `beat:` header, at the top level of its body: where a `<beat use=…>`'s own body goes",
        "  start=\"<condition>\" — activates the quest when it holds; without it the quest is accept-driven",
        "  visibleWhen=\"<condition>\" — hides the objective while false; never gates `done`",
        "scenes (1; read as visited(\"<id>\")):",
        "  mara.first",
        "  helpMara",
        "  lampNote",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing line `{expected}`:\n{text}"
        );
    }
}

/// Round-5 UP lighthouse-1: a component param's declared `default:` (dsl
/// 0.26.0 §3) is part of its signature — a model writing `::use` against it
/// must know which params it may omit, and a `@def` default by name so it is
/// not overridden by a guessed literal. Every built-in directive shows its
/// optional `when=` guard (dsl 0.26.0 §4).
#[test]
fn context_shows_component_param_defaults_and_directive_guards() {
    let proj = project();
    write_at(
        &proj,
        "components/nod.component.lute",
        "---\ncomponent: nod\nparams:\n  who: { type: string, default: \"The inspector\" }\n  \
         mood: { type: { enum: [warm, cold] }, default: warm }\n  trust: { type: bool, default: \"@trusted\" }\n  \
         depth: int\n---\n\n## Nod\n\n@narrator: A nod.\n",
    );
    let v = context_json(&proj);
    let nod = v["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "nod")
        .unwrap_or_else(|| panic!("no nod: {}", v["components"]));
    let defaults: Vec<(&str, Option<&str>)> = nod["params"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["name"].as_str().unwrap(), p["default"].as_str()))
        .collect();
    assert_eq!(
        defaults,
        [
            ("who", Some("The inspector")),
            ("mood", Some("warm")),
            ("trust", Some("@trusted")),
            ("depth", None),
        ],
        "{nod}"
    );

    let text = context_text(&proj);
    for expected in [
        "  nod(who: string = \"The inspector\", mood: enum[warm, cold] = warm, trust: bool = @trusted, depth: int)",
        "  ::set{ <path> = <expr> [when=\"<condition>\"] }  (also += / -=) — write a declared state path; engine-owned paths are the engine's (E-ENGINE-OWNED-WRITE)",
        "  ::assert{ <relation>(<arg>, …) [when=\"<condition>\"] } — assert a ground fact of a declared, non-derived, non-reserved relation",
        "  ::retract{ <relation>(<arg | _>, …) [when=\"<condition>\"] } — retract the matching facts of a declared, non-derived, non-reserved relation",
        "  ::use{component=\"<name>\" <param>=<value> … [when=\"<condition>\"]} — expand an imported component with named arguments; a param with a default may be omitted",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing line `{expected}`:\n{text}"
        );
    }
}

/// dsl 0.23.0 §4: a lore document's `<beat>` bundles are listed by canonical
/// id (`<document id>.<beat id>`) — the key `visited()` reads — in both the
/// JSON surface and the outline.
#[test]
fn context_lists_bundle_beat_canonical_ids() {
    let proj = project();
    write_at(
        &proj,
        "lore/barks.lute",
        "---\nkind: lore\nid: lore.barks\n---\n\n<beat id=\"greet\" on=\"talk\" target=\"npc.mara\">\n  @mara: Hi.\n</beat>\n",
    );
    let v = context_json(&proj);
    assert_eq!(v["ids"]["beats"], serde_json::json!(["lore.barks.greet"]));
    assert_eq!(v["ids"]["entries"], serde_json::json!(["lampNote"]));
    let text = context_text(&proj);
    for expected in [
        "beats (1; bundle beats; read as visited(\"<id>\")):",
        "  lore.barks.greet",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing line `{expected}`:\n{text}"
        );
    }
}

/// dsl 0.27.0: every new key shows where its siblings do — an occasion's
/// `raisedWhen` and `payload` beside `select` / `target`, a kind's `labels`
/// beside its members, a component's `beat:` header beside its params, and
/// the project's clock (`days` / `last`), `terminal`, `seasons` and the
/// manifest's `sequence`.
#[test]
fn context_shows_the_0_27_project_keys() {
    let proj = project();
    write_at(
        &proj,
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { demo.occasions: true }\n\
         defaults:\n  uses: [world.schema.yaml]\nchapters: [{ on: talk, scenes: [mara.first] }]\n",
    );
    write_at(
        &proj,
        "plugins/demo.occasions/occasions/game.yaml",
        "occasions:\n  talk: { select: first, target: { prefix: npc, entity: person }, raisedWhen: \"run.day <= 3\" }\n  \
         summon: { select: sequence, payload: { copies: int } }\n",
    );
    write_at(
        &proj,
        "world.schema.yaml",
        "state:\n  run.day: { type: int, default: 1, owner: engine }\n  run.fate: { type: { enum: [alive, dead] }, default: alive }\n  \
         season.harvest.tokens: { type: int, default: 0 }\n\
         clock:\n  day: run.day\n  last: { day: 5 }\n\
         terminal: \"run.fate == 'dead'\"\n\
         seasons:\n  harvest: { live: \"run.day >= 2\" }\n\
         entities:\n  person: { members: [mara, tomas], labels: { mara: \"Mara Voss\" } }\n",
    );
    write_at(
        &proj,
        "components/nod.component.lute",
        "---\ncomponent: nod\nparams:\n  who: { entity: person }\nbeat:\n  on: talk\n  target: \"npc.@who\"\n  once: user\n---\n\n\
         ## Nod\n\n@narrator: A nod.\n",
    );
    let v = context_json(&proj);
    assert_eq!(v["occasions"]["talk"]["raisedWhen"], "run.day <= 3");
    assert_eq!(
        v["occasions"]["summon"]["payload"],
        serde_json::json!({ "copies": "int" })
    );
    let person = v["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "person")
        .unwrap();
    assert_eq!(person["labels"], serde_json::json!({ "mara": "Mara Voss" }));
    let nod = v["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "nod")
        .unwrap();
    assert_eq!(
        nod["beat"],
        serde_json::json!({ "on": "talk", "target": "npc.@who", "once": "user" })
    );
    assert_eq!(
        v["clock"],
        serde_json::json!({ "day": "run.day", "last": { "day": 5 } })
    );
    assert_eq!(v["terminal"], "run.fate == 'dead'");
    assert_eq!(
        v["seasons"],
        serde_json::json!([{ "name": "harvest", "live": "run.day >= 2" }])
    );
    assert_eq!(
        v["chapters"],
        serde_json::json!([{ "on": "talk", "scenes": ["mara.first"], "applied": true, "chained": true }])
    );
    // Payload is the occasion's, not state.
    assert!(
        !v["stateSchema"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["path"]
                .as_str()
                .is_some_and(|p| p.starts_with("occasion."))),
        "{}",
        v["stateSchema"]
    );

    let text = context_text(&proj);
    for expected in [
        "  talk (select: first, target: npc.<person>, raisedWhen: run.day <= 3)",
        "  summon (select: sequence, payload: { occasion.payload.copies: int })",
        "  person: mara (\"Mara Voss\"), tomas",
        "  nod(who: entity:person)   [template: <beat use=\"nod\">]",
        "clock: day run.day, last day 5",
        "terminal: run.fate == 'dead' (no occasion is raised once it holds)",
        "  harvest — live: run.day >= 2",
        "  on talk: mara.first — each scene gets `on:`, `after: visited(\"<previous>\")` and a descending `priority:` unless it writes its own",
        "  prev.season.harvest.tokens: int (owner: engine)",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing line `{expected}`:\n{text}"
        );
    }
    assert!(
        text.lines()
            .any(|l| l.starts_with("    beat: ") && l.contains("target: npc.@who")),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|l| l.starts_with("  nod(") && l.contains("[template: <beat use=\"nod\">]")),
        "{text}"
    );
}

/// A plugin directive shows its attribute types and declared effects; an
/// occasion shows `judge:`; a component's `speaker` param prints `speaker`;
/// a beat reading an occasion payload does not list it as state.
#[test]
fn context_shows_directive_effects_judge_and_speaker_params() {
    let proj = project();
    write_at(
        &proj,
        "plugins/demo.occasions/plugin.yaml",
        "id: demo.occasions\nversion: 0.1.0\nkind: capability\ndepends: [ { id: lute.core, range: \"^0.0.1\" } ]\nexports:\n  occasions: occasions/\n  directives: directives/\n",
    );
    write_at(
        &proj,
        "plugins/demo.occasions/occasions/game.yaml",
        "occasions:\n  talk: { select: first, target: { prefix: npc, entity: person } }\n  \
         dusk: { select: first, judge: before, payload: { seconds: int } }\n",
    );
    write_at(
        &proj,
        "plugins/demo.occasions/directives/game.yaml",
        "directives:\n  - name: salvage\n    attrs:\n      - { name: what, type: string, required: true }\n    \
         effects:\n      writes:\n        - { scope: run, path: [salvage], value: { op: increment, by: 1 } }\n        \
         - { scope: run, path: [loot, { fromAttr: { name: what } }], value: { fromAttr: what } }\n",
    );
    write_at(
        &proj,
        "components/nod.component.lute",
        "---\ncomponent: nod\nparams:\n  who: speaker\n---\n\n## Nod\n\n@@who: A nod.\n",
    );
    write_at(
        &proj,
        "scenes/mara.lute",
        "---\nkind: scene\nid: mara.first\non: dusk\nwhen: \"occasion.payload.seconds > 1\"\ncomponents: [../components/nod.component.lute]\n---\n\n## Mara\n\n@mara: Hello.\n",
    );
    let v = context_json(&proj);
    let salvage = v["directives"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "salvage")
        .unwrap_or_else(|| panic!("{}", v["directives"]));
    assert_eq!(
        salvage["effects"]["writes"][0]["path"],
        serde_json::json!(["salvage"])
    );
    assert!(
        !v["stateSchema"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["path"] == "occasion.payload.seconds"),
        "{}",
        v["stateSchema"]
    );
    let text = context_text(&proj);
    for expected in [
        "  salvage: what: string (required)",
        // Declared effects read as writes, not as raw IR JSON.
        "    effects: writes run.salvage += 1; writes run.loot.<what> = <what>",
        "permissions: unrestricted (authoring/compile-time restrictions; not runtime sandbox enforcement)",
        "  dusk (select: first, payload: { occasion.payload.seconds: int }, judge: before)",
        "  nod(who: speaker)",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing line `{expected}`:\n{text}"
        );
    }
}

/// Every beat key and quest attribute the checker accepts is listed in
/// `beatKeys` / `questKeys` — a key added to the language shows in the
/// authoring surface (dsl 0.27.0: `spentBy`, `once: week | season:<name>`,
/// `for`, `use`, `rearm`).
#[test]
fn context_lists_every_beat_key_and_quest_attribute() {
    let proj = project();
    let v = context_json(&proj);
    let listed = |key: &str| -> Vec<(String, String)> {
        v[key]
            .as_array()
            .unwrap_or_else(|| panic!("no {key}: {v}"))
            .iter()
            .map(|k| {
                (
                    k["key"].as_str().unwrap().to_string(),
                    k["syntax"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };
    let beat_keys = listed("beatKeys");
    // Identity and catalogue attributes are not beat keys.
    let not_beat = ["id", "title", "category", "series", "order"];
    for key in lute_check::beats::BEAT_KEYS
        .iter()
        .chain(lute_check::BUNDLE_BEAT_ATTRS)
        .chain(lute_check::logic_attrs::ENTRY_ATTRS)
        .filter(|k| !not_beat.contains(k))
    {
        assert!(
            beat_keys.iter().any(|(k, _)| k == key),
            "beatKeys lacks `{key}`: {beat_keys:?}"
        );
    }
    let once = &beat_keys.iter().find(|(k, _)| k == "once").unwrap().1;
    assert!(
        once.contains("week") && once.contains("season:<name>"),
        "{once}"
    );
    let quest_keys = listed("questKeys");
    for key in lute_check::logic_attrs::QUEST_ATTRS {
        assert!(
            quest_keys
                .iter()
                .any(|(k, s)| k == key && s.starts_with(&format!("{key}=\""))),
            "questKeys lacks `{key}=\"…\"`: {quest_keys:?}"
        );
    }
}

#[test]
fn task_context_refuses_unknown_and_reports_target() {
    let proj = project();
    let file = proj.join("scenes/mara.lute");
    let output = Command::new(BIN)
        .args([
            "context",
            file.to_str().unwrap(),
            "--project",
            proj.to_str().unwrap(),
            "--node",
            "scene:mara.first",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value = support::data(&output);
    assert_eq!(value["target"]["kind"], "scene");
    assert_eq!(value["target"]["key"], "mara.first");

    let refused = Command::new(BIN)
        .args([
            "context",
            file.to_str().unwrap(),
            "--project",
            proj.to_str().unwrap(),
            "--node",
            "scene:missing",
        ])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("E-CONTEXT-TARGET"));
}

#[test]
fn position_context_resolves_imported_state_type() {
    let proj = project();
    let source = "---\nkind: scene\nid: query.scene\n---\n\n## Query\n\n::set{user.bond = 1}\n";
    write_at(&proj, "scenes/query.lute", source);
    let file = proj.join("scenes/query.lute");
    let output = Command::new(BIN)
        .args([
            "context",
            file.to_str().unwrap(),
            "--at",
            &format!("{}:8:10", file.display()),
            "--project",
            proj.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value = support::data(&output);
    assert_eq!(value["expectedType"], "int");
    assert_eq!(value["cursor"]["kind"], "state-path");
    assert!(
        value["visibleSymbols"]
            .as_array()
            .unwrap()
            .iter()
            .any(|symbol| symbol["name"] == "user.bond" && symbol["type"] == "int")
    );
}

#[test]
fn nested_duplicate_choice_key_is_ambiguous() {
    let proj = project();
    write_at(
        &proj,
        "scenes/mara.lute",
        "---\nkind: scene\nid: mara.first\n---\n\n## Mara\n<branch id=\"outer\">\n<choice id=\"one\">\n<branch id=\"nested\">\n<choice id=\"coffee\" text=\"Coffee\">@mara: One.</choice>\n</branch>\n</choice>\n<choice id=\"two\">\n<branch id=\"nested\">\n<choice id=\"coffee\" text=\"Coffee\">@mara: Two.</choice>\n</branch>\n</choice>\n</branch>\n",
    );
    let file = proj.join("scenes/mara.lute");
    let output = Command::new(BIN)
        .args([
            "context",
            file.to_str().unwrap(),
            "--project",
            proj.to_str().unwrap(),
            "--node",
            "choice:mara.first:nested.coffee",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("ambiguous"));
}

#[test]
fn drowned_crown_target_context_golden() {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/games/drowned-crown");
    let output = Command::new(BIN)
        .args([
            "context",
            root.to_str().unwrap(),
            "--node",
            "choice:last.crown:crownChoice.wear",
            "--json",
            "--max-items",
            "3",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value = support::data(&output);
    assert_eq!(
        value["target"],
        serde_json::json!({
            "kind": "choice",
            "key": "last.crown:crownChoice.wear",
            "file": "scenes/last/crown.lute",
            "identity": {
                "computed": "last.crown:crownChoice.wear",
                "kind": "choice",
                "source": "computed",
                "stable": true
            },
            "span": {
                "line": 12,
                "column": 3,
                "byteStart": 174,
                "byteEnd": 455
            },
            "excerpt": "<choice id=\"wear\" text=\"Put it on\">\n    @ilo{code=\"0010\" mono}: It's cold. It's so cold. It fits.\n    @narrator{code=\"0010\"}: Far above, the sea around the Gull's Mercy goes flat and bright, and stays that way.\n    ::set{user.crowned = true}\n    ::end{reason=\"crowned\"}\n  </choice>"
        })
    );
    assert_eq!(value["declared"]["writes"][0]["node"], "state:user.crowned");
    assert_eq!(
        value["vocabulary"]["state"],
        serde_json::json!(["user.crowned"])
    );
    assert_eq!(
        value["references"]["in"][0]["node"],
        "shot:last.crown:Throne"
    );
    assert_eq!(value["notIncluded"][0]["kind"], "scripts");
}

#[test]
fn task_context_discovers_project_root_for_file_targets() {
    let proj = project();
    let file = proj.join("scenes/mara.lute");
    let output = Command::new(BIN)
        .args([
            "context",
            file.to_str().unwrap(),
            "--node",
            "scene:mara.first",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value = support::data(&output);
    assert_eq!(value["target"]["key"], "mara.first");
    assert_eq!(value["target"]["file"], "scenes/mara.lute");
}

#[test]
fn position_context_rejects_column_beyond_line() {
    let proj = project();
    let file = proj.join("scenes/mara.lute");
    let output = Command::new(BIN)
        .args([
            "context",
            file.to_str().unwrap(),
            "--at",
            &format!("{}:1:999999", file.display()),
            "--project",
            proj.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("outside the source"));
}

#[test]
fn related_scripts_use_typed_include_expansion() {
    let proj = project();
    write_at(
        &proj,
        "plays/linked.play.yaml",
        "steps:\n  - include: steps.yaml\n",
    );
    write_at(
        &proj,
        "plays/steps.yaml",
        "steps:\n  - occasion: talk\n    expect: { winner: 'mara.first:Mara' }\n",
    );
    let file = proj.join("scenes/mara.lute");
    let output = Command::new(BIN)
        .args([
            "context",
            file.to_str().unwrap(),
            "--project",
            proj.to_str().unwrap(),
            "--node",
            "shot:mara.first:Mara",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value = support::data(&output);
    assert!(value["plays"].as_array().unwrap().iter().any(|play| {
        play["file"] == "plays/linked.play.yaml" && play["classification"] == "static"
    }));
}

/// A project of `files` under the core profile, which declares nothing.
fn bare_project(tag: &str, files: &[(&str, &str)]) -> lute_scratch::ScratchDir {
    let proj = lute_scratch::ScratchDir::named(tag);
    write_at(
        &proj,
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core: { plugins: {} }\n",
    );
    for (rel, content) in files {
        write_at(&proj, rel, content);
    }
    proj
}

/// #314: `builtinDirectives` is under the `directives` permission ceiling, as
/// `directives` is.
#[test]
fn builtin_directives_obey_the_directives_ceiling() {
    let proj = lute_scratch::ScratchDir::named("context-ceiling");
    write_at(
        &proj,
        "lute.project.yaml",
        "defaultProfile: ui\nprofiles:\n  ui:\n    plugins: {}\n    permissions:\n      directives: [use]\n",
    );
    write_at(
        &proj,
        "st.lute",
        "---\nkind: scene\nid: st\n---\n\n## Main\n\n@narrator: Hi.\n",
    );
    let output = Command::new(BIN)
        .arg("context")
        .arg(proj.join("st.lute"))
        .arg("--project")
        .arg(proj.as_os_str())
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value = support::data(&output);
    let names: Vec<&str> = value["builtinDirectives"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["name"].as_str())
        .collect();
    assert_eq!(names, ["use"]);
}

/// #361: a beat's `after="visited(…)"` in a file read earlier refers to the
/// scene; it is no second declaration of it.
#[test]
fn a_scene_referenced_by_an_earlier_file_is_not_ambiguous() {
    let proj = bare_project(
        "context-referenced",
        &[
            (
                "a-talks.lute",
                "---\nkind: lore\nid: talks\n---\n\n<beat id=\"after-opening\" on=\"talk\" after=\"visited('opening')\">\n  @narrator: Later.\n</beat>\n",
            ),
            (
                "b-opening.lute",
                "---\nkind: scene\nid: opening\n---\n\n## Start\n\n@narrator: Hello.\n",
            ),
        ],
    );
    for node in ["scene:opening", "shot:opening:Start"] {
        let output = Command::new(BIN)
            .arg("context")
            .arg(proj.join("b-opening.lute"))
            .arg("--project")
            .arg(proj.as_os_str())
            .args(["--node", node, "--json"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{node}: {output:?}");
        let value = support::data(&output);
        assert_eq!(value["target"]["file"], "b-opening.lute", "{node}");
    }
}

/// #371: without `--json`, `--node` and `--at` print an outline of the report,
/// not a line of JSON.
#[test]
fn task_context_prints_an_outline_without_json() {
    let proj = project();
    write_at(
        &proj,
        "scenes/query.lute",
        "---\nkind: scene\nid: query.scene\n---\n\n## Query\n\n::set{user.bond = 1}\n",
    );
    let file = proj.join("scenes/query.lute");
    let outline = |select: &str, value: &str| {
        let output = Command::new(BIN)
            .arg("context")
            .arg(&file)
            .arg("--project")
            .arg(proj.as_os_str())
            .args([select, value])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    // The shot owns the write.
    let node = outline("--node", "shot:query.scene:Query");
    assert!(
        node.starts_with("target: shot:query.scene:Query\n  file: scenes/query.lute:"),
        "{node}"
    );
    assert!(node.contains("\ndeclared.writes ("), "{node}");
    assert!(
        node.contains("\n  state:user.bond [proven] writes: "),
        "{node}"
    );

    let position = outline("--at", &format!("{}:8:10", file.display()));
    assert!(
        position.starts_with("cursor: state-path at 8:"),
        "{position}"
    );
    assert!(position.contains("\nexpectedType: int\n"), "{position}");
    assert!(position.contains("\n  user.bond ["), "{position}");
}

/// #372: a refused `--node` / `--at` names the code documented for it, beside
/// `INPUT_INVALID`.
#[test]
fn refused_queries_name_their_documented_code() {
    let proj = project();
    let file = proj.join("scenes/mara.lute");
    let outside = format!("{}:999:1", file.display());
    for (select, value, code) in [
        ("--node", "scene:nope", "E-CONTEXT-TARGET"),
        ("--node", "nonsense", "E-CONTEXT-TARGET"),
        ("--at", outside.as_str(), "E-CONTEXT-POSITION"),
        ("--at", "nonsense", "E-CONTEXT-POSITION"),
    ] {
        let run = |json: &[&str]| {
            Command::new(BIN)
                .arg("context")
                .arg(&file)
                .arg("--project")
                .arg(proj.as_os_str())
                .args([select, value])
                .args(json)
                .output()
                .unwrap()
        };
        let output = run(&["--json"]);
        assert_eq!(output.status.code(), Some(2), "{value}: {output:?}");
        let error = support::error(&output);
        assert_eq!(error["code"], "INPUT_INVALID", "{error}");
        assert_eq!(error["x-lute"]["diagnostics"][0]["code"], code, "{error}");
        assert!(error["message"].as_str().unwrap().contains(code), "{error}");

        let output = run(&[]);
        assert_eq!(output.status.code(), Some(2), "{value}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{output:?}"
        );
    }
}
