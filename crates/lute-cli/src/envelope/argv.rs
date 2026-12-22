//! What the command line says: whether it asks for JSON, which command it
//! names, and what clap refused, in the contract's terms.

use std::ffi::OsString;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Arg, Command, CommandFactory};
use serde_json::{json, Value};

use super::{CliError, Reason};
use crate::cli::Cli;

/// Whether `args` request JSON mode: `--json` before any `--`.
pub(crate) fn json_mode_in(args: &[OsString]) -> bool {
    args.iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "--json")
}

/// The command id `args` (without the program name) names, read without
/// parsing: the first operand naming a top-level command, then — for a
/// command with subcommands — the first later operand naming one of those.
/// Used where the command line did not parse; a parsed one has
/// [`crate::cli::Command::id`].
pub(crate) fn command_id_in(args: &[OsString]) -> Option<String> {
    let root = Cli::command();
    let mut rest = operands(args);
    let first = rest.next()?;
    let top = root.get_subcommands().find(|c| c.get_name() == first)?;
    let mut id = top.get_name().to_string();
    if let Some(sub) = rest.find_map(|word| {
        top.get_subcommands()
            .find(|c| c.get_name() == word)
            .map(|c| c.get_name().to_string())
    }) {
        id.push(' ');
        id.push_str(&sub);
    }
    Some(id)
}

/// The words of `args` that are neither options nor the value of the one
/// top-level option that takes one (`--explain CODE`), up to `--`.
fn operands(args: &[OsString]) -> impl Iterator<Item = String> + '_ {
    let mut skip_value = false;
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .take_while(|a| a != "--")
        .filter(move |a| {
            if std::mem::take(&mut skip_value) {
                return false;
            }
            if a == "--explain" {
                skip_value = true;
                return false;
            }
            !a.starts_with('-')
        })
}

/// A command id as the contract spells it: `scenario reach` is
/// `scenario.reach`.
pub(crate) fn operation_id(command: &str) -> String {
    command.replace(' ', ".")
}

/// The clap command of the command id `id`; the root for an empty one.
fn find(id: &str) -> Option<Command> {
    let mut command = Cli::command();
    // Propagates the `global` options into the subcommands.
    command.build();
    for word in id.split_whitespace() {
        command = command.find_subcommand(word)?.clone();
    }
    Some(command)
}

/// The command ids one level under `parent`, a command group or the root
/// (empty): what a caller can put where a command is missing or wrong.
pub(crate) fn operations_under(parent: &str) -> Vec<String> {
    let Some(command) = find(parent) else {
        return Vec::new();
    };
    let ids: Vec<String> = command
        .get_subcommands()
        .filter(|c| !c.is_hide_set() && c.get_name() != "help")
        .map(|c| operation_id(format!("{parent} {}", c.get_name()).trim_start()))
        .collect();
    if ids.is_empty() && !parent.is_empty() {
        // Nothing is under a command that is no group.
        return operations_under("");
    }
    ids
}

/// `word` (`max-items`, `max_items`) in camelCase.
fn camel_case(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut upper = false;
    for c in word.chars() {
        if c == '-' || c == '_' {
            upper = !out.is_empty();
        } else if std::mem::take(&mut upper) {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The contract name of `arg`: its long option, else its id.
fn name_of(arg: &Arg) -> String {
    camel_case(arg.get_long().unwrap_or(arg.get_id().as_str()))
}

/// The arguments `command` declares, `--json`, `--help` and `--version`
/// aside: those choose the form of the answer.
pub(crate) fn declared_arguments(command: Option<&str>) -> Vec<String> {
    let Some(command) = command.and_then(find) else {
        return Vec::new();
    };
    command
        .get_arguments()
        .filter(|a| !a.is_hide_set())
        .map(name_of)
        .filter(|name| !matches!(name.as_str(), "json" | "help" | "version"))
        .collect()
}

/// The contract name of the argument typed as `spelling`: `--max-items`,
/// `-o`, or a positional's value name (`FILE`, `<FILE>...`).
pub(crate) fn argument_name(command: Option<&str>, spelling: &str) -> String {
    let word = spelling.split([' ', '=']).next().unwrap_or(spelling);
    let command = command.and_then(find);
    let mut arguments = command.iter().flat_map(Command::get_arguments);
    if let Some(long) = word.strip_prefix("--") {
        return camel_case(long);
    }
    if let Some(short) = word.strip_prefix('-') {
        return arguments
            .find(|a| a.get_short().is_some_and(|c| short.starts_with(c)))
            .map_or_else(|| camel_case(short), name_of);
    }
    let value = word.trim_matches(['<', '>', '[', ']', '.']);
    arguments
        .find(|a| {
            a.is_positional()
                && a.get_value_names()
                    .is_some_and(|names| names.iter().any(|n| n.as_str() == value))
        })
        .map_or_else(|| camel_case(&value.to_ascii_lowercase()), name_of)
}

/// Where a caller whose arguments were refused as a whole reads them.
pub(crate) fn schema_hint(command: Option<&str>) -> Value {
    match command {
        Some(command) => json!({
            "text": format!("`lute schema {command} --json` describes the arguments"),
            "operation": "schema",
            "arguments": { "path": command.split(' ').collect::<Vec<_>>() },
        }),
        None => json!({
            "text": "`lute schema --json` lists the commands",
            "operation": "schema",
        }),
    }
}

/// Whether a clap "error" is a help or version display, which is not an
/// error.
pub(crate) fn is_display(err: &clap::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    )
}

/// What clap refused of `args`, whose command is `command`, in the
/// contract's terms. The message is the first line of clap's, without its
/// `error: ` prefix.
pub(crate) fn refusal_from_clap(
    err: &clap::Error,
    args: &[OsString],
    command: Option<&str>,
) -> CliError {
    let rendered = err.render().to_string();
    let first = rendered.lines().next().unwrap_or_default();
    let message = first.strip_prefix("error: ").unwrap_or(first).to_string();
    let strings = |kind| -> Vec<String> {
        match err.get(kind) {
            Some(ContextValue::String(s)) => vec![s.clone()],
            Some(ContextValue::Strings(v)) => v.clone(),
            _ => Vec::new(),
        }
    };
    // clap lists suggestions from the least to the most similar.
    let suggested = |kind| -> Vec<String> { strings(kind).into_iter().rev().collect() };
    let argument = strings(ContextKind::InvalidArg).into_iter().next();
    let did_you_mean = |error: CliError, spelled: &[String]| match spelled.first() {
        Some(best) => error.with_hint(format!("did you mean `{best}`?")),
        None => error,
    };
    let group = command.unwrap_or_default();
    // `lute loc --json`: clap stops at an option the group does not declare
    // before it misses the subcommand.
    if err.kind() == ErrorKind::UnknownArgument
        && command
            .and_then(find)
            .is_some_and(|c| c.is_subcommand_required_set())
    {
        return match operands(args).nth(group.split(' ').count()) {
            Some(word) => {
                CliError::operation_not_found(group, format!("unrecognized subcommand '{word}'"))
            }
            None => CliError::operation_required(group, "the command line names no command"),
        };
    }
    match err.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => CliError::syntax(
            "`--help` and `--version` print text: leave out `--json`, or ask `lute schema`",
        ),
        ErrorKind::InvalidSubcommand => {
            let close = suggested(ContextKind::SuggestedSubcommand);
            let ids = close
                .iter()
                .map(|word| operation_id(format!("{group} {word}").trim_start()))
                .collect();
            did_you_mean(
                CliError::operation_not_found(group, message).with_suggestions(ids),
                &close,
            )
        }
        ErrorKind::MissingSubcommand | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            CliError::operation_required(group, "the command line names no command")
        }
        _ if command.is_none() && operands(args).next().is_none() => {
            CliError::operation_required("", "the command line names no command")
        }
        ErrorKind::UnknownArgument => {
            let close = suggested(ContextKind::SuggestedArg);
            let names = close
                .iter()
                .map(|spelling| argument_name(command, spelling))
                .collect();
            let argument = argument.unwrap_or_default();
            if argument.starts_with('-') && argument != "-" {
                did_you_mean(
                    CliError::unknown_argument(&argument, message).with_suggestions(names),
                    &close,
                )
            } else {
                // An operand beyond the declared ones has no name.
                CliError::syntax(message)
            }
        }
        ErrorKind::MissingRequiredArgument => match argument {
            Some(argument) => {
                let message = format!(
                    "a required argument is missing: {}",
                    strings(ContextKind::InvalidArg).join(", ")
                );
                CliError::missing(&argument, message)
            }
            None => CliError::invalid(Reason::MissingArgument, message),
        },
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            let given = strings(ContextKind::InvalidValue)
                .first()
                .is_some_and(|value| !value.is_empty());
            match argument {
                Some(argument) if given => {
                    let close = suggested(ContextKind::SuggestedValue);
                    did_you_mean(
                        CliError::usage(message)
                            .with_argument(argument)
                            .with_expected(strings(ContextKind::ValidValue))
                            .with_suggestions(close.clone()),
                        &close,
                    )
                }
                _ => CliError::syntax(message),
            }
        }
        ErrorKind::ArgumentConflict => {
            let other = strings(ContextKind::PriorArg);
            match argument {
                // clap reports an option given twice as a conflict with itself.
                Some(argument) if !other.is_empty() && !other.contains(&argument) => {
                    CliError::conflict(&argument, message)
                }
                _ => CliError::syntax(message),
            }
        }
        _ => CliError::syntax(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    /// The error object of the command line `words`, which clap refuses.
    fn refused(words: &[&str]) -> Value {
        let args = args(words);
        let err = Cli::try_parse_from(std::iter::once("lute".into()).chain(args.clone()))
            .err()
            .unwrap_or_else(|| panic!("{words:?} parses"));
        let command = command_id_in(&args);
        let mut error = refusal_from_clap(&err, &args, command.as_deref()).to_json();
        // `to_json` reads the process's command, which a unit test has none
        // of; the fields that need it are covered over the real binary.
        error.as_object_mut().unwrap().remove("message");
        error
    }

    #[test]
    fn command_id_names_the_typed_subcommand_path() {
        let id = |words: &[&str]| command_id_in(&args(words));
        assert_eq!(id(&["check", "--json", "x.lute"]).as_deref(), Some("check"));
        assert_eq!(
            id(&["scenario", "reach", "--node", "scene:a", "--json"]).as_deref(),
            Some("scenario reach")
        );
        assert_eq!(id(&["scenario", "--json"]).as_deref(), Some("scenario"));
        assert_eq!(
            id(&["loc", "report", "--project", "dir"]).as_deref(),
            Some("loc report")
        );
        assert_eq!(id(&["--explain", "check", "chek"]), None);
        assert_eq!(id(&["chek", "x"]), None);
        assert_eq!(id(&[]), None);
    }

    #[test]
    fn json_mode_is_the_flag_before_the_separator() {
        assert!(json_mode_in(&args(&["check", "--json", "x"])));
        assert!(json_mode_in(&args(&["--json"])));
        assert!(!json_mode_in(&args(&["scenario", "--format", "json"])));
        assert!(!json_mode_in(&args(&["schema"])));
        assert!(!json_mode_in(&args(&["check", "x", "--", "--json"])));
    }

    #[test]
    fn an_argument_has_one_contract_name_however_it_is_typed() {
        assert_eq!(
            argument_name(Some("context"), "--max-items <N>"),
            "maxItems"
        );
        assert_eq!(argument_name(Some("compile"), "-o"), "output");
        assert_eq!(argument_name(Some("check"), "[FILE]..."), "files");
        assert_eq!(argument_name(Some("trace"), "<FILE>"), "file");
        assert_eq!(argument_name(Some("calendar"), "--where"), "where");
        assert_eq!(argument_name(None, "--bogus-xyz=1"), "bogusXyz");
        let declared = declared_arguments(Some("scenario reach"));
        for name in ["node", "endings", "project"] {
            assert!(declared.iter().any(|d| d == name), "{name}: {declared:?}");
        }
        assert!(!declared.iter().any(|d| d == "json"));
    }

    #[test]
    fn a_refused_command_line_names_its_reason() {
        for (words, code, reason) in [
            (&["chek", "x"][..], "OPERATION_NOT_FOUND", None),
            (&["loc", "exprt"], "OPERATION_NOT_FOUND", None),
            (&["--json"], "OPERATION_REQUIRED", None),
            (&["loc", "--json"], "OPERATION_REQUIRED", None),
            (
                &["check", "--jsn"],
                "INPUT_INVALID",
                Some("UNKNOWN_ARGUMENT"),
            ),
            (&["trace"], "INPUT_INVALID", Some("MISSING_ARGUMENT")),
            (&["check", "--deny"], "INPUT_INVALID", Some("SYNTAX")),
            (
                &["check", "--project", "a", "--project", "b"],
                "INPUT_INVALID",
                Some("SYNTAX"),
            ),
            (
                &["scenario", "--format", "yaml"],
                "INPUT_INVALID",
                Some("INVALID_VALUE"),
            ),
            (
                &["context", "a.lute", "--max-items", "many"],
                "INPUT_INVALID",
                Some("INVALID_VALUE"),
            ),
            (
                &["context", "a.lute", "--node", "n", "--at", "a:1:1"],
                "INPUT_INVALID",
                Some("CONSTRAINT"),
            ),
            (&["check", "--help"], "INPUT_INVALID", Some("SYNTAX")),
            (&["version", "extra"], "INPUT_INVALID", Some("SYNTAX")),
        ] {
            let error = refused(words);
            assert_eq!(error["code"], code, "{words:?}: {error}");
            assert_eq!(error["reason"].as_str(), reason, "{words:?}: {error}");
            assert_eq!(error["refused"], true, "{words:?}");
        }
    }

    #[test]
    fn a_wrong_command_lists_the_ones_it_could_be() {
        let error = refused(&["loc", "exprt"]);
        assert_eq!(
            error["expected"],
            json!(["loc.export", "loc.import", "loc.report"])
        );
        assert_eq!(error["suggestions"][0], "loc.export");
        let top = refused(&["chek"]);
        assert!(top["expected"]
            .as_array()
            .unwrap()
            .contains(&json!("check")));
        assert_eq!(top["suggestions"][0], "check");
        assert_eq!(top["field"], Value::Null);
    }
}
