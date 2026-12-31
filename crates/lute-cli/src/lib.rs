//! The binary (`src/main.rs`) only calls [`run`]; the library exists so the
//! in-process benchmark (`lute-bench`) can drive the play runner ([`bench`]).
//!
//! Two subcommands, both thin shells over library code (arch: "`check()` is the
//! contract, not the LSP protocol" — the CLI adds argument parsing, file I/O, and
//! output formatting, and owns NO validation logic):
//!
//! - `lute check <file> [--json] [--providers <dir>]` — statically validate one
//!   `.lute` document against the built-in `lute.core` snapshot plus an optional
//!   pinned provider catalog. Exit `0` when clean, `1` when any `Error`-severity
//!   diagnostic is present (`CheckResult::ok`), `2` on an I/O failure. `--json`
//!   prints the serialized [`CheckResult`]; otherwise a human line per diagnostic.
//! - `lute check --project <dir> [--json] [--providers <dir>]` — recursively
//!   `check` every `*.lute` file under `<dir>` (deterministic sorted order),
//!   resolving EACH file's project root independently as its nearest
//!   ancestor directory containing a `lute.project.yaml` (bounded below by
//!   `<dir>` itself; falls back to `<dir>` when no ancestor has one) — so a
//!   `<dir>` containing nested subprojects checks each file against ITS OWN
//!   subproject, not the walk root. PLUS project-wide `<quest id>`
//!   uniqueness (dsl 0.2.0 §6.3), scoped PER RESOLVED PROJECT ROOT (two
//!   different subprojects declaring the same id is not a collision), for
//!   quest docs `check`'s own import-graph-scoped `E-QUEST-ID-DUP` (0.2.0
//!   F4) cannot see: two quest docs sharing an id with no `uses:`/`extends:`
//!   edge between them. ALSO, PER RESOLVED PROJECT ROOT, `W-QUEST-REF-UNKNOWN`
//!   (dsl 0.5.1 §1.4): every referenced reserved `quest.<id>.state` /
//!   `quest.<id>.objectives.<oid>.done` path across the root's docs must
//!   resolve to a quest (and objective) some quest doc in the root DEFINES —
//!   a WARNING (never flips the exit verdict) naming the referencing
//!   document and the unresolved path; single-file `lute check` has no
//!   project graph and never emits it. Exit `0` clean, `1` when any file has
//!   an `Error` or any resolved root's quest-id pass finds a collision, `2`
//!   on an I/O failure. `--json` prints a structured report (per-file
//!   `CheckResult`s + the project-wide diagnostics); otherwise per-file
//!   human lines plus a project-wide section.
//! - `lute catalog refresh --providers <dir>` — re-stamp every pinned provider snapshot in
//!   `<dir>` against the current `capabilitySnapshot` and clear its `stale` flag,
//!   rewriting each file in the flat on-disk format `ProviderSet::load` reads
//!   (plugin §10; "an explicit `catalog refresh` precedes a build"). Correctness
//!   never depends on a live/remote catalog — refresh only canonicalizes and
//!   re-stamps the already-pinned artifacts, so `refresh` then `load` round-trips.

pub use play::events;
use std::process::ExitCode;

use clap::Parser;

/// Append one formatted line to an output buffer — the EPIPE-safe
/// replacement for `println!` in a report that is written once through
/// [`write_stdout`] (T3-15: `println!` panics when the reader of a pipe goes
/// away, e.g. `lute scenario … | head`). Writing into a `String` cannot fail.
macro_rules! outln {
    ($out:expr) => {
        $out.push('\n')
    };
    ($out:expr, $($arg:tt)*) => {{
        use std::fmt::Write as _;
        let _ = writeln!($out, $($arg)*);
    }};
}

/// What the crate prints goes through [`envelope`]: text mode prints it, JSON
/// mode, whose stdout is one answer and whose stderr is empty, keeps it for
/// that answer. These four shadow the standard macros in every module below.
macro_rules! eprint {
    ($($arg:tt)*) => { $crate::envelope::note(format_args!($($arg)*)) };
}
macro_rules! eprintln {
    ($($arg:tt)*) => { $crate::envelope::note(format_args!("{}\n", format_args!($($arg)*))) };
}
macro_rules! print {
    ($($arg:tt)*) => { $crate::envelope::say(format_args!($($arg)*)) };
}
macro_rules! println {
    ($($arg:tt)*) => { $crate::envelope::say(format_args!("{}\n", format_args!($($arg)*))) };
}

mod beats_cmd;
pub mod bench;
mod bindings;
mod bundle;
mod cli;
mod cmd_catalog;
mod cmd_check;
mod cmd_check_project;
mod cmd_compile;
mod cmd_constraints;
mod cmd_context;
mod cmd_diff;
mod cmd_expr;
mod cmd_fmt;
mod cmd_impact;
mod cmd_patch;
mod cmd_scenario;
mod cmd_schema;
mod cmd_trace;
mod cmd_version;
mod codes;
mod compile_all;
mod context;
#[cfg(test)]
mod differential_test;
mod doctor;
mod endings;
mod engine_matrix;
mod envelope;
mod explain;
mod knowledge;
mod lint;
mod loc;
mod lore_report;
mod manifests;
mod mockcheck;
mod output;
mod play;
mod play_expect;
mod plugin_origins;
mod project;
mod refs;
mod rewrite;
pub(crate) use engine_matrix::EngineMatrix;
mod runner;
mod scaffold;
mod scenario_fmt;
mod stream;
mod telemetry;
mod testcmd;

use cli::{CatalogCommand, Cli, Command, LocCommand, NewCommand};
use cmd_catalog::run_refresh;
use cmd_compile::dispatch_compile;
use cmd_constraints::{ScriptSelection, run_constraints};
use cmd_context::run_context;
use cmd_impact::run_impact;
use cmd_scenario::run_scenario;
use cmd_trace::run_trace;
use cmd_version::run_version;
use envelope::CliError;

// The shared surface the other modules reach as `crate::…`.
pub(crate) use cli::ScenarioCommand;
pub(crate) use cmd_context::attr_type_str;
pub(crate) use cmd_scenario::graph::{FactGraph, fact_edge_label, topo_layers, when_visited_hint};
pub(crate) use cmd_scenario::reach::{
    format_prereq, reach_evidence, reach_verdict_text, unanchored_quests,
};
pub(crate) use cmd_scenario::{
    NodeRef, node_ref_to_id, primary_node_ambiguity_note, resolve_node_ref,
};
pub(crate) use lute_load::BuiltInput;
pub(crate) use lute_model::ReconciledProject;
pub(crate) use lute_model::{RootScenario, node_cycle_degraded};
pub(crate) use output::{
    SeverityPolicy, cwd_relative, render_diagnostics, severity_str, write_stdout,
};
pub(crate) use project::{
    ByRoot, DocGroup, collect_project_docs, find_lute_files, parse_project_docs,
};

/// The `lute` command line: parse `std::env::args`, run the command, and
/// record the invocation in the local telemetry file (dsl 0.43.0 §6).
///
/// With `LUTE_STATS` in the environment (tooling only, spec 0.53.0 §3.7) it
/// prints one stderr line at exit: for `input-cache`, the work of every
/// [`lute_load::InputCache`] the command used, a project model's included,
/// `lute: stats: input-cache bases=<n> vocabs=<n> assemblies=<n>`; for
/// `project`, the project-wide passes it ran,
/// `lute: stats: project reconciliations=<n> scenarios=<n> fixpoints=<n>`. Any other
/// value prints nothing.
pub fn run() -> ExitCode {
    let started = std::time::Instant::now();
    let stats = std::env::var_os("LUTE_STATS");
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    envelope::begin(envelope::json_mode_in(&args));
    if envelope::json_mode() {
        // The answer names the panic; stderr stays empty.
        std::panic::set_hook(Box::new(|_| {}));
    }
    let ended = caught(|| dispatch(&args));
    let (code, ran) = match ended {
        Ended::Ran(code) => (code, true),
        Ended::Described(code) => (code, false),
    };
    let code = envelope::finish(code);
    // `std::`: a line the environment asks for, never part of the answer.
    match stats.as_ref().and_then(|value| value.to_str()) {
        Some("input-cache") => {
            std::eprintln!("lute: stats: input-cache {}", lute_load::dropped_stats());
        }
        Some("project") => {
            std::eprintln!("lute: stats: project {}", lute_model::project_work_stats());
        }
        _ => {}
    }
    // A refusal, and a command that only describes lute, has no effect: it
    // leaves no record either (dsl 0.54.0 §5).
    if ran && code != ExitCode::from(2) {
        telemetry::record(code, started.elapsed());
    }
    code
}

/// How an invocation ended.
enum Ended {
    /// A command ran, or was refused.
    Ran(ExitCode),
    /// It only described lute: `--help`, `--version`, `schema`.
    Described(ExitCode),
}

/// Run `command`; a panic is answered as the defect it is.
fn caught(command: impl FnOnce() -> Ended + std::panic::UnwindSafe) -> Ended {
    std::panic::catch_unwind(command)
        .unwrap_or_else(|panic| Ended::Ran(envelope::defect(panic_message(panic.as_ref()))))
}

/// The text a panic carries.
fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    let text = panic
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    format!("lute: internal error: {text}")
}

fn dispatch(args: &[std::ffi::OsString]) -> Ended {
    let cli = match Cli::try_parse_from(
        std::iter::once(std::ffi::OsString::from("lute")).chain(args.iter().cloned()),
    ) {
        Ok(cli) => cli,
        Err(err) => {
            let command = envelope::command_id_in(args);
            envelope::set_command(command.clone());
            if let Some(code) = explain_subcommand_typo() {
                // A refusal in JSON mode repeats no value.
                let code = if envelope::json_mode() {
                    "<CODE>"
                } else {
                    code.as_str()
                };
                return Ended::Ran(envelope::fail(
                    CliError::operation_not_found(
                        "",
                        format!(
                            "error: unrecognized subcommand 'explain'; did you mean `lute --explain {code}`?"
                        ),
                    )
                    .with_hint(format!("lute --explain {code}")),
                ));
            }
            if envelope::json_mode() {
                return Ended::Ran(envelope::fail(envelope::refusal_from_clap(
                    &err,
                    args,
                    command.as_deref(),
                )));
            }
            // What `err.exit()` does, minus the exit.
            let _ = err.print();
            let code = ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(2));
            return if envelope::is_display(&err) {
                Ended::Described(code)
            } else {
                Ended::Ran(code)
            };
        }
    };
    envelope::set_command(cli.command.as_ref().map(|c| c.id().to_string()));
    if let Some(code) = cli.explain {
        return Ended::Ran(codes::explain(code));
    }
    let unreadable = cli.command.as_ref().and_then(Command::ids_dir);
    if let Some(error) = unreadable.and_then(unreadable_dir) {
        return Ended::Ran(envelope::fail(error));
    }
    match cli.command {
        Some(command @ Command::Schema { .. }) => Ended::Described(run_command(command)),
        Some(command) => Ended::Ran(run_command(command)),
        // `arg_required_else_help` already answers a bare `lute`.
        None => Ended::Ran(envelope::fail(CliError::operation_required(
            "",
            "lute: the command line names no command",
        ))),
    }
}

/// The refusal of `dir`, an option's value, when it is no directory that can
/// be read.
fn unreadable_dir(dir: &std::path::Path) -> Option<CliError> {
    let error = std::fs::read_dir(dir).err()?;
    let reason = lute_manifest::io_reason(&error);
    let message = format!("lute: cannot read {}: {reason}", dir.display());
    Some(CliError::not_a_directory(dir, message))
}

fn run_command(command: Command) -> ExitCode {
    match command {
        Command::Check {
            files,
            project,
            providers,
            permission_profile,
            engine,
            wip,
            gate,
            json,
        } => cmd_check::run(
            &files,
            &cmd_check::CheckOptions {
                json: json.json,
                providers: providers.providers.as_deref(),
                project: project.project.as_deref(),
                permission_profile: permission_profile.permission_profile.as_deref(),
                engine: engine.as_deref(),
                wip,
                policy: &SeverityPolicy::new(&gate.deny, gate.deny_warnings),
            },
        ),
        Command::Impact {
            node,
            project,
            providers,
            json,
        } => match project_for("impact", &project) {
            Ok(dir) => run_impact(&dir, &node, json.json, providers.providers.as_deref()),
            Err(code) => code,
        },
        Command::Constraints {
            project,
            providers,
            script,
            all_scripts,
            json,
        } => match project_for("constraints", &project) {
            Ok(dir) => run_constraints(
                &dir,
                json.json,
                &script,
                all_scripts,
                providers.providers.as_deref(),
            ),
            Err(code) => code,
        },
        Command::Lint {
            path,
            project,
            providers,
            deny,
            deny_warnings,
            config,
            json,
        } => lint::run_lint(&lint::LintOptions {
            path: path.as_deref(),
            project: project.project.as_deref(),
            providers: providers.providers.as_deref(),
            json: json.json,
            deny: &deny,
            deny_warnings,
            config: config.as_deref(),
        }),
        Command::Compile {
            file,
            project,
            providers,
            permission_profile,
            output,
            locale_bundle,
            gate,
            json,
            stream,
        } => dispatch_compile(&cmd_compile::CompileOptions {
            file: file.as_deref(),
            json: json.json,
            providers: providers.providers.as_deref(),
            project: project.project.as_deref(),
            permission_profile: permission_profile.permission_profile.as_deref(),
            output: output.as_deref(),
            locale_bundle: locale_bundle.as_deref(),
            deny: &gate.deny,
            deny_warnings: gate.deny_warnings,
            stream,
        }),
        Command::Expr {
            cel,
            project,
            permission_profile,
            gate,
            json,
        } => cmd_expr::run_expr(&cmd_expr::ExprOptions {
            cel: &cel,
            project: project.project.as_deref(),
            permission_profile: permission_profile.permission_profile.as_deref(),
            policy: &SeverityPolicy::new(&gate.deny, gate.deny_warnings),
            // The condition may be any word: `lute expr --json`, with none,
            // must still be refused as JSON.
            json: json.json || envelope::json_mode(),
        }),
        Command::Fmt { paths, check, json } => cmd_fmt::run(&paths, check, json.json),
        Command::Diff {
            before,
            after,
            json,
        } => cmd_diff::run(&before, &after, json.json),
        Command::Patch {
            file,
            project,
            providers,
            permission_profile,
            dry_run,
            json,
        } => match project_for("patch", &project) {
            Ok(dir) => cmd_patch::run(
                &dir,
                &file,
                dry_run,
                json.json,
                &lute_model::ModelOptions {
                    providers: providers.providers,
                    permission_profile: permission_profile.permission_profile,
                    ..lute_model::ModelOptions::default()
                },
            ),
            Err(code) => code,
        },
        Command::Context {
            file,
            project,
            providers,
            permission_profile,
            node,
            at,
            max_items,
            script,
            all_scripts,
            json,
        } => run_context(&cmd_context::ContextOptions {
            file: &file,
            json: json.json,
            providers: providers.providers.as_deref(),
            project: project.project.as_deref(),
            permission_profile: permission_profile.permission_profile.as_deref(),
            node: node.as_deref(),
            at: at.as_deref(),
            max_items,
            scripts: ScriptSelection {
                scripts: &script,
                all: all_scripts,
                providers: providers.providers.as_deref(),
                permission_profile: permission_profile.permission_profile.as_deref(),
            },
        }),
        Command::Trace {
            file,
            project,
            providers,
            permission_profile,
            gate,
            state,
            fact,
            choice,
            event,
            accepted_quest,
            occasion,
            mock,
            json,
            entry,
            beat,
            no_derive,
            expand,
        } => run_trace(&cmd_trace::TraceOptions {
            file: &file,
            state,
            fact,
            choose: choice,
            event,
            accept: accepted_quest,
            occasion,
            mock: mock.as_deref(),
            json: json.json,
            providers: providers.providers.as_deref(),
            project: project.project.as_deref(),
            permission_profile: permission_profile.permission_profile.as_deref(),
            policy: &SeverityPolicy::new(&gate.deny, gate.deny_warnings),
            entry: entry.as_deref(),
            beat: beat.as_deref(),
            no_derive,
            expand,
        }),
        Command::Tag {
            paths,
            renumber,
            commit,
            check,
            json,
        } => rewrite::run_tag(&rewrite::TagOptions {
            paths: &paths,
            renumber,
            commit,
            check,
            json: json.json,
        }),
        Command::Fix { paths, check, json } => rewrite::run_fix(&paths, check, json.json),
        Command::Catalog(CatalogCommand::Refresh {
            project,
            providers,
            json,
        }) => run_refresh(
            project.project.as_deref(),
            providers.providers.as_deref(),
            json.json,
        ),
        Command::Init { dir, template, .. } => {
            scaffold::run_init(dir.as_deref(), template.as_deref())
        }
        Command::New(new) => {
            let (kind, name, project, occasion, target, start) = match &new {
                NewCommand::Scene {
                    name,
                    project,
                    occasion,
                    target,
                    ..
                } => (
                    "scene",
                    name,
                    project,
                    occasion.as_deref(),
                    target.as_deref(),
                    false,
                ),
                NewCommand::Quest {
                    name,
                    project,
                    start,
                    ..
                } => ("quest", name, project, None, None, *start),
                NewCommand::Lore { name, project, .. } => {
                    ("lore", name, project, None, None, false)
                }
                NewCommand::Schema { name, project, .. } => {
                    ("schema", name, project, None, None, false)
                }
            };
            scaffold::run_new(
                kind,
                name,
                project.project.as_deref(),
                occasion,
                target,
                start,
            )
        }
        Command::Lore { project, json } => match project_for("lore", &project) {
            Ok(dir) => lore_report::run_lore(&dir, json.json),
            Err(code) => code,
        },
        Command::Refs {
            project,
            attr,
            reward,
            json,
        } => match project_for("refs", &project) {
            Ok(dir) => refs::run_refs(&dir, &attr, &reward, json.json),
            Err(code) => code,
        },
        Command::Doctor {
            project,
            json,
            strict,
        } => {
            // With no project the current directory is scanned and the
            // missing manifest reported (0.48.0 §3.14).
            let dir = project
                .project
                .or_else(project::discover_project_from_cwd)
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            doctor::run_doctor(&dir, json.json, strict)
        }
        Command::Run {
            artifact,
            engine,
            mock,
            occasion,
            json,
            entry,
            beat,
            conditions_output,
        } => runner::run_artifact(runner::RunArtifactOptions {
            artifact: &artifact,
            engine: engine.as_deref(),
            mock: mock.as_deref(),
            occasions: occasion,
            json_out: json,
            entry: entry.as_deref(),
            beat: beat.as_deref(),
            conditions_output: conditions_output.as_deref(),
        }),
        Command::Play {
            project,
            providers,
            permission_profile,
            gate,
            script,
            engine,
            events,
            json,
            no_derive,
            derivation,
            ir,
            quiet,
            conditions_output,
        } => match project_for("play", &project) {
            Ok(dir) => play::run_play(&play::PlayOptions {
                dir: &dir,
                script: &script,
                engine: engine.as_deref(),
                events,
                json: json.json,
                no_derive,
                derivation: &derivation,
                ir,
                quiet,
                conditions_output: conditions_output.as_deref(),
                // dsl 0.50.0 §6.2: a simulation runs on native results, so
                // `play` gates on `--deny`/`--deny-warnings` only.
                build: play::Build {
                    providers: providers.providers.as_deref(),
                    permission_profile: permission_profile.permission_profile.as_deref(),
                    policy: SeverityPolicy::new(&gate.deny, gate.deny_warnings),
                },
            }),
            Err(code) => code,
        },
        Command::Test {
            paths,
            project,
            providers,
            permission_profile,
            gate,
            json,
            coverage,
            no_derive,
        } => match project_for("test", &project) {
            Ok(dir) => testcmd::run_test(&testcmd::TestOptions {
                project: &dir,
                paths: &paths,
                json: json.json,
                coverage,
                no_derive,
                // 0.52.0 §8.4: the discovery note only for a discovered
                // project.
                note: if project.project.is_some() {
                    testcmd::DiscoveryNote::Silent
                } else {
                    testcmd::DiscoveryNote::Announce
                },
                // dsl 0.50.0 §6.2: project levels never change what a
                // `.test.yaml` expectation observes, so `lute test` gates
                // on `--deny`/`--deny-warnings` only.
                build: play::Build {
                    providers: providers.providers.as_deref(),
                    permission_profile: permission_profile.permission_profile.as_deref(),
                    policy: SeverityPolicy::new(&gate.deny, gate.deny_warnings),
                },
            }),
            Err(code) => code,
        },
        Command::Loc(LocCommand::Export {
            project,
            format,
            output,
            json,
        }) => match project_for("loc export", &project) {
            Ok(dir) => loc::run_export(
                &dir,
                format.as_deref().unwrap_or("json"),
                output.as_deref(),
                json.json,
            ),
            Err(code) => code,
        },
        Command::Loc(LocCommand::Import {
            files,
            output,
            json,
        }) => loc::run_import(&files, output.as_deref(), json.json),
        Command::Loc(LocCommand::Report { project, json }) => {
            match project_for("loc report", &project) {
                Ok(dir) => loc::run_report(&dir, json.json),
                Err(code) => code,
            }
        }
        Command::Scenario {
            project,
            providers,
            format,
            json,
            facts,
            command,
        } => {
            if facts && command.is_some() {
                return envelope::fail(CliError::conflict(
                    "--facts",
                    "lute scenario: --facts applies to the graph view only; \
                         `reach`/`envelope`/`knowledge` already show a node's facts",
                ));
            }
            if json.json && format.is_some() {
                return envelope::fail(CliError::conflict(
                    "--format",
                    "lute scenario: --json prints the JSON report; --format selects a text \
                         rendering (`text` or `dot`) — pass one of them",
                ));
            }
            let id = match &command {
                None => "scenario",
                Some(cli::ScenarioCommand::Reach { .. }) => "scenario reach",
                Some(cli::ScenarioCommand::Envelope { .. }) => "scenario envelope",
                Some(cli::ScenarioCommand::Knowledge { .. }) => "scenario knowledge",
            };
            let dir = match project_for(id, &project) {
                Ok(dir) => dir,
                Err(code) => return code,
            };
            let providers = providers.providers.as_deref();
            match format.as_deref() {
                _ if json.json => scenario_fmt::run(&dir, providers, command, "json", facts),
                None | Some("text") => run_scenario(&dir, providers, command, facts),
                Some(fmt) => scenario_fmt::run(&dir, providers, command, fmt, facts),
            }
        }
        Command::Beats {
            project,
            occasion,
            target,
            json,
            expand,
        } => match project_for("beats", &project) {
            Ok(dir) => beats_cmd::run_beats(&dir, &occasion, &target, json.json, expand),
            Err(code) => code,
        },
        Command::Calendar {
            project,
            providers,
            permission_profile,
            gate,
            axis,
            occasion,
            occasion_axes,
            relation,
            target,
            script,
            until,
            where_,
            format,
            json,
        } => {
            if json.json && format.is_some() {
                return envelope::fail(CliError::conflict(
                    "--format",
                    "lute calendar: --json prints the JSON grid; --format selects a text \
                         rendering (`text` or `csv`) — pass one of them",
                ));
            }
            match project_for("calendar", &project) {
                Ok(dir) => play::calendar::run_calendar(
                    &dir,
                    &play::calendar::CalendarArgs {
                        axes: &axis,
                        occasions: &occasion,
                        occasion_axes: &occasion_axes,
                        relations: &relation,
                        targets: &target,
                        script: script.as_deref(),
                        until: until.as_deref(),
                        where_: where_.as_deref(),
                        json: json.json,
                        csv: format.as_deref() == Some("csv"),
                        build: play::Build {
                            providers: providers.providers.as_deref(),
                            permission_profile: permission_profile.permission_profile.as_deref(),
                            policy: SeverityPolicy::new(&gate.deny, gate.deny_warnings),
                        },
                    },
                ),
                Err(code) => code,
            }
        }
        Command::Version { json } => run_version(json.json),
        Command::Schema { path, json } => cmd_schema::run(&path, json.json),
    }
}

/// The project a directory command works on (0.48.0 §2.1): `--project`, else
/// the nearest `lute.project.yaml` at or above the current directory, else
/// the refusal naming `--project`.
fn project_for(command: &str, project: &cli::ProjectOpt) -> Result<std::path::PathBuf, ExitCode> {
    project::require_project(command, project.project.as_deref()).map_err(envelope::fail)
}

/// `lute explain E-FOO`: the diagnostic-code lookup is the `--explain` flag,
/// not a subcommand, and clap would otherwise suggest `play`. Returns the
/// code-shaped argument (`^[EWL]-[A-Z0-9-]+$`, any case) when the first
/// positional argument is `explain` and the next one looks like a code.
fn explain_subcommand_typo() -> Option<String> {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let at = args.iter().position(|a| !a.starts_with('-'))?;
    if args[at] != "explain" {
        return None;
    }
    let code = args.get(at + 1)?;
    let upper = code.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    let looks_like_code = bytes.len() > 2
        && matches!(bytes[0], b'E' | b'W' | b'L')
        && bytes[1] == b'-'
        && bytes[2..]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'-');
    looks_like_code.then(|| code.clone())
}

#[cfg(test)]
mod caught_tests {
    use super::*;

    /// A panic ends the run as a failed one with an answer to give, not as
    /// an abort (dsl 0.54.0 §2.3).
    #[test]
    fn a_panic_is_a_failed_run() {
        let ended = caught(|| panic!("a defect"));
        assert!(matches!(ended, Ended::Ran(code) if code == ExitCode::from(1)));
    }
}
