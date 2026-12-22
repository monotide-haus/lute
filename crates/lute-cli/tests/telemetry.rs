//! dsl 0.43.0 §6 (#92): local, opt-out telemetry — one record per command
//! that ran (exit 0 or 1) in the state directory, nothing but the specified
//! fields, none for a refusal, `--help`, `--version` or `schema`, off under
//! `LUTE_TELEMETRY=0` / `DO_NOT_TRACK`, and never visible in the command's
//! output or exit code.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn state_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("lute-telemetry-043-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `lute args` with telemetry on and its state under `dir`.
fn lute_recording(dir: &Path, args: &[&str], extra: &[(&str, &str)]) -> Output {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .env_remove("LUTE_TELEMETRY")
        .env_remove("DO_NOT_TRACK")
        .env("XDG_STATE_HOME", dir)
        .env("HOME", dir)
        .env("LOCALAPPDATA", dir);
    for (key, value) in extra {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn records(dir: &Path) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(dir.join("lute").join("telemetry.jsonl")) else {
        return Vec::new();
    };
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn the_repository_runs_its_own_binaries_opted_out() {
    // `.cargo/config.toml` `[env]` reaches every test process (and so every
    // `lute` it spawns) under both `cargo test` and `cargo nextest`.
    assert_eq!(std::env::var("LUTE_TELEMETRY").as_deref(), Ok("0"));
    let dir = state_dir("inherited");
    let out = Command::new(BIN)
        .args(["version"])
        .env("XDG_STATE_HOME", &dir)
        .env("HOME", &dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(records(&dir).is_empty());
}

#[test]
fn each_command_that_ran_appends_one_record_of_the_specified_fields() {
    let dir = state_dir("record");
    let project = lute_scratch::ScratchDir::named("argument-marker-project");
    std::fs::write(
        project.join("scene.lute"),
        "---\nkind: scene\ncharacter: hall\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@narrator: hi\n",
    )
    .unwrap();
    let broken = lute_scratch::ScratchDir::named("argument-marker-broken");
    let broken_file = broken.join("broken.lute");
    std::fs::write(
        &broken_file,
        "---\nkind: scene\ncharacter: hall\nseason: 1\nepisode: 1\n---\n## Shot 1.\n::set{run.nope = 1}\n",
    )
    .unwrap();
    let without = Command::new(BIN)
        .args(["version", "--json"])
        .output()
        .unwrap();
    let with = lute_recording(&dir, &["version", "--json"], &[]);
    assert_eq!(with.stdout, without.stdout, "recording changes no output");
    assert_eq!(with.stderr, without.stderr);
    let failed = lute_recording(
        &dir,
        &["check", "--json", broken_file.to_str().unwrap()],
        &[],
    );
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let nested = lute_recording(
        &dir,
        &[
            "scenario",
            "--project",
            project.to_str().unwrap(),
            "reach",
            "--node",
            "hall.s01ep01",
        ],
        &[],
    );
    assert_eq!(nested.status.code(), Some(0), "{nested:?}");

    let all = records(&dir);
    assert_eq!(all.len(), 3, "{all:?}");
    for record in &all {
        let mut keys: Vec<&str> = record
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["command", "durationMs", "exit", "json", "lute", "ts", "v"]
        );
        assert_eq!(record["v"], 1);
        assert_eq!(record["lute"], env!("CARGO_PKG_VERSION"));
        assert!(record["ts"].as_u64().unwrap() > 0);
        assert!(record["durationMs"].is_u64());
    }
    assert_eq!(
        (&all[0]["command"], &all[0]["json"], &all[0]["exit"]),
        (&"version".into(), &true.into(), &0.into())
    );
    assert_eq!(
        (&all[1]["command"], &all[1]["json"], &all[1]["exit"]),
        (&"check".into(), &true.into(), &1.into())
    );
    assert_eq!(
        (&all[2]["command"], &all[2]["json"], &all[2]["exit"]),
        (&"scenario reach".into(), &false.into(), &0.into())
    );
    let text = std::fs::read_to_string(dir.join("lute").join("telemetry.jsonl")).unwrap();
    assert!(
        !text.contains("argument-marker"),
        "no argument value is recorded: {text}"
    );
}

/// cli.failure.07: a refusal leaves no trace on disk.
#[test]
fn cli_failure_07_a_refusal_leaves_no_trace_and_a_success_records_one_line() {
    let dir = state_dir("no-trace");
    for (args, exit) in [
        (&["check", "--json", "no/such/file.lute"][..], 2),
        (&["check", "no/such/file.lute"][..], 2),
        (&["chek"][..], 2),
        (&["chek", "--json"][..], 2),
        (&["--help"][..], 0),
        (&["check", "--help"][..], 0),
        (&["--version"][..], 0),
        (&["schema"][..], 0),
        (&["schema", "check", "--json"][..], 0),
        (&["schema", "chek", "--json"][..], 2),
    ] {
        let out = lute_recording(&dir, args, &[]);
        assert_eq!(out.status.code(), Some(exit), "{args:?}: {out:?}");
        assert!(
            std::fs::read_dir(&dir).unwrap().next().is_none(),
            "{args:?} wrote to the state directory"
        );
    }
    let ran = lute_recording(&dir, &["version"], &[]);
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    let all = records(&dir);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["command"], "version");
    assert_eq!(all[0]["exit"], 0);
}

#[test]
fn opt_out_variables_record_nothing() {
    for env in [
        ("LUTE_TELEMETRY", "0"),
        ("LUTE_TELEMETRY", "off"),
        ("LUTE_TELEMETRY", "False"),
        ("DO_NOT_TRACK", "1"),
    ] {
        let dir = state_dir(&format!("optout-{}-{}", env.0, env.1));
        assert!(lute_recording(&dir, &["version"], &[env]).status.success());
        assert!(records(&dir).is_empty(), "{env:?}");
    }
}

#[test]
fn an_unwritable_state_directory_changes_nothing() {
    let dir = state_dir("unwritable");
    std::fs::write(dir.join("lute"), "a file where the directory would go").unwrap();
    let without = Command::new(BIN).args(["version"]).output().unwrap();
    let with = lute_recording(&dir, &["version"], &[]);
    assert_eq!(with.status.code(), without.status.code());
    assert_eq!(with.stdout, without.stdout);
    assert_eq!(with.stderr, without.stderr);
}

#[test]
fn concurrent_invocations_never_interleave_a_line() {
    let dir = state_dir("concurrent");
    let children: Vec<_> = (0..16)
        .map(|_| {
            Command::new(BIN)
                .args(["version", "--json"])
                .env_remove("LUTE_TELEMETRY")
                .env_remove("DO_NOT_TRACK")
                .env("XDG_STATE_HOME", &dir)
                .env("HOME", &dir)
                .spawn()
                .unwrap()
        })
        .collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(records(&dir).len(), 16);
}
