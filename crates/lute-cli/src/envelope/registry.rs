//! The error registry (dsl 0.54.0 §4): every code a JSON-mode failure can
//! carry, with its reasons. A code's condition — the word after its subject —
//! fixes `refused` and the exit status; no code is retryable. The committed
//! copy callers and CI read is the `registry` of
//! `conformance/atip/atip.fixture.json`, which a test keeps equal to this one.

/// Why an [`ErrorCode::InputInvalid`] refusal was raised (ATIP-0002 4.3, CLI reasons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    /// The input is an array or NDJSON, and the operation takes no batch.
    BatchUnsupported,
    /// Arguments that are each valid but not together.
    Constraint,
    /// A control argument is a key of the input document.
    ControlInDocument,
    /// The input source is empty.
    Empty,
    /// An argument's value is not one the command takes.
    InvalidValue,
    /// A required argument is absent.
    MissingArgument,
    /// The input is not JSON.
    NotJson,
    /// The input is JSON and not an object.
    NotObject,
    /// The input is to be read from standard input, which is a terminal.
    StdinTty,
    /// The command line itself is malformed: an option without its value, or
    /// one given twice.
    Syntax,
    /// An option or operand the command does not declare.
    UnknownArgument,
    /// The input file cannot be read.
    Unreadable,
}

impl Reason {
    #[cfg(test)]
    const ALL: [Reason; 12] = [
        Reason::BatchUnsupported,
        Reason::Constraint,
        Reason::ControlInDocument,
        Reason::Empty,
        Reason::InvalidValue,
        Reason::MissingArgument,
        Reason::NotJson,
        Reason::NotObject,
        Reason::StdinTty,
        Reason::Syntax,
        Reason::UnknownArgument,
        Reason::Unreadable,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Reason::BatchUnsupported => "BATCH_UNSUPPORTED",
            Reason::Constraint => "CONSTRAINT",
            Reason::ControlInDocument => "CONTROL_IN_DOCUMENT",
            Reason::Empty => "EMPTY",
            Reason::InvalidValue => "INVALID_VALUE",
            Reason::MissingArgument => "MISSING_ARGUMENT",
            Reason::NotJson => "NOT_JSON",
            Reason::NotObject => "NOT_OBJECT",
            Reason::StdinTty => "STDIN_TTY",
            Reason::Syntax => "SYNTAX",
            Reason::UnknownArgument => "UNKNOWN_ARGUMENT",
            Reason::Unreadable => "UNREADABLE",
        }
    }

    pub(crate) fn from_str(reason: &str) -> Option<Self> {
        Some(match reason {
            "BATCH_UNSUPPORTED" => Reason::BatchUnsupported,
            "CONSTRAINT" => Reason::Constraint,
            "CONTROL_IN_DOCUMENT" => Reason::ControlInDocument,
            "EMPTY" => Reason::Empty,
            "INVALID_VALUE" => Reason::InvalidValue,
            "MISSING_ARGUMENT" => Reason::MissingArgument,
            "NOT_JSON" => Reason::NotJson,
            "NOT_OBJECT" => Reason::NotObject,
            "STDIN_TTY" => Reason::StdinTty,
            "SYNTAX" => Reason::Syntax,
            "UNKNOWN_ARGUMENT" => Reason::UnknownArgument,
            "UNREADABLE" => Reason::Unreadable,
            _ => return None,
        })
    }
}

/// Declares [`ErrorCode`] with each code's wire name and what it means — the
/// `error.message` of a command that answers with a report.
macro_rules! error_codes {
    ($($(#[$doc:meta])* $variant:ident = $code:literal: $meaning:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum ErrorCode {
            $($(#[$doc])* $variant,)*
        }

        impl ErrorCode {
            #[cfg(test)]
            const ALL: &[ErrorCode] = &[$(ErrorCode::$variant,)*];

            pub(crate) fn as_str(self) -> &'static str {
                match self {
                    $(ErrorCode::$variant => $code,)*
                }
            }

            pub(crate) fn meaning(self) -> &'static str {
                match self {
                    $(ErrorCode::$variant => $meaning,)*
                }
            }

            pub(crate) fn from_str(code: &str) -> Option<Self> {
                match code {
                    $($code => Some(ErrorCode::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

error_codes! {
    /// The command line is invalid; [`Reason`] says how.
    InputInvalid = "INPUT_INVALID": "the command line is invalid",
    /// An argument is given both on the command line and in `--input`.
    InputConflict = "INPUT_CONFLICT": "an argument is given both on the command line and in --input",
    /// Registered by the contract; an `--input` document exceeds the operation's `maxBytes`.
    InputTooLarge = "INPUT_TOO_LARGE": "the request is larger than the command takes",
    OperationNotFound = "OPERATION_NOT_FOUND": "there is no such command",
    OperationRequired = "OPERATION_REQUIRED": "the command line names no command",
    /// Registered by the contract; lute reads no credential.
    AuthenticationRequired = "AUTHENTICATION_REQUIRED": "the command needs a credential",
    /// A defect in lute itself.
    Internal = "INTERNAL": "lute failed unexpectedly",

    PathNotFound = "PATH_NOT_FOUND": "a path does not exist",
    PathDenied = "PATH_DENIED": "the system refuses access to a path",
    /// The path exists and can be opened, and is not what the command reads
    /// (a directory, text that is not UTF-8).
    PathInvalid = "PATH_INVALID": "a path cannot be read as the command needs it",
    /// A command that creates a file found one in its place.
    PathExists = "PATH_EXISTS": "a path the command would create already exists",
    /// An input file is not valid for the command.
    DocumentInvalid = "DOCUMENT_INVALID": "an input file is not valid for the command",
    /// The command did its work and could not write the result.
    OutputFailed = "OUTPUT_FAILED": "the command could not write its output",

    PatchStale = "PATCH_STALE": "the project changed since the patch was made",
    PatchTargetInvalid = "PATCH_TARGET_INVALID": "the patch names a target it cannot edit",
    PatchEditInvalid = "PATCH_EDIT_INVALID": "an edit of the patch cannot be applied",
    PatchResultInvalid = "PATCH_RESULT_INVALID": "the patched project does not check",
    PatchPreserveConflict = "PATCH_PRESERVE_CONFLICT": "the patch changes what it says it preserves",
    PatchFormatInvalid = "PATCH_FORMAT_INVALID": "a patched file is not in canonical form",

    BeatsFailed = "BEATS_FAILED": "the project's beats cannot be listed",
    CalendarFailed = "CALENDAR_FAILED": "the project does not compile, so its calendar cannot be evaluated",
    CheckFailed = "CHECK_FAILED": "the check found errors",
    CompileFailed = "COMPILE_FAILED": "the source does not compile",
    ConstraintsFailed = "CONSTRAINTS_FAILED": "a constraint does not hold",
    ContextFailed = "CONTEXT_FAILED": "the project surface does not resolve",
    DoctorFailed = "DOCTOR_FAILED": "a doctor check failed",
    ExprFailed = "EXPR_FAILED": "the condition does not lower",
    FixFailed = "FIX_FAILED": "a fix applies and was not written",
    FmtFailed = "FMT_FAILED": "a file is not in canonical form",
    ImpactFailed = "IMPACT_FAILED": "the project's impact cannot be answered",
    LintFailed = "LINT_FAILED": "the lint found errors",
    LocImportFailed = "LOC_IMPORT_FAILED": "a translation file is not valid",
    LoreFailed = "LORE_FAILED": "the project's lore cannot be reported",
    /// The patch was accepted and changes what the project means.
    PatchFailed = "PATCH_FAILED": "the patch was accepted and changes the project's meaning",
    PlayFailed = "PLAY_FAILED": "the play failed",
    PlayIncomplete = "PLAY_INCOMPLETE": "the play stopped at something it could not decide",
    RunFailed = "RUN_FAILED": "the execution IR cannot be run",
    RunIncomplete = "RUN_INCOMPLETE": "the run stopped at a choice the mocks do not decide",
    ScenarioFailed = "SCENARIO_FAILED": "the project's scenario cannot be read",
    ScenarioReachFailed = "SCENARIO_REACH_FAILED": "an ending is unreachable",
    TagFailed = "TAG_FAILED": "a tag is missing and was not written",
    TestFailed = "TEST_FAILED": "a test failed",
    TraceFailed = "TRACE_FAILED": "the trace was refused",
    TraceIncomplete = "TRACE_INCOMPLETE": "the trace stopped at a guard it could not decide",
}

impl ErrorCode {
    /// Whether the command refused before doing anything (exit `2`) rather
    /// than ran and answered negatively (exit `1`).
    pub(crate) fn refused(self) -> bool {
        let code = self.as_str();
        !(code.ends_with("_FAILED") || code.ends_with("_INCOMPLETE") || self == ErrorCode::Internal)
    }

    /// The exit status of a failure with this code.
    pub(crate) fn exit(self) -> u8 {
        if self.refused() { 2 } else { 1 }
    }

    /// The code of a command that ran and answered negatively; `None` for a
    /// command that has no such answer.
    pub(crate) fn failed(command: &str) -> Option<Self> {
        Some(match command {
            "beats" => ErrorCode::BeatsFailed,
            "calendar" => ErrorCode::CalendarFailed,
            "check" => ErrorCode::CheckFailed,
            "compile" => ErrorCode::CompileFailed,
            "constraints" => ErrorCode::ConstraintsFailed,
            "context" => ErrorCode::ContextFailed,
            "doctor" => ErrorCode::DoctorFailed,
            "expr" => ErrorCode::ExprFailed,
            "fix" => ErrorCode::FixFailed,
            "fmt" => ErrorCode::FmtFailed,
            "impact" => ErrorCode::ImpactFailed,
            "lint" => ErrorCode::LintFailed,
            "loc import" => ErrorCode::LocImportFailed,
            "lore" => ErrorCode::LoreFailed,
            "patch" => ErrorCode::PatchFailed,
            "play" => ErrorCode::PlayFailed,
            "run" => ErrorCode::RunFailed,
            "scenario graph" | "scenario envelope" | "scenario knowledge" => {
                ErrorCode::ScenarioFailed
            }
            "scenario reach" => ErrorCode::ScenarioReachFailed,
            "tag" => ErrorCode::TagFailed,
            "test" => ErrorCode::TestFailed,
            "trace" => ErrorCode::TraceFailed,
            _ => return None,
        })
    }

    /// The code of a walk that stopped before its end.
    pub(crate) fn incomplete(command: &str) -> Option<Self> {
        Some(match command {
            "play" => ErrorCode::PlayIncomplete,
            "run" => ErrorCode::RunIncomplete,
            "trace" => ErrorCode::TraceIncomplete,
            _ => return None,
        })
    }
}

/// The one warning code: a line the command prints beside its result in text
/// mode, carried in `meta.warnings` because JSON mode leaves stderr empty.
pub(crate) const NOTE: &str = "COMMAND_NOTED";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// The sixteen conditions of the contract, refusals first.
    const REFUSALS: [&str; 13] = [
        "INVALID",
        "REQUIRED",
        "NOT_FOUND",
        "EXISTS",
        "CONFLICT",
        "STALE",
        "EXPIRED",
        "DENIED",
        "UNSUPPORTED",
        "TOO_LARGE",
        "LIMITED",
        "CORRUPT",
        "UNAVAILABLE",
    ];

    #[test]
    fn every_code_follows_the_subject_condition_grammar() {
        for code in ErrorCode::ALL {
            let name = code.as_str();
            assert!(name.len() <= 63, "{name}");
            if *code == ErrorCode::Internal {
                continue;
            }
            let ends = |condition: &&str| {
                name.strip_suffix(*condition)
                    .and_then(|subject| subject.strip_suffix('_'))
                    .is_some_and(|subject| !subject.is_empty())
            };
            let refusal = REFUSALS.iter().any(ends);
            let ran = ["FAILED", "INCOMPLETE"].iter().any(ends);
            assert!(refusal ^ ran, "{name} names one condition");
            assert_eq!(code.refused(), refusal, "{name}");
        }
    }

    #[test]
    fn the_committed_fixture_lists_exactly_the_codes_the_cli_can_emit() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../conformance/atip/atip.fixture.json"
        );
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let fixture: Value = serde_json::from_str(&text).unwrap();
        let expected: Vec<Value> = ErrorCode::ALL
            .iter()
            .map(|code| {
                let mut row = json!({
                    "code": code.as_str(),
                    "refused": code.refused(),
                    "retryable": false,
                });
                if *code == ErrorCode::InputInvalid {
                    row["reasons"] = Reason::ALL.iter().map(|r| r.as_str()).collect();
                } else if *code == ErrorCode::InputTooLarge {
                    row["reasons"] = json!(["TOO_MANY_BYTES"]);
                }
                row
            })
            .collect();
        assert_eq!(fixture["registry"], Value::Array(expected), "{path}");
        assert_eq!(fixture["warnings"], json!([NOTE]), "{path}");
    }
}
