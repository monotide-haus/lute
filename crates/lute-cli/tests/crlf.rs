//! A document with CRLF line endings (a Windows checkout under git's default
//! `core.autocrlf`) reads as its LF copy does: the same diagnostics at the
//! same lines and columns, and the same compiled artifact.

use std::process::Command;

use serde_json::Value;

/// The `data` of `lute <command> --json scene.lute` over `source`.
fn answer(command: &str, source: &str) -> Value {
    let dir = lute_scratch::ScratchDir::new();
    std::fs::write(dir.join("scene.lute"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lute"))
        .args([command, "--json", "scene.lute"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let mut answer: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    answer["data"].take()
}

/// `(code, line, column, message)` of every diagnostic `check` reports.
fn diagnostics(source: &str) -> Vec<(Value, Value, Value, Value)> {
    answer("check", source)["files"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["code"].clone(),
                d["span"]["line"].clone(),
                d["span"]["column"].clone(),
                d["message"].clone(),
            )
        })
        .collect()
}

#[test]
fn a_crlf_scene_checks_and_compiles_as_its_lf_copy() {
    let scene = "---\nkind: scene\nid: opening\nstate:\n  run.mood: { type: int, default: 0 }\n---\n\n## Door\n\n@narrator: The door is open.\n::set{run.mood = 1}\n";
    let compiled = answer("compile", scene);
    assert!(compiled.is_object(), "{compiled}");
    assert_eq!(answer("compile", &scene.replace('\n', "\r\n")), compiled);

    // Faults whose lines are counted through the frontmatter and the body.
    let faulty = scene
        .replace(
            "id: opening\n",
            "id: opening\nsome_key: 1\nentities:\n  who: [ann, bo, ann]\n",
        )
        .replace("::set{run.mood = 1}", "::set{run.gone = 1}");
    let lf = diagnostics(&faulty);
    let codes: Vec<&str> = lf.iter().filter_map(|d| d.0.as_str()).collect();
    for code in ["E-AUTHOR-CASE", "E-ENTITY-KIND-SHAPE", "E-UNDECLARED"] {
        assert!(codes.contains(&code), "{code} in {lf:?}");
    }
    assert_eq!(diagnostics(&faulty.replace('\n', "\r\n")), lf);
}
