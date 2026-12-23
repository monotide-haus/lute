//! Reverse dependency impact queries over [`lute_semantic::SemanticGraph`].
use crate::ProjectModel;
use lute_core_span::{Evidence, Span};
use lute_manifest::fact::{DatalogError, parse_fact};
use lute_semantic::{NodeKey, NodeKind, SemanticGraph, fact_overlap};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// A user-facing graph target, parsed from `kind:key` or `fact:relation(args)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ImpactTarget {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Why [`ImpactTarget::parse`] refused a CLI target.
#[derive(Clone, Debug, PartialEq)]
pub enum ImpactTargetError {
    /// `fact:rel(…` without the closing `)`.
    UnclosedFact,
    /// `fact:rel(args)` that is not a fact pattern.
    MalformedFact(DatalogError),
    /// No `kind:` prefix.
    NotKindKey,
    /// A kind with no impact query, or an empty key.
    UnknownOrEmpty,
    /// A `state:` path with an empty segment.
    MalformedState,
    /// A `state:` path no document of the project declares, with the nearest
    /// declared path when one is close enough.
    UndeclaredState {
        path: String,
        suggestion: Option<String>,
    },
    /// An `occasion:` name no plugin declares and nothing in the project
    /// names, with the nearest known name when one is close enough.
    UnknownOccasion {
        name: String,
        suggestion: Option<String>,
    },
}

impl std::fmt::Display for ImpactTargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImpactTargetError::UnclosedFact => f.write_str("fact target must end with `)`"),
            ImpactTargetError::MalformedFact(_) => f.write_str("malformed fact target"),
            ImpactTargetError::NotKindKey => f.write_str("target must be kind:key"),
            ImpactTargetError::UnknownOrEmpty => f.write_str("unknown or empty impact target"),
            ImpactTargetError::MalformedState => f.write_str("malformed state target"),
            ImpactTargetError::UndeclaredState { path, suggestion } => {
                write!(f, "`{path}` is not a declared state path in this project")?;
                did_you_mean(f, suggestion.as_deref())
            }
            ImpactTargetError::UnknownOccasion { name, suggestion } => {
                write!(f, "`{name}` is not an occasion of this project")?;
                did_you_mean(f, suggestion.as_deref())
            }
        }
    }
}

fn did_you_mean(f: &mut std::fmt::Formatter<'_>, near: Option<&str>) -> std::fmt::Result {
    match near {
        Some(near) => write!(f, " — did you mean `{near}`?"),
        None => Ok(()),
    }
}

impl std::error::Error for ImpactTargetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ImpactTargetError::MalformedFact(e) => Some(e),
            _ => None,
        }
    }
}

impl ImpactTarget {
    /// Parse a CLI target into its structured representation.
    ///
    /// # Errors
    ///
    /// [`ImpactTargetError`]: `raw` is neither `kind:key` for a queryable
    /// kind nor `fact:relation(args)`.
    pub fn parse(raw: &str) -> Result<Self, ImpactTargetError> {
        if let Some((rel, rest)) = raw.strip_prefix("fact:").and_then(|s| s.split_once('(')) {
            let args = rest
                .strip_suffix(')')
                .ok_or(ImpactTargetError::UnclosedFact)?;
            let parsed =
                parse_fact(&format!("{rel}({args})")).map_err(ImpactTargetError::MalformedFact)?;
            return Ok(Self {
                kind: "fact".into(),
                relation: Some(parsed.relation),
                args: Some(
                    parsed
                        .args
                        .into_iter()
                        .map(|a| match a.term {
                            lute_manifest::fact::FactTerm::Ident(s) => s,
                            lute_manifest::fact::FactTerm::Bool(v) => v.to_string(),
                            lute_manifest::fact::FactTerm::Wildcard => "_".into(),
                            lute_manifest::fact::FactTerm::Param(s) => format!("@{s}"),
                            lute_manifest::fact::FactTerm::Target => "occasion.target".into(),
                        })
                        .collect(),
                ),
                key: None,
            });
        }
        let (kind, key) = raw.split_once(':').ok_or(ImpactTargetError::NotKindKey)?;
        if !matches!(
            kind,
            "state"
                | "relation"
                | "scene"
                | "quest"
                | "objective"
                | "entry"
                | "beat"
                | "occasion"
                | "def"
                | "component"
        ) || key.trim().is_empty()
        {
            return Err(ImpactTargetError::UnknownOrEmpty);
        }
        if kind == "state" && key.split('.').any(str::is_empty) {
            return Err(ImpactTargetError::MalformedState);
        }
        Ok(Self {
            kind: kind.into(),
            relation: None,
            args: None,
            key: Some(key.into()),
        })
    }
    /// Convert this target into its graph node key.
    pub fn node(&self) -> NodeKey {
        match self.kind.as_str() {
            "fact" => NodeKey::new(
                NodeKind::Fact,
                format!(
                    "{}({})",
                    self.relation.as_deref().unwrap_or_default(),
                    self.args.clone().unwrap_or_default().join(",")
                ),
            ),
            "state" => NodeKey::new(NodeKind::State, self.key.clone().unwrap_or_default()),
            "relation" => NodeKey::new(NodeKind::Relation, self.key.clone().unwrap_or_default()),
            "scene" => NodeKey::new(NodeKind::Scene, self.key.clone().unwrap_or_default()),
            "quest" => NodeKey::new(NodeKind::Quest, self.key.clone().unwrap_or_default()),
            "objective" => NodeKey::new(NodeKind::Objective, self.key.clone().unwrap_or_default()),
            "entry" => NodeKey::new(NodeKind::Entry, self.key.clone().unwrap_or_default()),
            "beat" => NodeKey::new(NodeKind::Beat, self.key.clone().unwrap_or_default()),
            "occasion" => NodeKey::new(NodeKind::Occasion, self.key.clone().unwrap_or_default()),
            "def" => NodeKey::new(NodeKind::Def, self.key.clone().unwrap_or_default()),
            "component" => NodeKey::new(NodeKind::Component, self.key.clone().unwrap_or_default()),
            _ => NodeKey::new(NodeKind::Engine, self.key.clone().unwrap_or_default()),
        }
    }
}
/// One edge in an impact explanation chain.
#[derive(Clone, Debug, Serialize)]
pub struct ImpactLink {
    pub edge: String,
    pub reason: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    #[serde(rename = "sourceSpan", skip_serializing_if = "Option::is_none")]
    pub source_span: Option<Span>,
}
/// One affected graph node and its strongest explanation.
#[derive(Clone, Debug, Serialize)]
pub struct ImpactItem {
    pub key: String,
    pub evidence: Evidence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(rename = "lineId", skip_serializing_if = "Option::is_none")]
    pub line_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    pub reasons: Vec<ImpactLink>,
}
/// The deterministic reverse-impact result.
#[derive(Clone, Debug, Serialize)]
pub struct ImpactReport {
    pub target: ImpactTarget,
    pub root: String,
    pub items: BTreeMap<String, Vec<ImpactItem>>,
    /// For a `state:` target: the scenes, beats and other owners that write
    /// it (`::set`, a choice's `into=`, a plugin directive's declared
    /// effects), each with its `writes` links. A `per:` family target covers
    /// its members. Absent for every other target kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub writers: Option<Vec<ImpactItem>>,
}

/// The declared state paths a `state:` target covers: the path itself and,
/// for a `per:` family, its members. `None` when no document declares the
/// path (an engine-owned path such as `quest.<id>.state` counts as declared).
fn state_paths(model: &ProjectModel, path: &str) -> Option<Vec<String>> {
    let mut declared = lute_check::cel_paths::is_engine_owned_path(path);
    let mut covered = BTreeSet::from([path.to_string()]);
    for document in model.documents() {
        let state = &document.folded.env.state;
        if state.is_family(path) {
            declared = true;
            covered.extend(
                state
                    .members_of(path)
                    .map(|(member, _)| member.into_owned()),
            );
        } else if state.contains(path) {
            declared = true;
        }
    }
    declared.then(|| covered.into_iter().collect())
}

/// Check that a `state:` target names a declared path or `per:` family, and
/// an `occasion:` target an occasion of the project.
///
/// # Errors
///
/// [`ImpactTargetError::UndeclaredState`] with the nearest declared path, or
/// [`ImpactTargetError::UnknownOccasion`] with the nearest known occasion.
pub fn validate(model: &ProjectModel, target: &ImpactTarget) -> Result<(), ImpactTargetError> {
    match (target.kind.as_str(), target.key.as_deref()) {
        ("state", Some(path)) => validate_state(model, path),
        ("occasion", Some(name)) => validate_occasion(model, name),
        _ => Ok(()),
    }
}

fn validate_state(model: &ProjectModel, path: &str) -> Result<(), ImpactTargetError> {
    if state_paths(model, path).is_some() {
        return Ok(());
    }
    let mut candidates = BTreeSet::new();
    for document in model.documents() {
        let state = &document.folded.env.state;
        for key in state.keys() {
            if let Some((family, _)) = state.family_of(&key) {
                candidates.insert(family.to_string());
            }
            candidates.insert(key.into_owned());
        }
    }
    let suggestion =
        lute_manifest::suggest::nearest(path, candidates.iter().map(String::as_str), 3)
            .map(str::to_string);
    Err(ImpactTargetError::UndeclaredState {
        path: path.to_string(),
        suggestion,
    })
}

/// A plugin declares the occasion, or the project names it: a beat, an
/// objective or a chapter chain.
fn validate_occasion(model: &ProjectModel, name: &str) -> Result<(), ImpactTargetError> {
    let graph = model.graph();
    let declared = || {
        model
            .documents()
            .iter()
            .flat_map(|document| document.input.snapshot().occasions.keys())
    };
    if graph
        .nodes
        .contains_key(&NodeKey::new(NodeKind::Occasion, name))
        || declared().any(|occasion| occasion == name)
    {
        return Ok(());
    }
    let candidates: BTreeSet<&str> = declared()
        .map(String::as_str)
        .chain(
            graph
                .nodes
                .keys()
                .filter(|key| key.kind == NodeKind::Occasion)
                .map(|key| key.key.as_str()),
        )
        .collect();
    let suggestion = lute_manifest::suggest::nearest(name, candidates, 3).map(str::to_string);
    Err(ImpactTargetError::UnknownOccasion {
        name: name.to_string(),
        suggestion,
    })
}

/// The graph's fact nodes of `relation`. Nodes are ordered by kind then key,
/// so they are the run of `relation(` keys.
fn facts_of<'g>(
    graph: &'g SemanticGraph,
    relation: &str,
) -> impl Iterator<Item = &'g NodeKey> + use<'g> {
    let prefix = format!("{relation}(");
    graph
        .nodes
        .range(NodeKey::new(NodeKind::Fact, prefix.as_str())..)
        .map(|(key, _)| key)
        .take_while(move |key| key.kind == NodeKind::Fact && key.key.starts_with(&prefix))
}

/// The fact nodes of `fact`'s relation whose arguments overlap its own,
/// `fact` itself aside.
fn overlapping_facts<'a>(
    graph: &'a SemanticGraph,
    fact: &'a NodeKey,
) -> impl Iterator<Item = &'a NodeKey> {
    let relation = fact
        .key
        .split_once('(')
        .map_or("", |(relation, _)| relation);
    facts_of(graph, relation)
        .filter(move |key| *key != fact && fact_overlap(&key.key, &fact.key).is_some())
}

/// Build an impact report from the model's semantic graph. A `state:` target
/// that names a `per:` family covers every member; call [`validate`] first to
/// refuse an undeclared path.
pub fn query(model: &ProjectModel, target: &ImpactTarget) -> ImpactReport {
    let paths = target
        .key
        .as_deref()
        .filter(|_| target.kind == "state")
        .and_then(|path| state_paths(model, path));
    walk(
        model.graph(),
        model.root().to_string_lossy().to_string(),
        target,
        paths.as_deref(),
    )
}
/// Traverse a graph from `target`, retaining the strongest explanation paths.
pub fn query_graph(graph: &SemanticGraph, root: String, target: &ImpactTarget) -> ImpactReport {
    walk(graph, root, target, None)
}

fn walk(
    graph: &SemanticGraph,
    root: String,
    target: &ImpactTarget,
    state_paths: Option<&[String]>,
) -> ImpactReport {
    let root_node = target.node();
    let roots: Vec<NodeKey> = match state_paths {
        Some(paths) => paths
            .iter()
            .map(|path| NodeKey::new(NodeKind::State, path.clone()))
            .collect(),
        None => vec![root_node.clone()],
    };
    let mut starts = roots.clone();
    // A `fact:` target stands for every overlapping fact, a `relation:` one
    // for every fact of the relation.
    match root_node.kind {
        NodeKind::Fact => starts.extend(overlapping_facts(graph, &root_node).cloned()),
        NodeKind::Relation => starts.extend(facts_of(graph, &root_node.key).cloned()),
        _ => {}
    }
    let mut best: BTreeMap<NodeKey, (Evidence, usize, Vec<NodeKey>, Vec<usize>)> = BTreeMap::new();
    let mut queue = VecDeque::new();
    for s in starts {
        queue.push_back((s, Evidence::Proven, Vec::new(), Vec::new()));
    }
    while let Some((node, ev, path, edges)) = queue.pop_front() {
        let mut path2 = path.clone();
        path2.push(node.clone());
        // A relation's closure holds every reader of a fact it reaches: a
        // rule's `loyal(ada)` is read by `loyal(_)` too.
        let alike = (root_node.kind == NodeKind::Relation && node.kind == NodeKind::Fact)
            .then(|| overlapping_facts(graph, &node));
        let adjacent = std::iter::once(&node)
            .chain(alike.into_iter().flatten())
            .filter_map(|source| graph.outgoing.get(source))
            .flatten();
        for &idx in adjacent {
            let edge = &graph.edges[idx];
            if edge.source.kind == NodeKind::Fact
                && fact_overlap(&edge.source.key, &node.key).is_none()
            {
                continue;
            }
            if edge.target == edge.source {
                continue;
            }
            let next_ev = weaker(&ev, &edge.evidence);
            let mut ep = edges.clone();
            ep.push(idx);
            let replace = best.get(&edge.target).is_none_or(|(old, n, oldp, _)| {
                rank(&next_ev) > rank(old)
                    || (rank(&next_ev) == rank(old)
                        && (ep.len() < *n || (ep.len() == *n && path_key(&path2) < path_key(oldp))))
            });
            if replace {
                best.insert(
                    edge.target.clone(),
                    (next_ev.clone(), ep.len(), path2.clone(), ep.clone()),
                );
                queue.push_back((edge.target.clone(), next_ev, path2.clone(), ep));
            }
        }
    }
    let mut groups: BTreeMap<String, Vec<ImpactItem>> = BTreeMap::from([
        ("lines".into(), vec![]),
        ("quests".into(), vec![]),
        ("objectives".into(), vec![]),
        ("rewards".into(), vec![]),
        ("disclosures".into(), vec![]),
        ("beats".into(), vec![]),
        ("downstream".into(), vec![]),
    ]);
    for (node, (ev, _, _, edge_idxs)) in best {
        if roots.contains(&node) {
            continue;
        }
        let group = match node.kind {
            NodeKind::Line => "lines",
            NodeKind::Quest => "quests",
            NodeKind::Objective => "objectives",
            NodeKind::Reward => "rewards",
            NodeKind::Entry => "disclosures",
            NodeKind::Beat => "disclosures",
            NodeKind::Scene | NodeKind::Shot | NodeKind::Occasion => "beats",
            NodeKind::Fact | NodeKind::State | NodeKind::Relation | NodeKind::Engine => {
                "downstream"
            }
            _ => "downstream",
        };
        let declaration = graph.nodes.get(&node);
        let file = declaration
            .and_then(|n| n.file.as_ref())
            .map(|p| display_file(p, &root));
        let line = declaration.and_then(|n| n.span.map(|s| s.line));
        let (line_id, speaker) = if node.kind == NodeKind::Line {
            (
                Some(node.key.clone()),
                declaration.and_then(|n| n.speaker.clone()),
            )
        } else {
            (None, None)
        };
        let reasons = edge_idxs
            .into_iter()
            .map(|i| impact_link(graph, &root, i))
            .collect();
        groups
            .get_mut(group)
            .expect("`groups` is seeded with every group name above")
            .push(ImpactItem {
                key: node.canonical(),
                evidence: ev,
                file,
                line,
                line_id,
                speaker,
                reasons,
            });
    }
    for values in groups.values_mut() {
        values.sort_by(|a, b| a.key.cmp(&b.key));
    }
    let writers = (root_node.kind == NodeKind::State).then(|| writers(graph, &root, &roots));
    ImpactReport {
        target: target.clone(),
        root,
        items: groups,
        writers,
    }
}

fn impact_link(graph: &SemanticGraph, root: &str, edge: usize) -> ImpactLink {
    let e = &graph.edges[edge];
    ImpactLink {
        edge: e.kind.clone(),
        reason: e.reason.clone(),
        file: e.file.as_ref().map(|p| display_file(p, root)),
        line: e.span.map(|s| s.line),
        source_span: e.span,
    }
}

/// The owners of `writes` edges into `targets`, each resolved from the shot or
/// choice that holds the write up to its scene (a bundle beat, quest or entry
/// is already its own owner); an owner keeps its strongest evidence.
fn writers(graph: &SemanticGraph, root: &str, targets: &[NodeKey]) -> Vec<ImpactItem> {
    let mut parent: BTreeMap<&NodeKey, &NodeKey> = BTreeMap::new();
    let mut scene_of: BTreeMap<&NodeKey, &NodeKey> = BTreeMap::new();
    for e in graph.edges.iter().filter(|e| e.kind == "contains") {
        parent.entry(&e.target).or_insert(&e.source);
        if e.source.kind == NodeKind::Document && e.target.kind == NodeKind::Scene {
            scene_of.insert(&e.source, &e.target);
        }
    }
    let resolve = |start: &NodeKey| -> NodeKey {
        let mut node = start;
        loop {
            match node.kind {
                NodeKind::Shot | NodeKind::Choice => match parent.get(node) {
                    Some(up) => node = up,
                    None => return node.clone(),
                },
                NodeKind::Document => return scene_of.get(node).copied().unwrap_or(node).clone(),
                _ => return node.clone(),
            }
        }
    };
    let mut owners: BTreeMap<NodeKey, (Evidence, Vec<usize>)> = BTreeMap::new();
    for (idx, e) in graph.edges.iter().enumerate() {
        if e.kind != "writes" || !targets.contains(&e.target) {
            continue;
        }
        let entry = owners
            .entry(resolve(&e.source))
            .or_insert_with(|| (e.evidence.clone(), Vec::new()));
        if rank(&e.evidence) > rank(&entry.0) {
            entry.0 = e.evidence.clone();
        }
        entry.1.push(idx);
    }
    let mut items: Vec<ImpactItem> = owners
        .into_iter()
        .map(|(node, (evidence, edges))| {
            let declaration = graph.nodes.get(&node);
            ImpactItem {
                key: node.canonical(),
                evidence,
                file: declaration
                    .and_then(|n| n.file.as_ref())
                    .map(|p| display_file(p, root)),
                line: declaration.and_then(|n| n.span.map(|s| s.line)),
                line_id: None,
                speaker: None,
                reasons: edges
                    .into_iter()
                    .map(|i| impact_link(graph, root, i))
                    .collect(),
            }
        })
        .collect();
    items.sort_by(|a, b| a.key.cmp(&b.key));
    items
}
fn rank(e: &Evidence) -> u8 {
    match e {
        Evidence::Proven => 5,
        Evidence::Witnessed => 4,
        Evidence::Bounded { .. } => 3,
        Evidence::Heuristic => 2,
        Evidence::Unknown => 1,
    }
}
fn weaker(a: &Evidence, b: &Evidence) -> Evidence {
    if rank(a) <= rank(b) {
        a.clone()
    } else {
        b.clone()
    }
}
fn path_key(p: &[NodeKey]) -> String {
    p.iter()
        .map(NodeKey::canonical)
        .collect::<Vec<_>>()
        .join("\u{1f}")
}

fn display_file(path: &std::path::Path, root: &str) -> String {
    let root_path = std::path::Path::new(root);
    let normalized_path = path
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let normalized_root = root_path
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    if let Some(relative) = normalized_path.strip_prefix(&(normalized_root.clone() + "/")) {
        return relative.to_string();
    }
    if path.is_absolute() {
        let absolute_root =
            std::fs::canonicalize(root).unwrap_or_else(|_| std::path::PathBuf::from(root));
        let absolute_path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Ok(relative) = absolute_path.strip_prefix(&absolute_root) {
            return relative
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
        }
    }
    normalized_path
}

/// Render an impact report in the stable human-readable format.
pub fn human(report: &ImpactReport) -> String {
    let mut out = String::new();
    for (group, items) in &report.items {
        if items.is_empty() {
            continue;
        }
        out.push_str(group);
        out.push('\n');
        for item in items {
            push_item(&mut out, item);
        }
    }
    if let Some(writers) = report.writers.as_ref().filter(|w| !w.is_empty()) {
        out.push_str("writers\n");
        for item in writers {
            push_item(&mut out, item);
        }
    }
    if out.is_empty() {
        out.push_str("no affected items\n");
    }
    out
}
fn push_item(out: &mut String, item: &ImpactItem) {
    out.push_str(&format!(
        "  {} [{}]\n",
        item.key,
        evidence_name(&item.evidence)
    ));
    for r in &item.reasons {
        if let Some(file) = &r.file {
            out.push_str(&format!("    - {}: {} ({}", r.edge, r.reason, file));
            if let Some(line) = r.line {
                out.push_str(&format!(":{line}"));
            }
            out.push_str(")\n");
        } else {
            out.push_str(&format!("    - {}: {}\n", r.edge, r.reason));
        }
    }
}
fn evidence_name(e: &Evidence) -> &'static str {
    match e {
        Evidence::Proven => "proven",
        Evidence::Witnessed => "witnessed",
        Evidence::Bounded { .. } => "bounded",
        Evidence::Heuristic => "heuristic",
        Evidence::Unknown => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lute_semantic::{GraphEdge, GraphNode, IdentityMetadata};

    /// 0.49.1: the typed refusal renders the 0.49.0 `lute impact` text; a
    /// malformed fact keeps the fact parser's error as its `source()`.
    #[test]
    fn parse_error_text_is_the_0_49_0_message() {
        let text = |raw: &str| ImpactTarget::parse(raw).unwrap_err().to_string();
        assert_eq!(text("fact:knows(kai"), "fact target must end with `)`");
        assert_eq!(text("nokind"), "target must be kind:key");
        assert_eq!(text("shot:x"), "unknown or empty impact target");
        assert_eq!(text("state: "), "unknown or empty impact target");
        assert_eq!(text("state:a..b"), "malformed state target");
        let malformed = ImpactTarget::parse("fact:knows(f(x))").unwrap_err();
        assert_eq!(malformed.to_string(), "malformed fact target");
        let ImpactTargetError::MalformedFact(cause) = &malformed else {
            panic!("expected a fact parse error, got {malformed:?}");
        };
        assert_eq!(
            std::error::Error::source(&malformed).map(ToString::to_string),
            Some(cause.to_string())
        );
    }

    #[test]
    fn reverse_closure_terminates_on_cycles_and_excludes_self_reads() {
        let a = NodeKey::new(NodeKind::State, "a");
        let b = NodeKey::new(NodeKind::State, "b");
        let mut graph = SemanticGraph::default();
        graph.nodes.insert(
            a.clone(),
            GraphNode {
                id: a.clone(),
                file: None,
                span: None,
                speaker: None,
                identity: IdentityMetadata::computed("state", "a"),
            },
        );
        graph.nodes.insert(
            b.clone(),
            GraphNode {
                id: b.clone(),
                file: None,
                span: None,
                speaker: None,
                identity: IdentityMetadata::computed("state", "b"),
            },
        );
        graph.edges = vec![
            GraphEdge {
                source: a.clone(),
                target: a.clone(),
                kind: "reads".into(),
                reason: "self".into(),
                file: None,
                span: None,
                evidence: Evidence::Proven,
            },
            GraphEdge {
                source: a.clone(),
                target: b.clone(),
                kind: "reads".into(),
                reason: "a feeds b".into(),
                file: None,
                span: None,
                evidence: Evidence::Proven,
            },
            GraphEdge {
                source: b.clone(),
                target: a.clone(),
                kind: "reads".into(),
                reason: "b feeds a".into(),
                file: None,
                span: None,
                evidence: Evidence::Proven,
            },
        ];
        graph.outgoing.insert(a.clone(), vec![0, 1]);
        graph.outgoing.insert(b.clone(), vec![2]);
        let target = ImpactTarget::parse("state:a").unwrap();
        let report = query_graph(&graph, "test".into(), &target);
        assert!(
            report
                .items
                .values()
                .flatten()
                .any(|item| item.key == "state:b")
        );
        assert!(
            !report
                .items
                .values()
                .flatten()
                .any(|item| item.key == "state:a")
        );
    }

    /// A project whose `porter` scene (a kind beat on `visit`) makes the
    /// declared raises `calls` of `cutscene`, which only declared raises
    /// raise and `chapter2` answers for `scene.chapter2`.
    fn raise_project(tag: &str, calls: &str) -> (lute_scratch::ScratchDir, ProjectModel) {
        let dir = lute_scratch::ScratchDir::named(tag);
        let write = |rel: &str, text: &str| {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "lute.project.yaml",
            "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins:\n      \
             acme.stage: true\ndefaults:\n  contentLang: en\n  uses: [world.schema.yaml]\n",
        );
        write(
            "plugins/acme.stage/plugin.yaml",
            "id: acme.stage\nversion: 0.1.0\nkind: capability\ndepends:\n  - { id: lute.core, \
             range: \"^0.0.1\" }\nexports:\n  directives: directives/\n  occasions: occasions/\n",
        );
        write(
            "plugins/acme.stage/occasions/o.yaml",
            "occasions:\n  cutscene: { target: { prefix: scene, entity: cutsceneId }, raisedBy: \
             declared }\n  visit: { target: { prefix: scene, entity: cutsceneId } }\n",
        );
        write(
            "plugins/acme.stage/directives/d.yaml",
            "directives:\n  - name: playScene\n    attrs:\n      - { name: scene, type: { \
             entity: cutsceneId }, default: chapter2 }\n    effects: { raises: [{ occasion: \
             cutscene, target: \"@scene\" }] }\n",
        );
        write(
            "world.schema.yaml",
            "entities:\n  cutsceneId: { members: [porter, chapter2] }\n",
        );
        write(
            "scenes/porter.lute",
            &format!(
                "---\nkind: scene\nid: porter\non: visit\ntarget: \"kind:cutsceneId\"\n---\n\n\
                 ## Shot 1.\n\n@narrator: Porter.\n\n{calls}\n"
            ),
        );
        write(
            "scenes/chapter2.lute",
            "---\nkind: scene\nid: chapter2\non: cutscene\ntarget: scene.chapter2\n---\n\n\
             ## Shot 1.\n\n@narrator: Two.\n",
        );
        let model = ProjectModel::build_single_root(&dir, &crate::ModelOptions::default()).unwrap();
        (dir, model)
    }

    /// `scene:chapter2` in `scene:porter`'s impact: its evidence and the
    /// `raises` reasons of its explanation.
    fn raised_chapter2(model: &ProjectModel) -> (Evidence, Vec<String>) {
        let report = query(model, &ImpactTarget::parse("scene:porter").unwrap());
        let item = report
            .items
            .values()
            .flatten()
            .find(|item| item.key == "scene:chapter2")
            .unwrap_or_else(|| panic!("no scene:chapter2 in {}", human(&report)));
        let reasons = item
            .reasons
            .iter()
            .map(|r| format!("{}: {}", r.edge, r.reason))
            .collect();
        (item.evidence.clone(), reasons)
    }

    /// 0.52.0 §8.2 (Review052 F4): a `[raises]` edge every backing site of
    /// which has a static target is `Proven`.
    #[test]
    fn a_static_raise_edge_is_proven() {
        let (_dir, model) = raise_project("impact-raise-static", "::playScene");
        assert_eq!(
            raised_chapter2(&model),
            (
                Evidence::Proven,
                vec!["raises: scene(porter) raises scene(chapter2)".to_string()]
            )
        );
    }

    /// A `[raises]` edge whose only backing site raises `occasion.target`
    /// (standing for every answerer) is `Heuristic`.
    #[test]
    fn a_dynamic_only_raise_edge_is_heuristic() {
        let (_dir, model) =
            raise_project("impact-raise-dynamic", "::playScene{scene=occasion.target}");
        assert_eq!(
            raised_chapter2(&model),
            (
                Evidence::Heuristic,
                vec![
                    "raises: scene(porter) may raise scene(chapter2) (target `occasion.target`, \
                     every answerer)"
                        .to_string()
                ]
            )
        );
    }

    /// A `[raises]` edge backed by a static and a dynamic site is `Proven`:
    /// one static site suffices.
    #[test]
    fn a_mixed_raise_edge_is_proven() {
        let (_dir, model) = raise_project(
            "impact-raise-mixed",
            "::playScene{scene=occasion.target}\n::playScene",
        );
        assert_eq!(
            raised_chapter2(&model),
            (
                Evidence::Proven,
                vec!["raises: scene(porter) raises scene(chapter2)".to_string()]
            )
        );
    }
}
