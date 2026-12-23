//! Every integration test of `lute-bench`, as one binary: a file per crate root would
//! link the whole dependency graph once per file. Each `.rs` file beside this
//! one is a module here; `scripts/check-test-roots.py` fails on one that is not.

mod contract;
mod flow_loops;
mod fold_equivalence;
mod lint_nodes;
