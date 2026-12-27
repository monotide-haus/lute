//! `lute new quest`.

use std::process::ExitCode;

use lute_check::ident_from_name;

use super::create::{create, created};
use super::destination::Destination;
use super::document_ids::{first_scene_id, refuse_taken_id};
use super::names::{id_path, title_case, to_id};

/// `lute new quest <name> [--start]`.
///
/// Heads like `lute new scene` — the same `uses:` of the project's shared
/// schemas (round-5 FS-F11), no state of its own. Its one objective is done
/// once the player has seen the project's first scene (`visited(…)`), a
/// placeholder the comment tells the author to replace; only where the
/// project has no scene yet does it fall back to a self-contained progress
/// counter, since nothing else is there to read. Accept-driven by default —
/// no `start`, so the quest stays inactive until content runs
/// `::accept{quest="<ident>"}`, the shape quest-heavy games start from;
/// `--start` scaffolds the auto-starting `start="true"` form instead. The
/// quest id is [`ident_from_name`] of the name (a single identifier, as
/// `quest.<id>.state` needs); the document id (dsl 0.19.0 §2.1) is
/// [`to_id`] of the name, as typed — no prefix — and the file is named
/// after it ([`id_path`]).
pub(crate) fn new_quest(name: &str, dest: &Destination, start: bool) -> ExitCode {
    let path = id_path(&dest.root.join("quests"), name, "quest");
    let ident = ident_from_name(name, "quest");
    let title = title_case(name);
    let (lifecycle, start_attr) = if start {
        (
            "// `start=\"true\"`: active from the first moment of play.\n",
            " start=\"true\"",
        )
    } else {
        (
            "// Accept-driven: inactive until a scene or a lore `<beat>` runs\n\
             // ::accept{quest=\"IDENT\"} (a lore `<entry>` cannot) — add that where the\n\
             // player takes the quest on.\n",
            "",
        )
    };
    let lifecycle = lifecycle.replace("IDENT", &ident);
    let doc_id = to_id(name, "quest");
    if !path.exists()
        && let Err(code) = refuse_taken_id(dest, &doc_id)
    {
        return code;
    }
    let mut content = dest.head("quest", &doc_id, &title);
    content.push_str(&dest.uses(1 + name.matches('/').count()));
    // The counter fallback reads only run state, so the quest says it is
    // run-tier (`W-QUEST-TIER-IMPLICIT`); a `visited(…)` objective is no
    // tier evidence either way and keeps the project's default.
    let (note, done, tier_attr) = match first_scene_id(dest) {
        Some(scene) => (
            "  // Replace `done` with what finishes this step: a path from the shared\n  \
             // schema, a fact (`holds(…)`), or the scene that ends it (`visited(…)`).\n"
                .to_string(),
            format!("visited('{scene}')"),
            "",
        ),
        None => {
            let progress = format!("run.{ident}Progress");
            content.push_str(&format!(
                "# No scene to read yet: a progress counter a scene bumps with\n\
                 # `::set{{ {progress} += 1 }}`. Move it into the shared schema\n\
                 # once the project has one.\n\
                 state:\n  {progress}: {{ type: int, default: 0 }}\n"
            ));
            (String::new(), format!("{progress} >= 1"), " tier=\"run\"")
        }
    };
    content.push_str(&format!(
        "---\n\n{lifecycle}<quest id=\"{ident}\" title=\"{title}\"{tier_attr}{start_attr}>\n\
         {note}  <objective id=\"begin\" title=\"Make progress\" done=\"{done}\"/>\n</quest>\n"
    ));
    if let Err(code) = create(&path, &content) {
        return code;
    }
    created(
        "quest",
        &doc_id,
        &path,
        &format!("check it with: lute check {}", path.display()),
        None,
    )
}
