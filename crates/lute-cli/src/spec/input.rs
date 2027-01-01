//! ATIP-0034 CLI input pipeline: argv validation, `--help`/`--version` JSON
//! refusals, relaxed parse, `--input <JSON|FILE|->` framing/merge/validation,
//! and rendering back to argv for the typed clap [`Cli`] handlers.

use std::ffi::OsString;
use std::process::ExitCode;
use std::sync::OnceLock;

use atip::help::Resolved;
use clap::{Arg, ArgAction, Command, Parser};
use serde_json::{Map, Value};

use crate::cli::Cli;
use crate::envelope::{self, CliError};

/// Outcome of reading and validating a CLI invocation before running it.
pub(crate) enum ParseOutcome {
    /// A regular CLI command parsed cleanly into the typed [`Cli`] tree.
    Command(Box<Cli>),
    /// The built-in `schema` operation with its validated ATIP input document.
    Schema {
        arguments: Map<String, Value>,
        json: bool,
    },
    /// Already answered and ready to exit without telemetry (`--help`, `--version`, bare `lute`).
    Described(ExitCode),
    /// Already answered as a refusal.
    Refused(ExitCode),
}

static RELAXED: OnceLock<Command> = OnceLock::new();

/// Read, frame, merge, validate, and parse `args` (argv without program name)
/// in ATIP-0034 §3.2 order.
pub(crate) fn read_and_parse(args: &[OsString]) -> ParseOutcome {
    let catalog = super::catalog();
    let json = envelope::json_mode();

    // 1. ATIP-0035 §1.2: `--help --json` / `-h --json` / `--version --json` / `-V --json`.
    if let Some(req) = atip::help::json_request(args) {
        if let Ok(resolved) = atip::help::resolve(catalog, &req.words) {
            set_resolved_command(&resolved);
        }
        let code = envelope::fail(CliError::from_atip(req.refusal(catalog, "lute")));
        return ParseOutcome::Refused(code);
    }

    // 2. Non-JSON display requests (`--help`, `-h`, `--version`, `-V`, or bare `lute`).
    if !json && is_text_display_request(args) {
        let full_argv = std::iter::once(OsString::from("lute")).chain(args.iter().cloned());
        if let Err(err) = super::cli_command().try_get_matches_from(full_argv)
            && (envelope::is_display(&err)
                || err.kind() == clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand)
        {
            let _ = err.print();
            let code = ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(2));
            return ParseOutcome::Described(code);
        }
    }

    // 3. ATIP-0033 §2.5: command word resolution and malformed argv checks before clap.
    let str_args: Vec<String> = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if let Some((resolved, error)) = atip::argv::argv_refusal(catalog, &str_args) {
        set_resolved_command(&resolved);
        let code = envelope::fail(CliError::from_atip(error));
        return ParseOutcome::Refused(code);
    }

    // 4. Relaxed parse: accepts missing required args, unvalidated custom values, and
    //    unvalidated constraints so `--input` framing/merge/validation runs in ATIP-0034 order.
    let relaxed = relaxed_command();
    let full_argv = std::iter::once(OsString::from("lute")).chain(args.iter().cloned());
    let matches = match relaxed.clone().try_get_matches_from(full_argv) {
        Ok(matches) => matches,
        Err(err) => {
            let command = envelope::command_id_in(args);
            envelope::set_command(command.clone());
            if let Some(op_id) = command.as_deref().map(|c| c.replace(' ', "."))
                && let Some(spec) = super::input_spec(&op_id)
                && let Some(framing) =
                    atip::input::framing_refusal(&spec, &str_args, &atip::Process)
            {
                let code = envelope::fail(CliError::from_atip(framing));
                return ParseOutcome::Refused(code);
            }
            if json {
                let code =
                    envelope::fail(envelope::refusal_from_clap(&err, args, command.as_deref()));
                return ParseOutcome::Refused(code);
            }
            let _ = err.print();
            let code = ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(2));
            return if envelope::is_display(&err) {
                ParseOutcome::Described(code)
            } else {
                ParseOutcome::Refused(code)
            };
        }
    };

    // 5. Resolve the leaf operation and run ATIP-0034 steps 1–5 (`atip::input::read`).
    let leaf = atip::help::leaf(relaxed, &matches);
    let operation = match atip::help::require_operation(catalog, &leaf.words) {
        Ok(op) => op,
        Err((resolved, error)) => {
            set_resolved_command(&resolved);
            let code = envelope::fail(CliError::from_atip(error));
            return ParseOutcome::Refused(code);
        }
    };
    let command_id = operation.replace('.', " ");
    envelope::set_command(Some(command_id.clone()));

    let Some(spec) = super::input_spec(&operation) else {
        let code = envelope::fail(CliError::internal(format!(
            "lute: internal error: operation `{operation}` missing from catalog"
        )));
        return ParseOutcome::Refused(code);
    };
    let received = match atip::input::read(&spec, leaf.command, leaf.matches, &atip::Process) {
        Ok(received) => received,
        Err(error) => {
            let code = envelope::fail(CliError::from_atip(error));
            return ParseOutcome::Refused(code);
        }
    };
    let request = match received {
        atip::Received::One(request) => request,
        atip::Received::Batch(_) => {
            let code = envelope::fail(CliError::from_atip(
                atip::Error::core(
                    "INPUT_INVALID",
                    "this operation takes one input document, not a batch",
                )
                .reason("BATCH_UNSUPPORTED")
                .field(""),
            ));
            return ParseOutcome::Refused(code);
        }
    };

    // 6. Built-in `schema` operation answers directly from the validated input document.
    if operation == "schema" {
        return ParseOutcome::Schema {
            arguments: request.arguments,
            json,
        };
    }

    // 7. Render the validated request back to argv for the strict typed `Cli` parser.
    let real_root = super::cli_command();
    let Some(real_leaf) = find_subcommand(&real_root, &leaf.words) else {
        let code = envelope::fail(CliError::internal(format!(
            "lute: internal error: command `{command_id}` missing from command tree"
        )));
        return ParseOutcome::Refused(code);
    };
    let rendered = render(real_leaf, &leaf.words, &request.carried(), json);
    let rendered_os: Vec<OsString> = rendered.iter().map(OsString::from).collect();
    let parse_argv = std::iter::once(OsString::from("lute")).chain(rendered_os.iter().cloned());
    match Cli::try_parse_from(parse_argv) {
        Ok(cli) => ParseOutcome::Command(Box::new(cli)),
        Err(err) => {
            if json {
                let code = envelope::fail(envelope::refusal_from_clap(
                    &err,
                    &rendered_os,
                    Some(&command_id),
                ));
                ParseOutcome::Refused(code)
            } else {
                let _ = err.print();
                let code = ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(2));
                ParseOutcome::Refused(code)
            }
        }
    }
}

fn set_resolved_command(resolved: &Resolved) {
    match resolved {
        Resolved::Operation(op) => envelope::set_command(Some(op.replace('.', " "))),
        Resolved::Collection(col) => envelope::set_command(Some(col.clone())),
        Resolved::Root => envelope::set_command(None),
    }
}

fn is_text_display_request(args: &[OsString]) -> bool {
    if args.is_empty() {
        return true;
    }
    args.iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| matches!(arg.to_str(), Some("--help" | "-h" | "--version" | "-V")))
}

fn find_subcommand<'a>(root: &'a Command, words: &[String]) -> Option<&'a Command> {
    words
        .iter()
        .try_fold(root, |cmd, word| cmd.find_subcommand(word))
}

fn relaxed_command() -> &'static Command {
    RELAXED.get_or_init(|| {
        let mut cmd = relax_tree(&super::cli_command());
        cmd.build();
        cmd
    })
}

fn leak_str(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

/// Clone `cmd`'s syntax tree with every requirement, conflict, group, default,
/// and custom value parser removed so clap only tokenizes argv for
/// `atip::input::read`.
fn relax_tree(cmd: &Command) -> Command {
    let mut out = Command::new(leak_str(cmd.get_name()))
        .args_override_self(true)
        .disable_help_flag(true)
        .disable_help_subcommand(true)
        .disable_version_flag(true);
    for arg in cmd.get_arguments() {
        if matches!(
            arg.get_action(),
            ArgAction::Help | ArgAction::HelpShort | ArgAction::HelpLong | ArgAction::Version
        ) {
            continue;
        }
        out = out.arg(relax_arg(arg));
    }
    for sub in cmd.get_subcommands() {
        if sub.get_name() == "help" {
            continue;
        }
        out = out.subcommand(relax_tree(sub));
    }
    out
}

fn relax_arg(arg: &Arg) -> Arg {
    let mut out = Arg::new(leak_str(arg.get_id().as_str()))
        .action(arg.get_action().clone())
        .required(false)
        .global(arg.is_global_set());
    if let Some(long) = arg.get_long() {
        out = out.long(leak_str(long));
    }
    if let Some(short) = arg.get_short() {
        out = out.short(short);
    }
    if let Some(index) = arg.get_index() {
        out = out.index(index);
    }
    if let Some(num_args) = arg.get_num_args() {
        out = out.num_args(num_args);
    }
    if arg.is_allow_hyphen_values_set() {
        out = out.allow_hyphen_values(true);
    }
    if arg.get_action().takes_values() {
        out = out.value_parser(clap::value_parser!(String));
    }
    out
}

/// Render a validated ATIP request back to argv for the strict [`Cli`] parser:
/// valued options as `--name=value`, boolean switches as `--name`, counts
/// repeated, `--json` when requested, and positional operands after `--` so
/// leading-dash values (`-1`, `--help`) are never misread as flags.
fn render(
    leaf: &Command,
    words: &[String],
    arguments: &Map<String, Value>,
    json: bool,
) -> Vec<String> {
    let text = |value: &Value| match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let mut line: Vec<String> = words.to_vec();
    let mut operands: Vec<(usize, Vec<String>)> = Vec::new();
    for arg in leaf.get_arguments() {
        let Some(value) = arguments.get(&atip::id::clap_argument_name(arg)) else {
            continue;
        };
        let repeatable = matches!(arg.get_action(), ArgAction::Append)
            || arg
                .get_num_args()
                .is_some_and(|range| range.max_values() > 1);
        let values: Vec<String> = match value {
            Value::Array(items) if repeatable => items.iter().map(text).collect(),
            other => vec![text(other)],
        };
        if arg.is_positional() {
            operands.push((arg.get_index().unwrap_or(usize::MAX), values));
            continue;
        }
        let Some(long) = arg.get_long() else {
            continue;
        };
        match arg.get_action() {
            ArgAction::SetTrue => {
                if value == &Value::Bool(true) {
                    line.push(format!("--{long}"));
                }
            }
            ArgAction::Count => line.extend(std::iter::repeat_n(
                format!("--{long}"),
                value
                    .as_u64()
                    .map_or(0, |n| usize::try_from(n).unwrap_or(0)),
            )),
            _ => line.extend(values.into_iter().map(|v| format!("--{long}={v}"))),
        }
    }
    if json {
        line.push("--json".to_string());
    }
    if !operands.is_empty() {
        operands.sort_by_key(|(index, _)| *index);
        line.push("--".to_string());
        line.extend(operands.into_iter().flat_map(|(_, values)| values));
    }
    line
}
