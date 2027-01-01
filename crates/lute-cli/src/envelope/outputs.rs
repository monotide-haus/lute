//! The machine-readable outputs of each command (dsl 0.54.0 §2): the one
//! table the envelope's `meta` and `lute schema` read.

/// One machine-readable output of a command.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Output {
    /// The output's name: `meta.output` when the command has several.
    pub(crate) name: &'static str,
    /// The `<major>.<minor>` of the shape of `data`: a minor adds a member, a
    /// major changes or removes one. `None` for an output that is no envelope.
    pub(crate) schema_version: Option<&'static str>,
}

/// An enveloped output `--json` selects.
const fn enveloped_output(name: &'static str, version: &'static str) -> Output {
    Output {
        name,
        schema_version: Some(version),
    }
}

pub(crate) static CHECK: Output = enveloped_output("check", "1.0");
pub(crate) static IMPACT: Output = enveloped_output("impact", "1.0");
pub(crate) static CONSTRAINTS: Output = enveloped_output("constraints", "1.0");
pub(crate) static LINT: Output = enveloped_output("lint", "1.0");
pub(crate) static TAG: Output = enveloped_output("tag", "1.0");
pub(crate) static FIX: Output = enveloped_output("fix", "1.0");
pub(crate) static FMT: Output = enveloped_output("fmt", "1.1");
pub(crate) static CATALOG_REFRESH: Output = enveloped_output("catalogRefresh", "1.0");
pub(crate) static INIT: Output = enveloped_output("init", "1.0");
pub(crate) static NEW: Output = enveloped_output("new", "1.0");
/// The execution IR `lute compile <FILE> --json` answers.
pub(crate) static EXECUTION_IR: Output = enveloped_output("executionIr", "1.0");
/// What `lute compile -o` wrote.
pub(crate) static COMPILE_FILES: Output = enveloped_output("files", "1.0");
/// Why a document or project did not compile.
pub(crate) static COMPILE_DIAGNOSTICS: Output = enveloped_output("diagnostics", "1.0");
pub(crate) static EXPR: Output = enveloped_output("expr", "1.0");
pub(crate) static SURFACE: Output = enveloped_output("surface", "1.0");
pub(crate) static CONTEXT_NODE: Output = enveloped_output("node", "1.0");
pub(crate) static CONTEXT_POSITION: Output = enveloped_output("position", "1.0");
pub(crate) static DIFF: Output = enveloped_output("diff", "1.0");
pub(crate) static PATCH: Output = enveloped_output("patch", "1.0");
pub(crate) static TRACE: Output = enveloped_output("trace", "1.0");
pub(crate) static RUN: Output = enveloped_output("run", "1.0");
pub(crate) static PLAY: Output = enveloped_output("play", "1.0");
pub(crate) static TEST: Output = enveloped_output("test", "1.0");
pub(crate) static SCENARIO: Output = enveloped_output("scenario", "1.0");
pub(crate) static SCENARIO_REACH: Output = enveloped_output("scenarioReach", "1.0");
pub(crate) static SCENARIO_ENVELOPE: Output = enveloped_output("scenarioEnvelope", "1.0");
pub(crate) static SCENARIO_KNOWLEDGE: Output = enveloped_output("scenarioKnowledge", "1.0");
pub(crate) static BEATS: Output = enveloped_output("beats", "1.0");
pub(crate) static CALENDAR: Output = enveloped_output("calendar", "1.0");
pub(crate) static REFS: Output = enveloped_output("refs", "1.0");
pub(crate) static LORE: Output = enveloped_output("lore", "1.0");
/// The units `lute loc export --json` answers.
pub(crate) static LOC_UNITS: Output = enveloped_output("units", "1.0");
/// What `lute loc export -o` wrote.
pub(crate) static LOC_FILE: Output = enveloped_output("file", "1.0");
pub(crate) static LOC_REPORT: Output = enveloped_output("locReport", "1.0");
pub(crate) static LOC_IMPORT: Output = enveloped_output("locImport", "1.0");
pub(crate) static DOCTOR: Output = enveloped_output("doctor", "1.0");
pub(crate) static EXPLAIN: Output = enveloped_output("explain", "1.0");
pub(crate) static VERSION: Output = enveloped_output("version", "1.0");
/// A `schema` answer carries the minor of the contract it describes, not a
/// version of its own (ATIP-0001 1.5).
pub(crate) static SCHEMA: Output = enveloped_output("schema", super::CONTRACT_VERSION);

/// The outputs of each command, by command id. A command absent here has
/// none.
static OUTPUTS: &[(&str, &[&Output])] = &[
    ("check", &[&CHECK]),
    ("impact", &[&IMPACT]),
    ("constraints", &[&CONSTRAINTS]),
    ("lint", &[&LINT]),
    ("tag", &[&TAG]),
    ("fix", &[&FIX]),
    ("fmt", &[&FMT]),
    ("catalog refresh", &[&CATALOG_REFRESH]),
    ("init", &[&INIT]),
    ("new scene", &[&NEW]),
    ("new quest", &[&NEW]),
    ("new lore", &[&NEW]),
    ("new schema", &[&NEW]),
    (
        "compile",
        &[&EXECUTION_IR, &COMPILE_FILES, &COMPILE_DIAGNOSTICS],
    ),
    ("expr", &[&EXPR]),
    ("context", &[&SURFACE, &CONTEXT_NODE, &CONTEXT_POSITION]),
    ("diff", &[&DIFF]),
    ("patch", &[&PATCH]),
    ("trace", &[&TRACE]),
    ("run", &[&RUN]),
    ("play", &[&PLAY]),
    ("test", &[&TEST]),
    ("scenario graph", &[&SCENARIO]),
    ("scenario reach", &[&SCENARIO_REACH]),
    ("scenario envelope", &[&SCENARIO_ENVELOPE]),
    ("scenario knowledge", &[&SCENARIO_KNOWLEDGE]),
    ("beats", &[&BEATS]),
    ("calendar", &[&CALENDAR]),
    ("refs", &[&REFS]),
    ("lore", &[&LORE]),
    ("loc export", &[&LOC_UNITS, &LOC_FILE]),
    ("loc report", &[&LOC_REPORT]),
    ("loc import", &[&LOC_IMPORT]),
    ("doctor", &[&DOCTOR]),
    ("explain", &[&EXPLAIN]),
    ("version", &[&VERSION]),
    ("schema", &[&SCHEMA]),
];

/// The outputs of the command `id`; empty for a command without one.
pub(crate) fn outputs(id: &str) -> &'static [&'static Output] {
    OUTPUTS
        .iter()
        .find(|(name, _)| *name == id)
        .map_or(&[], |(_, outputs)| outputs)
}

/// The outputs of the command `id` that are envelopes, first one first.
pub(crate) fn enveloped(id: &str) -> impl Iterator<Item = &'static Output> + use<> {
    outputs(id)
        .iter()
        .copied()
        .filter(|output| output.schema_version.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_with_json_has_an_enveloped_output_and_its_names_are_unique() {
        fn walk(command: &clap::Command, id: &str) {
            for sub in command.get_subcommands().filter(|c| c.get_name() != "help") {
                let id = format!("{id} {}", sub.get_name());
                let id = id.trim_start();
                let is_leaf = !sub.get_subcommands().any(|c| c.get_name() != "help");
                if is_leaf {
                    assert!(enveloped(id).next().is_some(), "{id} answers with --json");
                }
                let mut names: Vec<&str> = outputs(id).iter().map(|o| o.name).collect();
                let count = names.len();
                names.sort_unstable();
                names.dedup();
                assert_eq!(names.len(), count, "{id}");
                walk(sub, id);
            }
        }
        walk(&crate::spec::cli_command(), "");
    }

    #[test]
    fn output_names_and_versions_follow_the_contract() {
        for output in OUTPUTS.iter().flat_map(|(_, outputs)| *outputs) {
            assert!(
                output.name.chars().all(|c| c.is_ascii_alphanumeric())
                    && output.name.starts_with(|c: char| c.is_ascii_alphabetic()),
                "{}",
                output.name
            );
            if let Some(version) = output.schema_version {
                let (major, minor) = version.split_once('.').expect(output.name);
                assert!(major.parse::<u32>().is_ok() && minor.parse::<u32>().is_ok());
            }
        }
    }
}
