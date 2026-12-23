//! End-to-end CLI test for `lute tag`: spawn the built binary on a temp scene
//! and assert the §12 localization pass back-fills a stable `code` into each
//! untagged `:line` AND that a second run is a byte-identical no-op (idempotent,
//! never partial-writes). Pins the Task L2 acceptance contract.

use crate::support;

use std::path::Path;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_lute");

#[test]
fn tag_backfills_code_and_is_idempotent() {
    let dir = lute_scratch::ScratchDir::named("tag");
    let f = dir.join("scene.lute");
    std::fs::write(
        &f,
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n",
    )
    .unwrap();
    let out = Command::new(BIN)
        .args(["tag", f.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let after = std::fs::read_to_string(&f).unwrap();
    // Pin the exact 0.1.0 rewrite shape (Task 9a): `code` is inserted as
    // `{code="…"}` BETWEEN the speaker ident and the second colon — not merely
    // present somewhere. A tagger that placed the code in the wrong slot (or
    // reordered/dropped other attrs) would fail this, unlike a bare substring.
    assert!(
        after.contains("@narrator{code=\"0010\"}: hi"),
        "expected `@narrator{{code=\"0010\"}}: hi`, got:\n{after}"
    );
    assert_eq!(
        after,
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator{code=\"0010\"}: hi\n",
        "full file must match the @speaker{{code}} rewrite exactly"
    );
    // idempotent: second run changes nothing
    let out2 = Command::new(BIN)
        .args(["tag", f.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out2.status.success());
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        after,
        "second tag run must be a no-op"
    );
}

/// dsl 0.22.0 §13: `lute tag <dir>` tags every `.lute` file under the
/// directory, recursively and in sorted order, naming each file it changed
/// and leaving already-tagged files untouched; non-`.lute` files are ignored.
#[test]
fn tag_walks_a_directory_recursively_in_sorted_order() {
    let dir = lute_scratch::ScratchDir::named("tag-dir");
    let scene = |line: &str| format!("---\nkind: scene\nid: s\n---\n## Shot 1.\n{line}\n");
    std::fs::create_dir_all(dir.join("scenes/talk")).unwrap();
    std::fs::write(dir.join("scenes/talk/b.lute"), scene("@ann: b")).unwrap();
    std::fs::write(dir.join("scenes/a.lute"), scene("@ann: a")).unwrap();
    let tagged = scene("@ann{code=\"0010\"}: done");
    std::fs::write(dir.join("scenes/done.lute"), &tagged).unwrap();
    std::fs::write(dir.join("scenes/notes.txt"), "@ann: not lute\n").unwrap();

    let out = Command::new(BIN)
        .args(["tag", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let a = dir.join("scenes/a.lute").display().to_string();
    let b = dir.join("scenes/talk/b.lute").display().to_string();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            format!("lute: {a}: tagged 1 line(s)").as_str(),
            format!("lute: {b}: tagged 1 line(s)").as_str(),
            "lute: tagged 2 line(s) in 2 of 3 file(s)",
        ],
        "{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("scenes/talk/b.lute")).unwrap(),
        scene("@ann{code=\"0010\"}: b")
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("scenes/done.lute")).unwrap(),
        tagged
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("scenes/notes.txt")).unwrap(),
        "@ann: not lute\n"
    );
}

/// A refused file in a tree does not stop the walk: `--renumber --commit`
/// renumbers the
/// draft and refuses the `codesLocked:` one, and the exit code reports the
/// refusal.
#[test]
fn tag_renumber_commit_over_a_directory_continues_past_a_refusal() {
    let dir = lute_scratch::ScratchDir::named("tag-dir-force");
    let draft = "---\nkind: scene\nid: d\n---\n## Shot 1.\n@ann{code=\"0050\"}: one\n";
    let locked =
        "---\nkind: scene\nid: l\ncodesLocked: true\n---\n## Shot 1.\n@ann{code=\"0050\"}: one\n";
    std::fs::write(dir.join("a-locked.lute"), locked).unwrap();
    std::fs::write(dir.join("b-draft.lute"), draft).unwrap();

    let out = Command::new(BIN)
        .args(["tag", "--renumber", "--commit", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("codesLocked"),
        "{out:?}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("a-locked.lute")).unwrap(),
        locked
    );
    assert!(
        std::fs::read_to_string(dir.join("b-draft.lute"))
            .unwrap()
            .contains("@ann{code=\"0010\"}: one"),
        "the draft after the refused file is still renumbered"
    );
}

/// `lute fix <dir>` migrates every `.lute` file under the directory.
#[test]
fn fix_walks_a_directory_recursively() {
    let dir = lute_scratch::ScratchDir::named("fix-dir");
    std::fs::create_dir_all(dir.join("nested")).unwrap();
    let legacy = "---\nkind: scene\nid: s\n---\n## Shot 1.\n:line[ann]: hi\n";
    std::fs::write(dir.join("nested/old.lute"), legacy).unwrap();
    std::fs::write(
        dir.join("new.lute"),
        "---\nkind: scene\nid: t\n---\n## Shot 1.\n@ann: hi\n",
    )
    .unwrap();

    let out = Command::new(BIN)
        .args(["fix", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        std::fs::read_to_string(dir.join("nested/old.lute")).unwrap(),
        "---\nkind: scene\nid: s\n---\n## Shot 1.\n@ann: hi\n"
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).ends_with("in 1 of 2 file(s)\n"),
        "{out:?}"
    );
}

/// `tag`, `fix` and `fmt` go on past a file they cannot write and answer
/// `OUTPUT_FAILED` with their report, in which only a written file is
/// changed.
#[test]
fn a_failed_write_is_answered_with_the_files_that_were_written() {
    for command in ["tag", "fix", "fmt"] {
        let dir = lute_scratch::ScratchDir::named("write-fails");
        let files = ["a.lute", "b.lute", "c.lute"].map(|name| dir.join(name));
        // Untagged, behind on its stamp and not in canonical form: each
        // command has something to write.
        let originals = ["a", "b", "c"].map(|id| {
            format!(
                "---\nkind: scene\nid: {id}\nluteVersion: \"0.1.0\"\n---\n## Shot 1.\n@ann: hi  \n"
            )
        });
        for (file, original) in files.iter().zip(&originals) {
            std::fs::write(file, original).unwrap();
        }
        if !deny_writes(&files[1]) {
            return;
        }
        let out = Command::new(BIN)
            .args([command, ".", "--json"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{command}: {out:?}");
        let answer = support::answer(&out);
        assert_eq!(answer["error"]["code"], "OUTPUT_FAILED", "{answer}");
        assert_eq!(answer["error"]["x-lute"]["path"], "./b.lute", "{answer}");
        assert_eq!(answer["data"]["applied"], true, "{answer}");
        let rows: Vec<(&str, bool)> = answer["data"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["path"].as_str().unwrap(),
                    row["changed"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [("./a.lute", true), ("./b.lute", false), ("./c.lute", true)],
            "{answer}"
        );
        for ((file, original), written) in files.iter().zip(&originals).zip([true, false, true]) {
            let now = std::fs::read_to_string(file).unwrap();
            assert_eq!(now != *original, written, "{command}: {}", file.display());
        }
    }
}

/// Make `path` read-only; `false` when this user writes it anyway (root), so
/// that no write of it can be made to fail.
fn deny_writes(path: &Path) -> bool {
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(path, permissions).unwrap();
    std::fs::OpenOptions::new().write(true).open(path).is_err()
}

/// The code of a directory the system refuses is that failure's own, not what
/// the operand holding it answers to.
#[cfg(unix)]
#[test]
fn a_refused_directory_under_the_operand_is_path_denied() {
    use std::os::unix::fs::PermissionsExt;
    let dir = lute_scratch::ScratchDir::named("walk-denied");
    let locked = dir.join("locked");
    std::fs::create_dir(&locked).unwrap();
    let allow = |mode: u32| {
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(0o000);
    // Root reads it anyway.
    if std::fs::read_dir(&locked).is_ok() {
        allow(0o755);
        return;
    }
    let outs = ["tag", "fix", "fmt"].map(|command| {
        Command::new(BIN)
            .args([command, ".", "--json"])
            .current_dir(&dir)
            .output()
            .unwrap()
    });
    // Restored before any assertion, so that the directory can be removed.
    allow(0o755);
    for out in outs {
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        let error = support::error(&out);
        assert_eq!(error["code"], "PATH_DENIED", "{error}");
    }
}

/// A text-mode command whose reader has gone away ends quietly, exit 1.
#[cfg(unix)]
#[test]
fn a_closed_stdout_ends_a_command_without_a_panic_message() {
    for args in [
        &["check", "a.lute"][..],
        &["lint", "a.lute"],
        &["doctor"],
        &["fix", "."],
        &["tag", "."],
    ] {
        let dir = lute_scratch::ScratchDir::named("closed-stdout");
        std::fs::write(
            dir.join("a.lute"),
            "---\nkind: scene\nid: a\nluteVersion: \"0.1.0\"\n---\n## Shot 1.\n@ann: hi\n",
        )
        .unwrap();
        // A pipe whose reader has exited.
        let mut reader = Command::new("true").stdin(Stdio::piped()).spawn().unwrap();
        let closed = reader.stdin.take().unwrap();
        reader.wait().unwrap();
        let out = Command::new(BIN)
            .args(args)
            .current_dir(&dir)
            .stdout(closed)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(!stderr.contains("panicked"), "{args:?}: {stderr}");
    }
}
