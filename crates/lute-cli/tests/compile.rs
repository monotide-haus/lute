//! `lute compile` acceptance: exit codes 0/1/2, stdout artifact JSON, `-o`.

use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

#[test]
fn compile_marina_exits_zero_with_artifact_json() {
    let out = Command::new(BIN)
        .args(["compile", "../../docs/examples/marina-s01ep02.lute"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["lute"], "0.54.0");
    assert_eq!(v["irVersion"], "0.54.0");
    assert_eq!(
        v["requiredSemantics"],
        serde_json::json!(["lute.core/1", "lute.staging/1", "lute.timeline/1"])
    );
    assert!(
        v["capabilitySnapshot"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "capabilitySnapshot must be a non-empty snapshot stamp"
    );
    assert_eq!(v["meta"]["episodeId"], "s01ep02");
    let commands = v["commands"].as_array().unwrap();
    assert!(!commands.is_empty());
    assert_eq!(commands[0]["position"], "001-0100");
}

#[test]
fn compile_error_doc_exits_one_and_emits_no_artifact() {
    // A loose scene (no manifest above it) writing an undeclared path.
    let dir_scratch = lute_scratch::ScratchDir::new();
    let dir = dir_scratch.join("lute-compile-error");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bad.lute");
    std::fs::write(
        &file,
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n\
         ::set{ run.nowhere = 1 }\n@narrator: hi.\n",
    )
    .unwrap();
    let out = Command::new(BIN)
        .args(["compile", file.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        out.stdout.is_empty() || !out.stdout.starts_with(b"{"),
        "no artifact on stdout"
    );
}

#[test]
fn compile_missing_file_exits_two() {
    let out = Command::new(BIN)
        .args(["compile", "../../docs/examples/no-such-file.lute"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn compile_writes_out_file() {
    let tmp_scratch = lute_scratch::ScratchDir::new();
    let tmp = tmp_scratch.join("lute-compile-cli-test.json");
    let _ = std::fs::remove_file(&tmp);
    let out = Command::new(BIN)
        .args(["compile", "../../docs/examples/marina-s01ep02.lute", "-o"])
        .arg(&tmp)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stdout.is_empty(),
        "artifact goes to the file, not stdout"
    );
    let s = std::fs::read_to_string(&tmp).unwrap();
    assert!(s.starts_with("{\n"));
    assert!(s.ends_with("\n"));
    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn compile_out_to_unwritable_path_exits_two() {
    // A `-o` target whose parent directory does not exist makes the file write
    // fail; the CLI maps that I/O error to exit 2 (never panics) — the same
    // contract `run_compile`'s stdout artifact write now follows on EPIPE.
    let scratch = lute_scratch::ScratchDir::named("unwritable");
    let bad = scratch.join("no-such-dir").join("out.json");
    let out = Command::new(BIN)
        .args(["compile", "../../docs/examples/marina-s01ep02.lute", "-o"])
        .arg(&bad)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
