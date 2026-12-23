//! `lute scenario --json` and `--format dot` — machine-readable renderings of the
//! SAME per-root scenario analysis the text view reports. Never a second
//! analysis: every graph/reach/envelope datum comes from each project
//! root's model ([`crate::project::project_models_in`]): its documents and
//! the scenario it assembled (one per root per command, spec 0.53.0 §3.10,
//! the same the text `lute scenario` view reads), reusing `crate::reach_verdict_text`,
//! `crate::format_prereq`, `crate::topo_layers`, `crate::node_cycle_degraded`,
//! and the `reach`/`envelope` node-resolution seam verbatim — only the
//! presentation differs.
//!
//! Determinism: output is byte-identical across runs. `serde_json`'s default
//! `Map` is key-sorted and every array is built from a `BTreeMap`/`BTreeSet`
//! iteration or an explicitly sorted `topo_layers` order.

use std::path::Path;
use std::process::ExitCode;

use serde_json::{Map, Value};

use lute_check::connectivity::{ConnGraph, EdgeKind, FollowsDecl, HostGate, NodeId, PrereqState};
use lute_check::envelope;

use crate::envelope::{self as cli_envelope, outputs, CliError, Outcome};
use crate::{
    format_prereq, node_cycle_degraded, node_ref_to_id, primary_node_ambiguity_note,
    reach_evidence, reach_verdict_text, resolve_node_ref, topo_layers, unanchored_quests, NodeRef,
    RootScenario, ScenarioCommand,
};
/// Render the scenario report in a non-text format. See
/// [`crate::Command::Scenario`]. `json` (the `--json` report) and `dot` are
/// the only renderings here; anything else is a refused `--format`.
pub fn run(
    dir: &Path,
    providers: Option<&Path>,
    command: Option<ScenarioCommand>,
    format: &str,
    facts: bool,
) -> ExitCode {
    match format {
        "json" => run_json(dir, providers, command, facts),
        "dot" => run_dot(dir, providers, command, facts),
        other => cli_envelope::fail(
            CliError::usage(format!(
                "lute scenario: unknown --format `{other}` (valid formats: text, dot)"
            ))
            .with_argument("--format"),
        ),
    }
}

// ===========================================================================
// Shared node → token mappings (presentation of the SAME analysis fields).
// ===========================================================================

/// The node kind token — matches the `NodeId` variant, never re-derived.
fn node_kind_str(node: &NodeId) -> &'static str {
    match node {
        NodeId::Scene(_) => "scene",
        NodeId::Quest(_) => "quest",
        NodeId::Beat(_) => "beat",
        NodeId::Entry(_) => "entry",
    }
}

/// The stable lowercase reach token, derived from the SAME verdict logic the
/// text view prints ([`crate::reach_verdict_text`]) plus the SAME per-node
/// cycle-degradation test ([`crate::node_cycle_degraded`]) — so a node's JSON
/// token and its text verdict can never disagree. A cycle-degraded node reads
/// `cycle-degraded` (its reach is genuinely unavailable, `E-CONN-CYCLE`),
/// never a fabricated reachable/unreachable claim; a declared quest without
/// `after=` reads `unanchored` (dsl 0.21.0 §7a.5).
fn reach_token(scenario: &RootScenario, node: &NodeId) -> &'static str {
    if node_cycle_degraded(scenario, node) {
        return "cycle-degraded";
    }
    let verdict = reach_verdict_text(scenario, node);
    if verdict.starts_with("Reachable") {
        "reachable"
    } else if verdict.starts_with("Unreachable") {
        "unreachable"
    } else if verdict.starts_with("Unanchored") {
        "unanchored"
    } else {
        "unknown"
    }
}

/// A node's declared `after` prerequisite (a quest's `follows`) as JSON,
/// read from [`lute_check::connectivity::NodeInfo::follows`] (dsl 0.53.0
/// §7.1, beside any anchors): `null` when absent, the malformed marker
/// string when present-but-unparseable (`E-CONN-PROFILE`, already reported
/// by `check`), else the fully parenthesized formula text
/// ([`crate::format_prereq`] — `&&`/`||` intact, never flattened into a
/// misleading joint requirement).
fn prereq_json(scenario: &RootScenario, node: &NodeId) -> Value {
    match scenario.graph.nodes.get(node).map(|info| &info.follows) {
        None | Some(FollowsDecl::Absent) => Value::Null,
        Some(FollowsDecl::Malformed(code)) => Value::String(format!("(malformed — {code})")),
        Some(FollowsDecl::Valid(f)) => Value::String(format_prereq(f)),
    }
}

/// dsl 0.24.0 §2, 0.25.0 §4: an anchored node's anchors, in order — each
/// `{kind, from}` with `kind` `subquest` / `start` / `accept` / `raises`
/// and `from` its alternative source nodes; dsl 0.53.0 §7.1: an accept
/// anchor of an `accept="external"` quest adds `host` (`"always"`, or
/// `{"follows": …}`). `None` for any other node.
fn anchors_json(scenario: &RootScenario, node: &NodeId) -> Option<Value> {
    let Some(PrereqState::Anchored(anchors)) = scenario.graph.nodes.get(node).map(|i| &i.prereq)
    else {
        return None;
    };
    Some(Value::Array(
        anchors
            .iter()
            .map(|a| {
                let mut anchor = serde_json::json!({
                    "kind": a.kind.as_str(),
                    "from": a.from.iter().map(std::string::ToString::to_string).collect::<Vec<_>>(),
                });
                if let Some(host) = &a.host {
                    let host = match host {
                        HostGate::Always => Value::String("always".to_string()),
                        HostGate::Follows(f) => serde_json::json!({ "follows": format_prereq(f) }),
                        HostGate::Unreadable => serde_json::json!({
                            "follows": format!("(malformed — {})", lute_check::prereq::E_CONN_PROFILE)
                        }),
                    };
                    anchor["host"] = host;
                }
                anchor
            })
            .collect(),
    ))
}

/// A sorted JSON array of a path set (`Guaranteed`/`Possible`/difference) —
/// the envelope tables are pure path sets (no per-path type is computed
/// anywhere in the analysis), so this emits exactly what the text view's
/// `print_path_set` lists, honestly, never a fabricated `path: type` map.
fn path_set_json(set: &std::collections::BTreeSet<String>) -> Value {
    Value::Array(set.iter().map(|p| Value::String(p.clone())).collect())
}

// ===========================================================================
// JSON
// ===========================================================================

fn run_json(
    dir: &Path,
    providers: Option<&Path>,
    command: Option<ScenarioCommand>,
    facts: bool,
) -> ExitCode {
    let models = match crate::project::project_models_in(
        &lute_model::ModelMemo::default(),
        dir,
        providers,
        None,
    ) {
        Ok(models) => models,
        Err(code) => return code,
    };
    let by_root = crate::project::root_groups(&models);
    match command {
        None => {
            let roots: Vec<Value> = by_root
                .iter()
                .map(|(root, group_full)| {
                    let scenario = crate::project::model_scenario(&models, root)
                        .expect("every collected root has its model's scenario");
                    let docs = lute_model::project_docs(group_full);
                    let facts =
                        facts.then(|| crate::FactGraph::of(group_full, &docs, &scenario.graph));
                    root_graph_json(root, scenario, &docs, facts.as_ref())
                })
                .collect();
            let mut top = Map::new();
            top.insert("roots".to_string(), Value::Array(roots));
            cli_envelope::emit_report(&outputs::SCENARIO, Outcome::Success, &top)
        }
        Some(ScenarioCommand::Reach {
            endings: Some(occasion),
            ..
        }) => match crate::endings::json(
            &by_root,
            &models,
            (!occasion.is_empty()).then_some(occasion.as_str()),
        ) {
            Ok((v, outcome)) => cli_envelope::emit_report(&outputs::SCENARIO_REACH, outcome, &v),
            Err(code) => code,
        },
        Some(ScenarioCommand::Reach { node, .. }) => {
            reach_json(dir, &models, node.as_deref().unwrap_or_default())
        }
        Some(ScenarioCommand::Envelope { node }) => envelope_json(dir, &by_root, &models, &node),
        Some(ScenarioCommand::Knowledge { node }) => {
            match crate::knowledge::json(&by_root, node.as_deref()) {
                Ok(v) => {
                    cli_envelope::emit_report(&outputs::SCENARIO_KNOWLEDGE, Outcome::Success, &v)
                }
                Err(e) => cli_envelope::fail(
                    CliError::usage(format!("lute scenario knowledge: {e}"))
                        .with_argument("--node"),
                ),
            }
        }
    }
}

/// The atom kind(s) justifying one `from -> to` edge, as a sorted JSON array
/// of `EdgeKind` tokens (lang 0.8.0). An ARRAY, not a scalar: one formula may
/// reach the same node through both `active(Q)` and `completed(Q)`, and
/// collapsing that would hide the stronger or the weaker justification.
/// Sourced from `ConnGraph::edge_kinds_for`'s `BTreeSet`, so the order is
/// deterministic; an `edges` pair with no recorded kind (impossible — the two
/// maps are built in one pass) emits `[]` rather than a fabricated kind.
fn edge_kinds_json(graph: &ConnGraph, from: &NodeId, to: &NodeId) -> Value {
    match graph.edge_kinds_for(from, to) {
        Some(kinds) => Value::Array(
            kinds
                .iter()
                .map(|k| Value::String(k.as_str().to_string()))
                .collect(),
        ),
        None => Value::Array(Vec::new()),
    }
}

/// One root's bare graph view as JSON: `root`, its `nodes` (id in `NodeId`
/// display form so edges resolve unambiguously, `kind`, `reach` token, and
/// declared `prereq` formula), the flattened `edges` (prerequisite ->
/// dependent, mirroring `print_graph_for_root`'s SAME `graph.edges` walk,
/// each carrying the `kinds` array that justifies it — lang 0.8.0, see
/// [`edge_kinds_json`]), the deterministic topological `layers`
/// ([`crate::topo_layers`]), and the `unanchored` quests the graph does not
/// hold (dsl 0.21.0 §7a.5; omitted when there are none) — dsl 0.25.0 §3:
/// plus every beat whose `when` reads `visited()` but that declares no
/// `after`, each with its `unanchoredHints` entry (the `after` to write).
/// dsl 0.26.0 §8 (`--facts`): plus `factEdges` (`from`, `to`, `fact`, `via`
/// when the gate reads a derived fact, `layered`), the layers then drawn
/// over them too.
fn root_graph_json(
    root: &Path,
    scenario: &RootScenario,
    docs: &[lute_check::ProjectDoc<'_>],
    facts: Option<&crate::FactGraph>,
) -> Value {
    let start_cycle = crate::cmd_scenario::graph::start_cycle_quests(&scenario.graph);
    let nodes: Vec<Value> = scenario
        .graph
        .nodes
        .keys()
        .map(|node| {
            let mut obj = Map::new();
            obj.insert("id".to_string(), Value::String(node.to_string()));
            obj.insert(
                "kind".to_string(),
                Value::String(node_kind_str(node).to_string()),
            );
            obj.insert(
                "reach".to_string(),
                Value::String(reach_token(scenario, node).to_string()),
            );
            obj.insert(
                "evidence".to_string(),
                Value::String(reach_evidence(scenario, node).to_string()),
            );
            obj.insert("prereq".to_string(), prereq_json(scenario, node));
            // dsl 0.49.0 §6.1: a quest on a start cycle (or a self-read).
            if start_cycle.contains(node) {
                obj.insert("startCycle".to_string(), Value::Bool(true));
            }
            Value::Object(obj)
        })
        .collect();

    let mut edges: Vec<Value> = Vec::new();
    for (from, targets) in &scenario.graph.edges {
        for to in targets {
            let mut obj = Map::new();
            obj.insert("from".to_string(), Value::String(from.to_string()));
            obj.insert("to".to_string(), Value::String(to.to_string()));
            obj.insert(
                "kinds".to_string(),
                edge_kinds_json(&scenario.graph, from, to),
            );
            edges.push(Value::Object(obj));
        }
    }

    let layers: Vec<Value> = topo_layers(facts.map_or(&scenario.graph, |f| &f.layered))
        .into_iter()
        .map(|layer| {
            Value::Array(
                layer
                    .into_iter()
                    .map(|n| Value::String(n.to_string()))
                    .collect(),
            )
        })
        .collect();

    let mut obj = Map::new();
    obj.insert(
        "root".to_string(),
        Value::String(root.display().to_string()),
    );
    obj.insert("nodes".to_string(), Value::Array(nodes));
    obj.insert("edges".to_string(), Value::Array(edges));
    obj.insert("layers".to_string(), Value::Array(layers));
    if let Some(facts) = facts {
        let edges = facts
            .edges
            .iter()
            .map(|(e, layered)| {
                let mut m = Map::new();
                m.insert("from".to_string(), Value::String(e.from.to_string()));
                m.insert("to".to_string(), Value::String(e.to.to_string()));
                m.insert("fact".to_string(), Value::String(e.fact.clone()));
                if let Some(via) = &e.via {
                    m.insert("via".to_string(), Value::String(via.clone()));
                }
                m.insert("layered".to_string(), Value::Bool(*layered));
                Value::Object(m)
            })
            .collect();
        obj.insert("factEdges".to_string(), Value::Array(edges));
    }
    let unanchored = unanchored_quests(&scenario.quest_ids, &scenario.graph);
    let when_visited = lute_check::connectivity::when_visited_unanchored(docs, &scenario.graph);
    if !unanchored.is_empty() || !when_visited.is_empty() {
        obj.insert(
            "unanchored".to_string(),
            Value::Array(
                unanchored
                    .iter()
                    .chain(when_visited.iter().map(|(n, _)| n))
                    .map(|n| Value::String(n.to_string()))
                    .collect(),
            ),
        );
    }
    if !when_visited.is_empty() {
        obj.insert(
            "unanchoredHints".to_string(),
            Value::Object(
                when_visited
                    .iter()
                    .map(|(n, ids)| {
                        (
                            n.to_string(),
                            Value::String(crate::when_visited_hint(n, ids)),
                        )
                    })
                    .collect(),
            ),
        );
    }
    let omitted =
        lute_check::connectivity::omitted_refs(docs, &scenario.graph, &scenario.quest_ids);
    if !omitted.is_empty() {
        use lute_check::connectivity::OmittedRef;
        let refs = omitted
            .iter()
            .map(|r| match r {
                OmittedRef::Lifecycle { from, kind, quest } => serde_json::json!({
                    "from": from.to_string(),
                    "kind": kind.as_str(),
                    "quest": quest,
                }),
                OmittedRef::Visited { quest, scene, slot } => serde_json::json!({
                    "from": format!("quest({quest})"),
                    "kind": "visited",
                    "scene": scene,
                    "slot": slot,
                }),
            })
            .collect();
        obj.insert("omitted".to_string(), Value::Array(refs));
    }
    Value::Object(obj)
}

/// `scenario reach --node <node> --json`: the single-node reachability view
/// (verdict text + token + declared `after` structure + each directly
/// referenced node's own verdict) — the JSON mirror of `run_scenario_reach`.
fn reach_json(dir: &Path, models: &crate::project::RootModels, node_id_raw: &str) -> ExitCode {
    let (node_ref, root, scenario) = match resolve_node_ref(dir, models, node_id_raw) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let node_id = node_ref_to_id(&node_ref);
    let mut obj = Map::new();
    obj.insert(
        "root".to_string(),
        Value::String(root.display().to_string()),
    );
    obj.insert("node".to_string(), Value::String(node_id.to_string()));
    obj.insert(
        "kind".to_string(),
        Value::String(node_kind_str(&node_id).to_string()),
    );

    if let Some(note) = primary_node_ambiguity_note(scenario, &node_ref) {
        obj.insert("unavailable".to_string(), Value::String(note));
        obj.insert("evidence".to_string(), Value::String("unknown".to_string()));
        return cli_envelope::emit_report(&outputs::SCENARIO_REACH, Outcome::Success, &obj);
    }

    obj.insert(
        "reach".to_string(),
        Value::String(reach_token(scenario, &node_id).to_string()),
    );
    obj.insert(
        "evidence".to_string(),
        Value::String(reach_evidence(scenario, &node_id).to_string()),
    );
    obj.insert(
        "verdict".to_string(),
        Value::String(reach_verdict_text(scenario, &node_id)),
    );
    obj.insert("prereq".to_string(), prereq_json(scenario, &node_id));
    if let Some(anchors) = anchors_json(scenario, &node_id) {
        obj.insert("anchors".to_string(), anchors);
    }

    // Directly referenced nodes (same set `print_prereq_structure` lists) —
    // each with its own verdict, so a disjunction's alternatives are visible
    // without pretending the `after` formula is a flat requirement list (the
    // `prereq` string above carries the real && / || structure). Both
    // quest-lifecycle atoms name the SAME node; the `completed`/`active`
    // distinction lives on the graph edge.
    let targets = scenario
        .graph
        .nodes
        .get(&node_id)
        .map(|i| i.referenced(&scenario.graph.nodes))
        .unwrap_or_default();
    if !targets.is_empty() {
        let referenced: Vec<Value> = targets
            .iter()
            .map(|t| {
                let mut r = Map::new();
                r.insert("node".to_string(), Value::String(t.to_string()));
                r.insert(
                    "kind".to_string(),
                    Value::String(node_kind_str(t).to_string()),
                );
                r.insert(
                    "reach".to_string(),
                    Value::String(reach_token(scenario, t).to_string()),
                );
                r.insert(
                    "evidence".to_string(),
                    Value::String(reach_evidence(scenario, t).to_string()),
                );
                r.insert(
                    "verdict".to_string(),
                    Value::String(reach_verdict_text(scenario, t)),
                );
                Value::Object(r)
            })
            .collect();
        obj.insert("referenced".to_string(), Value::Array(referenced));
    }

    cli_envelope::emit_report(&outputs::SCENARIO_REACH, Outcome::Success, &obj)
}

/// `scenario envelope --node <node> --json`: the single-node envelope view —
/// the SAME `Guaranteed`/`Possible` tables + `Possible \ Guaranteed`
/// difference the text `print_scene_envelope`/`print_quest_envelope` report,
/// reusing `envelope::quest_envelope` verbatim for quests and the SAME
/// `envs`/`D` fallback for scenes.
fn envelope_json(
    dir: &Path,
    by_root: &crate::ByRoot,
    models: &crate::project::RootModels,
    node_id_raw: &str,
) -> ExitCode {
    let (node_ref, root, scenario) = match resolve_node_ref(dir, models, node_id_raw) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let docs = lute_model::project_docs(
        by_root
            .get(root)
            .expect("resolved scenario root must have documents"),
    );
    let node_id = node_ref_to_id(&node_ref);
    let mut obj = Map::new();
    obj.insert(
        "root".to_string(),
        Value::String(root.display().to_string()),
    );
    obj.insert("node".to_string(), Value::String(node_id.to_string()));
    obj.insert(
        "kind".to_string(),
        Value::String(node_kind_str(&node_id).to_string()),
    );

    if let Some(note) = primary_node_ambiguity_note(scenario, &node_ref) {
        obj.insert("unavailable".to_string(), Value::String(note));
        return cli_envelope::emit_report(&outputs::SCENARIO_ENVELOPE, Outcome::Success, &obj);
    }

    obj.insert(
        "reach".to_string(),
        Value::String(reach_token(scenario, &node_id).to_string()),
    );
    obj.insert("prereq".to_string(), prereq_json(scenario, &node_id));
    obj.insert(
        "cycleDegraded".to_string(),
        Value::Bool(node_cycle_degraded(scenario, &node_id)),
    );

    let (env, enrichment_note, facts) = match &node_ref {
        // A bundle beat is an edgeless entry node: its envelope is the entry
        // floor, exactly as an `after`-less scene's.
        NodeRef::Scene(key) | NodeRef::Beat(key) => {
            obj.insert(
                "tainted".to_string(),
                Value::Bool(scenario.tainted.contains(&node_id)),
            );
            let env = scenario.env(&node_id).unwrap_or_else(|| envelope::Env {
                guaranteed: scenario.envelope_d.clone(),
                possible: scenario.envelope_d.clone(),
            });
            (env, None, scenario.scene_must.get(key))
        }
        NodeRef::Quest(id) => {
            let Some(quest) = docs
                .iter()
                .flat_map(|d| d.doc.quests.iter())
                .find(|q| &q.id == id)
            else {
                return cli_envelope::fail(CliError::internal(format!(
                    "lute: internal error: quest `{id}` resolved but no declaration found"
                )));
            };
            let qe = envelope::quest_envelope(
                quest,
                &scenario.graph,
                &scenario.route_envs,
                &scenario.envelope_d,
            );
            (qe.env, Some(qe.enrichment_note), None)
        }
    };

    let diff: std::collections::BTreeSet<String> =
        env.possible.difference(&env.guaranteed).cloned().collect();
    let mut envelope_obj = Map::new();
    envelope_obj.insert("guaranteed".to_string(), path_set_json(&env.guaranteed));
    envelope_obj.insert("possible".to_string(), path_set_json(&env.possible));
    envelope_obj.insert("possibleNotGuaranteed".to_string(), path_set_json(&diff));
    // dsl 0.20.0 §6: the fact envelope beside the scalar one (scenes and
    // bundle beats — a quest body runs at engine-chosen times, not on
    // arrival).
    if let NodeRef::Scene(_) | NodeRef::Beat(_) = &node_ref {
        let facts: Vec<Value> = facts
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(|m| {
                let mut f = Map::new();
                f.insert("fact".to_string(), Value::String(m.fact.to_string()));
                f.insert(
                    "establishedBy".to_string(),
                    Value::String(m.provenance.to_string()),
                );
                Value::Object(f)
            })
            .collect();
        envelope_obj.insert("guaranteedFacts".to_string(), Value::Array(facts));
    }
    obj.insert("envelope".to_string(), Value::Object(envelope_obj));
    if let Some(note) = enrichment_note {
        obj.insert("enrichmentNote".to_string(), Value::Bool(note));
    }

    cli_envelope::emit_report(&outputs::SCENARIO_ENVELOPE, Outcome::Success, &obj)
}

// ===========================================================================
// DOT (Graphviz)
// ===========================================================================

fn run_dot(
    dir: &Path,
    providers: Option<&Path>,
    command: Option<ScenarioCommand>,
    facts: bool,
) -> ExitCode {
    // `dot` renders the graph structure only; a single-node reach/envelope
    // report has no graph to draw, so the two are refused together rather
    // than answered with a misleading empty digraph.
    if command.is_some() {
        return cli_envelope::fail(CliError::conflict(
            "--format",
            "lute scenario: --format dot applies to the graph view only; \
             `reach`/`envelope`/`knowledge` have no graph to render (use --json or --format text)",
        ));
    }
    let models = match crate::project::project_models_in(
        &lute_model::ModelMemo::default(),
        dir,
        providers,
        None,
    ) {
        Ok(models) => models,
        Err(code) => return code,
    };
    let by_root = crate::project::root_groups(&models);
    if by_root.is_empty() {
        return cli_envelope::emit_text(
            "// lute scenario: no .lute files found\n",
            Outcome::Success,
        );
    }
    let mut out = String::new();
    for (root, group_full) in &by_root {
        let scenario = crate::project::model_scenario(&models, root)
            .expect("every collected root has its model's scenario");
        let docs = lute_model::project_docs(group_full);
        let facts = facts.then(|| crate::FactGraph::of(group_full, &docs, &scenario.graph));
        out.push_str(&root_dot(root, scenario, facts.as_ref()));
    }
    cli_envelope::emit_text(&out, Outcome::Success)
}

/// One `digraph` for one root: a node line per `graph.nodes` (shape by kind —
/// box scene / ellipse quest / note bundle beat / tab lore entry, dsl 0.25.0
/// §4; color by reach verdict — green reachable / red
/// unreachable / gray unknown / orange cycle-degraded; label = id), a dashed
/// blue edgeless node per unanchored quest (dsl 0.21.0 §7a.5), and an
/// edge line per `graph.edges` entry (the SAME prerequisite -> dependent walk
/// the JSON/text views use, with an `active`-ONLY edge drawn `style=dashed` —
/// lang 0.8.0). Every id is JSON-escaped+quoted so an id
/// containing a `"`/`\`/control char stays valid Graphviz. dsl 0.26.0 §8
/// (`--facts`): a dotted purple edge per fact edge, labelled with the fact
/// (a producer outside the graph drawn as a plain node).
fn root_dot(root: &Path, scenario: &RootScenario, facts: Option<&crate::FactGraph>) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "digraph {} {{\n",
        dot_quote(&root.display().to_string())
    ));
    let start_cycle = crate::cmd_scenario::graph::start_cycle_quests(&scenario.graph);
    for node in scenario.graph.nodes.keys() {
        let shape = match node {
            NodeId::Scene(_) => "box",
            NodeId::Quest(_) => "ellipse",
            NodeId::Beat(_) => "note",
            NodeId::Entry(_) => "tab",
        };
        let color = match reach_token(scenario, node) {
            "reachable" => "green",
            "unreachable" => "red",
            "cycle-degraded" => "orange",
            _ => "gray",
        };
        // dsl 0.49.0 §6.1: a quest on a start cycle is bold, class `startCycle`.
        let start = if start_cycle.contains(node) {
            ", style=bold, class=\"startCycle\""
        } else {
            ""
        };
        let label = node.to_string();
        s.push_str(&format!(
            "  {} [shape={}, color={}{start}, label={}];\n",
            dot_quote(&label),
            shape,
            color,
            dot_quote(&label),
        ));
    }
    for node in unanchored_quests(&scenario.quest_ids, &scenario.graph) {
        let id = node.to_string();
        s.push_str(&format!(
            "  {} [shape=ellipse, style=dashed, color=blue, label={}];\n",
            dot_quote(&id),
            dot_quote(&format!("{id} (unanchored)")),
        ));
    }
    // `active`-only edges are dashed: the prerequisite is the weaker "reached
    // `active`" claim, not "completed". An edge justified by `completed`
    // (or `visited`) — including one ALSO justified by `active` — stays solid,
    // since the stronger justification is what a reader may rely on. 0.51.0
    // §4.5: an edge a declared raise draws is solid and labelled `raises`.
    // Walk order is `graph.edges`' own `BTreeMap`/`BTreeSet` order, so the
    // output is byte-deterministic.
    for (from, targets) in &scenario.graph.edges {
        for to in targets {
            let kinds = scenario.graph.edge_kinds_for(from, to);
            let active_only = kinds.is_some_and(|ks| ks.iter().all(|k| *k == EdgeKind::Active));
            let raises = kinds.is_some_and(|ks| ks.contains(&EdgeKind::Raises));
            let style = if active_only {
                " [style=dashed]"
            } else if raises {
                " [label=\"raises\"]"
            } else {
                ""
            };
            s.push_str(&format!(
                "  {} -> {}{};\n",
                dot_quote(&from.to_string()),
                dot_quote(&to.to_string()),
                style,
            ));
        }
    }
    if let Some(facts) = facts {
        let mut outside = std::collections::BTreeSet::new();
        for (e, _) in &facts.edges {
            if !scenario.graph.nodes.contains_key(&e.from) && outside.insert(&e.from) {
                let id = e.from.to_string();
                s.push_str(&format!(
                    "  {} [shape=plaintext, label={}];\n",
                    dot_quote(&id),
                    dot_quote(&id)
                ));
            }
            s.push_str(&format!(
                "  {} -> {} [style=dotted, color=purple, label={}];\n",
                dot_quote(&e.from.to_string()),
                dot_quote(&e.to.to_string()),
                dot_quote(&crate::fact_edge_label(e)),
            ));
        }
    }
    s.push_str("}\n");
    s
}

/// Quote a string as a Graphviz double-quoted ID. JSON string-literal
/// escaping (`serde_json::to_string`) is a safe superset of DOT's
/// double-quoted-ID escaping (both escape `"` and `\`), so it never emits an
/// unescaped delimiter — mirroring `crate::quote_cel_string`'s reasoning.
fn dot_quote(s: &str) -> String {
    serde_json::to_string(s).expect("String -> JSON serialization is infallible")
}
