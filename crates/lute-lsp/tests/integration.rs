//! Every integration test of `lute-lsp`, as one binary: a file per crate root would
//! link the whole dependency graph once per file. Each `.rs` file beside this
//! one is a module here; `scripts/check-test-roots.py` fails on one that is not.

mod code_action;
mod divergence;
mod imported_related;
mod input_cache;
mod lint;
mod non_ascii;
mod stale;
mod version;
