//! Draft 2020-12 JSON Schema validator for `tree-sitter-lute/test/json_schema.test.js`.
//!
//! Reads one JSON request from stdin and writes one JSON response to stdout:
//! - `{"op":"meta","schema":...}` validates a schema against its declared meta-schema.
//! - `{"op":"validate","resources":[...],"schema":...,"doc":...}` validates one document.
//! - `{"op":"validate_batch","resources":[...],"items":[{"schema":...,"doc":...}]}`
//!   validates a batch of documents while caching compiled validators per schema.

use jsonschema::{Draft, Registry, Resource, Validator};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, Read as _, Write as _};
use std::process::ExitCode;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Meta {
        schema: Value,
    },
    Validate {
        #[serde(default)]
        resources: Vec<Value>,
        schema: Value,
        doc: Value,
    },
    ValidateBatch {
        #[serde(default)]
        resources: Vec<Value>,
        items: Vec<BatchItem>,
    },
}

#[derive(Deserialize)]
struct BatchItem {
    schema: Value,
    doc: Value,
}

#[derive(Serialize)]
struct Verdict {
    ok: bool,
    errors: Option<Vec<String>>,
}

#[derive(Serialize)]
struct BatchResponse {
    results: Vec<Verdict>,
}

fn compile_validator(resources: &[Value], schema: &Value) -> Result<Validator, String> {
    let mut registry = Registry::new();
    for res in resources {
        if let Some(id) = res.get("$id").and_then(Value::as_str) {
            registry = registry
                .add(id, Resource::from_contents(res.clone()))
                .map_err(|err| err.to_string())?;
        }
    }
    let registry = registry.prepare().map_err(|err| err.to_string())?;
    jsonschema::options()
        .with_draft(Draft::Draft202012)
        .with_registry(&registry)
        .build(schema)
        .map_err(|err| err.to_string())
}

fn check_doc(validator: &Validator, doc: &Value) -> Verdict {
    let errors: Vec<String> = validator.iter_errors(doc).map(|e| e.to_string()).collect();
    if errors.is_empty() {
        Verdict {
            ok: true,
            errors: None,
        }
    } else {
        Verdict {
            ok: false,
            errors: Some(errors),
        }
    }
}

fn run() -> Result<String, String> {
    let mut raw = String::new();
    io::stdin()
        .read_to_string(&mut raw)
        .map_err(|err| format!("read stdin: {err}"))?;
    let request: Request =
        serde_json::from_str(&raw).map_err(|err| format!("decode request: {err}"))?;

    match request {
        Request::Meta { schema } => {
            let verdict = match jsonschema::meta::validate(&schema) {
                Ok(()) => Verdict {
                    ok: true,
                    errors: None,
                },
                Err(err) => Verdict {
                    ok: false,
                    errors: Some(vec![err.to_string()]),
                },
            };
            serde_json::to_string(&verdict).map_err(|err| format!("encode verdict: {err}"))
        }
        Request::Validate {
            resources,
            schema,
            doc,
        } => {
            let validator = compile_validator(&resources, &schema)?;
            let verdict = check_doc(&validator, &doc);
            serde_json::to_string(&verdict).map_err(|err| format!("encode verdict: {err}"))
        }
        Request::ValidateBatch { resources, items } => {
            let mut cache: HashMap<String, Validator> = HashMap::new();
            let mut results = Vec::with_capacity(items.len());
            for item in items {
                let key = serde_json::to_string(&item.schema)
                    .map_err(|err| format!("encode schema key: {err}"))?;
                if !cache.contains_key(&key) {
                    let compiled = compile_validator(&resources, &item.schema)?;
                    cache.insert(key.clone(), compiled);
                }
                let Some(validator) = cache.get(&key) else {
                    return Err(String::from("missing compiled validator"));
                };
                results.push(check_doc(validator, &item.doc));
            }
            let response = BatchResponse { results };
            serde_json::to_string(&response).map_err(|err| format!("encode batch: {err}"))
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(out) => {
            let mut stdout = io::stdout().lock();
            if let Err(err) = writeln!(stdout, "{out}") {
                let _ = writeln!(io::stderr(), "write stdout: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            let _ = writeln!(io::stderr(), "{err}");
            ExitCode::FAILURE
        }
    }
}
