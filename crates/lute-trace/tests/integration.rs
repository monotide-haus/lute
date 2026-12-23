//! Every integration test of `lute-trace`, as one binary: a file per crate root would
//! link the whole dependency graph once per file. Each `.rs` file beside this
//! one is a module here; `scripts/check-test-roots.py` fails on one that is not.

mod bundle_beat;
mod derive;
mod end_directive;
mod lore;
mod mock;
mod party;
mod quarantine;
mod quest;
mod quest_structure;
mod walk;
