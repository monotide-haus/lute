//! The document ids a project already declares.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use lute_load::manifest_context;

use super::destination::Destination;
use crate::envelope::{self, CliError};

/// Every `.lute` document of the project `dest`, parsed only (like `lute
/// context`'s ids); empty outside a project.
fn project_docs(dest: &Destination) -> Vec<(PathBuf, lute_syntax::ast::Document)> {
    if !dest.in_project {
        return Vec::new();
    }
    crate::find_lute_files(&dest.root)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok()?;
            Some((path, lute_syntax::parse(&text).0))
        })
        .collect()
}

/// The alphabetically first scene id in the project `dest`, `None` outside
/// a project or before its first scene.
pub(crate) fn first_scene_id(dest: &Destination) -> Option<String> {
    let snapshot = manifest_context(&dest.root).map_or_else(
        |_| lute_manifest::core::load_core_snapshot(),
        |context| context.snapshot,
    );
    let owned = lute_check::ProjectDocs::parse(project_docs(dest), &snapshot);
    let views = owned.views();
    lute_check::connectivity::scene_key_set(&views)
        .into_keys()
        .next()
}

/// Refuse (exit `2`, nothing written) a new document whose `id` a scene,
/// quest or lore document of the project already declares: document ids are
/// one namespace, so the new file would fail `lute check --project` at once.
pub(crate) fn refuse_taken_id(dest: &Destination, id: &str) -> Result<(), ExitCode> {
    let snapshot = manifest_context(&dest.root).map_or_else(
        |_| lute_manifest::core::load_core_snapshot(),
        |context| context.snapshot,
    );
    let owned = lute_check::ProjectDocs::parse(project_docs(dest), &snapshot);
    let views = owned.views();
    let taken = lute_check::connectivity::scene_key_set(&views)
        .remove(id)
        .and_then(|sites| sites.into_iter().next().map(|(path, _)| path))
        .or_else(|| {
            views
                .iter()
                .find(|item| lute_check::connectivity::bundle_id(item.meta).as_deref() == Some(id))
                .map(|item| item.path.to_path_buf())
        });
    let Some(path) = taken else {
        return Ok(());
    };
    let shown = path.strip_prefix(&dest.root).unwrap_or(&path);
    Err(envelope::fail(
        CliError::usage(format!(
            "lute new: `{}` already declares `id: {id}` — scenes, quests and lore share one set \
             of document ids; pick another name; nothing was written",
            shown.display()
        ))
        .with_argument("NAME"),
    ))
}
