//! The ATIP 2.0 CLI L1 metadata table for `lute`: collections, shared arguments,
//! per-operation effects/idempotency/outputs/schemas/examples/constraints, and
//! the error and warning registries.

use atip::doc::{Constraint, Idempotency, Level, On, Output, ValueType, schema_ref};
use atip::project::{ArgRow, Collection, Op, Table};
use serde_json::{Value, json};

use crate::spec::registry::{ERROR_REGISTRY, WARNING_REGISTRY};

/// Maximum `--input` document size in bytes (8 MiB).
pub(crate) const MAX_BYTES: u64 = 8 * 1024 * 1024;

fn object_schema() -> Value {
    json!({ "type": "object" })
}

fn array_schema() -> Value {
    json!({ "type": "array" })
}

fn report_op(effect: Op, schema_name: &str, example: Value, errors: &[&str]) -> Op {
    effect
        .max_bytes(MAX_BYTES)
        .report(schema_name)
        .schema(schema_name, object_schema())
        .example(example)
        .errors(errors.iter().copied())
}

fn patch_x_lute() -> Value {
    let mut request = json!({
        "argument": "FILE",
        "kind": "request",
        "format": "json",
    });
    if let (Value::Object(target), Value::Object(description)) = (
        &mut request,
        lute_model::patch::request::patch_request_description(),
    ) {
        target.extend(description);
    }
    json!({ "inputs": [request] })
}

/// Build the full ATIP 2.0 CLI L1 [`Table`] for `lute`.
pub(crate) fn table() -> Table {
    let io_read: &[&str] = &["PATH_NOT_FOUND", "PATH_DENIED", "PATH_INVALID"];
    let mut table = Table::new("lute", env!("CARGO_PKG_VERSION"), Level::L1)
        .surface("v1")
        .schema_example("check")
        .collection("catalog", Collection::new().singleton())
        .collection("new", Collection::new().singleton())
        .collection("loc", Collection::new().singleton())
        .collection("scenario", Collection::new().singleton())
        .share("project")
        .share("providers")
        .share("permissionProfile")
        .share("deny")
        .share("denyWarnings")
        .argument("deny", ArgRow::new().value_type(ValueType::String))
        .errors(ERROR_REGISTRY.iter().copied())
        .warnings(WARNING_REGISTRY.iter().copied());

    // Root read operations
    table = table
        .op(
            "check",
            report_op(
                Op::read(),
                "CheckReport",
                json!({ "project": "." }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "CHECK_FAILED",
                ],
            ),
        )
        .op(
            "impact",
            report_op(
                Op::read(),
                "ImpactReport",
                json!({ "node": "scene:intro" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "IMPACT_FAILED",
                ],
            ),
        )
        .op(
            "constraints",
            report_op(
                Op::read(),
                "ConstraintsReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "CONSTRAINTS_FAILED",
                ],
            ),
        )
        .op(
            "lint",
            report_op(
                Op::read(),
                "LintReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "LINT_FAILED",
                ],
            ),
        )
        .op(
            "compile",
            Op::write(Idempotency::ReplaySafe)
                .max_bytes(MAX_BYTES)
                .output(Output::Artifact {
                    schema_ref: schema_ref("executionIr"),
                    media_type: "application/json".to_string(),
                    schema_version: "1.0".to_string(),
                    when: Some("when compiling a single document without --output".to_string()),
                })
                .output(Output::Report {
                    schema_ref: schema_ref("files"),
                    schema_version: "1.0".to_string(),
                    batch: false,
                    when: Some("when --output is given".to_string()),
                    fields: None,
                })
                .output(Output::Report {
                    schema_ref: schema_ref("diagnostics"),
                    schema_version: "1.0".to_string(),
                    batch: false,
                    when: Some("when check or compilation fails".to_string()),
                    fields: None,
                })
                .schema("executionIr", object_schema())
                .schema("files", object_schema())
                .schema("diagnostics", object_schema())
                .example(json!({}))
                .errors([
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "OUTPUT_FAILED",
                    "COMPILE_FAILED",
                ]),
        )
        .op(
            "expr",
            report_op(
                Op::read(),
                "ExprReport",
                json!({ "cel": "true" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "EXPR_FAILED",
                ],
            ),
        )
        .op(
            "tag",
            report_op(
                Op::write(Idempotency::ReplaySafe),
                "TagReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "OUTPUT_FAILED",
                    "TAG_FAILED",
                ],
            )
            .constraint(Constraint::requires("apply", Vec::new(), ["renumber"])),
        )
        .op(
            "fix",
            report_op(
                Op::write(Idempotency::ReplaySafe),
                "FixReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "OUTPUT_FAILED",
                    "FIX_FAILED",
                ],
            ),
        )
        .op(
            "context",
            Op::read()
                .max_bytes(MAX_BYTES)
                .output(Output::Report {
                    schema_ref: schema_ref("surface"),
                    schema_version: "1.0".to_string(),
                    batch: false,
                    when: Some("without --node or --at".to_string()),
                    fields: None,
                })
                .output(Output::Report {
                    schema_ref: schema_ref("node"),
                    schema_version: "1.0".to_string(),
                    batch: false,
                    when: Some("when --node is given".to_string()),
                    fields: None,
                })
                .output(Output::Report {
                    schema_ref: schema_ref("position"),
                    schema_version: "1.0".to_string(),
                    batch: false,
                    when: Some("when --at is given".to_string()),
                    fields: None,
                })
                .schema("surface", object_schema())
                .schema("node", object_schema())
                .schema("position", object_schema())
                .example(json!({ "file": "scenes/intro.lute" }))
                .errors([
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "CONTEXT_FAILED",
                ]),
        )
        .op(
            "fmt",
            Op::write(Idempotency::ReplaySafe)
                .max_bytes(MAX_BYTES)
                .output(Output::Report {
                    schema_ref: schema_ref("FmtReport"),
                    schema_version: "1.1".to_string(),
                    batch: false,
                    when: None,
                    fields: None,
                })
                .schema("FmtReport", object_schema())
                .example(json!({}))
                .errors([
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "OUTPUT_FAILED",
                    "FMT_FAILED",
                ]),
        )
        .op(
            "diff",
            report_op(
                Op::read(),
                "DiffReport",
                json!({ "before": "before", "after": "after" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                ],
            ),
        )
        .op(
            "patch",
            report_op(
                Op::write(Idempotency::Once),
                "PatchReport",
                json!({ "file": "patch.json" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "OUTPUT_FAILED",
                    "PATCH_STALE",
                    "PATCH_TARGET_INVALID",
                    "PATCH_EDIT_INVALID",
                    "PATCH_RESULT_INVALID",
                    "PATCH_PRESERVE_CONFLICT",
                    "PATCH_FORMAT_INVALID",
                    "PATCH_FAILED",
                ],
            )
            .extension("x-lute", patch_x_lute()),
        )
        .op(
            "trace",
            report_op(
                Op::read(),
                "TraceReport",
                json!({ "file": "scenes/intro.lute" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "TRACE_FAILED",
                    "TRACE_INCOMPLETE",
                ],
            )
            .argument("state", ArgRow::new().value_type(ValueType::String))
            .argument("choice", ArgRow::new().value_type(ValueType::String)),
        )
        .op(
            "init",
            report_op(
                Op::write(Idempotency::Once),
                "InitReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "PATH_EXISTS",
                    "OUTPUT_FAILED",
                ],
            ),
        )
        .op(
            "doctor",
            report_op(
                Op::read(),
                "DoctorReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCTOR_FAILED",
                ],
            ),
        )
        .op(
            "run",
            Op::read()
                .max_bytes(MAX_BYTES)
                .output(Output::Artifact {
                    schema_ref: schema_ref("RunReport"),
                    media_type: "application/json".to_string(),
                    schema_version: "1.0".to_string(),
                    when: None,
                })
                .schema("RunReport", object_schema())
                .example(json!({ "artifact": "scene.ir.json" }))
                .errors([
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "OUTPUT_FAILED",
                    "RUN_FAILED",
                    "RUN_INCOMPLETE",
                ]),
        )
        .op(
            "play",
            report_op(
                Op::read(),
                "PlayReport",
                json!({ "script": "story.play.yaml" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "OUTPUT_FAILED",
                    "PLAY_FAILED",
                    "PLAY_INCOMPLETE",
                ],
            ),
        )
        .op(
            "test",
            report_op(
                Op::read(),
                "TestReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "TEST_FAILED",
                ],
            ),
        )
        .op(
            "lore",
            report_op(
                Op::read(),
                "LoreReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "LORE_FAILED",
                ],
            ),
        )
        .op(
            "refs",
            report_op(
                Op::read(),
                "RefsReport",
                json!({ "reward": ["ITEM"] }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                ],
            ),
        )
        .op(
            "beats",
            report_op(
                Op::read(),
                "BeatsReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "BEATS_FAILED",
                ],
            ),
        )
        .op(
            "calendar",
            report_op(
                Op::read(),
                "CalendarReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "CALENDAR_FAILED",
                ],
            )
            .argument("axis", ArgRow::new().value_type(ValueType::String))
            .argument("occasionAxes", ArgRow::new().value_type(ValueType::String))
            .constraint(Constraint::requires("until", Vec::new(), ["script"])),
        )
        .op(
            "explain",
            report_op(
                Op::read(),
                "ExplainReport",
                json!({ "code": "E-SET-SHAPE" }),
                &[],
            )
            .argument("code", ArgRow::new().value_type(ValueType::String)),
        )
        .op(
            "version",
            Op::read()
                .max_bytes(MAX_BYTES)
                .output(Output::Artifact {
                    schema_ref: schema_ref("VersionReport"),
                    media_type: "text/plain".to_string(),
                    schema_version: "1.0".to_string(),
                    when: None,
                })
                .schema("VersionReport", object_schema())
                .example(json!({})),
        );

    // Collection operations (all singletons, On::Collection)
    table = table
        .op(
            "catalog.refresh",
            report_op(
                Op::write(Idempotency::ReplaySafe).on(On::Collection),
                "CatalogRefreshReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "OUTPUT_FAILED",
                ],
            ),
        )
        .op(
            "new.scene",
            report_op(
                Op::write(Idempotency::Once).on(On::Collection),
                "NewReport",
                json!({ "name": "harbor" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "PATH_EXISTS",
                    "OUTPUT_FAILED",
                ],
            ),
        )
        .op(
            "new.quest",
            report_op(
                Op::write(Idempotency::Once).on(On::Collection),
                "NewReport",
                json!({ "name": "mystery" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "PATH_EXISTS",
                    "OUTPUT_FAILED",
                ],
            ),
        )
        .op(
            "new.lore",
            report_op(
                Op::write(Idempotency::Once).on(On::Collection),
                "NewReport",
                json!({ "name": "codex" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "PATH_EXISTS",
                    "OUTPUT_FAILED",
                ],
            ),
        )
        .op(
            "new.schema",
            report_op(
                Op::write(Idempotency::Once).on(On::Collection),
                "NewReport",
                json!({ "name": "state" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "PATH_EXISTS",
                    "OUTPUT_FAILED",
                ],
            ),
        )
        .op(
            "loc.export",
            Op::read()
                .on(On::Collection)
                .max_bytes(MAX_BYTES)
                .output(Output::Artifact {
                    schema_ref: schema_ref("units"),
                    media_type: "application/json".to_string(),
                    schema_version: "1.0".to_string(),
                    when: Some("without --output".to_string()),
                })
                .output(Output::Report {
                    schema_ref: schema_ref("file"),
                    schema_version: "1.0".to_string(),
                    batch: false,
                    when: Some("when --output is given".to_string()),
                    fields: None,
                })
                .schema("units", array_schema())
                .schema("file", object_schema())
                .example(json!({}))
                .errors([
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "OUTPUT_FAILED",
                ]),
        )
        .op(
            "loc.import",
            report_op(
                Op::write(Idempotency::ReplaySafe).on(On::Collection),
                "LocImportReport",
                json!({ "files": ["ja-JP.json"] }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "OUTPUT_FAILED",
                    "LOC_IMPORT_FAILED",
                ],
            ),
        )
        .op(
            "loc.report",
            report_op(
                Op::read().on(On::Collection),
                "LocReport",
                json!({}),
                io_read,
            ),
        )
        .op(
            "scenario.graph",
            report_op(
                Op::read().on(On::Collection),
                "ScenarioReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "SCENARIO_FAILED",
                ],
            ),
        )
        .op(
            "scenario.reach",
            report_op(
                Op::read().on(On::Collection),
                "ScenarioReachReport",
                json!({ "node": "scene:intro" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "SCENARIO_FAILED",
                    "SCENARIO_REACH_FAILED",
                ],
            )
            .example(json!({ "endings": true }))
            .constraint(Constraint::requires("occasion", Vec::new(), ["endings"])),
        )
        .op(
            "scenario.envelope",
            report_op(
                Op::read().on(On::Collection),
                "ScenarioEnvelopeReport",
                json!({ "node": "scene:intro" }),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "SCENARIO_FAILED",
                ],
            ),
        )
        .op(
            "scenario.knowledge",
            report_op(
                Op::read().on(On::Collection),
                "ScenarioKnowledgeReport",
                json!({}),
                &[
                    "PATH_NOT_FOUND",
                    "PATH_DENIED",
                    "PATH_INVALID",
                    "DOCUMENT_INVALID",
                    "SCENARIO_FAILED",
                ],
            ),
        );

    table
}
