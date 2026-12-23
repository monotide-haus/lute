//! What the command line says: whether it asks for JSON, which command it
//! names, and what clap refused, in the contract's terms.

use std::error::Error as _;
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
    let mut rest = operands(&root, args).into_iter();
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

/// The words of `args` that are neither options nor the value of one, up to
/// `--`.
fn operands(root: &Command, args: &[OsString]) -> Vec<String> {
    let mut words = Vec::new();
    let mut is_value = false;
    for arg in args {
        let word = arg.to_string_lossy();
        if word == "--" {
            break;
        }
        if std::mem::take(&mut is_value) {
            continue;
        }
        if word.starts_with('-') {
            is_value = takes_next(root, &word);
        } else {
            words.push(word.into_owned());
        }
    }
    words
}

/// Whether `word` is an option that takes the next word as its value, in
/// `command` or in one under it.
fn takes_next(command: &Command, word: &str) -> bool {
    (word.starts_with("--") || word.len() == 2)
        && (option(command, word).is_some_and(takes_value)
            || command.get_subcommands().any(|c| takes_next(c, word)))
}

/// The option of `command` that `word` (`--output`, `-o`) spells.
fn option<'a>(command: &'a Command, word: &str) -> Option<&'a Arg> {
    command
        .get_arguments()
        .find(|a| match word.strip_prefix("--") {
            Some(long) => a.get_long() == Some(long),
            None => word
                .strip_prefix('-')
                .is_some_and(|word| a.get_short().is_some_and(|c| word.starts_with(c))),
        })
}

/// Whether the option `arg` takes the word after it as its value.
fn takes_value(arg: &Arg) -> bool {
    arg.get_action().takes_values() && !arg.is_require_equals_set()
}

/// The command line `words` (without the program name) with every value the
/// caller gave replaced by its name: `check --project docs` is
/// `check --project <DIR>`. A value the option itself lists (`--format csv`)
/// stays.
pub(crate) fn placeholders(words: &[String]) -> Vec<String> {
    let mut root = Cli::command();
    root.build();
    let mut command = &root;
    let mut out = Vec::with_capacity(words.len());
    let mut words = words.iter().peekable();
    while let Some(word) = words.peek() {
        let Some(sub) = command.find_subcommand(word.as_str()) else {
            break;
        };
        command = sub;
        out.push(sub.get_name().to_string());
        words.next();
    }
    let mut operands = command.get_positionals();
    let mut operand = operands.next();
    while let Some(word) = words.next() {
        if !word.starts_with('-') || word == "-" {
            out.push(value_slot(operand, word));
            // The last operand is the one that can repeat.
            operand = operands.next().or(operand);
        } else if option_name(word) != word {
            // `--out=a.json`, or an option and its value typed as one word.
            let name = option_name(word);
            let value = word[name.len()..].trim_start_matches(['=', ' ']);
            out.push(format!(
                "{name}={}",
                value_slot(option(command, name), value)
            ));
        } else if !word.starts_with("--") && word.chars().count() > 2 {
            // `-oout`
            let short: String = word.chars().take(2).collect();
            let slot = value_slot(option(command, &short), "");
            out.push(format!("{short}{slot}"));
        } else {
            out.push(word.clone());
            let option = option(command, word);
            if option.is_some_and(takes_value) {
                out.extend(words.next().map(|value| value_slot(option, value)));
            }
        }
    }
    out
}

/// The placeholder of `arg`'s value; `value` itself when `arg` lists it.
fn value_slot(arg: Option<&Arg>, value: &str) -> String {
    let Some(arg) = arg else {
        return "<VALUE>".to_string();
    };
    if arg
        .get_possible_values()
        .iter()
        .any(|p| p.matches(value, false))
    {
        return value.to_string();
    }
    match arg.get_value_names().and_then(<[_]>::first) {
        Some(name) => format!("<{name}>"),
        None => format!("<{}>", arg.get_id().as_str().to_ascii_uppercase()),
    }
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

/// `value` in text mode, its placeholder `slot` in JSON mode: what a
/// refusal says about a value it was given (ATIP-0006 1.1).
pub(crate) fn shown<'a>(value: &'a str, slot: &'a str) -> &'a str {
    if super::json_mode() {
        slot
    } else {
        value
    }
}

/// The option name `word` starts with, without a value typed into the same
/// word: a long option's name ends at the first character no name holds
/// (`--out=a`, `--out a`, `--out:a`), any other word at a space or `=`.
fn option_name(word: &str) -> &str {
    let long = word.starts_with("--");
    let ends = |c: char| {
        if long {
            !(c.is_ascii_alphanumeric() || c == '-' || c == '_')
        } else {
            c == '=' || c.is_whitespace()
        }
    };
    &word[..word.find(ends).unwrap_or(word.len())]
}

/// Whether `args` ask `--explain` for a code.
fn explains(args: &[OsString]) -> bool {
    args.iter()
        .take_while(|a| *a != "--")
        .any(|a| a.to_str().is_some_and(|a| option_name(a) == "--explain"))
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
    let word = option_name(spelling);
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
/// contract's terms. The message names the argument and the rule it breaks,
/// never the value that was given (ATIP-0006 1.1): it is the first line of
/// clap's only where clap repeats none.
pub(crate) fn refusal_from_clap(
    err: &clap::Error,
    args: &[OsString],
    command: Option<&str>,
) -> CliError {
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
    let root = Cli::command();
    let given = operands(&root, args);
    let message = || {
        let rendered = err.render().to_string();
        let first = rendered.lines().next().unwrap_or_default();
        first.strip_prefix("error: ").unwrap_or(first).to_string()
    };
    let did_you_mean = |error: CliError, spelled: &[String]| match spelled.first() {
        Some(best) => error.with_hint(format!("did you mean `{best}`?")),
        None => error,
    };
    let group = command.unwrap_or_default();
    let no_such_command = || {
        if group.is_empty() {
            "there is no such command".to_string()
        } else {
            format!("`lute {group}` has no such command")
        }
    };
    // `lute loc --json`: clap stops at an option the group does not declare
    // before it misses the subcommand.
    if err.kind() == ErrorKind::UnknownArgument
        && command
            .and_then(find)
            .is_some_and(|c| c.is_subcommand_required_set())
    {
        return if given.len() > group.split(' ').count() {
            CliError::operation_not_found(group, no_such_command())
        } else {
            CliError::operation_required(group, "the command line names no command")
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
                CliError::operation_not_found(group, no_such_command()).with_suggestions(ids),
                &close,
            )
        }
        ErrorKind::MissingSubcommand | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            CliError::operation_required(group, "the command line names no command")
        }
        // `--explain` prints text: it names no command, and takes no `--json`.
        ErrorKind::UnknownArgument
            if command.is_none() && argument.as_deref() == Some("--json") && explains(args) =>
        {
            CliError::conflict("--json", "'--explain <CODE>' cannot be used with '--json'")
                .with_hint("leave out `--json`: `lute --explain <CODE>` prints text")
        }
        // `lute --json` names no command; clap stops at the option.
        ErrorKind::UnknownArgument if command.is_none() && given.is_empty() => {
            CliError::operation_required("", "the command line names no command")
        }
        ErrorKind::UnknownArgument => {
            let close = suggested(ContextKind::SuggestedArg);
            // `--json` and `--help` are no arguments of the command.
            let declared = declared_arguments(command);
            let names = close
                .iter()
                .map(|spelling| argument_name(command, spelling))
                .filter(|name| declared.contains(name))
                .collect();
            let argument = argument.unwrap_or_default();
            if argument.starts_with('-') && argument != "-" {
                // clap's message quotes the whole word, which may carry a
                // value (`"--token x"`): only the option's name is repeated.
                let name = option_name(&argument);
                let message = format!("unexpected argument '{name}' found");
                did_you_mean(
                    CliError::unknown_argument(name, message).with_suggestions(names),
                    &close,
                )
            } else {
                // An operand beyond the declared ones has no name.
                CliError::syntax("an operand more than the command takes")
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
            None => CliError::invalid(Reason::MissingArgument, message()),
        },
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            let given = strings(ContextKind::InvalidValue)
                .first()
                .is_some_and(|value| !value.is_empty());
            match argument {
                Some(argument) if given => {
                    let close = suggested(ContextKind::SuggestedValue);
                    let message = match err.source() {
                        Some(rule) => format!("invalid value for '{argument}': {rule}"),
                        None => format!("invalid value for '{argument}'"),
                    };
                    did_you_mean(
                        CliError::usage(message)
                            .with_argument(argument)
                            .with_expected(strings(ContextKind::ValidValue))
                            .with_suggestions(close.clone()),
                        &close,
                    )
                }
                _ => CliError::syntax(message()),
            }
        }
        ErrorKind::TooManyValues => CliError::syntax(match argument {
            Some(argument) => format!("'{argument}' was given more values than it takes"),
            None => "an option was given more values than it takes".to_string(),
        }),
        ErrorKind::ArgumentConflict => {
            let other = strings(ContextKind::PriorArg);
            match argument {
                // clap reports an option given twice as a conflict with itself.
                Some(argument) if !other.is_empty() && !other.contains(&argument) => {
                    CliError::conflict(&argument, message())
                }
                _ => CliError::syntax(message()),
            }
        }
        _ => CliError::syntax(message()),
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
        // The value of an option is no command.
        assert_eq!(id(&["--project", "check", "loc"]).as_deref(), Some("loc"));
    }

    #[test]
    fn a_placeholder_line_keeps_the_options_and_no_value() {
        let line = |words: &[&str]| {
            let words: Vec<String> = words.iter().map(|w| (*w).to_string()).collect();
            placeholders(&words).join(" ")
        };
        assert_eq!(
            line(&[
                "scenario",
                "reach",
                "--project",
                "d",
                "--node",
                "x",
                "--json"
            ]),
            "scenario reach --project <DIR> --node <NODE> --json"
        );
        assert_eq!(
            line(&["compile", "a.lute", "--locale-bundle=b.json", "-oout"]),
            "compile <FILE> --locale-bundle=<FILE> -o<PATH>"
        );
        assert_eq!(
            line(&["calendar", "--format", "csv", "--axis", "a=1..2"]),
            "calendar --format csv --axis <AXIS=VALUES>"
        );
        assert_eq!(
            line(&["version", "--token", "s", "--key=s"]),
            "version --token <VALUE> --key=<VALUE>"
        );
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
            (&["loc", "--project", "d"], "OPERATION_REQUIRED", None),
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
