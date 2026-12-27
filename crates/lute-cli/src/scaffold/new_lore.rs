//! `lute new lore`.

use std::process::ExitCode;

use lute_check::ident_from_name;

use super::create::{create, created};
use super::destination::Destination;
use super::document_ids::refuse_taken_id;
use super::names::{id_path, title_case, to_id};

/// `lute new lore <name>` (dsl 0.19.0 §2).
///
/// One `<entry>` whose id is [`ident_from_name`] of the name, attached to
/// `item.<ident>` as a `note`, with one content line; headed like `lute new
/// scene` (the same `uses:`, round-5 FS-F11). Entries live under `lore/`,
/// mirroring `quests/`, in a file named after the document id — [`to_id`]
/// of the name as typed, no prefix, like `lute new quest`'s.
pub(crate) fn new_lore(name: &str, dest: &Destination) -> ExitCode {
    let path = id_path(&dest.root.join("lore"), name, "entry");
    let ident = ident_from_name(name, "entry");
    let title = title_case(name);
    let doc_id = to_id(name, "entry");
    if !path.exists()
        && let Err(code) = refuse_taken_id(dest, &doc_id)
    {
        return code;
    }
    let mut content = dest.head("lore", &doc_id, &title);
    content.push_str(&format!(
        "\
# Each <entry> is text the engine looks up (an item description, a found
# note, a codex page). `target` names the engine-owned thing it belongs to;
# `::set`/`::assert` in a body apply on the first read only, after which
# `entry.<id>.read` is true.
{}---

<entry id=\"{ident}\" target=\"item.{ident}\" category=\"note\" title=\"{title}\">
  @narrator: A note about {title}. Replace this with your own text.
</entry>
",
        dest.uses(1 + name.matches('/').count())
    ));
    if let Err(code) = create(&path, &content) {
        return code;
    }
    created(
        "lore",
        &doc_id,
        &path,
        &format!("check it with: lute check {}", path.display()),
        None,
    )
}
