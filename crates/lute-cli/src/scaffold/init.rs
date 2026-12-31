//! `lute init`: write a template into a new project directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::beats::beats_files;
use super::blocker;
use super::investigation::investigation_files;
use super::minimal::minimal_files;
use crate::envelope::{self, CliError, Outcome, emit_report, outputs};

/// Scaffold a new project directory. See [`crate::Command::Init`].
///
/// `dir` defaults to `.`. Refuses (exit `2`, nothing written) an unknown
/// template, or when any file the template would write already exists or a
/// file stands where one of its directories goes, naming it. Otherwise creates
/// the directory tree and every template file, then prints a friendly summary
/// or, with `--json`, answers `{dir, template, files}`. Exit `0` on success,
/// `1` when a directory or file cannot be written.
pub fn run_init(dir: Option<&Path>, template: Option<&str>) -> ExitCode {
    let dir = dir.unwrap_or(Path::new("."));
    let template = template.unwrap_or("minimal");
    let files = match template {
        "minimal" => minimal_files(),
        "investigation" => investigation_files(),
        "beats" => beats_files(),
        other => {
            let message = format!(
                "lute init: unknown template `{}` (expected `minimal`, `investigation`, or `beats`)",
                envelope::shown(other, "<NAME>")
            );
            let expected = ["minimal", "investigation", "beats"].map(str::to_string);
            return envelope::fail(
                CliError::usage(message)
                    .with_argument("--template")
                    .with_expected(expected.into()),
            );
        }
    };

    // A file where a directory is needed would fail halfway; refuse first.
    for file in &files {
        let target = dir.join(file.rel);
        if let Some(blocker) = blocker(&target) {
            return envelope::fail(CliError::exists(
                blocker,
                format!(
                    "lute init: `{}` exists and is not a directory, so `{}` cannot be created — \
                     refusing (nothing was written)",
                    blocker.display(),
                    target.display()
                ),
            ));
        }
    }

    // Refuse to clobber: every file the template would write must be new.
    let existing: Vec<PathBuf> = files
        .iter()
        .map(|file| dir.join(file.rel))
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .collect();
    if !existing.is_empty() {
        let manifest = dir.join("lute.project.yaml");
        let message = if existing.contains(&manifest) {
            format!(
                "lute init: `{}` already contains a lute.project.yaml — refusing to overwrite",
                dir.display()
            )
        } else {
            let names: Vec<String> = existing
                .iter()
                .map(|path| format!("`{}`", path.display()))
                .collect();
            format!(
                "lute init: {} already {} — refusing to overwrite (nothing was written)",
                names.join(", "),
                if names.len() == 1 { "exists" } else { "exist" }
            )
        };
        return envelope::fail(CliError::exists(&existing[0], message));
    }

    for file in &files {
        let path = dir.join(file.rel);
        if let Some(parent) = path.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            let e = lute_manifest::io_reason(&e);
            return envelope::fail(CliError::output(
                parent,
                format!("lute init: cannot create `{}`: {e}", parent.display()),
            ));
        }
        if let Err(e) = fs::write(&path, &file.content) {
            let e = lute_manifest::io_reason(&e);
            return envelope::fail(CliError::output(
                &path,
                format!("lute init: cannot write `{}`: {e}", path.display()),
            ));
        }
    }

    if envelope::json_mode() {
        return emit_report(
            &outputs::INIT,
            Outcome::Success,
            &serde_json::json!({
                "dir": dir.display().to_string(),
                "template": template,
                "files": files
                    .iter()
                    .map(|file| dir.join(file.rel).display().to_string())
                    .collect::<Vec<_>>(),
            }),
        );
    }
    let d = dir.display();
    println!("Initialized `{template}` Lute project at {d}");
    println!("  created {} file(s):", files.len());
    for file in &files {
        println!("    {}", dir.join(file.rel).display());
    }
    println!("\nNext steps:");
    println!("  lute check --project {d}");
    if files.iter().any(|f| f.rel.starts_with("tests/")) {
        println!("  lute test --project {d}");
    }
    let play = files.iter().find(|f| f.rel.starts_with("plays/"));
    if let Some(play) = play {
        println!(
            "  lute play --project {d} --script {}",
            dir.join(play.rel).display()
        );
        println!("  lute new scene <name> --occasion <occasion> --project {d}");
    } else {
        println!("  lute scenario graph --project {d}");
        println!("  lute new scene <name> --project {d}");
    }
    ExitCode::SUCCESS
}
