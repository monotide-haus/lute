#![expect(
    dead_code,
    reason = "each integration-test binary compiles this module on its own and uses a different subset of it"
)]

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub const BIN: &str = env!("CARGO_BIN_EXE_lute");

/// A unique temporary project directory removed when the test finishes.
pub struct TempProject {
    dir: lute_scratch::ScratchDir,
}

impl TempProject {
    pub fn new(tag: &str) -> Self {
        Self {
            dir: lute_scratch::ScratchDir::named(tag),
        }
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    pub fn write(&self, relative: impl AsRef<Path>, text: &str) -> PathBuf {
        let path = self.dir.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create temporary project parent");
        }
        std::fs::write(&path, text).expect("write temporary project file");
        path
    }
}

impl Deref for TempProject {
    type Target = Path;
    fn deref(&self) -> &Path {
        self.path()
    }
}

impl AsRef<Path> for TempProject {
    fn as_ref(&self) -> &Path {
        self.path()
    }
}

pub fn run_cli<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    Command::new(BIN).args(args).output().expect("run lute CLI")
}

/// The whole answer of a `--json` call, checked against what every answer
/// owes: one compact line, nothing on stderr, exit status 0, 1 or 2, `ok`
/// exactly when it is 0, `error` exactly when it is not, `error.refused`
/// exactly when it is 2, and `data` on every success and no refusal.
#[track_caller]
pub fn answer(output: &Output) -> serde_json::Value {
    let stdout = std::str::from_utf8(&output.stdout).expect("stdout is UTF-8");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stdout
        .strip_suffix('\n')
        .unwrap_or_else(|| panic!("the answer ends with a newline: {stdout:?}; stderr: {stderr}"));
    assert!(!line.contains('\n'), "the answer is one line: {stdout}");
    let value: serde_json::Value = serde_json::from_str(line)
        .unwrap_or_else(|error| panic!("invalid CLI JSON ({error}): {stdout}; stderr: {stderr}"));
    assert_eq!(
        stderr, "",
        "a --json call writes nothing on stderr: {value}"
    );
    assert_eq!(value["meta"]["contract"], "atip/2", "{value}");
    let code = output.status.code();
    assert!(matches!(code, Some(0..=2)), "exit status {code:?}: {value}");
    assert_eq!(value["ok"], code == Some(0), "{code:?}: {value}");
    let error = value.get("error");
    assert_eq!(error.is_some(), code != Some(0), "{code:?}: {value}");
    if let Some(error) = error {
        assert_eq!(error["refused"], code == Some(2), "{code:?}: {value}");
    }
    // A success has a report and a refusal none; a command that ran and
    // failed has one when it got that far.
    match code {
        Some(0) => assert!(value.get("data").is_some(), "no data: {value}"),
        Some(2) => assert!(value.get("data").is_none(), "data: {value}"),
        _ => {}
    }
    value
}

/// The report of a `--json` call: the `data` of its answer.
#[track_caller]
pub fn data(output: &Output) -> serde_json::Value {
    let mut value = answer(output);
    match value.get_mut("data") {
        Some(data) => data.take(),
        None => panic!("the answer has no data: {value}"),
    }
}

/// The error of a `--json` call that did not succeed.
#[track_caller]
pub fn error(output: &Output) -> serde_json::Value {
    let mut value = answer(output);
    match value.get_mut("error") {
        Some(error) => error.take(),
        None => panic!("the answer has no error: {value}"),
    }
}
