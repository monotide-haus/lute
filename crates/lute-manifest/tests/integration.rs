//! Every integration test of `lute-manifest`, as one binary: a file per crate root would
//! link the whole dependency graph once per file. Each `.rs` file beside this
//! one is a module here; `scripts/check-test-roots.py` fails on one that is not.

mod assemble;
mod loader;
mod plugin_validation;
mod project;
mod raises;
mod reward_attrs;
mod reward_effects;
mod stamp_surfaces;
mod tree_sitter_stamp;
