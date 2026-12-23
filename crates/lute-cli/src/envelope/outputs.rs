//! The machine-readable outputs of each command (dsl 0.54.0 §2): the one
//! table the envelope's `meta` and `lute schema` read.

/// What a machine-readable output is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputKind {
    /// A report about the project.
    Report,
    /// A document engines or tools consume.
    Artifact,
    /// A line-delimited stream with its own protocol.
    Stream,
}

impl OutputKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            OutputKind::Report => "report",
            OutputKind::Artifact => "artifact",
            OutputKind::Stream => "stream",
        }
    }
}

/// One machine-readable output of a command.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Output {
    /// The output's name: `meta.output` when the command has several.
    pub(crate) name: &'static str,
    /// The flags selecting it; `None` for the default output.
    pub(crate) flag: Option<&'static str>,
    pub(crate) kind: OutputKind,
    /// The `<major>.<minor>` of the shape of `data`: a minor adds a member, a
    /// major changes or removes one. `None` for an output that is no envelope.
    pub(crate) schema_version: Option<&'static str>,
}

/// An enveloped report `--json` (with `flag`'s other options) selects.
const fn report(name: &'static str, flag: &'static str, version: &'static str) -> Output {
    Output {
        name,
        flag: Some(flag),
        kind: OutputKind::Report,
        schema_version: Some(version),
    }
}

/// An enveloped artifact.
const fn artifact(name: &'static str, flag: &'static str, version: &'static str) -> Output {
    Output {
        kind: OutputKind::Artifact,
        ..report(name, flag, version)
    }
}

/// An output with a form of its own: raw text, or a stream.
const fn raw(name: &'static str, flag: Option<&'static str>, kind: OutputKind) -> Output {
    Output {
        name,
        flag,
        kind,
        schema_version: None,
    }
}

pub(crate) static CHECK: Output = report("check", "--json", "1.0");
pub(crate) static IMPACT: Output = report("impact", "--json", "1.0");
pub(crate) static CONSTRAINTS: Output = report("constraints", "--json", "1.0");
pub(crate) static LINT: Output = report("lint", "--json", "1.0");
pub(crate) static TAG: Output = report("tag", "--json", "1.0");
pub(crate) static FIX: Output = report("fix", "--json", "1.0");
pub(crate) static FMT: Output = report("fmt", "--json", "1.1");
pub(crate) static CATALOG_REFRESH: Output = report("catalogRefresh", "--json", "1.0");
pub(crate) static INIT: Output = report("init", "--json", "1.0");
pub(crate) static NEW: Output = report("new", "--json", "1.0");
/// The execution IR `lute compile <FILE> --json` answers.
pub(crate) static EXECUTION_IR: Output = artifact("executionIr", "--json", "1.0");
/// What `lute compile -o` wrote.
pub(crate) static COMPILE_FILES: Output = report("files", "--json --output", "1.0");
/// Why a document or project did not compile.
pub(crate) static COMPILE_DIAGNOSTICS: Output = report("diagnostics", "--json", "1.0");
pub(crate) static EXPR: Output = report("expr", "--json", "1.0");
pub(crate) static SURFACE: Output = report("surface", "--json", "1.0");
pub(crate) static CONTEXT_NODE: Output = report("node", "--json --node", "1.0");
pub(crate) static CONTEXT_POSITION: Output = report("position", "--json --at", "1.0");
pub(crate) static DIFF: Output = report("diff", "--json", "1.0");
pub(crate) static PATCH: Output = report("patch", "--json", "1.0");
pub(crate) static TRACE: Output = report("trace", "--json", "1.0");
pub(crate) static RUN: Output = artifact("run", "--json", "1.0");
pub(crate) static PLAY: Output = report("play", "--json", "1.0");
pub(crate) static TEST: Output = report("test", "--json", "1.0");
pub(crate) static SCENARIO: Output = report("scenario", "--json", "1.0");
pub(crate) static SCENARIO_REACH: Output = report("scenarioReach", "--json", "1.0");
pub(crate) static SCENARIO_ENVELOPE: Output = report("scenarioEnvelope", "--json", "1.0");
pub(crate) static SCENARIO_KNOWLEDGE: Output = report("scenarioKnowledge", "--json", "1.0");
pub(crate) static BEATS: Output = report("beats", "--json", "1.0");
pub(crate) static CALENDAR: Output = report("calendar", "--json", "1.0");
pub(crate) static REFS: Output = report("refs", "--json", "1.0");
pub(crate) static LORE: Output = report("lore", "--json", "1.0");
/// The units `lute loc export --json` answers.
pub(crate) static LOC_UNITS: Output = artifact("units", "--json", "1.0");
/// What `lute loc export -o` wrote.
pub(crate) static LOC_FILE: Output = report("file", "--json --output", "1.0");
pub(crate) static LOC_REPORT: Output = report("locReport", "--json", "1.0");
pub(crate) static LOC_IMPORT: Output = report("locImport", "--json", "1.0");
pub(crate) static DOCTOR: Output = report("doctor", "--json", "1.0");
pub(crate) static VERSION: Output = artifact("version", "--json", "1.0");
/// A `schema` answer carries the minor of the contract it describes, not a
/// version of its own (ATIP-0001 1.5).
pub(crate) static SCHEMA: Output = report("schema", "--json", super::CONTRACT_VERSION);

static COMPILE_RAW: Output = raw("rawExecutionIr", None, OutputKind::Artifact);
static COMPILE_STREAM: Output = raw("stream", Some("--stream"), OutputKind::Stream);
static PLAY_EVENTS: Output = raw("events", Some("--events"), OutputKind::Stream);
static LOC_RAW: Output = raw("rawUnits", None, OutputKind::Artifact);
static LOC_CSV: Output = raw("csv", Some("--format csv"), OutputKind::Artifact);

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
        &[
            &EXECUTION_IR,
            &COMPILE_FILES,
            &COMPILE_DIAGNOSTICS,
            &COMPILE_RAW,
            &COMPILE_STREAM,
        ],
    ),
    ("expr", &[&EXPR]),
    ("context", &[&SURFACE, &CONTEXT_NODE, &CONTEXT_POSITION]),
    ("diff", &[&DIFF]),
    ("patch", &[&PATCH]),
    ("trace", &[&TRACE]),
    ("run", &[&RUN]),
    ("play", &[&PLAY, &PLAY_EVENTS]),
    ("test", &[&TEST]),
    ("scenario", &[&SCENARIO]),
    ("scenario reach", &[&SCENARIO_REACH]),
    ("scenario envelope", &[&SCENARIO_ENVELOPE]),
    ("scenario knowledge", &[&SCENARIO_KNOWLEDGE]),
    ("beats", &[&BEATS]),
    ("calendar", &[&CALENDAR]),
    ("refs", &[&REFS]),
    ("lore", &[&LORE]),
    ("loc export", &[&LOC_UNITS, &LOC_FILE, &LOC_RAW, &LOC_CSV]),
    ("loc report", &[&LOC_REPORT]),
    ("loc import", &[&LOC_IMPORT]),
    ("doctor", &[&DOCTOR]),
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
    use crate::cli::Cli;
    use clap::CommandFactory;

    #[test]
    fn every_command_with_json_has_an_enveloped_output_and_its_names_are_unique() {
        fn walk(command: &clap::Command, id: &str) {
            for sub in command.get_subcommands().filter(|c| c.get_name() != "help") {
                let id = format!("{id} {}", sub.get_name());
                let id = id.trim_start();
                if sub.get_arguments().any(|a| a.get_long() == Some("json")) {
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
        walk(&Cli::command(), "");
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
