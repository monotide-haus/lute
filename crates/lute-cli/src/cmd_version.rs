//! `lute version`.

use std::process::ExitCode;

use serde_json::json;

use crate::envelope::{emit_report, outputs, Outcome};

/// Print the three independent version axes (docs/versioning.md): the
/// TOOLCHAIN version (this CLI + the workspace crates, `CARGO_PKG_VERSION`),
/// the LANGUAGE version ([`lute_check::LUTE_LANG_VERSION`] — the grammar and
/// semantics the checker enforces), and the IR schema version
/// ([`lute_compile::LUTE_IR_VERSION`] — stamped as `irVersion` in every
/// compiled artifact). The three bump independently (a toolchain release need
/// not move the language, and vice versa). Always exit `0`.
pub(crate) fn run_version(json: bool) -> ExitCode {
    let toolchain = env!("CARGO_PKG_VERSION");
    let language = lute_check::LUTE_LANG_VERSION;
    let ir = lute_compile::LUTE_IR_VERSION;
    if json {
        let data = json!({ "toolchain": toolchain, "language": language, "ir": ir });
        return emit_report(&outputs::VERSION, Outcome::Success, &data);
    }
    println!("lute toolchain {toolchain}");
    println!("language      {language}");
    println!("IR schema     {ir}");
    ExitCode::SUCCESS
}
