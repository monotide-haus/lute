//! Session conformance (spec 0.38.0 §12): for every `conformance/session/<case>`
//! the script's `expect:` holds, `lute play --events` reproduces
//! `expected.jsonl`, and a runtime loaded from the case's whole-project
//! `lute compile` output, replaying `inputs.jsonl`, reproduces every output
//! byte-for-byte.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use lute_runtime::Runtime;
use lute_runtime::index::Bundle;
use lute_runtime::runtime::{Input, Seed};
use serde_json::Value;

fn cases() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/session");
    let mut out: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|case| case.join("project/script.play.yaml").is_file())
        .collect();
    out.sort();
    out
}

fn lute() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lute"))
}

/// `lute compile --project <project>` written to a scratch directory and read
/// back as a host reads it: `project.index.json` plus every artifact by its
/// index path.
fn compiled_bundle(project: &Path, scratch: &str) -> Bundle {
    let scratch = lute_scratch::ScratchDir::named(scratch);
    let out = scratch.join("bundle");
    let status = lute()
        .args(["compile", "--project"])
        .arg(project)
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}: {}",
        project.display(),
        String::from_utf8_lossy(&status.stderr)
    );
    let read = |path: &Path| -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let index = read(&out.join("project.index.json"));
    let artifacts: BTreeMap<String, Value> = index["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|doc| {
            let artifact = doc["artifact"].as_str().unwrap().to_string();
            let json = read(&out.join(&artifact));
            (artifact, json)
        })
        .collect();
    std::fs::remove_dir_all(&out).unwrap();
    Bundle::new(artifacts, index)
}

/// The stream's serialization: through `serde_json::Value`, whose maps sort
/// their keys.
fn canonical(output: &lute_runtime::runtime::Output) -> String {
    serde_json::to_value(output).unwrap().to_string()
}

fn lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn session_event_streams_and_runtime_replay_match() {
    let cases = cases();
    assert!(cases.len() >= 10, "session cases missing");
    for case in cases {
        let name = case.file_name().unwrap().to_string_lossy().to_string();
        let (project, script) = (case.join("project"), case.join("project/script.play.yaml"));
        let expected = std::fs::read_to_string(case.join("expected.jsonl")).unwrap();
        let play = |flags: &[&str]| {
            let got = lute()
                .arg("play")
                .arg("--project")
                .arg(&project)
                .arg("--script")
                .arg(&script)
                .args(flags)
                .output()
                .unwrap();
            assert_eq!(
                got.status.code(),
                Some(0),
                "{name} {flags:?}: {}{}",
                String::from_utf8_lossy(&got.stdout),
                String::from_utf8_lossy(&got.stderr)
            );
            got.stdout
        };
        // `--events` does not judge `expect:`; a play without it does.
        play(&[]);
        assert_eq!(
            String::from_utf8(play(&["--events"])).unwrap(),
            expected,
            "{name}: CLI stream"
        );

        let runtime = Runtime::load(compiled_bundle(&project, &name))
            .unwrap_or_else(|r| panic!("{name}: {} {}", r.code, r.message));
        let inputs = lines(&case.join("inputs.jsonl"));
        let outputs: Vec<String> = lines(&case.join("expected.jsonl"))
            .iter()
            .map(|line| line["output"].to_string())
            .collect();
        assert_eq!(
            inputs.len(),
            outputs.len(),
            "{name}: inputs.jsonl and expected.jsonl lengths"
        );
        let seed: Seed = serde_json::from_value(inputs[0]["seed"].clone()).unwrap();
        let (mut state, output) = runtime.begin(seed).unwrap();
        assert_eq!(canonical(&output), outputs[0], "{name}: begin");
        for (k, line) in inputs.iter().enumerate().skip(1) {
            let input: Input = serde_json::from_value(line["input"].clone()).unwrap();
            let (next, output) = runtime
                .step(state, input)
                .unwrap_or_else(|err| panic!("{name} input {k}: {} {}", err.1.code, err.1.message));
            assert_eq!(canonical(&output), outputs[k], "{name}: input {k}");
            state = next;
        }
    }
}

/// §4.1: load refuses another IR major.minor and a command kind it does not
/// execute.
#[test]
fn load_refuses_another_ir_line_and_unknown_kinds() {
    let project =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/session/hub-once/project");
    let bundle = compiled_bundle(&project, "gate");
    Runtime::load(bundle.clone()).unwrap();

    let mut older = bundle.clone();
    older.index["irVersion"] = Value::String("0.37.0".into());
    let r = Runtime::load(older).expect_err("an IR 0.37 index loaded");
    assert_eq!(r.code, "E-RUNTIME-IR-VERSION", "{}", r.message);

    let mut newer = bundle;
    let artifact = newer.artifacts.values_mut().next().unwrap();
    artifact["commands"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({ "kind": "hologram" }));
    let r = Runtime::load(newer).expect_err("an unknown command kind loaded");
    assert_eq!(r.code, "E-RUNTIME-IR-VERSION", "{}", r.message);
    assert!(r.message.contains("hologram"), "{}", r.message);
}

/// dsl 0.51.0 §3.7: load re-validates the checker's loop rules on the IR —
/// a backward jump without `max` and two crossing loops are refused; the
/// compiled `bounded-jump` case loads.
#[test]
fn load_refuses_malformed_loops() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/session");
    let bundle = compiled_bundle(&root.join("bounded-jump/project"), "loops");
    Runtime::load(bundle.clone()).unwrap();
    let with_jumps = |edit: &dyn Fn(&mut Vec<Value>)| {
        let mut b = bundle.clone();
        let artifact = b.artifacts.values_mut().next().unwrap();
        edit(artifact["commands"].as_array_mut().unwrap());
        Runtime::load(b).expect_err("malformed loops loaded")
    };
    // The bounded jump of the case, and its head.
    let (jump, head) = {
        let artifact = bundle.artifacts.values().next().unwrap();
        let cmds = artifact["commands"].as_array().unwrap();
        let j = cmds.iter().position(|c| c.get("max").is_some()).unwrap();
        (j, cmds[j]["target"].clone())
    };
    let r = with_jumps(&|cmds| {
        cmds[jump].as_object_mut().unwrap().remove("max");
    });
    assert_eq!(r.code, "E-RUNTIME-IR-VERSION", "{}", r.message);
    assert!(r.message.contains("goes back to"), "{}", r.message);
    // A bounded jump appended at the end back to the record after the head:
    // its loop starts inside the case's loop and ends after it — they cross.
    let r = with_jumps(&|cmds| {
        let after_head = cmds
            .iter()
            .position(|c| c["position"] == head)
            .map(|h| cmds[h + 1]["position"].clone())
            .unwrap();
        let last = cmds.last().unwrap()["position"]
            .as_str()
            .unwrap()
            .to_string();
        cmds.push(serde_json::json!({
            "kind": "jump", "family": "control", "position": format!("{last}z"),
            "target": after_head, "max": 1
        }));
    });
    assert!(
        r.message.contains("overlap without nesting"),
        "{}",
        r.message
    );
}

/// The runtime gates on the IR the compiler stamps.
#[test]
fn the_runtime_executes_the_ir_the_compiler_emits() {
    assert_eq!(
        lute_runtime::runtime::IR_VERSION,
        lute_compile::LUTE_IR_VERSION
    );
}
