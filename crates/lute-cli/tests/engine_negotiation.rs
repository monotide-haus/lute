use crate::support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value as Json;

const BIN: &str = env!("CARGO_BIN_EXE_lute");
const ALL_IDS: &[&str] = &[
    "lute.core/1",
    "lute.core.boundedJump/1",
    "lute.core.hubLeave/1",
    "lute.staging/1",
    "lute.timeline/1",
    "lute.quest.lifecycle/1",
    "lute.quest.rewards/1",
    "lute.quest.rewardEffects/1",
    "lute.time.clock/1",
    "lute.time.cadence/1",
    "lute.time.seasons/1",
    "lute.occasions.selection/1",
    "lute.occasions.gates/1",
    "lute.knowledge.facts/1",
    "lute.knowledge.rules/1",
    "lute.knowledge.temporal/1",
    "lute.lore/1",
];

fn write(dir: &Path, rel: &str, text: &str) -> PathBuf {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, text).unwrap();
    path
}

fn run(args: &[String]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn run_str(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn scene_source() -> &'static str {
    "---\nkind: scene\nluteVersion: \"0.8.0\"\ncharacter: hero\nseason: 1\nepisode: 1\ntitle: T\n---\n\n## Shot 1.\n\n::bg{location=\"room\" time=\"day\"}\n@narrator{code=\"0010\"}: Presented.\n"
}

fn compile_scene(tag: &str) -> (lute_scratch::ScratchDir, PathBuf, Json) {
    let dir = lute_scratch::ScratchDir::named(tag);
    let source = write(&dir, "scene.lute", scene_source());
    let artifact = dir.join("scene.json");
    let out = run(&[
        "compile".into(),
        source.display().to_string(),
        "-o".into(),
        artifact.display().to_string(),
    ]);
    assert!(
        out.status.success(),
        "compile failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Json = serde_json::from_str(&std::fs::read_to_string(&artifact).unwrap()).unwrap();
    (dir, artifact, json)
}

fn ir_version(artifact: &Json) -> &str {
    artifact["irVersion"]
        .as_str()
        .expect("compiled artifact irVersion")
}

fn matrix_yaml(engine: &str, ir: &str, ids: &[&str], extra: &str) -> String {
    let mut out = format!("engine: {engine}\nirVersion: \"{ir}\"\nsupportedIds:\n");
    for id in ids {
        out.push_str(&format!("  - {id}\n"));
    }
    out.push_str(extra);
    out
}

fn matrix_file(
    dir: &Path,
    name: &str,
    engine: &str,
    ir: &str,
    ids: &[&str],
    extra: &str,
) -> PathBuf {
    write(dir, name, &matrix_yaml(engine, ir, ids, extra))
}

fn required_ids(artifact: &Json) -> Vec<&str> {
    artifact["requiredSemantics"]
        .as_array()
        .expect("requiredSemantics array")
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect()
}

#[test]
fn run_engine_refuses_before_playback_and_accepts_all_required_ids() {
    let (_dir, artifact, json) = compile_scene("run-semantics");
    let dir = artifact.parent().unwrap();
    let ir = ir_version(&json);
    let missing = matrix_file(dir, "missing.yaml", "text-engine", ir, &["lute.core/1"], "");
    let failed = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        missing.to_str().unwrap(),
    ]);
    assert_eq!(failed.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(stderr.contains("E-ENGINE-SEMANTICS"), "{stderr}");
    assert!(stderr.contains("lute.staging/1"), "{stderr}");
    assert!(stderr.contains("text-engine"), "{stderr}");
    assert!(
        failed.stdout.is_empty(),
        "refused playback must not emit commands"
    );

    let supported = required_ids(&json);
    let accepted = matrix_file(dir, "all.yaml", "text-engine", ir, &supported, "");
    let played = run(&[
        "run".into(),
        artifact.display().to_string(),
        "--engine".into(),
        accepted.display().to_string(),
        "--json".into(),
    ]);
    assert!(
        played.status.success(),
        "{}",
        String::from_utf8_lossy(&played.stdout)
    );
    let transcript = support::data(&played);
    assert!(
        transcript["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "line")
    );
}

#[test]
fn engine_ir_version_accepts_patch_but_rejects_different_minor() {
    let (_dir, artifact, json) = compile_scene("ir-version");
    let dir = artifact.parent().unwrap();
    let ir = ir_version(&json);
    let parts: Vec<&str> = ir.split('.').collect();
    let major: u64 = parts[0].parse().unwrap();
    let minor: u64 = parts[1].parse().unwrap();
    let patch_ir = format!("{major}.{minor}.99");
    let different_minor = format!("{major}.{}.0", minor + 1);
    let ids = required_ids(&json);
    let patch = matrix_file(dir, "patch.yaml", "patch-engine", &patch_ir, &ids, "");
    let accepted = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        patch.to_str().unwrap(),
    ]);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );

    let minor_file = matrix_file(
        dir,
        "minor.yaml",
        "minor-engine",
        &different_minor,
        &ids,
        "",
    );
    let rejected = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        minor_file.to_str().unwrap(),
    ]);
    assert_eq!(rejected.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(stderr.contains("E-ENGINE-IR-VERSION"), "{stderr}");
    assert!(stderr.contains("minor-engine"), "{stderr}");
    for bad_artifact_version in ["0.33", "0.33.x", "0.33.0.1"] {
        let bad_artifact = dir.join(format!("artifact-{bad_artifact_version}.json"));
        let mut tampered = json.clone();
        tampered["irVersion"] = bad_artifact_version.into();
        std::fs::write(&bad_artifact, serde_json::to_vec(&tampered).unwrap()).unwrap();
        let out = run_str(&[
            "run",
            bad_artifact.to_str().unwrap(),
            "--engine",
            patch.to_str().unwrap(),
        ]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{bad_artifact_version}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("E-ENGINE-IR-VERSION"));
    }
}

#[test]
fn malformed_engine_matrices_exit_two() {
    let (_dir, artifact, json) = compile_scene("matrix-errors");
    let dir = artifact.parent().unwrap();
    let ir = ir_version(&json);
    let cases = [
        (
            "missing-engine.yaml",
            format!("irVersion: \"{ir}\"\nsupportedIds: [lute.core/1]\n"),
            "E-ENGINE-MATRIX",
        ),
        (
            "duplicate.yaml",
            matrix_yaml("dup", ir, &["lute.core/1", "lute.core/1"], ""),
            "E-ENGINE-MATRIX",
        ),
        (
            "malformed.yaml",
            matrix_yaml("bad-id", ir, &["not-an-id"], ""),
            "E-ENGINE-MATRIX",
        ),
        (
            "bad-version.yaml",
            matrix_yaml("bad-version", "0.33", &["lute.core/1"], ""),
            "E-ENGINE-MATRIX",
        ),
        (
            "unknown.yaml",
            matrix_yaml("unknown-id", ir, &["lute.nope.feature/1"], ""),
            "E-ENGINE-MATRIX",
        ),
    ];
    for (name, yaml, code) in cases {
        let file = write(dir, name, &yaml);
        let out = run_str(&[
            "run",
            artifact.to_str().unwrap(),
            "--engine",
            file.to_str().unwrap(),
        ]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(code),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let extra = matrix_file(
        dir,
        "extra.yaml",
        "extra-fields",
        ir,
        &["lute.core/1", "lute.staging/1"],
        "ignoredField: true\n",
    );
    let out = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        extra.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "unknown YAML fields are ignored: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_engine_reports_staging_at_the_directive_line() {
    let (_dir, artifact, json) = compile_scene("check-span");
    let source = artifact.parent().unwrap().join("scene.lute");
    let engine = matrix_file(
        artifact.parent().unwrap(),
        "core.yaml",
        "checker",
        ir_version(&json),
        &["lute.core/1"],
        "",
    );
    let out = run(&[
        "check".into(),
        source.display().to_string(),
        "--engine".into(),
        engine.display().to_string(),
        "--json".into(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report = support::data(&out);
    let diag = report["files"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "E-CHECK-ENGINE-SEMANTICS")
        .expect("engine semantic diagnostic");
    assert_eq!(diag["severity"], "error");
    assert_eq!(diag["span"]["line"], 12, "::bg is source line 12: {report}");
    assert!(diag["message"].as_str().unwrap().contains("lute.staging/1"));
}

#[test]
fn check_project_reports_each_contributing_document_and_clean_supports_all() {
    let dir = lute_scratch::ScratchDir::named("check-project");
    let a = write(&dir, "a.lute", scene_source());
    let b = write(
        &dir,
        "nested/b.lute",
        &scene_source().replace("character: hero", "character: villain"),
    );
    let (_dir, _, artifact) = compile_scene("check-project-ir");
    let ir = ir_version(&artifact);
    let core = matrix_file(
        &dir,
        "core.yaml",
        "project-checker",
        ir,
        &["lute.core/1"],
        "",
    );
    let out = run_str(&[
        "check",
        "--project",
        dir.to_str().unwrap(),
        "--engine",
        core.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report = support::data(&out);
    let findings: Vec<&Json> = report["files"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|f| f["diagnostics"].as_array().unwrap())
        .filter(|d| d["code"] == "E-CHECK-ENGINE-SEMANTICS")
        .collect();
    assert_eq!(findings.len(), 2, "{report}");
    assert!(findings.iter().all(|d| d["span"]["line"] == 12));
    assert!(
        report["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"].as_str().unwrap().ends_with("a.lute"))
    );
    assert!(
        report["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"].as_str().unwrap().ends_with("b.lute"))
    );

    let all = matrix_file(&dir, "all.yaml", "project-reference", ir, ALL_IDS, "");
    let clean = run_str(&[
        "check",
        "--project",
        dir.to_str().unwrap(),
        "--engine",
        all.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&clean.stdout)
    );
    let clean_report = support::data(&clean);
    assert!(
        !clean_report["files"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|f| f["diagnostics"].as_array().unwrap())
            .any(|d| d["code"] == "E-CHECK-ENGINE-SEMANTICS")
    );
    let _ = (a, b);
}

#[test]
fn check_engine_anchors_frontmatter_semantics_at_the_declaring_key() {
    let dir = lute_scratch::ScratchDir::named("check-frontmatter-span");
    let source_text = scene_source().replace(
        "title: T\n",
        "title: T\nentities:\n  person: { members: [hero] }\nrelations:\n  knows: { args: [person], tier: run }\n",
    );
    let source = write(&dir, "facts.lute", &source_text);
    let artifact = dir.join("facts.json");
    let compiled = run(&[
        "compile".into(),
        source.display().to_string(),
        "-o".into(),
        artifact.display().to_string(),
    ]);
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let json: Json = serde_json::from_str(&std::fs::read_to_string(&artifact).unwrap()).unwrap();
    let engine = matrix_file(
        &dir,
        "core.yaml",
        "checker",
        ir_version(&json),
        &["lute.core/1"],
        "",
    );
    let out = run(&[
        "check".into(),
        source.display().to_string(),
        "--engine".into(),
        engine.display().to_string(),
        "--json".into(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report = support::data(&out);
    let diag = report["files"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| {
            d["code"] == "E-CHECK-ENGINE-SEMANTICS"
                && d["message"]
                    .as_str()
                    .unwrap()
                    .contains("lute.knowledge.facts/1")
        })
        .expect("facts engine diagnostic");
    assert_eq!(
        diag["span"]["line"], 10,
        "relations: is source line 10: {report}"
    );
}
#[test]
fn built_in_reference_plays_a_staging_corpus_game() {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/command-staging/source.lute");
    let dir = lute_scratch::ScratchDir::named("reference-corpus");
    let artifact = dir.join("artifact.json");
    let out = run(&[
        "compile".into(),
        source.display().to_string(),
        "-o".into(),
        artifact.display().to_string(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let played = run(&[
        "run".into(),
        artifact.display().to_string(),
        "--json".into(),
    ]);
    assert!(
        played.status.success(),
        "{}",
        String::from_utf8_lossy(&played.stdout)
    );
    let transcript = support::data(&played);
    assert!(
        transcript["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "line")
    );
}

#[test]
fn play_engine_refuses_staging_before_presenting_and_full_matrix_plays() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/play-hub");
    let dir = lute_scratch::ScratchDir::named("play-project");
    copy_tree(&fixture, &dir);
    let scene = dir.join("scenes/hub/staging.lute");
    write(
        &dir,
        "scenes/hub/staging.lute",
        "---\nkind: scene\nid: hub.staging\nuses: ../../world.schema.yaml\non: hubVisit\npriority: 30\n---\n\n## Staged\n\n::bg{location=\"room\" time=\"day\"}\n@narrator: Staged line.\n",
    );
    let script = write(
        &dir,
        "staging.play.yaml",
        "steps:\n  - occasion: hubVisit\n",
    );
    let ir = compile_scene("play-ir").2["irVersion"]
        .as_str()
        .unwrap()
        .to_string();
    let matrix = matrix_file(&dir, "core.yaml", "play-checker", &ir, &["lute.core/1"], "");
    let failed = run_str(&[
        "play",
        "--project",
        dir.to_str().unwrap(),
        "--script",
        script.to_str().unwrap(),
        "--engine",
        matrix.to_str().unwrap(),
    ]);
    assert_eq!(
        failed.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&failed.stderr)
    );
    assert!(String::from_utf8_lossy(&failed.stderr).contains("E-ENGINE-SEMANTICS"));
    assert!(
        !String::from_utf8_lossy(&failed.stdout).contains("Staged line"),
        "refusal must happen before presentation"
    );

    let all = matrix_file(&dir, "all.yaml", "play-reference", &ir, ALL_IDS, "");
    let accepted = run_str(&[
        "play",
        "--project",
        dir.to_str().unwrap(),
        "--script",
        script.to_str().unwrap(),
        "--engine",
        all.to_str().unwrap(),
    ]);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    assert!(String::from_utf8_lossy(&accepted.stdout).contains("Staged line"));
    let _ = scene;
}

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            std::fs::copy(from, to).unwrap();
        }
    }
}

/// A project whose plugin declares reward kinds `BADGE` (with `effects`)
/// and `COINS` (without), and one quest document granting `kind`.
fn reward_project(tag: &str, kind: &str) -> (lute_scratch::ScratchDir, PathBuf, Json) {
    let dir = lute_scratch::ScratchDir::named(tag);
    write(
        &dir,
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins:\n      \
         acme.rewards: true\ndefaults:\n  uses: [world.schema.yaml]\n",
    );
    write(
        &dir,
        "plugins/acme.rewards/plugin.yaml",
        "id: acme.rewards\nversion: 0.1.0\nkind: capability\ndepends:\n  - { id: lute.core, \
         range: \"^0.0.1\" }\nexports:\n  rewardKinds: rewardkinds/\n",
    );
    write(
        &dir,
        "plugins/acme.rewards/rewardkinds/r.yaml",
        "rewardKinds:\n  BADGE: { target: { entity: person, required: true }, effects: { \
         asserts: [\"met(@target)\"] } }\n  COINS: {}\n",
    );
    write(
        &dir,
        "world.schema.yaml",
        "entities:\n  person: { members: [mira] }\nrelations:\n  met: { args: [person], \
         tier: user }\nstate:\n  run.go: { type: bool, default: false }\n",
    );
    let target = if kind == "BADGE" {
        " target=\"mira\""
    } else {
        ""
    };
    let source = write(
        &dir,
        "q.lute",
        &format!(
            "---\nkind: quest\nid: acme.q\n---\n\n<quest id=\"first\" tier=\"run\" \
             title=\"First\" start=\"true\">\n  <objective id=\"o\" title=\"O\" \
             done=\"run.go\"/>\n  <reward kind=\"{kind}\"{target}/>\n</quest>\n"
        ),
    );
    let artifact = dir.join("q.json");
    let out = run(&[
        "compile".into(),
        source.display().to_string(),
        "-o".into(),
        artifact.display().to_string(),
    ]);
    assert!(
        out.status.success(),
        "compile failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Json = serde_json::from_str(&std::fs::read_to_string(&artifact).unwrap()).unwrap();
    (dir, artifact, json)
}

/// 0.50.0 §5.5: `lute.quest.rewardEffects/1` is required only by an
/// artifact whose rewards carry effects, and an engine matrix without it
/// refuses that artifact before playback.
#[test]
fn reward_effects_require_their_semantic_id_only_when_used() {
    const EFFECTS: &str = "lute.quest.rewardEffects/1";
    let (_plain_dir, _, plain) = reward_project("reward-plain", "COINS");
    assert!(!required_ids(&plain).contains(&EFFECTS), "{plain}");
    assert!(required_ids(&plain).contains(&"lute.quest.rewards/1"));

    let (_dir, artifact, json) = reward_project("reward-effects", "BADGE");
    assert!(required_ids(&json).contains(&EFFECTS), "{json}");
    assert_eq!(
        json["commands"][0]["rewards"][0]["asserts"],
        serde_json::json!([{ "relation": "met", "args": ["mira"] }])
    );
    let dir = artifact.parent().unwrap();
    let ir = ir_version(&json);
    let without: Vec<&str> = ALL_IDS
        .iter()
        .copied()
        .filter(|id| *id != EFFECTS)
        .collect();
    let old = matrix_file(dir, "old.yaml", "old-engine", ir, &without, "");
    let refused = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        old.to_str().unwrap(),
    ]);
    assert_eq!(refused.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("E-ENGINE-SEMANTICS"), "{stderr}");
    assert!(stderr.contains(EFFECTS), "{stderr}");
    assert!(refused.stdout.is_empty(), "refused playback emits nothing");

    let all = matrix_file(dir, "all.yaml", "new-engine", ir, ALL_IDS, "");
    let accepted = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        all.to_str().unwrap(),
    ]);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
}

/// A scene with a retry loop (`with_max`) or the same jump forward only.
fn jump_scene(tag: &str, with_max: bool) -> (lute_scratch::ScratchDir, PathBuf, Json) {
    let dir = lute_scratch::ScratchDir::named(tag);
    let jump = if with_max {
        "::label{name=\"again\"}\n@narrator: Try.\n::jump{to=\"again\" max=\"2\"}\n"
    } else {
        "@narrator: Try.\n::jump{to=\"again\"}\n@narrator: Skipped.\n::label{name=\"again\"}\n"
    };
    let source = write(
        &dir,
        "scene.lute",
        &format!(
            "---\nkind: scene\nluteVersion: \"0.55.0\"\nid: loop\ntitle: T\n---\n\n## Shot \
             1.\n\n{jump}@narrator: Done.\n"
        ),
    );
    let artifact = dir.join("scene.json");
    let out = run(&[
        "compile".into(),
        source.display().to_string(),
        "-o".into(),
        artifact.display().to_string(),
    ]);
    assert!(
        out.status.success(),
        "compile failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Json = serde_json::from_str(&std::fs::read_to_string(&artifact).unwrap()).unwrap();
    (dir, artifact, json)
}

/// dsl 0.51.0 §3.6: `lute.core.boundedJump/1` is required only by an
/// artifact with a bounded jump, and an engine matrix without it refuses
/// that artifact before playback.
#[test]
fn bounded_jumps_require_their_semantic_id_only_when_used() {
    const BOUNDED: &str = "lute.core.boundedJump/1";
    let (_plain_dir, _, plain) = jump_scene("jump-forward", false);
    assert!(!required_ids(&plain).contains(&BOUNDED), "{plain}");
    assert!(
        plain["commands"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c.get("max").is_none()),
        "a forward jump carries no `max`: {plain}"
    );

    let (_dir, artifact, json) = jump_scene("jump-bounded", true);
    assert!(required_ids(&json).contains(&BOUNDED), "{json}");
    let jump = json["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "jump")
        .expect("the bounded jump record");
    assert_eq!(jump["max"], 2);
    assert!(jump["target"].as_str().unwrap() < jump["position"].as_str().unwrap());

    let dir = artifact.parent().unwrap();
    let ir = ir_version(&json);
    let without: Vec<&str> = ALL_IDS
        .iter()
        .copied()
        .filter(|id| *id != BOUNDED)
        .collect();
    let old = matrix_file(dir, "old.yaml", "old-engine", ir, &without, "");
    let refused = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        old.to_str().unwrap(),
    ]);
    assert_eq!(refused.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("E-ENGINE-SEMANTICS"), "{stderr}");
    assert!(stderr.contains(BOUNDED), "{stderr}");
    assert!(refused.stdout.is_empty(), "refused playback emits nothing");

    let all = matrix_file(dir, "all.yaml", "new-engine", ir, ALL_IDS, "");
    let accepted = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        all.to_str().unwrap(),
    ]);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    let stdout = String::from_utf8_lossy(&accepted.stdout);
    assert_eq!(stdout.matches("Try.").count(), 3, "{stdout}");
}

/// The #216 hub: `take` jumps past the hub (`leaves`) or to a label in its
/// own body (no `leaves`).
fn hub_scene(tag: &str, leaves: bool) -> (lute_scratch::ScratchDir, PathBuf, Json) {
    let dir = lute_scratch::ScratchDir::named(tag);
    let (jump, inside) = if leaves {
        ("::jump{to=\"after\"}", "")
    } else {
        (
            "::jump{to=\"in\"}",
            "    @narrator: Skipped.\n    ::label{name=\"in\"}\n",
        )
    };
    let source = write(
        &dir,
        "scene.lute",
        &format!(
            "---\nkind: scene\nluteVersion: \"0.55.0\"\nid: hub\ntitle: T\n---\n\n## Shot 1.\n\n\
             <hub id=\"desk\">\n  <choice id=\"take\" text=\"Take it\">\n    @narrator: Taking.\n    \
             {jump}\n{inside}  </choice>\n  <choice id=\"leave\" text=\"Leave\" exit>\n    \
             @narrator: Leaving.\n  </choice>\n</hub>\n::label{{name=\"after\"}}\n\
             @narrator: After the hub.\n"
        ),
    );
    let artifact = dir.join("scene.json");
    let out = run(&[
        "compile".into(),
        source.display().to_string(),
        "-o".into(),
        artifact.display().to_string(),
    ]);
    assert!(
        out.status.success(),
        "compile failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Json = serde_json::from_str(&std::fs::read_to_string(&artifact).unwrap()).unwrap();
    (dir, artifact, json)
}

/// dsl 0.52.0 §5.2: `lute.core.hubLeave/1` is required only by an artifact
/// with a `jump` that carries `leaves`, and an engine matrix without it
/// refuses that artifact before playback (an engine running the 0.51
/// behaviour would present the hub again).
#[test]
fn hub_leaves_require_their_semantic_id_only_when_used() {
    const HUB_LEAVE: &str = "lute.core.hubLeave/1";
    let (_plain_dir, _, plain) = hub_scene("hub-stays", false);
    assert!(!required_ids(&plain).contains(&HUB_LEAVE), "{plain}");
    assert!(
        plain["commands"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c.get("leaves").is_none()),
        "a jump in its own body carries no `leaves`: {plain}"
    );

    let (_dir, artifact, json) = hub_scene("hub-leaves", true);
    assert!(required_ids(&json).contains(&HUB_LEAVE), "{json}");
    let leaving: Vec<&Json> = json["commands"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c.get("leaves").is_some())
        .collect();
    let [jump] = leaving.as_slice() else {
        panic!("one leaving jump: {json}")
    };
    assert_eq!(
        (&jump["kind"], &jump["leaves"]),
        (&Json::from("jump"), &Json::from(1))
    );
    assert!(jump.get("max").is_none(), "{jump}");

    let dir = artifact.parent().unwrap();
    let ir = ir_version(&json);
    let without: Vec<&str> = ALL_IDS
        .iter()
        .copied()
        .filter(|id| *id != HUB_LEAVE)
        .collect();
    let old = matrix_file(dir, "old.yaml", "old-engine", ir, &without, "");
    let refused = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        old.to_str().unwrap(),
    ]);
    assert_eq!(refused.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("E-ENGINE-SEMANTICS"), "{stderr}");
    assert!(stderr.contains(HUB_LEAVE), "{stderr}");
    assert!(refused.stdout.is_empty(), "refused playback emits nothing");

    let all = matrix_file(dir, "all.yaml", "new-engine", ir, ALL_IDS, "");
    let mock = write(dir, "mock.yaml", "choose:\n  desk: [take, leave]\n");
    let accepted = run_str(&[
        "run",
        artifact.to_str().unwrap(),
        "--engine",
        all.to_str().unwrap(),
        "--mock",
        mock.to_str().unwrap(),
    ]);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    let stdout = String::from_utf8_lossy(&accepted.stdout);
    assert!(stdout.contains("After the hub."), "{stdout}");
    assert!(!stdout.contains("Leaving."), "{stdout}");
}
