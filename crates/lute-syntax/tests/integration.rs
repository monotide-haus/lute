//! Every integration test of `lute-syntax`, as one binary: a file per crate root would
//! link the whole dependency graph once per file. Each `.rs` file beside this
//! one is a module here; `scripts/check-test-roots.py` fails on one that is not.

mod examples;
mod facts;
mod line_errors;
mod line_when;
mod match_else;
mod property;
mod set_shape;
