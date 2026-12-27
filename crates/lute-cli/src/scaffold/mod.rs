//! `lute init` / `lute new` — project and document scaffolding.
//!
//! Every generated artifact is designed to pass the checker CLEAN: `lute init`
//! output survives `lute check --project <dir>` (and the `beats` and
//! `investigation` templates' `lute test` and `lute play` as well), and `lute
//! new` output survives `lute check --project` of the project it lands in
//! (modulo the advisory an accept-driven `lute new quest` stub carries until
//! a scene `::accept`s it). Frontmatter stamps the
//! current [`lute_check::LUTE_LANG_VERSION`] unless the manifest's
//! `defaults:` already supplies `luteVersion:`, so no `W-LUTE-VERSION-STALE`
//! fires, and every read state path carries a `default:` so definite
//! assignment holds without a cross-scene envelope.

mod beat_ladder;
mod beats;
mod create;
mod destination;
mod document_ids;
mod init;
mod investigation;
mod minimal;
mod names;
mod new;
mod new_lore;
mod new_quest;
mod new_scene;
mod new_schema;
mod readme;
mod vocabulary;

use std::fs;
use std::path::Path;

pub use init::run_init;
pub use new::run_new;

/// One scaffolded file: a path RELATIVE to the target directory and its
/// verbatim contents.
struct File {
    rel: &'static str,
    content: String,
}

/// The file standing where a directory above `path` is needed, if any.
fn blocker(path: &Path) -> Option<&Path> {
    path.ancestors()
        .skip(1)
        .find(|a| fs::metadata(a).is_ok_and(|m| !m.is_dir()))
}
