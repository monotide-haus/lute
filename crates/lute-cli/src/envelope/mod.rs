//! The JSON contract of the CLI (dsl 0.54.0 §2–§5): `atip/2` at level L1.
//!
//! In JSON mode — `--json` before any `--` — a process answers with exactly
//! one line on stdout, `{ok, data | error, meta}`, and leaves stderr empty.
//! [`run`](crate::run) records the mode once ([`begin`]) and prints the answer
//! once ([`finish`]); between the two a command answers through
//! [`emit_report`] or [`fail`], and whatever it prints for a human ([`note`],
//! [`say`]: the crate's `eprintln!` and `println!`) is held back and carried
//! in the answer. In text mode the same calls print.

use std::path::Path;
use std::process::ExitCode;
use std::sync::{Mutex, OnceLock, PoisonError};

use serde::Serialize;
use serde_json::{Map, Value, json};

mod argv;
pub(crate) mod outputs;
mod registry;

pub(crate) use argv::{command_id_in, is_display, json_mode_in, refusal_from_clap, shown};
pub(crate) use outputs::Output;
pub(crate) use registry::{ErrorCode, Reason};

/// The contract this CLI answers in, and its minor.
const CONTRACT: &str = "atip/2";
const CONTRACT_VERSION: &str = "2.0";

static JSON: OnceLock<bool> = OnceLock::new();
static COMMAND: OnceLock<Option<String>> = OnceLock::new();
/// The answer the command gave, held until [`finish`].
static ANSWER: Mutex<Option<Answer>> = Mutex::new(None);
/// The lines the command printed for a human in JSON mode.
static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Record whether this process is in JSON mode. The first call wins.
pub(crate) fn begin(json: bool) {
    let _ = JSON.set(json);
}

/// Record the command the invocation resolved to. The first call wins.
pub(crate) fn set_command(command: Option<String>) {
    let _ = COMMAND.set(command);
}

/// The invocation's command id (`scenario reach`), when one resolved.
pub(crate) fn command() -> Option<&'static str> {
    COMMAND.get().and_then(Option::as_deref)
}

/// Whether the invocation is in JSON mode.
pub(crate) fn json_mode() -> bool {
    JSON.get().copied().unwrap_or(false)
}

/// Print `text` on stderr as it is; in JSON mode keep it for the answer. The
/// crate's `eprintln!` and `eprint!`.
pub(crate) fn note(text: std::fmt::Arguments<'_>) {
    if !keep_note(text) {
        std::eprint!("{text}");
    }
}

/// Print `text` on stdout as it is; in JSON mode keep it for the answer. The
/// crate's `println!` and `print!`. A reader that has gone away ends the
/// command as a panic does, exit `1`, with nothing said about it.
pub(crate) fn say(text: std::fmt::Arguments<'_>) {
    if !keep_note(text) && std::io::Write::write_fmt(&mut std::io::stdout(), text).is_err() {
        // Unwinds without running the panic hook.
        std::panic::resume_unwind(Box::new("stdout is closed"));
    }
}

/// Keep `text` for the answer when in JSON mode; `false` in text mode.
fn keep_note(text: std::fmt::Arguments<'_>) -> bool {
    if !json_mode() {
        return false;
    }
    let text = text.to_string();
    let text = text.trim_end();
    if !text.is_empty() {
        lock(&NOTES).push(text.to_string());
    }
    true
}

/// How a command that ran ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Success,
    /// The answer is negative: exit `1`.
    Failed,
    /// The walk stopped before its end: exit `1`.
    Incomplete,
}

impl Outcome {
    /// [`Outcome::Success`] when `passed`, else [`Outcome::Failed`].
    pub(crate) fn passed(passed: bool) -> Self {
        if passed {
            Outcome::Success
        } else {
            Outcome::Failed
        }
    }

    fn exit(self) -> u8 {
        match self {
            Outcome::Success => 0,
            Outcome::Failed | Outcome::Incomplete => 1,
        }
    }

    /// The registered code of this outcome of the running command.
    fn code(self) -> Option<ErrorCode> {
        let command = command().unwrap_or_default();
        match self {
            Outcome::Success => None,
            Outcome::Failed => Some(ErrorCode::failed(command).unwrap_or(ErrorCode::Internal)),
            Outcome::Incomplete => {
                Some(ErrorCode::incomplete(command).unwrap_or(ErrorCode::Internal))
            }
        }
    }
}

impl From<Outcome> for ExitCode {
    fn from(outcome: Outcome) -> Self {
        ExitCode::from(outcome.exit())
    }
}

/// What the process answers in JSON mode.
struct Answer {
    /// Absent on success.
    error: Option<CliError>,
    /// The output `data` follows, and `data` as compact JSON.
    data: Option<(&'static Output, String)>,
}

impl Answer {
    fn exit(&self) -> u8 {
        self.error.as_ref().map_or(0, |error| error.code.exit())
    }

    /// The one line of stdout, `notes` in `meta.warnings`.
    fn line(&self, notes: &[String]) -> String {
        let operation = match &self.error {
            // Only `schema` runs before it finds a command missing.
            Some(error) if error.code == ErrorCode::OperationNotFound => {
                command().filter(|id| *id == "schema")
            }
            _ => command(),
        };
        let mut meta = Map::new();
        meta.insert("contract".into(), CONTRACT.into());
        meta.insert("contractVersion".into(), CONTRACT_VERSION.into());
        // A failure without `data` names the version of the output the
        // command would have answered with.
        let output = self
            .data
            .as_ref()
            .map(|(output, _)| *output)
            .or_else(|| outputs::enveloped(operation?).next());
        let version = output.and_then(|o| o.schema_version).unwrap_or("1.0");
        meta.insert("schemaVersion".into(), version.into());
        meta.insert("tool".into(), "lute".into());
        meta.insert("toolVersion".into(), env!("CARGO_PKG_VERSION").into());
        if let Some(operation) = operation {
            meta.insert("operation".into(), argv::operation_id(operation).into());
            if let Some((output, _)) = &self.data
                && outputs::enveloped(operation).nth(1).is_some()
            {
                meta.insert("output".into(), output.name.into());
            }
        }
        if !notes.is_empty() {
            let warnings: Vec<Value> = notes
                .iter()
                .map(|message| json!({ "code": registry::NOTE, "message": message }))
                .collect();
            meta.insert("warnings".into(), warnings.into());
        }
        // `data` is already serialized: a compiled project is large, and a
        // second tree of it would only be printed.
        let mut line = format!("{{\"ok\":{}", self.error.is_none());
        if let Some((_, data)) = &self.data {
            line.push_str(",\"data\":");
            line.push_str(data);
        }
        if let Some(error) = &self.error {
            line.push_str(",\"error\":");
            line.push_str(&error.to_json().to_string());
        }
        line.push_str(",\"meta\":");
        line.push_str(&Value::Object(meta).to_string());
        line.push_str("}\n");
        line
    }
}

/// Hold `answer` for [`finish`]. A command answers once.
fn set_answer(answer: Answer) {
    let mut held = lock(&ANSWER);
    debug_assert!(held.is_none(), "a command answers once");
    held.get_or_insert(answer);
}

/// Answer in JSON mode with `data`, shaped as `output` says; the exit code is
/// `outcome`'s. A negative outcome carries the command's own error code
/// beside the report.
pub(crate) fn emit_report(
    output: &'static Output,
    outcome: Outcome,
    data: &impl Serialize,
) -> ExitCode {
    emit_report_failing(output, outcome, None, data)
}

/// [`emit_report`] for a command that has a `failure` of its own beside its
/// report, such as an output it could not write: that is the answer's error,
/// in place of the outcome's, and its code fixes the exit code.
pub(crate) fn emit_report_failing(
    output: &'static Output,
    outcome: Outcome,
    failure: Option<CliError>,
    data: &impl Serialize,
) -> ExitCode {
    debug_assert!(json_mode(), "a report is the JSON-mode answer");
    match serde_json::to_string(data) {
        Ok(data) => {
            let answer = Answer {
                error: failure.or_else(|| {
                    outcome
                        .code()
                        .map(|code| CliError::new(code, code.meaning()))
                }),
                data: Some((output, data)),
            };
            let exit = answer.exit();
            set_answer(answer);
            ExitCode::from(exit)
        }
        Err(e) => fail(CliError::internal(format!(
            "lute: cannot serialize the report: {e}"
        ))),
    }
}

/// A write that failed while the command goes on to the next one. In JSON
/// mode the first is kept in `failure`, the error of the answer
/// ([`emit_report_failing`]); every other is a line on stderr as it happens
/// (in JSON mode, a note of the answer).
pub(crate) fn write_failed(failure: &mut Option<CliError>, error: CliError) {
    if json_mode() && failure.is_none() {
        *failure = Some(error);
    } else {
        note(format_args!("{error}\n"));
    }
}

/// Print `text`, a command's whole text-mode result, on stdout; the exit code
/// is `outcome`'s, or `1` when stdout cannot be written (a closed pipe),
/// which nobody is left to read about.
pub(crate) fn emit_text(text: &str, outcome: Outcome) -> ExitCode {
    if crate::write_stdout(text).is_err() {
        return ExitCode::from(ErrorCode::OutputFailed.exit());
    }
    outcome.into()
}

/// Report `err`: its message on stderr in text mode, the answer in JSON mode.
/// Returns the exit code its code fixes: `2` for a refusal, `1` for a command
/// that ran.
pub(crate) fn fail(err: CliError) -> ExitCode {
    let exit = err.code.exit();
    if json_mode() {
        set_answer(Answer {
            error: Some(err),
            data: None,
        });
    } else {
        std::eprintln!("{err}");
    }
    ExitCode::from(exit)
}

/// Report a panic, `message`, as the defect it is, whatever the command had
/// answered. In text mode the panic hook printed it already.
pub(crate) fn defect(message: String) -> ExitCode {
    if json_mode() {
        *lock(&ANSWER) = Some(Answer {
            error: Some(CliError::internal(message)),
            data: None,
        });
    }
    ExitCode::from(ErrorCode::Internal.exit())
}

/// End the invocation whose command returned `code`: in JSON mode print the
/// answer and return the exit code it names. An answer nobody can read fails
/// a command that ran; a refusal stays one.
pub(crate) fn finish(code: ExitCode) -> ExitCode {
    if !json_mode() {
        return code;
    }
    let mut notes = std::mem::take(&mut *lock(&NOTES));
    let answer = lock(&ANSWER)
        .take()
        .unwrap_or_else(|| unanswered(code, &mut notes));
    let exit = answer.exit();
    if crate::write_stdout(&answer.line(&notes)).is_err() {
        return ExitCode::from(exit.max(ErrorCode::OutputFailed.exit()));
    }
    ExitCode::from(exit)
}

/// The answer of a command that returned `code` without giving one. One that
/// ran and failed printed why for a human, and that text (`notes`) is the
/// message; anything else is a defect.
fn unanswered(code: ExitCode, notes: &mut Vec<String>) -> Answer {
    let failed = (code == ExitCode::from(1))
        .then(|| ErrorCode::failed(command()?))
        .flatten();
    let text = std::mem::take(notes).join("\n");
    let error = match (failed, text.is_empty()) {
        (Some(failed), false) => CliError::new(failed, text),
        (Some(failed), true) => CliError::new(failed, failed.meaning()),
        (None, false) => CliError::internal(text),
        (None, true) => CliError::internal("lute: the command ended without an answer"),
    };
    Answer {
        error: Some(error),
        data: None,
    }
}

/// A failure: the human message, and the fields of the error object. Boxed
/// slices keep it small in the `Result`s that carry it.
#[derive(Debug)]
pub(crate) struct CliError {
    code: ErrorCode,
    reason: Option<Reason>,
    message: Box<str>,
    /// The argument at fault as an author types it: `--max-items`, or a
    /// positional's value name (`FILE`).
    argument: Option<Box<str>>,
    hint: Option<Box<str>>,
    expected: Box<[String]>,
    suggestions: Box<[String]>,
    /// Members of `error.x-lute`: what the contract has no member for.
    extra: Map<String, Value>,
    /// An error already constructed by the `atip` contract crate.
    atip: Option<Box<atip::Error>>,
}

impl CliError {
    /// `code` with the human `message`.
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let message: String = message.into();
        CliError {
            code,
            reason: None,
            message: message.into_boxed_str(),
            argument: None,
            hint: None,
            expected: Box::default(),
            suggestions: Box::default(),
            extra: Map::new(),
            atip: None,
        }
    }

    /// Wrap an `atip::Error` verbatim so JSON mode emits the exact ATIP 2.0
    /// wire representation (`code`, `reason`, `field`, `hint`, `expected`,
    /// `suggestions`, `details`).
    pub(crate) fn from_atip(error: atip::Error) -> Self {
        let code = ErrorCode::from_str(error.code()).unwrap_or(ErrorCode::Internal);
        let reason = error.reason_name().and_then(Reason::from_str);
        let message = error.human("lute").into_boxed_str();
        CliError {
            code,
            reason,
            message,
            argument: None,
            hint: None,
            expected: Box::default(),
            suggestions: Box::default(),
            extra: Map::new(),
            atip: Some(Box::new(error)),
        }
    }

    fn invalid(reason: Reason, message: impl Into<String>) -> Self {
        CliError {
            reason: Some(reason),
            ..CliError::new(ErrorCode::InputInvalid, message)
        }
    }

    /// An argument whose value the command does not take; name it with
    /// [`CliError::with_argument`].
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        CliError::invalid(Reason::InvalidValue, message)
    }

    /// The required `argument` is absent.
    pub(crate) fn missing(argument: &str, message: impl Into<String>) -> Self {
        CliError::invalid(Reason::MissingArgument, message).with_argument(argument)
    }

    /// The command does not declare `argument`.
    pub(crate) fn unknown_argument(argument: &str, message: impl Into<String>) -> Self {
        CliError::invalid(Reason::UnknownArgument, message).with_argument(argument)
    }

    /// `argument` cannot stand with another one that was given.
    pub(crate) fn conflict(argument: &str, message: impl Into<String>) -> Self {
        CliError::invalid(Reason::Constraint, message).with_argument(argument)
    }

    /// The command line as a whole is malformed.
    pub(crate) fn syntax(message: impl Into<String>) -> Self {
        CliError::invalid(Reason::Syntax, message)
    }

    /// No command is named `<parent> <word>`; `parent` is a command group, or
    /// empty for the top level.
    pub(crate) fn operation_not_found(parent: &str, message: impl Into<String>) -> Self {
        CliError {
            expected: argv::operations_under(parent).into_boxed_slice(),
            ..CliError::new(ErrorCode::OperationNotFound, message)
        }
    }

    /// The command line stops at `parent`, a command group or the top level.
    pub(crate) fn operation_required(parent: &str, message: impl Into<String>) -> Self {
        CliError {
            expected: argv::operations_under(parent).into_boxed_slice(),
            ..CliError::new(ErrorCode::OperationRequired, message)
        }
    }

    /// A defect in lute.
    pub(crate) fn internal(message: impl Into<String>) -> Self {
        CliError::new(ErrorCode::Internal, message)
    }

    /// `path`, which the command reads, cannot be read: `kind` is the
    /// failure's own, and the code says why.
    pub(crate) fn io(path: &Path, kind: std::io::ErrorKind, message: impl Into<String>) -> Self {
        CliError::new(unreadable(path, kind), message).with_path(path)
    }

    /// `path`, which the command walks, is not a directory: it is not there,
    /// the system refuses it, or it is something else.
    pub(crate) fn not_a_directory(path: &Path, message: impl Into<String>) -> Self {
        let kind =
            std::fs::metadata(path).map_or_else(|e| e.kind(), |_| std::io::ErrorKind::InvalidInput);
        CliError::io(path, kind, message)
    }

    /// The command did its work and could not write `path`.
    pub(crate) fn output(path: &Path, message: impl Into<String>) -> Self {
        CliError::new(ErrorCode::OutputFailed, message).with_path(path)
    }

    /// The command would create `path`, and it exists.
    pub(crate) fn exists(path: &Path, message: impl Into<String>) -> Self {
        CliError::new(ErrorCode::PathExists, message).with_path(path)
    }

    /// The input file `path` is not valid for the command.
    pub(crate) fn input(path: &Path, message: impl Into<String>) -> Self {
        CliError::new(ErrorCode::DocumentInvalid, message).with_path(path)
    }

    /// An invalid input when no single file is at fault.
    pub(crate) fn input_without_path(message: impl Into<String>) -> Self {
        CliError::new(ErrorCode::DocumentInvalid, message)
    }

    /// `error.x-lute.path`.
    pub(crate) fn with_path(self, path: &Path) -> Self {
        self.with_extra("path", path.display().to_string())
    }

    /// The member `key` of `error.x-lute`.
    pub(crate) fn with_extra(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.extra.insert(key.into(), value.into());
        self
    }

    /// The argument at fault as an author types it: `--max-items`, or a
    /// positional's value name (`FILE`). Never the value that was given.
    pub(crate) fn with_argument(mut self, argument: impl Into<String>) -> Self {
        let argument: String = argument.into();
        self.argument = Some(argument.into_boxed_str());
        self
    }

    /// What to do instead, as one sentence or one command line.
    pub(crate) fn with_hint(mut self, hint: impl Into<String>) -> Self {
        let hint: String = hint.into();
        self.hint = Some(hint.into_boxed_str());
        self
    }

    /// The values the argument takes.
    pub(crate) fn with_expected(mut self, expected: Vec<String>) -> Self {
        self.expected = expected.into_boxed_slice();
        self
    }

    /// Close matches from the expected values, best first.
    fn with_suggestions(mut self, suggestions: Vec<String>) -> Self {
        self.suggestions = suggestions.into_boxed_slice();
        self
    }

    /// The error object.
    fn to_json(&self) -> Value {
        if let Some(atip_error) = &self.atip {
            return serde_json::to_value(atip_error).unwrap_or_else(|_| {
                json!({
                    "code": self.code.as_str(),
                    "refused": self.code.refused(),
                    "retryable": false,
                    "message": &*self.message,
                })
            });
        }
        let mut error = Map::new();
        error.insert("code".into(), self.code.as_str().into());
        error.insert("refused".into(), self.code.refused().into());
        error.insert("retryable".into(), false.into());
        error.insert("message".into(), Value::from(&*self.message));
        if let Some(reason) = self.reason {
            error.insert("reason".into(), reason.as_str().into());
        }
        let command = command();
        let field = match (self.reason, &self.argument) {
            (Some(Reason::Syntax), _) => Some(String::new()),
            (_, Some(argument)) => Some(format!("/{}", argv::argument_name(command, argument))),
            (_, None) => None,
        };
        let expected = match self.reason {
            Some(Reason::UnknownArgument | Reason::MissingArgument) => {
                argv::declared_arguments(command)
            }
            _ => self.expected.to_vec(),
        };
        if !expected.is_empty() {
            error.insert("expected".into(), expected.into());
        }
        if !self.suggestions.is_empty() {
            error.insert("suggestions".into(), self.suggestions.to_vec().into());
        }
        if let Some(hint) = &self.hint {
            error.insert("hint".into(), json!({ "text": hint }));
        } else if self.reason.is_some() && field.is_none() {
            error.insert("hint".into(), argv::schema_hint(command));
        }
        if let Some(field) = field {
            error.insert("field".into(), field.into());
        }
        if !self.extra.is_empty() {
            error.insert("x-lute".into(), Value::Object(self.extra.clone()));
        }
        Value::Object(error)
    }
}

/// A document the loader could not read.
impl From<lute_load::ReadError> for CliError {
    fn from(error: lute_load::ReadError) -> Self {
        CliError::io(&error.path, error.source.kind(), error.to_string())
    }
}

/// The human message, as [`fail`] prints it.
impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

/// Why `path` cannot be read, by the failure's `kind`: it is not there, the
/// system refuses it, or it is not what the command needs.
fn unreadable(path: &Path, kind: std::io::ErrorKind) -> ErrorCode {
    use std::io::ErrorKind;
    match kind {
        ErrorKind::NotFound => ErrorCode::PathNotFound,
        // `a.txt/b` is not there; `a.txt` read as a directory is.
        ErrorKind::NotADirectory if !path.exists() => ErrorCode::PathNotFound,
        ErrorKind::PermissionDenied => ErrorCode::PathDenied,
        _ => ErrorCode::PathInvalid,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_read_names_why() {
        let scratch = lute_scratch::ScratchDir::new();
        let file = scratch.join("scene.lute");
        std::fs::write(&file, [0xff]).unwrap();
        let code = |path: &Path| {
            let kind = std::fs::read_to_string(path).unwrap_err().kind();
            CliError::io(path, kind, "m").code
        };
        assert_eq!(code(&scratch.join("absent.lute")), ErrorCode::PathNotFound);
        assert_eq!(code(&file.join("under-a-file")), ErrorCode::PathNotFound);
        assert_eq!(code(&file), ErrorCode::PathInvalid);
        assert_eq!(code(file.parent().unwrap()), ErrorCode::PathInvalid);
    }

    #[test]
    fn a_line_is_compact_and_its_strings_keep_their_spaces() {
        let answer = Answer {
            error: Some(CliError::new(
                ErrorCode::CheckFailed,
                "two words\nand a line",
            )),
            data: Some((&outputs::CHECK, r#"{"files":[]}"#.to_string())),
        };
        let line = answer.line(&["a note".to_string()]);
        let value: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(line.len(), value.to_string().len() + 1, "no space: {line}");
        assert_eq!(line.matches('\n').count(), 1);
        assert_eq!(value["ok"], false);
        assert_eq!(value["data"], json!({ "files": [] }));
        assert_eq!(value["error"]["message"], "two words\nand a line");
        assert_eq!(
            value["meta"]["warnings"],
            json!([{ "code": "COMMAND_NOTED", "message": "a note" }])
        );
        assert_eq!(answer.exit(), 1);
    }
}
