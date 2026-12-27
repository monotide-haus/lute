//! `lute context`: the project-resolved authoring surface, as JSON or a
//! human outline.

mod node_query;
mod position;
mod query_outline;
mod surface;
mod surface_outline;
mod type_labels;

use std::path::Path;
use std::process::ExitCode;

use lute_check::fold_env;

use crate::cmd_constraints::ScriptSelection;
use crate::context;
use crate::envelope::{self, CliError, Outcome, outputs};
use crate::project::{note_project_diags, resolve_project};
use lute_load::{BuiltInput, build_input};
use node_query::run_task_context;
use surface::authoring_surface;
use surface_outline::context_outline;
pub(crate) use type_labels::attr_type_str;

/// The codes a `--node` / `--at` refusal is documented under.
const E_CONTEXT_TARGET: &str = "E-CONTEXT-TARGET";
const E_CONTEXT_POSITION: &str = "E-CONTEXT-POSITION";

/// `lute context`'s options (see [`crate::Command::Context`]).
pub(crate) struct ContextOptions<'a> {
    pub(crate) file: &'a Path,
    pub(crate) json: bool,
    pub(crate) providers: Option<&'a Path>,
    pub(crate) project: Option<&'a Path>,
    pub(crate) permission_profile: Option<&'a str>,
    pub(crate) node: Option<&'a str>,
    pub(crate) at: Option<&'a str>,
    pub(crate) max_items: usize,
    pub(crate) scripts: ScriptSelection<'a>,
}

/// Emit the project-resolved AUTHORING SURFACE for `file`: everything an AI
/// needs to WRITE valid Lute against THIS file's project — the resolved
/// directives/attrs/enums/asset-kinds/providers, the FOLDED state schema (author
/// `state:` ∪ `uses:` imports ∪ implicit `<branch>`/`<hub>` choice+visited slots
/// ∪ plugin-declared slots), the imported components, and the `capabilitySnapshot`
/// they were resolved under.
///
/// Reuses the SAME resolution `check`/`compile` use — `build_input` (project +
/// provider + import resolution) and `fold_env` (the folded schema) — so the
/// surface never diverges from what the checker validates against. It is a
/// capability QUERY, not validation: it emits the surface regardless of any
/// document diagnostics (`fold_env` is pure/total). Exit `0` on success, `1` on
/// a capability-resolution error, `2` when the file cannot be read.
pub(crate) fn run_context(opts: &ContextOptions<'_>) -> ExitCode {
    let ContextOptions {
        file,
        json,
        providers,
        project,
        permission_profile,
        node,
        at,
        max_items,
        ref scripts,
    } = *opts;
    if let Err(error) = scripts.require_scripts() {
        return envelope::fail(error);
    }
    if node.is_some() || at.is_some() {
        return run_task_context(
            file,
            json,
            providers,
            project,
            permission_profile,
            node,
            at,
            max_items,
            scripts,
        );
    }
    run_authoring_context(file, json, providers, project, permission_profile)
}

fn run_authoring_context(
    file: &Path,
    json: bool,
    providers: Option<&Path>,
    project: Option<&Path>,
    permission_profile: Option<&str>,
) -> ExitCode {
    // FS-F2: the same project `lute check` resolves the file against.
    let project = resolve_project(file, project);
    let built = match build_input(file, providers, project.as_deref(), permission_profile) {
        Ok(built) => built,
        Err(e) => return envelope::fail(e.into()),
    };
    note_project_diags(&built);
    let BuiltInput {
        input,
        resolve_error,
        ..
    } = built;
    // plugin 0.0.2 §2: an `E-` capability-resolution diagnostic (bad plugin
    // option, missing active plugin, bad identity template) is a build-failing
    // error; it printed above, and it MUST gate here or it would pass silently.
    if resolve_error {
        return ExitCode::from(1);
    }
    // Parse + fold exactly as `compile` does (minus codegen): the folded env's
    // `.state` is the document's valid readable/writable state surface. No CEL
    // fill is needed — the schema fold reads structural ids/attrs, not CEL slots.
    let (doc, _) = lute_syntax::parse(&input.text);
    let (folded, _, _) = fold_env(&doc, &input);
    // The ACTUAL implicit choice slots (`scene.choices.<branchId|hubId>`): reuse
    // compile's own discriminator so the surface's enum domains match the compiled
    // state table byte-for-byte (choice ids ∪ `unset`) — no divergence. The set is
    // expansion-invariant, so the raw parsed `doc` yields the same paths.
    let branch_paths = lute_compile::collect_branch_paths(&doc);
    // The reserved quest paths this document REFERENCES (any CEL slot) —
    // `lute-trace`'s own walk, the one `trace --state` admits by — joined in
    // `extend_surface` with every reserved path of every declared quest.
    let reserved_quest_paths = lute_trace::collect_referenced_reserved_quest_paths(&doc);
    let mut surface = authoring_surface(
        &input,
        &folded.env.state,
        &folded.env.rel_vocab,
        &branch_paths,
        &folded.domains,
    );
    // dsl 0.22.0 §13: defs, built-in directives, project ids; dsl 0.27.0:
    // beat / quest keys, clock, terminal, seasons, the manifest's chapters.
    context::extend_surface(
        &mut surface,
        &folded,
        &input,
        &reserved_quest_paths,
        file,
        project.as_deref(),
    );
    if json {
        envelope::emit_report(&outputs::SURFACE, Outcome::Success, &surface)
    } else {
        envelope::emit_text(&context_outline(&surface), Outcome::Success)
    }
}

/// Refuse a `--node` / `--at` query. `error.code` is `INPUT_INVALID`, as for
/// any refused argument; `code`, the diagnostic documented for the refusal, is
/// in `message` and in `error.x-lute.diagnostics`.
fn refuse_query(argument: &str, code: &str, message: String) -> ExitCode {
    envelope::fail(
        CliError::usage(message)
            .with_argument(argument)
            .with_extra("diagnostics", serde_json::json!([{ "code": code }])),
    )
}

fn refuse_position(detail: &str) -> ExitCode {
    refuse_query(
        "--at",
        E_CONTEXT_POSITION,
        format!("lute: context position refused: {E_CONTEXT_POSITION} {detail}"),
    )
}
