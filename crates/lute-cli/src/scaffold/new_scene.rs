//! `lute new scene`: a linear scene, or a beat validated against its project.

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use lute_load::build_input;

use super::beat_ladder::beat_ladder;
use super::create::{create, created};
use super::destination::Destination;
use super::document_ids::refuse_taken_id;
use super::names::{id_path, title_case, to_id};
use crate::envelope::{self, CliError};

/// Whether a beat on `on` (and `target`) answers something the project
/// declares, judged against the new scene's OWN resolution — the snapshot
/// and entity vocabulary `lute check` resolves for it (`crate::build_input`,
/// `fold_env`), so the scaffold cannot disagree with the checker. With no
/// declared occasion vocabulary (shape-only, dsl 0.21.0 §2) any occasion is
/// accepted. A targeted occasion needs `--target`: a scene without one
/// answers every target, which a new scene almost never means (T3-27). `Err`
/// is the refusal naming `--occasion` or `--target`.
fn validate_beat(path: &Path, root: &Path, on: &str, target: Option<&str>) -> Result<(), CliError> {
    let refused = |reason: &str| {
        format!(
            "lute new: {}; nothing was written",
            lute_core_span::plain_message(reason)
        )
    };
    let built = build_input(path, None, Some(root), None)?;
    let occasions = &built.input.snapshot().occasions;
    if occasions.is_empty() {
        return Ok(());
    }
    let Some(decl) = occasions.get(on) else {
        let declared: Vec<&str> = occasions.keys().map(String::as_str).collect();
        let hint = lute_manifest::suggest::did_you_mean(on, declared.iter().copied());
        return Err(CliError::usage(refused(&format!(
            "occasion `{on}` is not declared by the project's plugins{hint} (declared: {})",
            declared.join(", ")
        )))
        .with_argument("--occasion"));
    };
    match target {
        None if decl.target.takes_target() => {
            let example = match &decl.target {
                lute_manifest::schema::OccasionTarget::Domain { prefix, .. } => {
                    format!("{prefix}.<member>")
                }
                _ => "<target>".to_string(),
            };
            Err(CliError::missing(
                "--target",
                refused(&format!(
                    "occasion `{on}` is raised for a target, and a scene without `target:` would \
                     play for every one — pass `--target {example}`, the target this scene answers"
                )),
            ))
        }
        None => Ok(()),
        Some(t) if !decl.target.takes_target() => Err(CliError::conflict(
            "--target",
            refused(&format!(
                "occasion `{on}` is not raised for a target — drop `--target {}`",
                envelope::shown(t, "<TARGET>")
            )),
        )),
        Some(t) => {
            let (doc, _) = lute_syntax::parse(&built.input.text);
            let (folded, _, _) = lute_check::fold_env(&doc, &built.input);
            lute_check::occasion_target_ok(decl, t, &folded.env.rel_vocab.kinds)
                .map_err(|e| CliError::usage(refused(&e.to_string())).with_argument("--target"))
        }
    }
}

/// `lute new scene <name> [--occasion <occasion> [--target <target>]]`.
///
/// The scene lands at `<root>/scenes/` named after its id ([`id_path`];
/// `/` in the name nests it) with `id:` = [`to_id`] of the name
/// (`talk/mara-first` → `talk.maraFirst`, `isolde.night` → `isolde.night`).
/// With `--occasion` it is a beat answering that occasion (dsl 0.21.0 §3);
/// the occasion and target are validated against the project — a targeted
/// occasion needs `--target` — and the file, with any directory made for it,
/// is removed again when they do not resolve (exit `2`). Without `--occasion` it is a linear scene opening
/// on a `::bg`. `--occasion` always writes `on:`; when the occasion carries a
/// chain of the project's `chapters:`, it also says how to make the scene a
/// chapter instead (list it in the chain, drop `on:`).
pub(crate) fn new_scene(
    name: &str,
    dest: &Destination,
    on: Option<&str>,
    target: Option<&str>,
) -> ExitCode {
    let path = id_path(&dest.root.join("scenes"), name, "scene");
    let id = to_id(name, "scene");
    let title = title_case(name);
    if !path.exists()
        && let Err(code) = refuse_taken_id(dest, &id)
    {
        return code;
    }
    let head = dest.head("scene", &id, &title);
    let chapter = on.filter(|on| dest.defaults.chapters().iter().any(|c| c.on == *on));
    let target_line = target.map_or_else(String::new, |t| format!("target: {t}\n"));
    let raised_for = target.map_or_else(String::new, |t| format!(" for `{t}`"));
    let (front, body) = match on {
        Some(on) => {
            let mut front = format!(
                "# A beat: presented when the engine raises `{on}`. Add\n\
                 # `priority:`, `once:` (run | user | false | day | slot | week | season:<name>)\n\
                 # and `when:` as needed.\n\
                 on: {on}\n{target_line}"
            );
            if let Some((priority, why)) = beat_ladder(&dest.root, on, target).place(on) {
                front.push_str(&format!("priority: {priority}   # {why}\n"));
            }
            (
                front,
                format!(
                    "## {title}\n\n@narrator: What happens when `{on}` is raised{raised_for}. Replace this with your own lines.\n"
                ),
            )
        }
        None => (
            String::new(),
            format!(
                "## {title}\n\n::bg{{location=\"{id}\"}}\n@narrator: Replace this with your own lines.\n"
            ),
        ),
    };
    let depth = 1 + name.matches('/').count();
    let content = format!("{head}{front}{}---\n\n{body}", dest.uses(depth));
    // The directories `create` makes for the file, deepest first: a refused
    // beat takes them away with it.
    let made: Vec<&Path> = path
        .ancestors()
        .skip(1)
        .take_while(|a| !a.as_os_str().is_empty() && !a.exists())
        .collect();
    if let Err(code) = create(&path, &content) {
        return code;
    }
    // The beat is judged as the file it is: its `uses:` resolve against its
    // own directory.
    if let Some(Err(refusal)) = on.map(|on| validate_beat(&path, &dest.root, on, target)) {
        let _ = fs::remove_file(&path);
        for dir in made {
            let _ = fs::remove_dir(dir);
        }
        return envelope::fail(refusal);
    }
    let note = chapter.map(|on| {
        format!(
            "note: `{on}` carries a `chapters:` chain; to make `{id}` a chapter instead, add it \
             to that chain's `scenes:` in lute.project.yaml and drop its `on:`"
        )
    });
    created(
        "scene",
        &id,
        &path,
        &format!("check it with: lute check {}", path.display()),
        note.as_deref(),
    )
}
