//! Every integration test of `lute-compile`, as one binary: a file per crate root would
//! link the whole dependency graph once per file. Each `.rs` file beside this
//! one is a module here; `scripts/check-test-roots.py` fails on one that is not.

mod address;
mod compile;
mod component_code_backfill;
mod component_fold;
mod component_inject;
mod component_string_param;
mod components;
mod e2e;
mod end_cmd;
mod expr_eval;
mod flatten;
mod flow_loops;
mod hub_head;
mod index_defs;
mod inject;
mod into;
mod ir_golden;
mod loops_across_sections;
mod menu_text;
mod permissions;
mod round_trip;
mod semantics;
mod stamp_attrs;
mod streaming;
mod surface;
mod timeline;
mod unstamped;
mod when_sugar;
