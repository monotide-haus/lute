//! End-to-end CLI tests: spawn the built `lute` binary and assert exit codes +
//! output. These pin the Task 5.1 acceptance contract — `check` exit `0`/`1`
//! from `CheckResult::ok`, `--json` serializes the result, and `catalog refresh`
//! → `check --providers` round-trips the on-disk provider snapshot format.

use crate::support;

use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

/// `date-minigame.lute` copied OUT of `arcia-project/`: with no
/// `lute.project.yaml` above it, `lute check` resolves core-only, where its
/// plugin directive is `E-UNKNOWN-DIRECTIVE`. In place, `lute check` finds
/// the arcia project (0.21.1 T3-9) and the file is clean.
fn loose_date_minigame(tag: &str) -> (lute_scratch::ScratchDir, PathBuf) {
    let dir = lute_scratch::ScratchDir::named(tag);
    let file = dir.join("date-minigame.lute");
    std::fs::copy(
        "../../docs/examples/arcia-project/date-minigame.lute",
        &file,
    )
    .unwrap();
    (dir, file)
}

#[test]
fn check_clean_file_exits_zero_json() {
    let out = Command::new(BIN)
        .args(["check", "../../docs/examples/marina-s01ep02.lute", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(support::answer(&out)["ok"], true);
}

#[test]
fn check_json_has_resolved_view_and_diagnostics_array() {
    let out = Command::new(BIN)
        .args(["check", "../../docs/examples/marina-s01ep02.lute", "--json"])
        .output()
        .unwrap();
    let v = support::data(&out);
    assert!(
        v["files"][0]["diagnostics"].is_array(),
        "diagnostics must serialize as an array"
    );
    // A clean document carries a resolved view (Some-vs-None policy).
    assert!(
        v["files"][0]["resolved"].is_object(),
        "clean doc → resolved is Some: {v}"
    );
    assert!(v["files"][0]["resolved"]["commands_preview"].is_array());
    assert!(v["files"][0]["resolved"]["timeline_tables"].is_array());
    assert!(v["files"][0]["resolved"]["injections"].is_array());
}

#[test]
fn check_file_with_errors_exits_one() {
    let (_dir, file) = loose_date_minigame("errors-exit-one");
    let out = Command::new(BIN)
        .args(["check", file.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "a file with error diagnostics must exit non-zero"
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(support::answer(&out)["ok"], false);
}

#[test]
fn check_human_output_lists_diagnostics() {
    let (_dir, file) = loose_date_minigame("human-output");
    let out = Command::new(BIN)
        .args(["check", file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("E-UNKNOWN-DIRECTIVE"),
        "human output names codes: {stdout}"
    );
    assert!(
        stdout.contains("failed:"),
        "human summary reports failure: {stdout}"
    );
}

#[test]
fn check_missing_file_exits_two() {
    let out = Command::new(BIN)
        .args(["check", "/no/such/file.lute"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "an I/O failure exits 2, distinct from a check failure"
    );
}

#[test]
fn check_with_empty_providers_dir_is_permissive() {
    // `--providers` on an empty dir yields an empty set → no provider-id errors;
    // the example uses no `providerRef` attrs, so it stays clean either way.
    let dir = lute_scratch::ScratchDir::named("empty-providers");
    let out = Command::new(BIN)
        .args([
            "check",
            "../../docs/examples/marina-s01ep02.lute",
            "--providers",
        ])
        .arg(&dir)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(support::answer(&out)["ok"], true);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn catalog_refresh_then_load_round_trips() {
    let dir = lute_scratch::ScratchDir::named("refresh");
    // A stale snapshot with an old manifest stamp.
    std::fs::write(
        dir.join("core.yaml"),
        "manifestVersion: old-stamp\nproviderVersion: \"3\"\nstale: true\nentries:\n  character: [marina]\n",
    )
    .unwrap();

    let out = Command::new(BIN)
        .arg("catalog")
        .arg("refresh")
        .arg("--providers")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // The rewritten file must still parse as a snapshot, with stale cleared and
    // the manifest re-stamped to the current capabilitySnapshot.
    let refreshed = std::fs::read_to_string(dir.join("core.yaml")).unwrap();
    let snap: yaml_serde::Value = yaml_serde::from_str(&refreshed).unwrap();
    assert_eq!(snap["stale"], yaml_serde::Value::Bool(false));
    assert_ne!(
        snap["manifestVersion"],
        yaml_serde::Value::String("old-stamp".into())
    );

    // And `ProviderSet::load` reads the refreshed dir back (the load consumer).
    let set = lute_manifest::provider::ProviderSet::load(&dir);
    assert_eq!(set.snapshots().len(), 1);
    use lute_manifest::provider::IdStatus;
    assert_eq!(set.contains("character", "marina"), IdStatus::Fresh);
    assert_eq!(set.contains("character", "ghost"), IdStatus::Absent);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn catalog_refresh_missing_dir_is_created() {
    let base = lute_scratch::ScratchDir::named("refresh-missing");
    let target = base.join("brand/new");
    let out = Command::new(BIN)
        .arg("catalog")
        .arg("refresh")
        .arg("--providers")
        .arg(&target)
        .output()
        .unwrap();
    assert!(out.status.success(), "refresh creates a missing dir");
    assert!(target.is_dir(), "the target dir now exists");
    std::fs::remove_dir_all(&base).unwrap();
}

/// A directory that cannot be created is a write that failed: exit 1, not a
/// path that is missing.
#[test]
fn catalog_refresh_that_cannot_create_its_directory_is_output_failed() {
    let dir = lute_scratch::ScratchDir::named("refresh-uncreatable");
    std::fs::write(dir.join("taken"), "a file, not a directory").unwrap();
    let out = Command::new(BIN)
        .args(["catalog", "refresh", "--providers", "taken/new", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let error = support::error(&out);
    assert_eq!(error["code"], "OUTPUT_FAILED", "{error}");
}

/// `catalog refresh` goes on past a snapshot it cannot write, and the report
/// names the ones it did write.
#[test]
fn catalog_refresh_reports_the_snapshots_written_around_a_failed_one() {
    let dir = lute_scratch::ScratchDir::named("refresh-write-fails");
    let stale = "manifestVersion: old-stamp\nproviderVersion: \"1\"\nstale: true\nentries:\n  character: [marina]\n";
    let files = ["a.yaml", "b.yaml", "c.yaml"].map(|name| dir.join(name));
    for file in &files {
        std::fs::write(file, stale).unwrap();
    }
    let mut read_only = std::fs::metadata(&files[1]).unwrap().permissions();
    read_only.set_readonly(true);
    std::fs::set_permissions(&files[1], read_only).unwrap();
    // Root writes it anyway, so nothing can be made to fail.
    if std::fs::OpenOptions::new()
        .write(true)
        .open(&files[1])
        .is_ok()
    {
        return;
    }
    let out = Command::new(BIN)
        .args(["catalog", "refresh", "--providers", ".", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let answer = support::answer(&out);
    assert_eq!(answer["error"]["code"], "OUTPUT_FAILED", "{answer}");
    assert_eq!(
        answer["data"]["refreshed"],
        serde_json::json!(["./a.yaml", "./c.yaml"]),
        "{answer}"
    );
    for (file, written) in files.iter().zip([true, false, true]) {
        let now = std::fs::read_to_string(file).unwrap();
        assert_eq!(now != stale, written, "{}: {now}", file.display());
    }
}

// --- 0.1.0 golden coverage: the showcase `hub-demo.lute` exercises a `<hub>`,
// `<when is="…">` literal arms, and `{{…}}` interpolation (dsl §7.3.2, §7.3.1,
// §7.6). A `<hub>` PASSES `lute check` AND (Plan C, IR A2) COMPILES to a `hub`
// record. These two tests pin both halves: a clean, feature-bearing check, and a
// successful compile whose artifact carries the hub record.

#[test]
fn hub_demo_example_checks_clean() {
    let out = Command::new(BIN)
        .args([
            "check",
            "../../docs/examples/showcase/hub-demo.lute",
            "--project",
            "../../docs/examples/showcase",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "hub-demo must check clean; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    assert_eq!(
        v["files"][0]["diagnostics"].as_array().map(Vec::len),
        Some(0),
        "hub-demo must be diagnostic-free (0 errors, 0 warnings); got {v}"
    );
    // Prove the 0.1.0 features are actually present in the resolved view — the
    // `<hub>` and both `<when is>`-bearing matches — not a trivially clean doc.
    let preview = v["files"][0]["resolved"]["commands_preview"].to_string();
    assert!(
        preview.contains("<hub>"),
        "resolved view must contain the hub; got {preview}"
    );
    assert!(
        preview.contains("scene.choices.chatWithMarina"),
        "resolved view must contain the `<when is>` match over the hub's recorded choices; got {preview}"
    );
}

#[test]
fn hub_demo_example_compiles() {
    // Plan C: `<hub>` now LOWERS (IR A2), so hub-demo COMPILES — exit 0 with the
    // artifact on stdout, carrying a `hub` record for the revisit menu.
    let out = Command::new(BIN)
        .args([
            "compile",
            "../../docs/examples/showcase/hub-demo.lute",
            "--project",
            "../../docs/examples/showcase",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "hub compile succeeds → exit 0; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let artifact: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let hub = artifact["commands"]
        .as_array()
        .expect("commands array")
        .iter()
        .find(|c| c["kind"] == "hub")
        .expect("a `hub` record in the compiled artifact");
    assert_eq!(hub["id"], "chatWithMarina");
    assert_eq!(hub["selectionKey"], "scene.choices.chatWithMarina");
}

/// dsl 0.23.0 §4: `<hub prompt>` checks clean, and `lute run` carries the
/// prompt on every hub presentation — `"prompt"` on the JSON record and
/// quoted after the hub id in the human transcript.
#[test]
fn hub_prompt_checks_clean_and_runs_with_its_prompt() {
    const SRC: &str = "../lute-compile/tests/fixtures/scene_hub_prompt.lute";
    let check = Command::new(BIN).args(["check", SRC]).output().unwrap();
    assert_eq!(
        check.status.code(),
        Some(0),
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );

    let dir = lute_scratch::ScratchDir::named("hub-prompt");
    let art = dir.join("artifact.json");
    let mock = dir.join("mock.yaml");
    std::fs::write(&mock, "choose:\n  look: [shore, leave]\n").unwrap();
    let out = Command::new(BIN)
        .args(["compile", SRC, "-o", art.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = |json: bool| {
        let mut args = vec![
            "run",
            art.to_str().unwrap(),
            "--mock",
            mock.to_str().unwrap(),
        ];
        if json {
            args.push("--json");
        }
        let out = Command::new(BIN).args(&args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };

    let v = support::data(&run(true));
    let hubs: Vec<(&str, &str)> = v["commands"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "hub")
        .map(|c| (c["prompt"].as_str().unwrap(), c["chose"].as_str().unwrap()))
        .collect();
    assert_eq!(
        hubs,
        [
            ("Where do you look?", "shore"),
            ("Where do you look?", "leave")
        ],
        "{v}"
    );

    let human = String::from_utf8(run(false).stdout).unwrap();
    assert!(
        human.contains("hub    [look] \"Where do you look?\" -> shore"),
        "{human}"
    );
    assert!(
        human.contains("hub    [look] \"Where do you look?\" -> leave"),
        "{human}"
    );
}

// --- 0.1.0 golden coverage: the NON-HUB companion `when-is-demo.lute` exercises
// `<when is="…">` literal-pattern arms (dsl §7.3.1) — including an `is="a|b"`
// alternation — over a PLAIN scene-local finite enum (`scene.mood`), not a hub's
// implicit recording enums. A default-valued enum is definitely assigned, so full
// `is` coverage is exhaustive with NO `<otherwise>` (§11.2). This pins a clean,
// feature-bearing check for that path.

#[test]
fn when_is_demo_example_checks_clean() {
    let out = Command::new(BIN)
        .args([
            "check",
            "../../docs/examples/showcase/when-is-demo.lute",
            "--project",
            "../../docs/examples/showcase",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "when-is-demo must check clean; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    assert_eq!(
        v["files"][0]["diagnostics"].as_array().map(Vec::len),
        Some(0),
        "when-is-demo must be diagnostic-free (0 errors, 0 warnings); got {v}"
    );
    // Prove the `<when is>` feature is actually present in the resolved view — the
    // `<match>` over the plain scene enum — not a trivially clean doc.
    let preview = v["files"][0]["resolved"]["commands_preview"].to_string();
    assert!(
        preview.contains("<match"),
        "resolved view must contain the match; got {preview}"
    );
    assert!(
        preview.contains("scene.mood"),
        "resolved view must contain the `<when is>` match over the plain scene enum; got {preview}"
    );
}

// --- `lute context`: the project-resolved AUTHORING SURFACE an AI needs to
// write valid Lute against THIS file's project (Task D4). Reuses the SAME
// build_input/fold_env resolution check/compile use (no divergence); it is a
// capability query, NOT validation, so it emits the surface regardless of
// document diagnostics. exit 0 on success / 2 on an I/O failure.

#[test]
fn context_surface_has_plugin_and_core_directives() {
    // With `--project`, the resolved snapshot activates the showcase plugin, so
    // the surface carries the plugin `serve` directive (with its attrs +
    // semantics) alongside the core directives, a non-empty enum map, folded
    // `scene.*` state paths, and the resolved capabilitySnapshot.
    let out = Command::new(BIN)
        .args([
            "context",
            "../../docs/examples/showcase/episode01.lute",
            "--project",
            "../../docs/examples/showcase",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);

    let ver = v["capabilitySnapshot"]
        .as_str()
        .expect("capabilitySnapshot is a string");
    assert!(
        !ver.is_empty(),
        "resolved capabilitySnapshot is non-empty: {v}"
    );

    let dirs = v["directives"].as_array().expect("directives array");
    let names: Vec<&str> = dirs.iter().filter_map(|d| d["name"].as_str()).collect();
    assert!(
        names.contains(&"serve"),
        "plugin `serve` directive is present: {names:?}"
    );
    for core in ["bg", "music", "camera"] {
        assert!(
            names.contains(&core),
            "core directive `{core}` is present: {names:?}"
        );
    }

    let serve = dirs
        .iter()
        .find(|d| d["name"] == "serve")
        .expect("the serve directive view");
    let serve_attrs: Vec<&str> = serve["attrs"]
        .as_array()
        .expect("serve attrs array")
        .iter()
        .filter_map(|a| a["name"].as_str())
        .collect();
    assert!(
        serve_attrs.contains(&"resultKey"),
        "serve carries its resultKey attr: {serve_attrs:?}"
    );
    let serve_semantics: Vec<&str> = serve["semantics"]
        .as_array()
        .expect("serve semantics array")
        .iter()
        .filter_map(|s| s.as_str())
        .collect();
    assert!(
        serve_semantics.contains(&"bridgeCall"),
        "serve semantics carry `bridgeCall`: {serve_semantics:?}"
    );

    assert!(
        v["enums"].as_object().is_some_and(|o| !o.is_empty()),
        "enum map is non-empty: {v}"
    );

    let paths: Vec<&str> = v["stateSchema"]
        .as_array()
        .expect("stateSchema array")
        .iter()
        .filter_map(|s| s["path"].as_str())
        .collect();
    assert!(
        paths.iter().any(|p| p.starts_with("scene.")),
        "a folded `scene.*` state path is present: {paths:?}"
    );
}

#[test]
fn context_core_only_has_eight_core_directives() {
    // No `--project` → the core-only `lute.core` snapshot: exactly the 8 baseline
    // directives, no plugin `serve`, and the core capabilitySnapshot.
    let out = Command::new(BIN)
        .args([
            "context",
            "../../docs/examples/marina-s01ep02.lute",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    let names: Vec<&str> = v["directives"]
        .as_array()
        .expect("directives array")
        .iter()
        .filter_map(|d| d["name"].as_str())
        .collect();
    for core in [
        "bg", "music", "sfx", "actor", "vfx", "cg", "video", "camera",
    ] {
        assert!(
            names.contains(&core),
            "core directive `{core}` is present: {names:?}"
        );
    }
    assert!(
        !names.contains(&"serve"),
        "core-only surface excludes the plugin `serve` directive: {names:?}"
    );
    assert!(
        !v["capabilitySnapshot"]
            .as_str()
            .expect("capabilitySnapshot string")
            .is_empty(),
        "core capabilitySnapshot is non-empty: {v}"
    );
}

#[test]
fn context_missing_file_exits_two() {
    let out = Command::new(BIN)
        .args(["context", "/no/such/file.lute", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "an unreadable file exits 2 (I/O), matching run_check"
    );
}

#[test]
fn context_choice_slot_domain_includes_unset() {
    // A REAL implicit `scene.choices.<hubId|branchId>` slot's authorable domain is
    // choice ids ∪ `unset` — the author must write `<when is="unset">` for the
    // pre-choice state — so `lute context` MUST carry `unset` LAST (members then
    // unset), byte-identical to compile's/check's implicit-slot domain (no
    // divergence). An author-declared enum at any OTHER path keeps its declared
    // members (no spurious `unset`). `hub-demo` folds the hub `chatWithMarina` into
    // one implicit choice slot AND declares plain enums (`run.sofaOutcome`, …).
    let out = Command::new(BIN)
        .args([
            "context",
            "../../docs/examples/showcase/hub-demo.lute",
            "--project",
            "../../docs/examples/showcase",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    let schema = v["stateSchema"].as_array().expect("stateSchema array");
    let domain_of = |path: &str| -> Vec<String> {
        let entry = schema
            .iter()
            .find(|e| e["path"] == path)
            .unwrap_or_else(|| panic!("stateSchema entry for {path}; got {v}"));
        entry["domain"]
            .as_array()
            .unwrap_or_else(|| panic!("domain array for {path}; got {entry}"))
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect()
    };

    // The implicit hub choice slot: choice ids ∪ `unset`, `unset` LAST — matching
    // the compiled artifact's `state` table domain for the same path.
    assert_eq!(
        domain_of("scene.choices.chatWithMarina"),
        vec!["askCoffee", "compliment", "leave", "unset"],
        "implicit choice-slot domain is choice ids ∪ unset (matching compile): {v}"
    );

    // A plain author enum (NOT a branch/hub slot) keeps ONLY its declared members.
    let author = domain_of("run.sofaOutcome");
    assert_eq!(
        author,
        vec!["warm", "cold"],
        "author enum keeps its declared members, no spurious unset: {v}"
    );
    assert!(
        !domain_of("app.lang").contains(&"unset".to_string())
            && !domain_of("app.rating").contains(&"unset".to_string()),
        "author enums must never gain an implicit-slot unset: {v}"
    );
}

#[test]
fn context_json_surfaces_relational_vocabulary() {
    // spec §5: `lute context --json` MUST surface the relational vocabulary
    // `fold_env` already merges (`RelVocab`) — entity kinds, relations (name +
    // arity + argument domains + `derive`), seed facts, rules, and the
    // project-level `enums:` (kept under its OWN `projectEnums` key so it
    // never clobbers the plugin/core `enums` map).
    let dir = lute_scratch::ScratchDir::named("context-rel-vocab");
    let f = dir.join("scene.lute");
    std::fs::write(
        &f,
        "---\n\
         character: x\n\
         season: 1\n\
         episode: 1\n\
         enums:\n\
         \x20 emotion: [neutral, surprised, delighted, worried]\n\
         entities:\n\
         \x20 npc: { members: [ana, bo] }\n\
         relations:\n\
         \x20 friend: { args: [npc, npc], tier: run }\n\
         \x20 allied: { args: [npc, npc], derive: true }\n\
         facts:\n\
         \x20 - \"friend(ana, bo)\"\n\
         rules:\n\
         \x20 - \"allied(A, B) :- friend(A, B)\"\n\
         ---\n\
         ## Shot 1.\n\
         Hello there.\n",
    )
    .unwrap();

    let out = Command::new(BIN)
        .args(["context", f.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);

    // Entities: the declared `npc` kind, closed with its two members.
    let entities = v["entities"].as_array().expect("entities array");
    assert!(!entities.is_empty(), "entities is non-empty: {v}");
    let npc = entities
        .iter()
        .find(|e| e["name"] == "npc")
        .unwrap_or_else(|| panic!("npc entity kind present: {v}"));
    assert_eq!(npc["shape"], "members");
    let npc_members: Vec<&str> = npc["members"]
        .as_array()
        .expect("npc members array")
        .iter()
        .filter_map(|x| x.as_str())
        .collect();
    assert_eq!(npc_members, vec!["ana", "bo"], "npc member set: {v}");

    // Relations: `friend` (base) + `allied` (derive: true), both arity 2 over
    // the `npc` domain twice.
    let relations = v["relations"].as_array().expect("relations array");
    assert!(!relations.is_empty(), "relations is non-empty: {v}");
    let friend = relations
        .iter()
        .find(|r| r["name"] == "friend")
        .unwrap_or_else(|| panic!("friend relation present: {v}"));
    assert_eq!(friend["arity"], 2, "friend arity: {v}");
    assert_eq!(
        friend["args"],
        serde_json::json!(["npc", "npc"]),
        "friend argument domains: {v}"
    );
    assert_eq!(friend["derive"], false, "friend is not derive: {v}");
    let allied = relations
        .iter()
        .find(|r| r["name"] == "allied")
        .unwrap_or_else(|| panic!("allied relation present: {v}"));
    assert_eq!(allied["arity"], 2, "allied arity: {v}");
    assert_eq!(allied["derive"], true, "allied IS derive: {v}");

    // Seed facts + rules: raw source text, non-empty.
    let facts: Vec<&str> = v["facts"]
        .as_array()
        .expect("facts array")
        .iter()
        .filter_map(|x| x.as_str())
        .collect();
    assert!(
        facts.contains(&"friend(ana, bo)"),
        "seed fact is surfaced verbatim: {v}"
    );
    let rules: Vec<&str> = v["rules"]
        .as_array()
        .expect("rules array")
        .iter()
        .filter_map(|x| x.as_str())
        .collect();
    assert!(
        rules.contains(&"allied(A, B) :- friend(A, B)"),
        "rule is surfaced verbatim: {v}"
    );

    // Project-level `enums:` land under `projectEnums`, distinct from the
    // plugin/core `enums` key (which still exists and is untouched).
    assert!(
        v["enums"].is_object(),
        "capability enums key still present: {v}"
    );
    let project_emotion = v["projectEnums"]["emotion"]
        .as_array()
        .unwrap_or_else(|| panic!("projectEnums.emotion array: {v}"))
        .iter()
        .filter_map(|x| x.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        project_emotion,
        vec!["neutral", "surprised", "delighted", "worried"],
        "project enum members: {v}"
    );
}

#[test]
fn context_human_output_shows_enum_members_and_relational_vocabulary() {
    // spec §5: the HUMAN (non-`--json`) output MUST list enum MEMBERS (not
    // just names) and the relational vocabulary (entity kinds, relations with
    // arity, seed facts, rules) — an author should not need `--json` for
    // either.
    let dir = lute_scratch::ScratchDir::named("context-rel-vocab-human");
    let f = dir.join("scene.lute");
    std::fs::write(
        &f,
        "---\n\
         character: x\n\
         season: 1\n\
         episode: 1\n\
         enums:\n\
         \x20 emotion: [neutral, surprised, delighted, worried]\n\
         entities:\n\
         \x20 npc: { members: [ana, bo] }\n\
         relations:\n\
         \x20 friend: { args: [npc, npc], tier: run }\n\
         \x20 allied: { args: [npc, npc], derive: true }\n\
         facts:\n\
         \x20 - \"friend(ana, bo)\"\n\
         rules:\n\
         \x20 - \"allied(A, B) :- friend(A, B)\"\n\
         ---\n\
         ## Shot 1.\n\
         Hello there.\n",
    )
    .unwrap();

    let out = Command::new(BIN)
        .args(["context", f.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);

    // Enum MEMBERS, not just the enum name, appear in the human output.
    assert!(
        text.contains("neutral") && text.contains("surprised") && text.contains("delighted"),
        "enum members appear in human output: {text}"
    );

    // Relational vocabulary sections: entity kinds, relations w/ arity, seed
    // facts, rules.
    assert!(
        text.contains("npc") && text.contains("ana") && text.contains("bo"),
        "entity kind + members appear: {text}"
    );
    assert!(
        text.contains("friend/2") || text.contains("friend("),
        "relation with arity appears: {text}"
    );
    assert!(
        text.contains("allied") && text.contains("derive"),
        "derive:true relation is flagged: {text}"
    );
    assert!(
        text.contains("friend(ana, bo)"),
        "seed fact appears verbatim: {text}"
    );
    assert!(
        text.contains("allied(A, B) :- friend(A, B)"),
        "rule appears verbatim: {text}"
    );
}

#[test]
fn context_json_lists_referenced_reserved_quest_paths() {
    // dsl 0.5.1 §2: `lute context --json` MUST list the reserved
    // `quest.<id>.state` / `quest.<id>.objectives.<oid>.done` paths the
    // document actually REFERENCES (via a CEL slot), alongside the ordinary
    // `stateSchema`, with their domain — like other stateSchema entries.
    let dir = lute_scratch::ScratchDir::named("context-reserved-quest-refs");
    let f = dir.join("scene.lute");
    std::fs::write(
        &f,
        "---\n\
         character: x\n\
         season: 1\n\
         episode: 1\n\
         ---\n\
         ## Shot 1.\n\
         <match subject=\"quest.foo.state\">\n\
         <when is=\"active\" test=\"quest.foo.objectives.bar.done\">\n\
         @x: a\n\
         </when>\n\
         <otherwise>\n\
         @x: b\n\
         </otherwise>\n\
         </match>\n",
    )
    .unwrap();

    let out = Command::new(BIN)
        .args(["context", f.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    let reserved = v["reservedQuestPaths"]
        .as_array()
        .expect("reservedQuestPaths array");
    assert_eq!(reserved.len(), 2, "{v}");

    let state = reserved
        .iter()
        .find(|p| p["path"] == "quest.foo.state")
        .unwrap_or_else(|| panic!("quest.foo.state entry present: {v}"));
    assert_eq!(state["type"], "enum", "{state}");
    let state_domain: Vec<&str> = state["domain"]
        .as_array()
        .expect("state domain array")
        .iter()
        .filter_map(|x| x.as_str())
        .collect();
    assert_eq!(
        state_domain,
        vec!["active", "complete", "failed", "unset"],
        "quest.<id>.state domain: {v}"
    );

    let done = reserved
        .iter()
        .find(|p| p["path"] == "quest.foo.objectives.bar.done")
        .unwrap_or_else(|| panic!("quest.foo.objectives.bar.done entry present: {v}"));
    assert_eq!(done["type"], "bool", "{done}");
}

#[test]
fn context_json_lists_reserved_paths_of_declared_quests_only() {
    // A document that reads no reserved quest path still lists the reserved
    // paths of every quest its project declares — and of no other quest.
    let out = Command::new(BIN)
        .args([
            "context",
            "../../docs/examples/marina-s01ep02.lute",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    let reserved: Vec<&str> = v["reservedQuestPaths"]
        .as_array()
        .expect("reservedQuestPaths array")
        .iter()
        .filter_map(|p| p["path"].as_str())
        .collect();
    let quests: Vec<&str> = v["ids"]["quests"]
        .as_array()
        .expect("ids.quests")
        .iter()
        .filter_map(|q| q.as_str())
        .collect();
    assert!(!quests.is_empty(), "{v}");
    for q in &quests {
        let state = format!("quest.{q}.state");
        assert!(reserved.contains(&state.as_str()), "{state}: {reserved:?}");
    }
    for p in &reserved {
        let id = p.split('.').nth(1).unwrap();
        assert!(quests.contains(&id), "{p} names no declared quest");
    }
}

#[test]
fn context_human_shows_referenced_reserved_quest_paths() {
    let dir = lute_scratch::ScratchDir::named("context-reserved-quest-refs-human");
    let f = dir.join("scene.lute");
    std::fs::write(
        &f,
        "---\n\
         character: x\n\
         season: 1\n\
         episode: 1\n\
         ---\n\
         ## Shot 1.\n\
         <match subject=\"quest.foo.state\">\n\
         <when is=\"active\" test=\"quest.foo.objectives.bar.done\">\n\
         @x: a\n\
         </when>\n\
         <otherwise>\n\
         @x: b\n\
         </otherwise>\n\
         </match>\n",
    )
    .unwrap();

    let out = Command::new(BIN)
        .args(["context", f.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("quest.foo.state") && text.contains("quest.foo.objectives.bar.done"),
        "human output shows the referenced reserved quest paths: {text}"
    );
}

#[test]
fn context_json_lists_delivery_flags() {
    // dsl 0.5.1 §3: the fixed `{mono}`/`{os}`/`{vo}` delivery flags are
    // surfaced in the authoring surface, human + `--json`.
    let out = Command::new(BIN)
        .args([
            "context",
            "../../docs/examples/marina-s01ep02.lute",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    let flags = v["deliveryFlags"].as_array().expect("deliveryFlags array");
    let names: Vec<&str> = flags.iter().filter_map(|f| f["flag"].as_str()).collect();
    assert_eq!(names, vec!["mono", "os", "vo"], "{v}");
    for f in flags {
        assert!(
            f["meaning"].as_str().is_some_and(|m| !m.is_empty()),
            "delivery flag carries a non-empty meaning: {f}"
        );
    }
}

#[test]
fn context_human_lists_delivery_flags() {
    let out = Command::new(BIN)
        .args(["context", "../../docs/examples/marina-s01ep02.lute"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("{mono}") && text.contains("{os}") && text.contains("{vo}"),
        "human output lists all three delivery flags: {text}"
    );
}

// --- `lute fix`: the pre-0.2.2 migration codemod (Task C3/D5). Rewrites the
// file in place — `:line[speaker]{…}: text` → `@speaker{…}: text`, any other
// content line's leading `:` sigil → `@` (phase 1, parser migrate fix-its),
// AND `<choice>`/`<hub>` choice `as="…"` → `into="…"` (phase 2, AST walk).
// Exit 0; re-running is an idempotent no-op.

#[test]
fn fix_migrates_line_and_choice_as_in_place_idempotent() {
    let dir = lute_scratch::ScratchDir::named("fix");
    let f = dir.join("scene.lute");
    let before = "---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n:line[marina]{emotion=\"x\"}: hi\n<branch id=\"b\">\n<choice id=\"c\" text=\"L\" as=\"run.flag\">\n:fixer: yo\n</choice>\n</branch>\n";
    std::fs::write(&f, before).unwrap();

    let out = Command::new(BIN)
        .args(["fix", f.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let after = std::fs::read_to_string(&f).unwrap();
    let expected = "---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@marina{emotion=\"x\"}: hi\n<branch id=\"b\">\n<choice id=\"c\" text=\"L\" into=\"run.flag\">\n@fixer: yo\n</choice>\n</branch>\n";
    assert_eq!(after, expected, "both phases must migrate in place");

    // Idempotent: a second run rewrites nothing (file byte-identical).
    let out2 = Command::new(BIN)
        .args(["fix", f.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out2.status.success());
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        expected,
        "second fix run must be a no-op"
    );
}

// --- dsl 0.9.0 D-F: vocabulary OWNERSHIP. The compiler declares the seven
// slots and ships no members, so the opinionated starter set lives in the
// TEMPLATE (`lute init`) — a file the author owns and edits — and `lute
// doctor` reports which slots a project actually resolves, so a missing one
// surfaces before an author hits `E-DOMAIN-UNKNOWN`.

/// `lute init` must produce a project that checks clean out of the box, which
/// is only possible if it declares a vocabulary AND the scaffolded scene can
/// REACH it: the starter scene uses an `emotion=` attr, so an unreachable
/// (un-`uses:`-ed) declaration fails this with `E-DOMAIN-UNKNOWN`.
#[test]
fn init_scaffolds_a_checkable_vocabulary() {
    let dir = lute_scratch::ScratchDir::named("init-vocab");
    let proj = dir.join("proj");
    let out = Command::new(BIN)
        .args(["init", proj.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "init failed: {out:?}");
    assert!(
        proj.join("vocabulary.schema.yaml").is_file(),
        "init must scaffold a vocabulary declaration"
    );
    let scene = std::fs::read_to_string(proj.join("scenes/opening.lute")).unwrap();
    assert!(
        scene.contains("emotion="),
        "the starter scene must USE a vocabulary slot, or whole-project `check` below \
         would pass without ever resolving the declaration:\n{scene}"
    );
    let check = Command::new(BIN)
        .args(["check", "--project", proj.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "scaffolded project must check clean:\n{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}

/// T10.4 / #31 / D-E: the generated README's "Next steps" hard-coded
/// `scenes/opening.lute` into `lute check` and `lute trace`, the one file the
/// scaffold exists to have you replace. Replace it and the README's own
/// instructions answer `cannot read scenes/opening.lute` at exit 2 — scaffold
/// rot re-shipped by every `lute init`. §8's mock pass cannot reach a README,
/// so the README must be unable to rot.
///
/// Both halves are asserted, and neither is sufficient alone: a README that
/// simply lost its command block would satisfy the second, and a README that
/// kept the hard-coded paths would satisfy the first.
#[test]
fn init_readme_names_no_document_that_can_rot() {
    for template in ["minimal", "investigation", "beats"] {
        let dir = lute_scratch::ScratchDir::named(&format!("init-readme-{template}"));
        let proj = dir.join("proj");
        let out = Command::new(BIN)
            .args(["init", proj.to_str().unwrap(), "--template", template])
            .output()
            .unwrap();
        assert!(out.status.success(), "init failed: {out:?}");
        let readme = std::fs::read_to_string(proj.join("README.md")).unwrap();

        // Every `lute …` line inside the fenced block.
        let cmds: Vec<&str> = readme
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("lute "))
            .collect();
        assert!(
            cmds.len() >= 4,
            "{template}: the command block is still there:\n{readme}"
        );

        // 1. No command names a real document. `.lute`/`.yaml` may only ever
        //    appear behind a `<placeholder>`.
        for c in &cmds {
            let names_a_file = c.contains(".lute") || c.contains(".yaml");
            assert!(
                !names_a_file || c.contains('<'),
                "{template}: `{c}` hard-codes a document the author is invited to \
                 replace — that is exactly T10.4:\n{readme}"
            );
        }

        // 2. Every command that is runnable AS WRITTEN (no placeholder) must
        //    actually run green in the project just scaffolded. Otherwise
        //    rule 1 could be satisfied by writing nonsense.
        let runnable: Vec<&&str> = cmds.iter().filter(|c| !c.contains('<')).collect();
        assert!(
            runnable.len() >= 2,
            "{template}: templating must not have swallowed every runnable line:\n{readme}"
        );
        for c in runnable {
            let args: Vec<&str> = c.split_whitespace().skip(1).collect();
            let out = Command::new(BIN)
                .args(&args)
                .current_dir(&proj)
                .output()
                .unwrap();
            assert_eq!(
                out.status.code(),
                Some(0),
                "{template}: the README tells the author to run `{c}` and it fails:\n{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

/// `lute doctor` reports the seven vocabulary slots against what the project
/// actually resolves: every slot declared for a fresh scaffold, and every slot
/// missing once the declaration is deleted.
#[test]
fn doctor_reports_which_vocabulary_slots_resolve() {
    const SLOTS: &[&str] = &[
        "emotion",
        "action",
        "anchor",
        "mood",
        "volume",
        "musicPlayback",
        "vfxType",
    ];
    let dir = lute_scratch::ScratchDir::named("doctor-vocab");
    let proj = dir.join("proj");
    assert!(
        Command::new(BIN)
            .args(["init", proj.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success()
    );

    let out = Command::new(BIN)
        .args(["doctor", "--project", proj.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let declared = text
        .lines()
        .find(|l| l.contains("vocabulary slots declared"))
        .unwrap_or_else(|| panic!("doctor must report declared slots:\n{text}"))
        .to_string();
    for slot in SLOTS {
        assert!(
            declared.contains(slot),
            "the scaffolded vocabulary declares `{slot}`:\n{declared}"
        );
    }
    assert!(
        !text.contains("not declared"),
        "a fresh scaffold leaves no slot undeclared:\n{text}"
    );

    // Delete the declaration: the SAME report must now name every slot as
    // undeclared, so it tracks the project rather than printing a constant.
    std::fs::remove_file(proj.join("vocabulary.schema.yaml")).unwrap();
    let out = Command::new(BIN)
        .args(["doctor", "--project", proj.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let missing = text
        .lines()
        .find(|l| l.contains("not declared"))
        .unwrap_or_else(|| panic!("doctor must report undeclared slots:\n{text}"))
        .to_string();
    for slot in SLOTS {
        assert!(
            missing.contains(slot),
            "`{slot}` is undeclared once the vocabulary is gone:\n{missing}"
        );
    }
    assert!(
        text.contains("vocabulary slots declared: none"),
        "no slot resolves without the declaration:\n{text}"
    );
}

/// Write `rel` under `dir`, creating parents. The vocabulary/doctor fixtures
/// below are nested plugin trees, so every one of them needs this.
fn write_at(dir: &std::path::Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// `doctor --project <dir>` and `check --project <dir>` MUST resolve the same project root
/// for the same target, or `doctor` reports a vocabulary the checker rejects.
///
/// The fixture is the asymmetry itself: `proj/lute.project.yaml` activates a
/// plugin whose `enums` export declares `musicPlayback`, `proj/scenes/` carries NO
/// manifest, and `proj/scenes/a.lute` writes `::music{playback="start"}`.
/// `whole-project check proj/scenes` cannot ascend above the requested dir, loads no
/// project, and reports `E-DOMAIN-UNKNOWN`. A `doctor` that walks up to `proj`
/// would call the same slot declared.
///
/// A plugin `enums` export is the ONLY root-dependent domain source: a project
/// schema's `enums:` reaches a scene through its own `uses:`, resolved relative
/// to the scene's directory and so independent of the project root. Only plugin
/// activation flows through `lute.project.yaml`.
#[test]
fn doctor_and_check_project_agree_on_the_project_root_boundary() {
    let dir = lute_scratch::ScratchDir::named("doctor-root-boundary");
    let proj = dir.join("proj");
    write_at(
        &proj,
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: demo\nprofiles:\n  demo:\n    plugins: { demo.vocab: true }\n",
    );
    write_at(
        &proj,
        "plugins/demo.vocab/plugin.yaml",
        "id: demo.vocab\nversion: 0.1.0\nkind: capability\ndepends: [ { id: lute.core, range: \"^0.0.1\" } ]\nexports:\n  enums: enums/\n",
    );
    write_at(
        &proj,
        "plugins/demo.vocab/enums/vocab.yaml",
        "enums:\n  musicPlayback: [start, stop]\n",
    );
    write_at(
        &proj,
        "scenes/a.lute",
        "---\nkind: scene\ncharacter: narrator\nseason: 1\nepisode: 1\n---\n\n## Shot 1.\n\n::music{playback=\"start\"}\n@narrator: hello\n",
    );
    let scenes = proj.join("scenes");

    let check = Command::new(BIN)
        .args(["check", "--project", scenes.to_str().unwrap()])
        .output()
        .unwrap();
    let check_text = format!(
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    assert!(
        check_text.contains("E-DOMAIN-UNKNOWN") && check_text.contains("musicPlayback"),
        "fixture premise: the checker cannot ascend above the requested dir, so \
         `musicPlayback` is undeclared for it:\n{check_text}"
    );

    let out = Command::new(BIN)
        .args(["doctor", "--project", scenes.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let declared = text
        .lines()
        .find(|l| l.contains("vocabulary slots declared"))
        .unwrap_or_else(|| panic!("doctor must report declared slots:\n{text}"))
        .to_string();
    assert!(
        !declared.contains("musicPlayback"),
        "doctor called `musicPlayback` declared while whole-project `check` on the SAME \
         dir reports E-DOMAIN-UNKNOWN — doctor ascended above the requested \
         directory:\n{declared}"
    );
    let missing = text
        .lines()
        .find(|l| l.contains("not declared"))
        .unwrap_or_else(|| panic!("doctor must report undeclared slots:\n{text}"))
        .to_string();
    assert!(
        missing.contains("musicPlayback"),
        "doctor must agree with the checker's verdict for this dir:\n{missing}"
    );
}

/// A project-resolution failure is doctor's REASON TO EXIST, so it must ride the
/// `Check` model: once (not once per document), in the human checklist AND under
/// a stable `--json` key, with NOTHING on stderr — stderr plus exit `2` stays
/// reserved for an unreadable target.
#[test]
fn doctor_reports_a_broken_project_manifest_once_as_a_check() {
    let dir = lute_scratch::ScratchDir::named("doctor-broken-project");
    let proj = dir.join("proj");
    write_at(
        &proj,
        "lute.project.yaml",
        "defaultProfile: [not, a, string]\n",
    );
    write_at(
        &proj,
        "scenes/a.lute",
        "---\nkind: scene\ncharacter: narrator\nseason: 1\nepisode: 1\n---\n\n## Shot 1.\n\n@narrator: a\n",
    );
    write_at(
        &proj,
        "scenes/b.lute",
        "---\nkind: scene\ncharacter: narrator\nseason: 1\nepisode: 2\n---\n\n## Shot 1.\n\n@narrator: b\n",
    );

    // Two documents resolve the same broken project: the per-file loop used to
    // print the identical message twice, straight to stderr.
    let out = Command::new(BIN)
        .args(["doctor", "--project", proj.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "doctor reports, never gates: {out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        stderr.is_empty(),
        "a reportable project problem belongs in the checklist, not on stderr:\n{stderr}"
    );
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let hits = text
        .matches("[E-MANIFEST] a value has the wrong shape: defaultProfile")
        .count();
    assert_eq!(
        hits, 1,
        "the project problem must appear ONCE regardless of document count:\n{text}"
    );

    let out = Command::new(BIN)
        .args(["doctor", "--project", proj.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).is_empty(),
        "`--json` must be self-contained too: {out:?}"
    );
    let v = support::data(&out);
    let entry = &v["checks"]["projectResolution"];
    assert_eq!(entry["ok"], false, "a broken project is a ✗: {v}");
    let detail = entry["detail"].as_str().unwrap_or_default();
    assert_eq!(
        detail
            .matches("[E-MANIFEST] a value has the wrong shape: defaultProfile")
            .count(),
        1,
        "deduplicated in `--json` as well: {v}"
    );
    assert!(entry["hint"].is_string(), "a ✗ carries a remedy hint: {v}");
}

/// #25 / T9.11: a refused test held a diagnostic vector and printed four
/// words over it. Three different mock faults produced the identical line;
/// the harness even INSPECTED the codes to choose between two canned
/// strings, then discarded them.
#[test]
fn refused_test_prints_the_held_diagnostics_not_a_canned_string() {
    let dir = lute_scratch::ScratchDir::named("test-refusal-vector");
    write_at(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\
         \n## One\n\n<branch id=\"pick\">\n<choice id=\"a\" text=\"A\">\n@narrator: a.\n\
         </choice>\n<choice id=\"b\" text=\"B\">\n@narrator: b.\n</choice>\n</branch>\n",
    );
    write_at(
        &dir,
        "stale.test.yaml",
        "file: s.lute\nchoose:\n  pick: noSuchArm\nexpect:\n  end: complete\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();

    assert!(
        text.contains("E-TRACE-CHOICE"),
        "the held code must print: {text}"
    );
    assert!(
        text.contains("noSuchArm"),
        "the offending value must print: {text}"
    );
    assert!(
        !text.contains("invalid mock input"),
        "the canned string is what this issue deletes: {text}"
    );
    // T9.11's second half: the diagnostic renders a CLI flag spelling for
    // input that came from a YAML key, so even printed it points at the
    // wrong syntax.
    assert!(
        !text.contains("--choice") && !text.contains("--choose"),
        "render the YAML key, not the flag: {text}"
    );
    assert!(text.contains("choose:"), "the YAML key must appear: {text}");
}

/// #2(a) / T9.8, T3.10: `expect:` knew three keys and silently discarded
/// every other, at BOTH levels. Reproduced at HEAD: a file spelling
/// `chooses:` and asserting a bogus `transcriptContain:` returned
/// "1 passed, 0 failed" — the selection was dropped, trace auto-picked the
/// first eligible arm, and the assertions written for the arm the file names
/// were checked against the arm it excluded.
#[test]
fn test_file_with_a_typoed_top_level_key_fails_and_suggests_the_real_one() {
    let dir = lute_scratch::ScratchDir::named("test-closed-keys-top");
    write_at(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\
         \n## One\n\n<branch id=\"pick\">\n<choice id=\"a\" text=\"A\">\n@narrator: a.\n\
         </choice>\n<choice id=\"b\" text=\"B\">\n@narrator: b.\n</choice>\n</branch>\n",
    );
    write_at(
        &dir,
        "typo.test.yaml",
        "file: s.lute\nchooses:\n  pick: b\nexpect:\n  transcriptContains: [\"b.\"]\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(
        out.status.code(),
        Some(1),
        "a mis-keyed test must not pass: {text}"
    );
    assert!(text.contains("E-TEST-KEY"), "{text}");
    assert!(text.contains("`chooses`"), "{text}");
    assert!(text.contains("did you mean `choose`"), "{text}");
}

/// The same closure at the `expect:` level. T9.8's own control: the
/// one-letter-corrected twin must still FAIL on the assertion, which is what
/// proves the typo was the only reason it was green.
#[test]
fn test_file_with_a_typoed_expect_key_fails_and_its_corrected_twin_still_fails() {
    let dir = lute_scratch::ScratchDir::named("test-closed-keys-expect");
    write_at(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\n## One\n\n@narrator: a.\n",
    );
    write_at(
        &dir,
        "typo.test.yaml",
        "file: s.lute\nexpect:\n  transcriptContain: [\"nope\"]\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("E-TEST-KEY"), "{text}");
    assert!(text.contains("did you mean `transcriptContains`"), "{text}");

    let dir2 = lute_scratch::ScratchDir::named("test-closed-keys-expect-fixed");
    write_at(
        &dir2,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\n## One\n\n@narrator: a.\n",
    );
    write_at(
        &dir2,
        "fixed.test.yaml",
        "file: s.lute\nexpect:\n  transcriptContains: [\"nope\"]\n",
    );
    let out2 = Command::new(BIN)
        .args(["test", "--project", dir2.to_str().unwrap()])
        .output()
        .unwrap();
    let text2 = String::from_utf8_lossy(&out2.stdout).to_string();
    assert_eq!(
        out2.status.code(),
        Some(1),
        "the corrected twin must fail on the ASSERTION: {text2}"
    );
    assert!(!text2.contains("E-TEST-KEY"), "{text2}");
    assert!(text2.contains("transcriptContains"), "{text2}");
}

/// #2(d), first half: a test with zero RECOGNISED expectations reported PASS,
/// because the verdict is `all()` over an empty vector.
#[test]
fn test_with_zero_expectations_is_an_error_not_a_pass() {
    let dir = lute_scratch::ScratchDir::named("test-no-expect");
    write_at(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\n## One\n\n@narrator: a.\n",
    );
    write_at(&dir, "empty.test.yaml", "file: s.lute\nexpect: {}\n");
    write_at(&dir, "absent.test.yaml", "file: s.lute\n");
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert_eq!(
        text.matches("E-TEST-NO-EXPECT").count(),
        2,
        "both files, not just one: {text}"
    );
}

/// #2(d), second half: when no supplied selection survives, the walk
/// auto-picks the first eligible arm in document order. That is legal and
/// deliberate — but silent, and it is exactly what turned the `chooses:` typo
/// into a green run against the wrong arm. Report it.
#[test]
fn autopicked_branch_is_reported_not_silent() {
    let dir = lute_scratch::ScratchDir::named("test-autopick");
    write_at(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\
         \n## One\n\n<branch id=\"pick\">\n<choice id=\"a\" text=\"A\">\n@narrator: a.\n\
         </choice>\n<choice id=\"b\" text=\"B\">\n@narrator: b.\n</choice>\n</branch>\n",
    );
    write_at(
        &dir,
        "auto.test.yaml",
        "file: s.lute\nexpect:\n  end: complete\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(
        out.status.code(),
        Some(0),
        "auto-picking is legal, not a failure: {text}"
    );
    assert!(text.contains("auto-picked"), "{text}");
    assert!(text.contains("pick"), "the branch id must be named: {text}");
    assert!(
        text.contains("-> a"),
        "the arm actually taken must be named: {text}"
    );
}

/// T9.9 / #2: `<never written>` is how the report DISPLAYS an absent state
/// path. It was substituted for the absent value BEFORE the miss line was
/// built, so a test expecting that text produced
/// `state run.x: expected "<never written>", got "<never written>"` — a
/// difference whose two sides were byte-identical, at `0 passed, 1 failed`.
///
/// 0.21.1 (T2-5): `run.unwritten` used to carry `default: 0` here, and the
/// test pinned "never written" for it — but a declared default IS the path's
/// effective value, which `expect.state` now compares. A genuinely absent
/// value is a path with no write, no seed and no default.
#[test]
fn a_never_written_state_path_never_renders_as_its_own_expected_value() {
    let dir = lute_scratch::ScratchDir::named("test-never-written");
    write_at(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  \
         run.written: { type: int, default: 0 }\n  run.unwritten: { type: int }\n\
         ---\n\n## One\n\n::set{ run.written = 2 }\n@narrator: a.\n",
    );
    let run = |name: &str, body: &str| {
        let d = lute_scratch::ScratchDir::named(name);
        write_at(
            &d,
            "s.lute",
            &std::fs::read_to_string(dir.join("s.lute")).unwrap(),
        );
        write_at(&d, "t.test.yaml", body);
        let out = Command::new(BIN)
            .args(["test", "--project", d.to_str().unwrap()])
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).to_string(),
        )
    };

    // The reported case: the sentinel's own text, expected against a path the
    // walk never wrote.
    let (code, text) = run(
        "never-written-sentinel",
        "file: s.lute\nexpect:\n  state:\n    run.unwritten: \"<never written>\"\n",
    );
    assert_eq!(
        code,
        Some(1),
        "a sentinel is not a value and cannot match: {text}"
    );
    let miss = text
        .lines()
        .find(|l| l.contains("state run.unwritten:"))
        .unwrap_or_else(|| panic!("no miss line in:\n{text}"));
    assert!(
        miss.contains("never written"),
        "the absence must still be stated: {miss}"
    );
    assert!(
        !miss.contains("got"),
        "there is no observed value to report as `got`: {miss}"
    );
    // The defect in one assertion: the two sides of a declared difference
    // must never be the same text. This is what fails on the old renderer.
    let (before, after) = miss
        .split_once("expected ")
        .expect("miss line names the expectation");
    let _ = before;
    assert!(
        !after.contains("\"<never written>\", got \"<never written>\""),
        "a difference whose two sides are identical: {miss}"
    );
    // #19, named rather than invented: there is no `expect:` spelling for
    // "never written", and the note must say so instead of minting one.
    assert!(
        text.contains("#19"),
        "the deferred gap must be named: {text}"
    );

    // Control 1 — a WRITTEN path that genuinely differs still reports both
    // sides, so the fix did not blanket-suppress the `got` half.
    let (code, text) = run(
        "never-written-control-written",
        "file: s.lute\nexpect:\n  state:\n    run.written: 9\n",
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("expected 9, got 2"),
        "a real value miss still names both sides: {text}"
    );

    // Control 2 — a path written to the sentinel's literal TEXT matches an
    // expectation spelling that text. The sentinel is not equal to an absent
    // value, and it is not specially unequal to a written one either.
    let d = lute_scratch::ScratchDir::named("never-written-control-literal");
    write_at(
        &d,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  \
         run.label: { type: string, default: \"\" }\n---\n\n## One\n\n\
         ::set{ run.label = \"<never written>\" }\n@narrator: a.\n",
    );
    write_at(
        &d,
        "t.test.yaml",
        "file: s.lute\nexpect:\n  state:\n    run.label: \"<never written>\"\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", d.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(
        out.status.code(),
        Some(0),
        "a path actually written to that string matches it: {text}"
    );
}

/// A `*.test.yaml` and a `mocks/*.yaml` both key their subject on `file:`,
/// and both resolve it relative to THE FILE THAT CONTAINS IT (D-AC, D-Y).
/// One key, one meaning, one base rule — pinned here so the two cannot drift
/// into two once plan 02's mock work lands.
#[test]
fn test_file_key_resolves_relative_to_the_test_file_not_the_cwd() {
    let dir = lute_scratch::ScratchDir::named("test-file-base");
    write_at(
        &dir,
        "scenes/s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\n## One\n\n@narrator: a.\n",
    );
    write_at(
        &dir,
        "tests/t.test.yaml",
        "file: ../scenes/s.lute\nexpect:\n  end: complete\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(text.contains("1 passed, 0 failed"), "{text}");
}

/// #24 / T9.13: the coverage key was the guard's TEXT, not the construct's
/// identity, so two `<match subject="true">` blocks in one document collapsed into
/// one row reading `3/3` — the tool's only false statement, and its most
/// reassuring one.
#[test]
fn coverage_keys_on_the_construct_not_on_the_guard_text() {
    let dir = lute_scratch::ScratchDir::named("coverage-per-site");
    write_at(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\
         \n## One\n\n\
         <match subject=\"true\">\n<when is=\"true\">\n@narrator: first.\n</when>\n\
         <otherwise>\n@narrator: first-else.\n</otherwise>\n</match>\n\
         <match subject=\"true\">\n<when is=\"true\">\n@narrator: second.\n</when>\n\
         <otherwise>\n@narrator: second-else.\n</otherwise>\n</match>\n",
    );
    write_at(
        &dir,
        "t.test.yaml",
        "file: s.lute\nexpect:\n  end: complete\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap(), "--coverage"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{text}");

    let rows: Vec<&str> = text
        .lines()
        .filter(|l| l.trim_start().starts_with("match "))
        .collect();
    assert_eq!(
        rows.len(),
        2,
        "two blocks, two rows — not one collapsed row: {text}"
    );
    assert_ne!(
        rows[0], rows[1],
        "the two rows must be distinguishable: {text}"
    );
    assert!(
        rows.iter().all(|r| r.contains("`true`")),
        "the guard text survives as a LABEL: {text}"
    );
}

/// #24's second half, which T9.13 names as the real design hole: coverage
/// accumulated only from reports that RAN, so deleting a test made its scene
/// silently invisible rather than untested. `lute test` walks the project, so
/// the denominator was already in hand.
#[test]
fn coverage_reports_documents_with_no_test_at_all() {
    let dir = lute_scratch::ScratchDir::named("coverage-denominator");
    write_at(
        &dir,
        "tested.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n\n## One\n\n@narrator: a.\n",
    );
    write_at(
        &dir,
        "untested.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 2\n---\n\n## One\n\n@narrator: b.\n",
    );
    write_at(
        &dir,
        "t.test.yaml",
        "file: tested.lute\nexpect:\n  end: complete\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap(), "--coverage"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{text}");
    assert!(text.contains("untested unit(s)"), "{text}");
    assert!(text.contains("untested.lute"), "{text}");
}

/// T3-20 (round-5 OT-F11): the coverage unit is the beat, not the file. One
/// lore document holds two endings; a test presenting one of them left the
/// file "named", so deleting every proof of the other went unseen.
#[test]
fn coverage_names_each_bundle_beat_as_its_own_unit() {
    let dir = lute_scratch::ScratchDir::named("coverage-beat-units");
    write_at(
        &dir,
        "ren.lute",
        "---\nkind: lore\nid: end.ren\n---\n\n\
         <beat id=\"lantern\" on=\"termEnd\" priority=\"10\">\n  @narrator: lit.\n</beat>\n\n\
         <beat id=\"ember\" on=\"termEnd\">\n  @narrator: out.\n</beat>\n",
    );
    write_at(
        &dir,
        "t.test.yaml",
        "file: ren.lute\nbeat: lantern\nexpect:\n  end: complete\n",
    );
    let d = dir.to_str().unwrap();
    let out = Command::new(BIN)
        .args(["test", "--project", d, "--coverage"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{text}");
    assert!(text.contains("1 untested unit(s)"), "{text}");
    assert!(text.contains("ren.lute: ember\n"), "{text}");
    assert!(!text.contains("every testable document"), "{text}");

    let out = Command::new(BIN)
        .args(["test", "--project", d, "--coverage", "--json"])
        .output()
        .unwrap();
    let v = support::data(&out);
    let untested = v["coverage"]["untested"].as_array().unwrap();
    assert_eq!(untested.len(), 1, "{v:#}");
    assert_eq!(untested[0]["id"], "end.ren.ember", "{v:#}");
    assert_eq!(untested[0]["kind"], "beat", "{v:#}");
}

/// The denominator's other half, and the one that decides whether the list is
/// worth printing: a component document is **untestable**, not untested. It is
/// reached only by `::use`, it is never a `*.test.yaml`'s `file:`, and it
/// emits no artifact — `compile_all::is_component_file` already makes exactly
/// this call for `--all`. An entry no author can discharge is not a finding,
/// it is noise that trains the reader to ignore the list; and the component
/// case is already covered, honestly, by `W-COMPONENT-UNVERIFIED`.
#[test]
fn untested_denominator_excludes_component_documents() {
    let dir = lute_scratch::ScratchDir::named("coverage-denominator-components");
    write_at(
        &dir,
        "tested.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
         components: [greet.component.lute]\n---\n\n## One\n\n\
         ::use{component=\"greet\" who=\"x\"}\n",
    );
    write_at(
        &dir,
        "greet.component.lute",
        "---\ncomponent: greet\nparams:\n  who: string\n---\n\n## Body\n\n@narrator: hi.\n",
    );
    write_at(
        &dir,
        "untested.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 2\n---\n\n## One\n\n@narrator: b.\n",
    );
    write_at(
        &dir,
        "t.test.yaml",
        "file: tested.lute\nexpect:\n  end: complete\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap(), "--coverage"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{text}");
    // The scene no test names is listed — the filter must not swallow it.
    assert!(text.contains("untested.lute"), "{text}");
    // The component is NOT, although no test names it either. `::use`d, not
    // named: there is no `*.test.yaml` an author could write to discharge it.
    assert!(
        !text.contains("greet.component.lute"),
        "a component is untestABLE, not untested — listing it prints a line no \
         author can discharge; W-COMPONENT-UNVERIFIED is that document's \
         surface. Got:\n{text}"
    );
    assert!(
        text.contains("1 untested unit(s)"),
        "exactly one, not two: {text}"
    );
}

/// Ember N14: a `<match>` over a `@def` is listed by the author's spelling in
/// `--coverage` (as `lute trace` prints it), not by the def's expansion.
#[test]
fn coverage_names_a_def_match_as_authored() {
    let dir = lute_scratch::ScratchDir::named("coverage-def-match");
    write_at(
        &dir,
        "s.lute",
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
         state:\n  run.n: { type: int, default: 0 }\ndefs:\n  high: \"run.n >= 3\"\n---\n\n## One\n\n\
         <match subject=\"@high\">\n<when is=\"true\">\n@narrator: high\n</when>\n<otherwise>\n@narrator: low\n</otherwise>\n</match>\n",
    );
    write_at(
        &dir,
        "t.test.yaml",
        "file: s.lute\nexpect:\n  end: complete\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap(), "--coverage"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{text}");
    assert!(text.contains("match `@high`"), "{text}");
    assert!(!text.contains("run.n >= 3"), "{text}");
}

/// #32 / T2.5: `lute context`'s human mode dropped the `semantics` flags its
/// own --json already carries. `mayExitCharacter` is the machine-readable
/// statement that `::actor` is the construct that ends a presence, and it is
/// on no page of the shipped website.
#[test]
fn context_human_mode_keeps_the_semantics_flags_json_already_carries() {
    let out = Command::new(BIN)
        .args([
            "context",
            "../../docs/examples/haven/scenes/wake.lute",
            "--project",
            "../../docs/examples/haven",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let actor = text
        .lines()
        .find(|l| l.trim_start().starts_with("actor"))
        .expect("actor row");
    assert!(actor.contains("mayExitCharacter"), "{text}");
}

/// #21 / T3.9: `lute check world.schema.yaml` — the obvious next command —
/// parsed the YAML schema AS A SCENE and told the author to add `kind:
/// scene`, which destroys it. A VALID schema must check clean.
#[test]
fn check_on_a_yaml_schema_checks_it_as_a_schema_not_as_a_scene() {
    let dir = lute_scratch::ScratchDir::named("check-schema-kind");
    std::fs::write(
        dir.join("world.schema.yaml"),
        "state:\n  run.trust: { type: int, default: 0 }\n",
    )
    .unwrap();
    let out = Command::new(BIN)
        .args(["check", dir.join("world.schema.yaml").to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "a valid schema must check clean: {text}"
    );
    assert!(!text.contains("E-KIND-MISSING"), "{text}");
    assert!(!text.contains("E-META-MISSING"), "{text}");
    assert!(!text.contains("E-UNCLASSIFIED"), "{text}");

    std::fs::write(
        dir.join("bad.schema.yaml"),
        "state:\n  app.rating: { type: enum, values: [teen, adult], default: teen }\n",
    )
    .unwrap();
    let bad = Command::new(BIN)
        .args(["check", dir.join("bad.schema.yaml").to_str().unwrap()])
        .output()
        .unwrap();
    let btext = String::from_utf8_lossy(&bad.stdout).to_string();
    assert_eq!(bad.status.code(), Some(1), "{btext}");
    assert!(
        btext.contains("E-STATE-DECL"),
        "the REAL defect, named: {btext}"
    );
    assert!(!btext.contains("E-KIND-MISSING"), "{btext}");
    // The key's own line, not the whole file at 1:1.
    assert!(
        btext.contains("bad.schema.yaml:2:3:"),
        "anchored at `app.rating`'s own line and column: {btext}"
    );
}
#[test]
fn coverage_merges_match_arms_executed_only_by_a_play() {
    let dir = lute_scratch::ScratchDir::named("coverage-play-arms");
    write_at(
        &dir,
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n",
    );
    write_at(
        &dir,
        "scenes/s.lute",
        "---\nkind: scene\nid: s\non: visit\nonce: false\nstate:\n  run.flag: { type: bool, default: true }\n  run.guard: { type: int, default: 0 }\n---\n\n## S\n\
         ::set{run.guard = 1 when=\"run.flag\"}\n\
         <match subject=\"run.flag\">\n<when is=\"true\">\n@narrator: yes.\n</when>\n\
         <otherwise>\n@narrator: no.\n</otherwise>\n</match>\n",
    );
    write_at(
        &dir,
        "t.test.yaml",
        "file: scenes/s.lute\nexpect:\n  end: complete\n",
    );
    write_at(
        &dir,
        "p.play.yaml",
        "steps:\n  - engine: { state: { run.flag: false } }\n  - occasion: visit\n    expect: { winner: s }\nexpect:\n  end: complete\n",
    );
    let out = Command::new(BIN)
        .args(["test", "--project", dir.to_str().unwrap(), "--coverage"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains(
            "coverage over 1 traced path(s) and 1 play(s) (plays count toward what they presented, the choices they picked and the arms they executed):"
        ),
        "{text}"
    );
    assert!(text.contains("match `run.flag`"), "{text}");
    assert!(text.contains("2/2 arm(s) executed"), "{text}");
    let json_out = Command::new(BIN)
        .args([
            "test",
            "--project",
            dir.to_str().unwrap(),
            "--coverage",
            "--json",
        ])
        .output()
        .unwrap();
    let payload = support::data(&json_out);
    let arms = payload
        .pointer("/coverage/arms")
        .or_else(|| payload.pointer("/result/coverage/arms"))
        .expect("coverage arms in JSON");
    assert!(
        arms.as_object().unwrap().values().any(|row| {
            row["kind"] == "guard"
                && row["executed"]
                    .as_array()
                    .is_some_and(|values| values.len() == 2)
        }),
        "{payload}"
    );
}
