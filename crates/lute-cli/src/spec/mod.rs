//! ATIP 2.0 CLI L1 catalog projection and request input processing.
//!
//! [`cli_command`] is the single clap command tree that drives both catalog
//! projection ([`Table::project`]) and `--help` output. [`projection`] caches
//! the projected ATIP catalog (`tree`, `collections`, `operations`, `schemas`,
//! error/warning registries) once per process, and [`input_spec`] supplies the
//! typed [`atip::input::Spec`] for each leaf operation.

pub(crate) mod input;
pub(crate) mod meta;
pub(crate) mod registry;

use std::collections::BTreeMap;
use std::sync::OnceLock;

use atip::catalog::Catalog;
use atip::doc::{Argument, Constraint, InputDoc, Level};
use atip::project::Projection;
use clap::{Arg, Command, CommandFactory};

use crate::cli::Cli;

/// Owned input specification for one operation, cached for the process lifetime
/// so [`input_spec`] can hand out a `'static` [`atip::input::Spec`].
struct OwnedSpec {
    operation: String,
    arguments: Vec<Argument>,
    constraints: Vec<Constraint>,
    input: InputDoc,
}

static PROJECTION: OnceLock<Projection> = OnceLock::new();
static INPUT_SPECS: OnceLock<BTreeMap<String, OwnedSpec>> = OnceLock::new();

/// The full clap command tree for `lute`: `Cli::command()` plus ATIP's built-in
/// `schema` command, the global `--input <JSON|FILE|->` transport option, and
/// the ATIP-0035 §1.3 `--help` header pointing agents at `lute schema --json`.
pub(crate) fn cli_command() -> Command {
    let cmd = Cli::command()
        .subcommand(atip::project::schema_command())
        .arg(
            Arg::new("input")
                .long("input")
                .value_name("JSON|FILE|-")
                .global(true)
                .help("Arguments as a JSON object, a file path, or `-` for stdin"),
        );
    let mut cmd = atip::project::point_help_at_schema(cmd, "lute", Level::L1);
    cmd.build();
    cmd
}

/// The projected ATIP 2.0 CLI L1 catalog of `lute`, built once per process.
pub(crate) fn projection() -> &'static Projection {
    PROJECTION.get_or_init(|| {
        meta::table()
            .project(&cli_command())
            .expect("lute CLI command tree and ATIP table must project cleanly")
    })
}

/// The [`Catalog`] that serves `lute schema`, argv validation, and help refusals.
pub(crate) fn catalog() -> &'static Catalog {
    &projection().catalog
}

/// The ATIP input specification for the leaf operation `operation` (dotted id,
/// e.g. `"check"` or `"scenario.reach"`).
pub(crate) fn input_spec(operation: &str) -> Option<atip::input::Spec<'static>> {
    let specs = INPUT_SPECS.get_or_init(|| {
        let proj = projection();
        let mut map = BTreeMap::new();
        for op in &proj.operations {
            let is_item = proj
                .catalog
                .operation(&op.operation)
                .is_some_and(|doc| proj.catalog.is_item_operation(doc));
            let arguments = atip::input::full_arguments(
                &op.arguments,
                &op.outputs,
                &proj.tree.arguments,
                is_item,
                true,
            );
            map.insert(
                op.operation.clone(),
                OwnedSpec {
                    operation: op.operation.clone(),
                    arguments,
                    constraints: op.constraints.clone(),
                    input: op.input,
                },
            );
        }
        map
    });
    let owned = specs.get(operation)?;
    Some(atip::input::Spec {
        operation: &owned.operation,
        arguments: &owned.arguments,
        constraints: &owned.constraints,
        input: owned.input,
        errors: registry::ERROR_REGISTRY,
        catalog: catalog(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_catalog_has_no_atip_contract_problems() {
        let problems = atip::check::catalog_problems(catalog());
        assert!(
            problems.is_empty(),
            "ATIP catalog problems:\n{}",
            problems
                .iter()
                .map(|p| format!("  {p}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}
