//! Plugin-loaded acceptance (plugin §4/§11): `check --project <dir>` loads the
//! project's installed plugins and resolves the scene's activated snapshot, so a
//! document that is `E-UNKNOWN-DIRECTIVE` under core-only checks clean once its
//! plugins are active. The regression guard pins the core-only path: a copy of
//! `date-minigame.lute` under NO `lute.project.yaml` still exits `1` (in place,
//! `lute check` finds `arcia-project/`'s manifest since 0.21.1 T3-9).

use crate::support;

use std::process::Command;

fn lute_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lute")
}

#[test]
fn date_minigame_is_clean_with_plugin_project() {
    let out = Command::new(lute_bin())
        .args([
            "check",
            "../../docs/examples/arcia-project/date-minigame.lute",
            "--project",
            "../../docs/examples/arcia-project",
            "--providers",
            "../../docs/examples/arcia-project/catalog",
            "--json",
        ])
        .output()
        .expect("run lute");
    let answer = support::answer(&out);
    assert_eq!(answer["ok"], true, "expected ok:true, got: {answer}");
    assert_eq!(out.status.code(), Some(0), "exit 0 on clean");
}

#[test]
fn date_minigame_core_only_still_errors() {
    // REGRESSION GUARD: with no --project and no manifest above the file, the
    // core-only contract holds.
    let dir_scratch = lute_scratch::ScratchDir::new();
    let dir = dir_scratch.join("lute-plugin-loaded-core");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("date-minigame.lute");
    std::fs::copy(
        "../../docs/examples/arcia-project/date-minigame.lute",
        &file,
    )
    .unwrap();
    let out = Command::new(lute_bin())
        .args(["check", file.to_str().unwrap(), "--json"])
        .output()
        .expect("run lute");
    assert_eq!(out.status.code(), Some(1), "core-only still exits 1");
}

#[test]
fn refresh_stamps_resolved_version_under_project() {
    // Copy the fixture catalog to a temp dir, refresh with --project, and assert
    // the stamped manifestVersion equals the RESOLVED multi-plugin
    // capabilitySnapshot (and thus differs from core-only) — proving the
    // --project path actually resolves the plugin, not just replaces "pending".
    let proj = lute_manifest::project::load_project(std::path::Path::new(
        "../../docs/examples/arcia-project",
    ))
    .unwrap()
    .unwrap();
    let resolved_version = lute_manifest::project::resolve_document_snapshot(
        Some(&proj),
        None,
        &std::collections::BTreeMap::new(),
    )
    .0
    .version;
    let core_version = lute_manifest::core::load_core_snapshot().version;
    assert_ne!(
        resolved_version, core_version,
        "fixture must make the resolved version differ from core-only, else the test can't distinguish"
    );

    let tmp_scratch = lute_scratch::ScratchDir::new();
    let tmp = tmp_scratch.join("lute_cat");
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::copy(
        "../../docs/examples/arcia-project/catalog/minigame.yaml",
        tmp.join("minigame.yaml"),
    )
    .unwrap();
    let out = std::process::Command::new(lute_bin())
        .args([
            "catalog",
            "refresh",
            "--providers",
            tmp.to_str().unwrap(),
            "--project",
            "../../docs/examples/arcia-project",
        ])
        .output()
        .expect("refresh");
    assert_eq!(out.status.code(), Some(0));
    let after = std::fs::read_to_string(tmp.join("minigame.yaml")).unwrap();
    let snap: yaml_serde::Value = yaml_serde::from_str(&after).unwrap();
    let stamped = snap
        .get("manifestVersion")
        .and_then(|v| v.as_str())
        .expect("manifestVersion present");
    assert_eq!(
        stamped, resolved_version,
        "refresh --project must stamp the RESOLVED capabilitySnapshot, not core-only"
    );
}

#[test]
fn date_minigame_clean_with_project_catalog_autodiscovered() {
    let out = std::process::Command::new(lute_bin())
        .args([
            "check",
            "../../docs/examples/arcia-project/date-minigame.lute",
            "--project",
            "../../docs/examples/arcia-project",
            "--json",
        ])
        .output()
        .expect("run lute");
    let answer = support::answer(&out);
    assert_eq!(
        answer["ok"], true,
        "catalog auto-discovered from project -> ok:true; got {answer}"
    );
    assert_eq!(out.status.code(), Some(0));
}
