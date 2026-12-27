//! `lute new`: check the flags, find the project and dispatch on the kind.

use std::path::Path;
use std::process::ExitCode;

use super::destination::{Destination, nested_hint};
use super::new_lore::new_lore;
use super::new_quest::new_quest;
use super::new_scene::new_scene;
use super::new_schema::new_schema;
use crate::envelope::{self, CliError};

/// Scaffold one new document into a project. See [`crate::Command::New`].
///
/// Kinds `scene`/`quest`/`lore`/`schema`; `--occasion` on a non-scene,
/// `--target` without `--occasion`, or `--start` on a non-quest is refused
/// (exit `2`), and an unknown kind is a defect. Refuses to overwrite an existing
/// target (exit `2`). A `dir` inside a project but not its root is refused
/// (exit `2`, nothing written) with the `<sub>/<name>` spelling to use:
/// `--project` names the project, and writing to `<root>/scenes/<name>` when
/// the author pointed at `scenes/talk/` would land the document somewhere
/// they did not ask for. Outside a project (no `lute.project.yaml` at or
/// above `dir`) it says so — and refuses `--occasion`, since no occasion is
/// declared there for the beat to answer.
pub fn run_new(
    kind: &str,
    name: &str,
    project: Option<&Path>,
    on: Option<&str>,
    target: Option<&str>,
    start: bool,
) -> ExitCode {
    if !matches!(kind, "scene" | "quest" | "lore" | "schema") {
        return envelope::fail(CliError::internal(format!(
            "lute new: unknown kind `{kind}` (expected `scene`, `quest`, `lore`, or `schema`)"
        )));
    }
    if let (Some(_), false) = (on, kind == "scene") {
        return envelope::fail(CliError::conflict(
            "--occasion",
            format!("lute new: `--occasion` makes a scene a beat; a {kind} takes no `--occasion`"),
        ));
    }
    if let (Some(t), None) = (target, on) {
        let t = envelope::shown(t, "<TARGET>");
        return envelope::fail(CliError::missing(
            "--occasion",
            format!(
                "lute new: `--target {t}` names the target a beat answers for; pass the occasion \
                 too, `--occasion <OCCASION> --target {t}`"
            ),
        ));
    }
    if start && kind != "quest" {
        return envelope::fail(CliError::conflict(
            "--start",
            format!("lute new: `--start` makes a quest auto-start; a {kind} takes no `--start`"),
        ));
    }
    // `--project` names the project explicitly (and a non-root directory is
    // refused); otherwise the nearest `lute.project.yaml` at or above the
    // current directory is the project, and with none the document is
    // written self-contained into the current directory (0.48.0 §2.1).
    let given = project.is_some();
    let discovered = if given {
        None
    } else {
        crate::project::discover_project_from_cwd()
    };
    let dir = project.or(discovered.as_deref()).unwrap_or(Path::new("."));
    let dest = match Destination::find(dir) {
        Ok(dest) => dest,
        Err(root) => {
            return envelope::fail(
                CliError::usage(nested_hint(kind, name, dir, &root)).with_argument("--project"),
            );
        }
    };
    if !dest.in_project {
        if let Some(on) = on {
            let dir = dir.display().to_string();
            return envelope::fail(
                CliError::usage(format!(
                    "lute new: `{}` is not inside a Lute project (no lute.project.yaml at or \
                     above it), so no occasion `{}` is declared for a beat to answer — create \
                     one with `lute init --template beats <dir>`",
                    envelope::shown(&dir, "<DIR>"),
                    envelope::shown(on, "<OCCASION>")
                ))
                .with_argument("--occasion"),
            );
        }
        eprintln!(
            "lute new: note: `{}` is not inside a Lute project (no lute.project.yaml at or above \
             it) — writing a self-contained document; `lute init <dir>` creates a project",
            dir.display()
        );
    }
    match kind {
        "scene" => new_scene(name, &dest, on, target),
        "quest" => new_quest(name, &dest, start),
        "lore" => new_lore(name, &dest),
        _ => new_schema(name, &dest),
    }
}
