//! Every integration test of `lute-model`, as one binary: a file per crate root would
//! link the whole dependency graph once per file. Each `.rs` file beside this
//! one is a module here; `scripts/check-test-roots.py` fails on one that is not.

mod diff;
mod identity_require_stable;
mod impact_closure;
mod memo;
mod patch;
mod reconcile_idempotent;
