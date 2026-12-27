//! `lute context --node`: one node's references, affected lines, scripts and vocabulary.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;

use lute_manifest::types::Type;
use lute_model::{ModelOptions, ProjectModel};
use lute_semantic::{GraphEdge, NodeKey, NodeKind, SemanticGraph};

use super::position::run_position_context;
use super::query_outline::node_outline;
use super::{E_CONTEXT_TARGET, refuse_query};
use crate::cmd_constraints::ScriptSelection;
use crate::envelope::{self, CliError, Outcome, outputs};
use crate::project::{model_cli_error_with_message, resolve_project};

#[expect(
    clippy::too_many_arguments,
    reason = "CLI flags are kept explicit at the command boundary"
)]
pub(crate) fn run_task_context(
    file: &Path,
    json: bool,
    providers: Option<&Path>,
    project: Option<&Path>,
    permission_profile: Option<&str>,
    target: Option<&str>,
    at: Option<&str>,
    max_items: usize,
    scripts: &ScriptSelection<'_>,
) -> ExitCode {
    if let Some(spec) = at {
        return run_position_context(file, json, providers, project, permission_profile, spec);
    }
    let Some(raw_target) = target else {
        return envelope::fail(
            CliError::usage("lute context: --node requires a value").with_argument("--node"),
        );
    };
    let root = resolve_project(file, project).unwrap_or_else(|| {
        file.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    });
    let opts = ModelOptions {
        providers: providers.map(Path::to_path_buf),
        permission_profile: permission_profile.map(str::to_string),
        mode: lute_check::Mode::Ci,
        compile: true,
        wip: false,
    };
    // One model of the root, which every witness script reads too (spec
    // 0.49.0 §9.6).
    let memo = lute_model::ModelMemo::selecting(opts.clone());
    let model = match memo.single_root(&root, &opts) {
        Ok(model) => model,
        Err(error) => {
            return envelope::fail(model_cli_error_with_message(
                &root,
                &error,
                format!("lute: cannot build context model: {error}"),
            ));
        }
    };
    if let Some(code) = crate::project::load_failure([&*model], Some(&outputs::CONTEXT_NODE)) {
        return code;
    }
    let key = match lute_resolve::parse_node_key(raw_target) {
        Ok(key) => key,
        Err(error) => {
            // The parse error quotes the node's kind, which was given.
            let detail = format!("{error:?}");
            return refuse_query(
                "--node",
                E_CONTEXT_TARGET,
                format!(
                    "lute: context target refused: {E_CONTEXT_TARGET} {}",
                    envelope::shown(&detail, "`--node` is not `<kind>:<key>` with a known kind")
                ),
            );
        }
    };
    let graph = model.graph();
    let candidates = graph
        .edges
        .iter()
        .filter(|edge| edge.target == key && edge.kind == "contains")
        .filter_map(|edge| edge.file.as_ref().map(|path| path.display().to_string()))
        .collect::<BTreeSet<_>>();
    if graph.ambiguous.contains(&key) || candidates.len() > 1 {
        return refuse_query(
            "--node",
            E_CONTEXT_TARGET,
            format!(
                "lute: context target refused: {E_CONTEXT_TARGET} ambiguous `{raw_target}` candidates: {}",
                candidates.into_iter().collect::<Vec<_>>().join(", ")
            ),
        );
    }
    let Some(node) = graph.nodes.get(&key) else {
        return refuse_query(
            "--node",
            E_CONTEXT_TARGET,
            format!(
                "lute: context target refused: {E_CONTEXT_TARGET} unknown target `{raw_target}`"
            ),
        );
    };
    let limit = max_items;
    let mut not_included = Vec::new();
    let mut outgoing = Vec::new();
    let mut incoming = Vec::new();
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    let mut queries = Vec::new();
    let mut asserts = Vec::new();
    for edge in &graph.edges {
        if edge.source == key {
            let item = edge_json(edge, &model, &edge.target);
            match edge.kind.as_str() {
                "writes" => writes.push(item.clone()),
                "asserts" => asserts.push(item.clone()),
                _ => {}
            }
            outgoing.push(item);
        }
        if edge.target == key {
            let item = edge_json(edge, &model, &edge.source);
            match edge.kind.as_str() {
                "reads" => reads.push(item.clone()),
                "queries" => queries.push(item.clone()),
                _ => {}
            }
            incoming.push(item);
        }
    }
    sort_and_truncate(&mut outgoing, limit, "references.out", &mut not_included);
    sort_and_truncate(&mut incoming, limit, "references.in", &mut not_included);
    sort_and_truncate(&mut reads, limit, "declared.reads", &mut not_included);
    sort_and_truncate(&mut writes, limit, "declared.writes", &mut not_included);
    sort_and_truncate(&mut queries, limit, "declared.queries", &mut not_included);
    sort_and_truncate(&mut asserts, limit, "declared.asserts", &mut not_included);
    let impact_target = lute_model::impact::ImpactTarget {
        kind: key.kind.as_str().to_string(),
        relation: None,
        args: None,
        key: Some(key.key.clone()),
    };
    let impact = lute_model::impact::query(&model, &impact_target);
    let mut affected = impact
        .items
        .values()
        .flat_map(|items| items.iter())
        .map(|item| serde_json::to_value(item).unwrap_or_default())
        .collect::<Vec<_>>();
    sort_and_truncate(&mut affected, limit, "affected", &mut not_included);
    let scripts = related_scripts(&memo, &model, &key, limit, scripts, &mut not_included);
    let vocabulary = vocabulary(&model, graph, &key, limit, &mut not_included);
    let excerpt = node
        .file
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|source: String| node.span.map(|span| excerpt(&source, span)));
    let identity = {
        let mut value = serde_json::to_value(&node.identity).unwrap_or_default();
        if key.kind == NodeKind::Line
            && let Some(scope) = model
                .documents()
                .iter()
                .filter_map(|document| document.artifact.as_ref())
                .flat_map(|artifact| artifact.commands.iter())
                .find_map(|command| match command {
                    lute_compile::Command::Line(line) if line.line_id == key.key => line
                        .stamp
                        .source
                        .as_ref()
                        .map(|source| source.scope.clone()),
                    _ => None,
                })
            && let serde_json::Value::Object(map) = &mut value
        {
            map.insert("componentScope".into(), serde_json::Value::String(scope));
        }
        value
    };
    let target_value = serde_json::json!({
        "kind": key.kind.as_str(),
        "key": key.key,
        "identity": identity,
        "file": node.file.as_ref().map(|p| relative(&model, p)),
        "span": node.span.map(|s| serde_json::json!({"line":s.line,"column":s.column,"byteStart":s.byte_start,"byteEnd":s.byte_end})),
        "excerpt": excerpt,
    });
    let revision = format!("sha256:{}", model.revisions().sha256);
    let files = model
        .revisions()
        .files
        .iter()
        .map(|(path, revision)| {
            (
                relative(&model, path),
                serde_json::json!(format!("sha256:{}", revision.sha256)),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let output = serde_json::json!({
        "projectRevision": revision,
        "files": files,
        "target": target_value,
        "declared": {
            "reads": reads,
            "writes": writes,
            "queries": queries,
            "asserts": asserts,
        },
        "references": {"in": incoming, "out": outgoing},
        "affected": affected,
        "tests": scripts.tests,
        "plays": scripts.plays,
        "vocabulary": vocabulary,
        "notIncluded": not_included,
    });
    if json {
        envelope::emit_report(&outputs::CONTEXT_NODE, Outcome::Success, &output)
    } else {
        envelope::emit_text(&node_outline(&output), Outcome::Success)
    }
}

fn relative(model: &ProjectModel, path: &Path) -> String {
    path.strip_prefix(model.root())
        .unwrap_or(path)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

fn excerpt(source: &str, span: lute_core_span::Span) -> String {
    let start = span.byte_start.min(source.len());
    let end = span.byte_end.min(source.len());
    source
        .get(start..end)
        .unwrap_or_default()
        .chars()
        .take(512)
        .collect()
}

fn edge_json(edge: &GraphEdge, model: &ProjectModel, neighbor: &NodeKey) -> serde_json::Value {
    serde_json::json!({"node":neighbor.canonical(),"kind":edge.kind,"reason":edge.reason,"evidence":edge.evidence,"file":edge.file.as_ref().map(|p|relative(model,p)),"span":edge.span})
}

fn sort_and_truncate(
    items: &mut Vec<serde_json::Value>,
    limit: usize,
    kind: &str,
    not_included: &mut Vec<serde_json::Value>,
) {
    items.sort_by_key(std::string::ToString::to_string);
    let available = items.len();
    if available > limit {
        let omitted = available - limit;
        items.truncate(limit);
        not_included.push(serde_json::json!({"kind":kind,"limit":limit,"available":available,"omitted":omitted,"reason":"max-items"}));
    }
}

struct Scripts {
    tests: Vec<serde_json::Value>,
    plays: Vec<serde_json::Value>,
}

fn related_scripts(
    memo: &lute_model::ModelMemo,
    model: &ProjectModel,
    key: &NodeKey,
    limit: usize,
    scripts: &ScriptSelection<'_>,
    not_included: &mut Vec<serde_json::Value>,
) -> Scripts {
    let mut tests = Vec::new();
    let mut plays = Vec::new();
    let needle = key.key.as_str();
    let mut all = Vec::new();
    let mut stack = vec![model.root().to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name.ends_with(".play.yaml") || name.ends_with(".test.yaml") {
                all.push(path);
            }
        }
    }
    all.sort();
    let mut omitted = 0usize;
    for path in all {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let static_match = if name.ends_with(".test.yaml") {
            crate::testcmd::static_context_references(&path)
        } else {
            crate::play::static_context_references(&path)
        }
        .ok()
        .is_some_and(|references| references.iter().any(|reference| reference == needle));
        let selected = scripts.selects(&path);
        let witnessed = selected
            && crate::cmd_constraints::run_script_for_context(
                memo,
                model.root(),
                &path,
                key,
                &scripts.build(),
            );
        if !static_match && !witnessed {
            omitted += 1;
            continue;
        }
        let classification = if witnessed { "witnessed" } else { "static" };
        let evidence = if witnessed {
            "witnessed"
        } else {
            "typed-id-or-lineId"
        };
        let value = serde_json::json!({
            "file": relative(model, &path),
            "classification": classification,
            "evidence": evidence,
        });
        if name.ends_with(".test.yaml") {
            tests.push(value);
        } else {
            plays.push(value);
        }
    }
    if omitted > 0 {
        not_included.push(serde_json::json!({
            "kind": "scripts",
            "available": omitted,
            "omitted": omitted,
            "reason": if scripts.any() { "unrun-or-no-observable-target" } else { "unrun-or-no-static-target" }
        }));
    }
    sort_and_truncate(&mut tests, limit, "tests", not_included);
    sort_and_truncate(&mut plays, limit, "plays", not_included);
    Scripts { tests, plays }
}

fn vocabulary(
    model: &ProjectModel,
    graph: &SemanticGraph,
    key: &NodeKey,
    limit: usize,
    not_included: &mut Vec<serde_json::Value>,
) -> serde_json::Value {
    let mut relations = Vec::new();
    let mut state = Vec::new();
    let mut defs = Vec::new();
    let mut state_paths = BTreeSet::new();
    if key.kind == NodeKind::State {
        state.push(serde_json::json!(key.key));
        state_paths.insert(key.key.clone());
    }
    for edge in &graph.edges {
        if edge.source != *key && edge.target != *key {
            continue;
        }
        let other = if edge.source == *key {
            &edge.target
        } else {
            &edge.source
        };
        match other.kind {
            NodeKind::Relation => relations.push(serde_json::json!(other.key)),
            NodeKind::State => {
                state.push(serde_json::json!(other.key));
                state_paths.insert(other.key.clone());
            }
            NodeKind::Def => defs.push(serde_json::json!(other.key)),
            _ => {}
        }
    }
    let mut enums = Vec::new();
    for document in model.documents() {
        for (path, declaration) in document.folded.env.state.iter() {
            if !state_paths.contains(path.as_ref()) {
                continue;
            }
            if let Type::Enum(members) = &declaration.ty {
                enums.push(serde_json::json!({"path": path, "members": members}));
            }
        }
    }
    relations.sort_by_key(std::string::ToString::to_string);
    state.sort_by_key(std::string::ToString::to_string);
    defs.sort_by_key(std::string::ToString::to_string);
    enums.sort_by_key(std::string::ToString::to_string);
    sort_and_truncate(&mut relations, limit, "vocabulary.relations", not_included);
    sort_and_truncate(&mut state, limit, "vocabulary.state", not_included);
    sort_and_truncate(&mut defs, limit, "vocabulary.defs", not_included);
    sort_and_truncate(&mut enums, limit, "vocabulary.enums", not_included);
    serde_json::json!({"relations":relations,"state":state,"defs":defs,"enums":enums})
}
