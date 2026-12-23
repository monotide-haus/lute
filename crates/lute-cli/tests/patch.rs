use crate::support;

use std::process::Command;

use lute_model::{ModelOptions, ProjectModel};
use lute_semantic::NodeKind;

/// A fresh project per test. Tests run in parallel, so the directory name
/// carries the process id and a per-process counter, not only a timestamp.
fn project() -> lute_scratch::ScratchDir {
    let root = lute_scratch::ScratchDir::new();
    std::fs::write(root.join("scene.lute"), "---\nkind: scene\nid: hall\ncharacter: hero\nseason: 1\nepisode: 1\n---\n\n## Opening\n\n@hero: Hello\n").unwrap();
    root
}

#[test]
fn dry_run_json_reports_diff_and_preserves_source() {
    let root = project();
    let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
    let line = model
        .graph()
        .nodes
        .keys()
        .find(|key| key.kind == NodeKind::Line)
        .unwrap()
        .canonical();
    let request = serde_json::json!({
        "base": {"project": format!("sha256:{}", model.revisions().sha256)},
        "targets": [line.clone()],
        "edits": [{"op":"replaceNode", "node":line, "text":"@hero: Goodbye"}],
        "preserve": []
    });
    let patch = root.join("patch.json");
    std::fs::write(&patch, serde_json::to_vec(&request).unwrap()).unwrap();
    let original = std::fs::read(root.join("scene.lute")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_lute"))
        .args([
            "patch",
            "--project",
            root.to_str().unwrap(),
            patch.to_str().unwrap(),
            "--dry-run",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let answer = support::answer(&output);
    assert_eq!(answer["meta"]["operation"], "patch", "{answer}");
    assert_eq!(answer["meta"]["schemaVersion"], "1.0", "{answer}");
    assert_eq!(answer["data"]["writes"][0], "scene.lute", "{answer}");
    assert_eq!(std::fs::read(root.join("scene.lute")).unwrap(), original);
}

#[test]
fn unknown_json_field_is_refused() {
    let root = project();
    let patch = root.join("patch.json");
    std::fs::write(
        &patch,
        br#"{"base":{"project":"sha256:x"},"edits":[],"unknown":true}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_lute"))
        .args([
            "patch",
            "--project",
            root.to_str().unwrap(),
            patch.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let error = support::error(&output);
    assert_eq!(error["code"], "PATCH_EDIT_INVALID", "{error}");
}

#[test]
fn a_project_that_cannot_be_read_is_refused_as_a_path_not_a_patch() {
    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute-cli-patch-missing");
    let patch_scratch = lute_scratch::ScratchDir::new();
    let patch = patch_scratch.join("lute-cli-patch-request.json");
    std::fs::write(&patch, br#"{"base":{"project":"sha256:x"},"edits":[]}"#).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_lute"))
        .args([
            "patch",
            "--project",
            root.to_str().unwrap(),
            patch.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let error = support::error(&output);
    assert_eq!(error["code"], "PATH_NOT_FOUND", "{error}");
    assert_eq!(error["x-lute"]["path"], root.to_str().unwrap(), "{error}");
    let _ = std::fs::remove_file(patch);
}
#[test]
fn accepted_json_has_shape_and_exit_review() {
    let root = project();
    let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
    let line = model
        .graph()
        .nodes
        .keys()
        .find(|key| key.kind == NodeKind::Line)
        .unwrap()
        .canonical();
    let patch = root.join("patch.json");
    std::fs::write(
        &patch,
        serde_json::to_vec(&serde_json::json!({
            "base": {"project": format!("sha256:{}", model.revisions().sha256)},
            "targets": [line.clone()],
            "edits": [{"op":"replaceNode", "node":line, "text":"@hero: Applied"}],
            "preserve": []
        }))
        .unwrap(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_lute"))
        .args([
            "patch",
            "--project",
            root.to_str().unwrap(),
            patch.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let answer = support::answer(&output);
    assert_eq!(answer["meta"]["operation"], "patch", "{answer}");
    assert_eq!(answer["meta"]["schemaVersion"], "1.0", "{answer}");
    // Accepted with semantic changes: exit 1, so the answer's `ok` is false
    // while `accepted` says the patch applied.
    assert_eq!(answer["ok"], false, "{answer}");
    assert_eq!(answer["error"]["code"], "PATCH_FAILED", "{answer}");
    let report = &answer["data"];
    assert_eq!(report["accepted"], true);
    assert!(report["before"]["sha256"].is_string());
    assert!(report["after"]["sha256"].is_string());
    assert!(report["diff"]["changes"].is_array());
    assert!(
        std::fs::read_to_string(root.join("scene.lute"))
            .unwrap()
            .contains("Applied")
    );
}

/// cli.failure.05: a stale patch is refused and changes nothing.
#[test]
fn cli_failure_05_a_stale_patch_is_refused_and_changes_nothing() {
    let root = project();
    let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
    let base = format!("sha256:{}", model.revisions().sha256);
    let line = model
        .graph()
        .nodes
        .keys()
        .find(|key| key.kind == NodeKind::Line)
        .unwrap()
        .canonical();
    let patch = root.join("patch.json");
    std::fs::write(
        &patch,
        serde_json::to_vec(&serde_json::json!({
            "base": {"project": base},
            "targets": [line.clone()],
            "edits": [{"op":"replaceNode", "node":line, "text":"@hero: Goodbye"}],
            "preserve": []
        }))
        .unwrap(),
    )
    .unwrap();
    // The source moves on after the patch was made.
    let scene = root.join("scene.lute");
    let moved = std::fs::read_to_string(&scene)
        .unwrap()
        .replace("Hello", "Welcome");
    std::fs::write(&scene, &moved).unwrap();
    let current = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_lute"))
        .args([
            "patch",
            "--project",
            root.to_str().unwrap(),
            patch.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let answer = support::answer(&output);
    assert!(answer.get("data").is_none(), "{answer}");
    assert_eq!(answer["meta"]["operation"], "patch", "{answer}");
    assert_eq!(answer["meta"]["schemaVersion"], "1.0", "{answer}");
    let error = &answer["error"];
    assert_eq!(error["code"], "PATCH_STALE", "{answer}");
    assert!(error["message"].is_string(), "{answer}");
    assert_eq!(error["x-lute"]["expected"], base, "{answer}");
    assert_eq!(
        error["x-lute"]["actual"],
        format!("sha256:{}", current.revisions().sha256),
        "{answer}"
    );
    assert_eq!(std::fs::read_to_string(&scene).unwrap(), moved);
}

/// A path no edit can create, and a base path outside the project, are
/// refused like any other bad edit: nothing is written.
#[test]
fn a_path_the_project_cannot_hold_is_refused() {
    let root = project();
    let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
    let base = format!("sha256:{}", model.revisions().sha256);
    let scene = std::fs::read_to_string(root.join("scene.lute")).unwrap();
    // Outside the project: a file there that names `scene.lute` holds its move.
    let request_dir = lute_scratch::ScratchDir::new();
    let patch = request_dir.join("patch.json");
    for (files, edit) in [
        (
            serde_json::json!({}),
            serde_json::json!({"op": "createFile", "path": "scene.lute/under.lute", "text": scene}),
        ),
        (
            serde_json::json!({}),
            serde_json::json!({"op": "moveFile", "from": "scene.lute", "to": "scene.lute/a.lute"}),
        ),
        (
            serde_json::json!({"../outside.lute": base}),
            serde_json::json!({"op": "createFile", "path": "new.lute", "text": scene}),
        ),
    ] {
        let request = serde_json::json!({
            "base": {"project": base, "files": files},
            "targets": [],
            "edits": [edit],
            "preserve": []
        });
        std::fs::write(&patch, serde_json::to_vec(&request).unwrap()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_lute"))
            .args([
                "patch",
                "--project",
                root.to_str().unwrap(),
                patch.to_str().unwrap(),
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{request}: {output:?}");
        let answer = support::answer(&output);
        assert_eq!(answer["error"]["code"], "PATCH_EDIT_INVALID", "{answer}");
        assert_eq!(
            std::fs::read_to_string(root.join("scene.lute")).unwrap(),
            scene
        );
        assert!(!root.join("new.lute").exists());
    }
}

/// #123 through the binary: two `replaceNode` edits in one file, the second
/// below indented lines the first edit's growth shifts. `accepted`, the file
/// passes `lute fmt --check`, and only the two nodes' lines changed.
#[test]
fn two_edits_in_one_file_leave_it_fmt_check_clean() {
    let root = lute_scratch::ScratchDir::new();
    let original = "---\nkind: scene\nid: fair\n---\n\n## Opening\n\n@narrator{code=\"0010\"}: First line of the fair.\n@narrator{code=\"0020\"}: Someone runs past.\n\n<branch id=\"pick\">\n  <choice id=\"go\" text=\"Go\">\n    ::bg{location=\"square\"}\n    @pell{code=\"0010\"}: Paper and a frame.\n  </choice>\n</branch>\n";
    std::fs::write(root.join("scene.lute"), original).unwrap();
    let lute = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_lute"))
            .args(args)
            .output()
            .unwrap()
    };
    let scene = root.join("scene.lute");
    assert_eq!(
        lute(&["fmt", "--check", scene.to_str().unwrap()])
            .status
            .code(),
        Some(0)
    );
    let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
    let request = serde_json::json!({
        "base": {"project": format!("sha256:{}", model.revisions().sha256)},
        "targets": ["line:fair.narrator_0020", "line:fair.pell_0010"],
        "edits": [
            {"op": "replaceNode", "node": "line:fair.narrator_0020",
             "text": "@narrator{code=\"0020\"}: Someone runs past, shouting loudly."},
            {"op": "replaceNode", "node": "line:fair.pell_0010",
             "text": "@pell{code=\"0010\"}: Paper, a frame, and a pencil."}
        ],
        "preserve": [{"lineIds": []}, {"hostContracts": true}]
    });
    let patch = root.join("patch.json");
    std::fs::write(&patch, serde_json::to_vec(&request).unwrap()).unwrap();
    let output = lute(&[
        "patch",
        "--project",
        root.to_str().unwrap(),
        patch.to_str().unwrap(),
        "--json",
    ]);
    let report = support::data(&output);
    assert_eq!(report["accepted"], true, "{report:#}");
    let fmt = lute(&["fmt", "--check", scene.to_str().unwrap()]);
    assert_eq!(
        fmt.status.code(),
        Some(0),
        "{}",
        std::fs::read_to_string(&scene).unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(&scene).unwrap(),
        original
            .replace("Someone runs past.", "Someone runs past, shouting loudly.")
            .replace("Paper and a frame.", "Paper, a frame, and a pencil.")
    );
}

/// dsl 0.47.0 §5.1: the format guard end to end. Wrapping three lines of a
/// clean file in a new `<branch>` through two inserts formats only the two
/// inserted runs; the untouched middle line would need re-indenting, so the
/// written file would not be `fmt --check` clean. The patch is refused with
/// `PATCH_FORMAT_INVALID` naming the file, exit 2, and nothing is written.
#[test]
fn a_patch_that_would_leave_a_clean_file_unclean_is_refused() {
    let root = lute_scratch::ScratchDir::new();
    let original = "---\nkind: scene\nid: fair\n---\n\n## Opening\n\n@narrator{code=\"0010\"}: One.\n@narrator{code=\"0020\"}: Two.\n@narrator{code=\"0030\"}: Three.\n";
    std::fs::write(root.join("scene.lute"), original).unwrap();
    let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
    let request = serde_json::json!({
        "base": {"project": format!("sha256:{}", model.revisions().sha256)},
        "targets": ["line:fair.narrator_0010", "line:fair.narrator_0030"],
        "edits": [
            {"op": "insertBefore", "node": "line:fair.narrator_0010",
             "text": "<branch id=\"w\">\n<choice id=\"a\" text=\"A\">\n"},
            {"op": "insertAfter", "node": "line:fair.narrator_0030",
             "text": "\n</choice>\n</branch>"}
        ],
        "preserve": []
    });
    let patch = root.join("patch.json");
    std::fs::write(&patch, serde_json::to_vec(&request).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_lute"))
        .args([
            "patch",
            "--project",
            root.to_str().unwrap(),
            patch.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let answer = support::answer(&output);
    assert!(answer.get("data").is_none(), "{answer}");
    let error = &answer["error"];
    assert_eq!(error["code"], "PATCH_FORMAT_INVALID", "{answer}");
    assert_eq!(error["x-lute"]["path"], "scene.lute", "{answer}");
    assert!(error["message"].as_str().unwrap().contains("scene.lute"));
    assert_eq!(
        std::fs::read_to_string(root.join("scene.lute")).unwrap(),
        original
    );
}

/// The base revision of the project at `root`, as a patch names it.
fn base_of(root: &std::path::Path) -> String {
    let model = ProjectModel::build_single_root(root, &ModelOptions::default()).unwrap();
    format!("sha256:{}", model.revisions().sha256)
}

/// Run `lute patch --json` on `root` with `edits`, the temporary directory at
/// `temporary` when one is given. The request is written outside the project.
fn apply(
    root: &std::path::Path,
    edits: serde_json::Value,
    temporary: Option<&std::path::Path>,
) -> std::process::Output {
    let request = lute_scratch::ScratchDir::new();
    let patch = request.join("patch.json");
    let body = serde_json::json!({ "base": {"project": base_of(root)}, "edits": edits });
    std::fs::write(&patch, serde_json::to_vec(&body).unwrap()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_lute"));
    command
        .arg("patch")
        .arg("--project")
        .arg(root)
        .arg(&patch)
        .arg("--json");
    if let Some(temporary) = temporary {
        command.env("TMPDIR", temporary);
    }
    command.output().unwrap()
}

/// A staging copy that fails part way is removed.
#[cfg(unix)]
#[test]
fn a_patch_that_cannot_stage_the_project_leaves_no_copy() {
    let root = project();
    // A link is a file the staging copy refuses.
    std::os::unix::fs::symlink("scene.lute", root.join("alias.txt")).unwrap();
    let temporary = lute_scratch::ScratchDir::new();
    let output = apply(&root, serde_json::json!([]), Some(&temporary));
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error = support::error(&output);
    assert_eq!(error["code"], "PATH_INVALID", "{error}");
    assert_eq!(std::fs::read_dir(&*temporary).unwrap().count(), 0);
}

/// A commit that fails on a later file leaves no temporary file beside the
/// earlier ones.
#[cfg(unix)]
#[test]
fn a_patch_that_cannot_write_a_target_leaves_no_temporary_file() {
    let root = project();
    // A name the file system holds, and whose temporary spelling it does not.
    let long = format!("{}.lute", "z".repeat(240));
    let scene =
        |id: &str| format!("---\nkind: scene\nid: {id}\n---\n\n## Opening\n\n@narrator: Hi\n");
    let edits = serde_json::json!([
        {"op": "createFile", "path": "a.lute", "text": scene("first")},
        {"op": "createFile", "path": long, "text": scene("second")},
    ]);
    let output = apply(&root, edits, None);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = support::error(&output);
    assert_eq!(error["code"], "OUTPUT_FAILED", "{error}");
    let names: Vec<_> = std::fs::read_dir(&*root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["scene.lute"]);
}

/// A staging directory that cannot be created is a write that failed.
#[cfg(unix)]
#[test]
fn a_patch_without_a_temporary_directory_is_output_failed() {
    let root = project();
    let scene = root.join("scene.lute");
    // A file, under which no directory can be made.
    let output = apply(&root, serde_json::json!([]), Some(&scene));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = support::error(&output);
    assert_eq!(error["code"], "OUTPUT_FAILED", "{error}");
}

/// The code of a project file the system refuses is that failure's own, not
/// what the project directory answers to.
#[cfg(unix)]
#[test]
fn an_unreadable_project_file_is_path_denied() {
    use std::os::unix::fs::PermissionsExt;
    let root = project();
    let art = root.join("art.bin");
    std::fs::write(&art, "art").unwrap();
    std::fs::set_permissions(&art, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads it anyway.
    if std::fs::File::open(&art).is_ok() {
        return;
    }
    let output = apply(&root, serde_json::json!([]), None);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error = support::error(&output);
    assert_eq!(error["code"], "PATH_DENIED", "{error}");
}

/// Run `lute patch --json` on `root` with one `replaceAttr` of `node`, which is
/// also its only target.
fn replace_attr(
    root: &std::path::Path,
    node: &str,
    (attr, value): (&str, &str),
    preserve: serde_json::Value,
) -> std::process::Output {
    let request = lute_scratch::ScratchDir::new();
    let patch = request.join("patch.json");
    let body = serde_json::json!({
        "base": {"project": base_of(root)},
        "targets": [node],
        "edits": [{"op": "replaceAttr", "node": node, "attr": attr, "value": value}],
        "preserve": preserve
    });
    std::fs::write(&patch, serde_json::to_vec(&body).unwrap()).unwrap();
    Command::new(env!("CARGO_BIN_EXE_lute"))
        .arg("patch")
        .arg("--project")
        .arg(root)
        .arg(&patch)
        .arg("--json")
        .output()
        .unwrap()
}

/// #313: `replaceAttr` edits only an attribute the node itself has, never a
/// match inside its body.
#[test]
fn replace_attr_does_not_reach_into_a_node_body() {
    let root = lute_scratch::ScratchDir::new();
    let original = "---\nkind: scene\nid: card\n---\n\n## Main\n\n<branch id=\"pick\">\n  <choice id=\"go\" text=\"Go\">\n    ::bg{location=\"square\"}\n  </choice>\n</branch>\n";
    std::fs::write(root.join("scene.lute"), original).unwrap();
    for (node, code) in [
        ("scene:card", "PATCH_TARGET_INVALID"),
        ("choice:card:pick.go", "PATCH_EDIT_INVALID"),
    ] {
        let output = replace_attr(&root, node, ("location", "pier"), serde_json::json!([]));
        assert_eq!(output.status.code(), Some(2), "{node}: {output:?}");
        assert_eq!(support::error(&output)["code"], code, "{node}");
        assert_eq!(
            std::fs::read_to_string(root.join("scene.lute")).unwrap(),
            original
        );
    }
}

/// #362: rewording an option keeps `preserve.choiceEffects`, and is reported as
/// a text change.
#[test]
fn a_new_option_text_is_not_a_choice_effect_change() {
    let root = lute_scratch::ScratchDir::new();
    std::fs::write(
        root.join("fair.lute"),
        "---\nkind: scene\nid: fair\nstate:\n  scene.coins: { type: int, default: 0 }\n---\n\n## Start\n\n<branch id=\"pick\">\n  <choice id=\"go\" text=\"Go\">\n    ::set{scene.coins += 1}\n  </choice>\n  <choice id=\"stay\" text=\"Stay\">\n    @narrator: You stay.\n  </choice>\n</branch>\n",
    )
    .unwrap();
    let node = "choice:fair:pick.go";
    let output = replace_attr(
        &root,
        node,
        ("text", "Go now"),
        serde_json::json!([{"choiceEffects": [node]}]),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = support::answer(&output);
    let kinds: Vec<&str> = report["data"]["diff"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|change| change["node"] == node)
        .filter_map(|change| change["kind"].as_str())
        .collect();
    assert_eq!(kinds, ["choiceText"], "{report:#}");
}
