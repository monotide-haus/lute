use crate::envelope::{self, CliError, Outcome, outputs};
use crate::project::model_cli_error_with_message;
use lute_model::{ModelOptions, ProjectModel, impact};
use std::path::Path;
use std::process::ExitCode;

pub(crate) fn run_impact(
    dir: &Path,
    target: &str,
    json: bool,
    providers: Option<&Path>,
) -> ExitCode {
    let query_target = match impact::ImpactTarget::parse(target) {
        Ok(t) => t,
        Err(e) => {
            return envelope::fail(
                CliError::usage(format!("lute impact: {e}")).with_argument("--node"),
            );
        }
    };
    let opts = ModelOptions {
        providers: providers.map(std::path::Path::to_path_buf),
        compile: true,
        ..ModelOptions::default()
    };
    let model = match ProjectModel::build_single_root(dir, &opts) {
        Ok(m) => m,
        Err(e) => {
            return envelope::fail(model_cli_error_with_message(
                dir,
                &e,
                format!("lute impact: {e}"),
            ));
        }
    };
    if let Some(code) = crate::project::manifest_failure([&model], None) {
        return code;
    }
    if let Err(e) = impact::validate(&model, &query_target) {
        return envelope::fail(
            CliError::usage(format!("lute impact: {e}")).with_argument("--node"),
        );
    }
    let report = impact::query(&model, &query_target);
    if json {
        envelope::emit_report(&outputs::IMPACT, Outcome::Success, &report)
    } else {
        envelope::emit_text(&impact::human(&report), Outcome::Success)
    }
}
