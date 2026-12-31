//! Deterministic project semantic dependency graph.
use crate::{ModelDocument, ProjectModel};
use lute_core_span::{Evidence, Span};
use lute_manifest::fact::FactTerm;
use lute_semantic::{EdgeInput, IdentityMetadata, NodeKey, NodeKind, SemanticGraph, fact_node};
use lute_syntax::ast::{Arm, Node};
use std::collections::{BTreeMap, BTreeSet};

/// Build the deterministic graph for one project model.
pub fn build(model: &ProjectModel) -> SemanticGraph {
    let mut graph = SemanticGraph::default();
    let project = NodeKey::new(NodeKind::Project, model.root().display().to_string());
    graph.node(project.clone(), None, None);
    for document in model.documents() {
        add_document(&mut graph, model, document, &project);
    }
    add_project_dependencies(&mut graph, model);
    add_scenario_alternatives(&mut graph, model);
    crate::derivation::add_derivations(&mut graph, model);
    graph.rebuild_adjacency();
    graph
}

/// The id [`add_document`] gives a document's semantic nodes: its authored
/// `id:`, else its root-relative path.
pub(crate) fn document_id(model: &ProjectModel, d: &ModelDocument) -> String {
    d.folded.typed.id.clone().unwrap_or_else(|| {
        d.path
            .strip_prefix(model.root())
            .unwrap_or(&d.path)
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/")
    })
}

fn add_document(g: &mut SemanticGraph, model: &ProjectModel, d: &ModelDocument, project: &NodeKey) {
    let doc_id = document_id(model, d);
    let document = NodeKey::new(NodeKind::Document, doc_id.clone());
    g.node(document.clone(), Some(d.path.clone()), Some(d.doc.span));
    g.edge(EdgeInput {
        source: project.clone(),
        target: document.clone(),
        kind: "contains",
        reason: "project contains document",
        file: Some(d.path.clone()),
        span: Some(d.doc.span),
        evidence: Evidence::Proven,
    });
    let mut owners: Vec<(Span, NodeKey)> = Vec::new();
    let scene_owner = (d.folded.doc_kind == lute_check::DocKind::Scene).then(|| {
        let scene = NodeKey::new(NodeKind::Scene, doc_id.clone());
        g.node(scene.clone(), Some(d.path.clone()), Some(d.doc.span));
        g.edge(EdgeInput {
            source: document.clone(),
            target: scene.clone(),
            kind: "contains",
            reason: "document contains scene",
            file: Some(d.path.clone()),
            span: Some(d.doc.span),
            evidence: Evidence::Proven,
        });
        if let Some(beat) = &d.folded.typed.beat {
            // A chapter's `on:` is written in the manifest, where
            // `add_project_dependencies` anchors its edge.
            if !lute_check::chapters::derived(&d.doc.meta, "on") {
                let span = lute_check::meta::meta_key_span(&d.doc.meta, "on");
                add_occasion_edge(g, &beat.on, &scene, &d.path, span);
            }
            if let Some(slot) = &beat.when {
                let deps = lute_check::deps::slot_dependencies(&slot.raw, slot.span);
                for read in deps.reads {
                    let evidence = if lute_check::cel_paths::is_engine_owned_path(&read.path) {
                        Evidence::Unknown
                    } else {
                        Evidence::Proven
                    };
                    g.edge(EdgeInput {
                        source: NodeKey::new(NodeKind::State, read.path),
                        target: scene.clone(),
                        kind: "reads",
                        reason: read.reason,
                        file: Some(d.path.clone()),
                        span: Some(read.span),
                        evidence,
                    });
                }
                for query in deps.queries {
                    let fk = fact_node(
                        &query.pattern.relation,
                        &query
                            .pattern
                            .args
                            .iter()
                            .map(|a| a.term.clone())
                            .collect::<Vec<_>>(),
                    );
                    g.edge(EdgeInput {
                        source: fk,
                        target: scene.clone(),
                        kind: "gates",
                        reason: query.reason,
                        file: Some(d.path.clone()),
                        span: Some(query.span),
                        evidence: Evidence::Proven,
                    });
                }
                for used in deps.defs {
                    g.edge(EdgeInput {
                        source: NodeKey::new(NodeKind::Def, used.name.clone()),
                        target: scene.clone(),
                        kind: "expands",
                        reason: format!("@{}", used.name),
                        file: Some(d.path.clone()),
                        span: Some(used.span),
                        evidence: Evidence::Proven,
                    });
                }
            }
        }
        owners.push((d.doc.span, scene.clone()));
        scene
    });
    // Authored choices/options are source nodes in their own right.  Their
    // identity is document + owning branch/hub id + option id; it is stable
    // across unrelated source movement and is the spelling used by context
    // targets (for example `choice:scene.key:branch.option`).
    for shot in &d.doc.sections {
        let parent = NodeKey::new(NodeKind::Shot, format!("{doc_id}:{}", shot.heading));
        add_choice_nodes(g, d, &doc_id, &parent, &shot.body, &mut owners);
    }
    for q in &d.doc.quests {
        let parent = NodeKey::new(NodeKind::Quest, q.id.clone());
        add_choice_nodes(g, d, &doc_id, &parent, &q.body, &mut owners);
    }

    let mut line_nodes: Vec<(Span, NodeKey)> = Vec::new();
    for shot in &d.doc.sections {
        let key = NodeKey::new(NodeKind::Shot, format!("{doc_id}:{}", shot.heading));
        g.node(key.clone(), Some(d.path.clone()), Some(shot.span));
        g.edge(EdgeInput {
            source: document.clone(),
            target: key.clone(),
            kind: "contains",
            reason: "document contains shot",
            file: Some(d.path.clone()),
            span: Some(shot.span),
            evidence: Evidence::Proven,
        });
        owners.push((shot.span, key));
    }
    for q in &d.doc.quests {
        let qk = NodeKey::new(NodeKind::Quest, q.id.clone());
        g.node(qk.clone(), Some(d.path.clone()), Some(q.span));
        g.edge(EdgeInput {
            source: document.clone(),
            target: qk.clone(),
            kind: "contains",
            reason: "document contains quest",
            file: Some(d.path.clone()),
            span: Some(q.span),
            evidence: Evidence::Proven,
        });
        owners.push((q.span, qk.clone()));
        for n in &q.body {
            if let Node::Objective(o) = n {
                let ok = NodeKey::new(NodeKind::Objective, format!("{}.{}", q.id, o.id));
                g.node(ok.clone(), Some(d.path.clone()), Some(o.span));
                g.edge(EdgeInput {
                    source: qk.clone(),
                    target: ok.clone(),
                    kind: "contains",
                    reason: "quest contains objective",
                    file: Some(d.path.clone()),
                    span: Some(o.span),
                    evidence: Evidence::Proven,
                });
                g.edge(EdgeInput {
                    source: ok.clone(),
                    target: qk.clone(),
                    kind: "completes",
                    reason: "objective contributes to quest completion",
                    file: Some(d.path.clone()),
                    span: Some(o.span),
                    evidence: Evidence::Proven,
                });
                owners.push((o.span, ok.clone()));
                if let Some((occasion, span)) = &o.on {
                    add_occasion_edge(g, occasion, &ok, &d.path, *span);
                }
                for (i, r) in o.rewards.iter().enumerate() {
                    let rk = NodeKey::new(
                        NodeKind::Reward,
                        format!("{}.{}#{}", q.id, o.id, r.key_segment(i)),
                    );
                    g.node(rk.clone(), Some(d.path.clone()), Some(r.span));
                    g.edge(EdgeInput {
                        source: ok.clone(),
                        target: rk.clone(),
                        kind: "contains",
                        reason: "objective contains reward",
                        file: Some(d.path.clone()),
                        span: Some(r.span),
                        evidence: Evidence::Proven,
                    });
                    owners.push((r.span, rk));
                }
            }
        }
        g.edge(EdgeInput {
            source: qk.clone(),
            target: NodeKey::new(NodeKind::State, format!("quest.{}.state", q.id)),
            kind: "writes",
            reason: "quest lifecycle state",
            file: Some(d.path.clone()),
            span: Some(q.span),
            evidence: Evidence::Proven,
        });
        for (i, r) in q.rewards.iter().enumerate() {
            let rk = NodeKey::new(NodeKind::Reward, format!("{}#{}", q.id, r.key_segment(i)));
            g.node(rk.clone(), Some(d.path.clone()), Some(r.span));
            g.edge(EdgeInput {
                source: qk.clone(),
                target: rk.clone(),
                kind: "contains",
                reason: "quest contains reward",
                file: Some(d.path.clone()),
                span: Some(r.span),
                evidence: Evidence::Proven,
            });
            owners.push((r.span, rk));
        }
    }
    for e in &d.doc.entries {
        let ek = NodeKey::new(NodeKind::Entry, e.id.clone());
        g.node(ek.clone(), Some(d.path.clone()), Some(e.span));
        g.edge(EdgeInput {
            source: document.clone(),
            target: ek.clone(),
            kind: "contains",
            reason: "document contains entry",
            file: Some(d.path.clone()),
            span: Some(e.span),
            evidence: Evidence::Proven,
        });
        if let Some((occasion, span)) = &e.on {
            add_occasion_edge(g, occasion, &ek, &d.path, *span);
        }
        owners.push((e.span, ek));
    }
    for b in &d.doc.beats {
        let bk = NodeKey::new(NodeKind::Beat, format!("{}.{}", doc_id, b.id));
        g.node(bk.clone(), Some(d.path.clone()), Some(b.span));
        g.edge(EdgeInput {
            source: document.clone(),
            target: bk.clone(),
            kind: "contains",
            reason: "document contains bundle beat",
            file: Some(d.path.clone()),
            span: Some(b.span),
            evidence: Evidence::Proven,
        });
        if let Some((occasion, span)) = &b.on {
            add_occasion_edge(g, occasion, &bk, &d.path, *span);
        }
        if let Some((after, span)) = &b.after
            && let Some(prefix) = after.strip_prefix("visited('")
            && let Some(id) = prefix.strip_suffix("')")
        {
            g.edge(EdgeInput {
                source: NodeKey::new(NodeKind::Scene, id),
                target: bk.clone(),
                kind: "gates",
                reason: after.clone(),
                file: Some(d.path.clone()),
                span: Some(*span),
                evidence: Evidence::Proven,
            });
        }
        owners.push((b.span, bk));
    }
    // Compiler back-fills omitted host line codes, so source provenance is
    // needed to distinguish a durable authored code from that fallback.
    let authored_line_spans = authored_line_spans(&d.doc);
    // Expanded line spans belong to component files. Only authored line
    // spans may compete with host-document owners; expanded lines are anchored
    // at their outermost host use site for containment and source queries.
    let expansion_sites = component_use_sites(d.source_map.as_ref());
    for command in d
        .artifact
        .as_ref()
        .map(|a| &a.commands)
        .into_iter()
        .flatten()
    {
        if let lute_compile::Command::Line(line) = command
            && let Some(info) = d
                .source_map
                .as_ref()
                .and_then(|m| m.by_addr.get(&line.position))
        {
            let lk = NodeKey::new(NodeKind::Line, line.line_id.clone());
            let expanded = line.stamp.source.is_some();
            let host_span = if expanded {
                expansion_sites.get(&line.position).copied()
            } else {
                Some(info.span)
            };
            g.node(lk.clone(), Some(d.path.clone()), host_span);
            if let Some(node) = g.nodes.get_mut(&lk) {
                node.speaker = Some(line.speaker.clone());
                node.identity = if let Some(source) = &line.stamp.source {
                    if source.stable {
                        IdentityMetadata::authored("line", line.line_id.clone())
                    } else {
                        IdentityMetadata::fallback("line", line.line_id.clone())
                    }
                } else if authored_line_spans.contains(&(info.span.byte_start, info.span.byte_end))
                {
                    IdentityMetadata::authored("line", line.line_id.clone())
                } else {
                    IdentityMetadata::fallback("line", line.line_id.clone())
                };
            }
            if let Some(span) = host_span {
                line_nodes.push((span, lk.clone()));
            }
            if !expanded {
                owners.push((info.span, lk));
            }
        }
    }
    for (span, line) in &line_nodes {
        if let Some((_, owner)) = owners
            .iter()
            .filter(|(s, key)| {
                key.kind != NodeKind::Line
                    && s.byte_start <= span.byte_start
                    && s.byte_end >= span.byte_end
            })
            .min_by_key(|(s, _)| s.byte_end.saturating_sub(s.byte_start))
        {
            g.edge(EdgeInput {
                source: owner.clone(),
                target: line.clone(),
                kind: "contains",
                reason: "containing node contains line",
                file: Some(d.path.clone()),
                span: Some(*span),
                evidence: Evidence::Proven,
            });
            if owner.kind == NodeKind::Shot
                && let Some(scene) = &scene_owner
            {
                g.edge(EdgeInput {
                    source: scene.clone(),
                    target: line.clone(),
                    kind: "contains",
                    reason: "scene contains line",
                    file: Some(d.path.clone()),
                    span: Some(*span),
                    evidence: Evidence::Proven,
                });
            }
        }
    }
    let feed = lute_check::deps::collect_document_dependencies(&d.doc);
    for q in &d.doc.quests {
        for n in &q.body {
            let Node::Objective(o) = n else { continue };
            for (i, reward) in o.rewards.iter().enumerate() {
                let rk = NodeKey::new(
                    NodeKind::Reward,
                    format!("{}.{}#{}", q.id, o.id, reward.key_segment(i)),
                );
                if let Some(when) = &reward.when {
                    add_slot_dependency_edges(g, &rk, &d.path, when);
                }
            }
        }
    }
    for read in feed.reads {
        let owner = owner_for(&owners, read.span, &document);
        let sk = NodeKey::new(NodeKind::State, read.path.clone());
        g.node(sk.clone(), None, None);
        let evidence = if read.path.starts_with("quest.") {
            Evidence::Proven
        } else if lute_check::cel_paths::is_engine_owned_path(&read.path) {
            Evidence::Unknown
        } else {
            Evidence::Proven
        };
        if let Some(entry_id) = lute_manifest::semantics::cel_paths::reserved_entry_id(&read.path) {
            let ek = NodeKey::new(NodeKind::Entry, entry_id.to_string());
            g.edge(EdgeInput {
                source: ek,
                target: owner.clone(),
                kind: "discloses",
                reason: read.reason.clone(),
                file: Some(d.path.clone()),
                span: Some(read.span),
                evidence: Evidence::Proven,
            });
        }
        if !feed
            .writes
            .iter()
            .any(|w| w.path == read.path && owner_for(&owners, w.span, &document) == owner)
        {
            g.edge(EdgeInput {
                source: sk,
                target: owner,
                kind: "reads",
                reason: read.reason,
                file: Some(d.path.clone()),
                span: Some(read.span),
                evidence,
            });
        }
    }
    for write in feed.writes {
        let owner = owner_for(&owners, write.span, &document);
        let sk = NodeKey::new(NodeKind::State, write.path.clone());
        g.node(sk.clone(), None, None);
        let evidence = if lute_check::cel_paths::is_engine_owned_path(&write.path) {
            Evidence::Unknown
        } else {
            Evidence::Proven
        };
        g.edge(EdgeInput {
            source: owner,
            target: sk,
            kind: "writes",
            reason: write.reason,
            file: Some(d.path.clone()),
            span: Some(write.span),
            evidence,
        });
    }
    for q in feed.queries {
        let owner = owner_for(&owners, q.span, &document);
        let terms = q
            .pattern
            .args
            .iter()
            .map(|a| a.term.clone())
            .collect::<Vec<_>>();
        let fk = fact_node(&q.pattern.relation, &terms);
        let rel = NodeKey::new(NodeKind::Relation, q.pattern.relation.clone());
        let reason = q.reason.clone();
        let evidence = if q.negated || terms.iter().any(|a| matches!(a, FactTerm::Param(_))) {
            Evidence::Heuristic
        } else {
            Evidence::Proven
        };
        g.edge(EdgeInput {
            source: rel,
            target: owner.clone(),
            kind: "queries",
            reason: reason.clone(),
            file: Some(d.path.clone()),
            span: Some(q.span),
            evidence: evidence.clone(),
        });
        g.edge(EdgeInput {
            source: fk,
            target: owner,
            kind: "queries",
            reason,
            file: Some(d.path.clone()),
            span: Some(q.span),
            evidence,
        });
    }
    for w in feed.fact_writes {
        let owner = owner_for(&owners, w.span, &document);
        let terms = w
            .pattern
            .args
            .iter()
            .map(|a| a.term.clone())
            .collect::<Vec<_>>();
        let fk = fact_node(&w.pattern.relation, &terms);
        let reason = w.reason.clone();
        g.edge(EdgeInput {
            source: owner,
            target: fk,
            kind: if w.retract { "retracts" } else { "asserts" },
            reason,
            file: Some(d.path.clone()),
            span: Some(w.span),
            evidence: Evidence::Proven,
        });
    }
    let mut directive_effects = |dir: &lute_syntax::ast::Directive| {
        let owner = owner_for(&owners, dir.span, &document);
        if let Some(facts) = d.folded.env.rel_vocab.call_facts(dir) {
            for (pattern, asserted) in facts.writes() {
                let terms = pattern
                    .args
                    .iter()
                    .map(|a| a.term.clone())
                    .collect::<Vec<_>>();
                let fk = fact_node(&pattern.relation, &terms);
                let edge = if asserted { "asserts" } else { "retracts" };
                let reason = lute_check::directive_facts::pattern_text(pattern);
                g.edge(EdgeInput {
                    source: owner.clone(),
                    target: fk,
                    kind: edge,
                    reason,
                    file: Some(d.path.clone()),
                    span: Some(dir.span),
                    evidence: Evidence::Proven,
                });
            }
        }
        if let Some(decl) = d.folded.env.rel_vocab.effect_directives.get(&dir.tag)
            && let Some(effects) = &decl.effects
        {
            for write in &effects.writes {
                let Some(path) = resolve_effect_path(write, dir) else {
                    continue;
                };
                let state = NodeKey::new(NodeKind::State, path.clone());
                g.edge(EdgeInput {
                    source: owner.clone(),
                    target: state,
                    kind: "writes",
                    reason: format!("::{} writes {path}", dir.tag),
                    file: Some(d.path.clone()),
                    span: Some(dir.span),
                    evidence: if lute_check::cel_paths::is_engine_owned_path(&path) {
                        Evidence::Unknown
                    } else {
                        Evidence::Proven
                    },
                });
            }
        }
    };
    for shot in &d.doc.sections {
        lute_check::directive_facts::for_each_call(&shot.body, &mut directive_effects);
    }
    for quest in &d.doc.quests {
        lute_check::directive_facts::for_each_call(&quest.body, &mut directive_effects);
    }
    for entry in &d.doc.entries {
        lute_check::directive_facts::for_each_call(&entry.body, &mut directive_effects);
    }
    for beat in &d.doc.beats {
        lute_check::directive_facts::for_each_call(&beat.body, &mut directive_effects);
    }
    // 0.50.0 §5.4: a reward's effects write facts at its grant point.
    for quest in &d.doc.quests {
        for grant in
            lute_check::reward_effects::quest_grants(quest, &d.folded.snapshot.reward_kinds)
        {
            let Some((pattern, asserted)) = grant.fact() else {
                continue;
            };
            let span = grant.reward.kind_span;
            let terms = pattern
                .args
                .iter()
                .map(|a| a.term.clone())
                .collect::<Vec<_>>();
            g.edge(EdgeInput {
                source: owner_for(&owners, span, &document),
                target: fact_node(&pattern.relation, &terms),
                kind: if asserted { "asserts" } else { "retracts" },
                reason: format!(
                    "reward {}: {}",
                    grant.kind(),
                    lute_check::directive_facts::pattern_text(pattern)
                ),
                file: Some(d.path.clone()),
                span: Some(span),
                evidence: Evidence::Proven,
            });
        }
    }
    for u in feed.defs {
        let dk = NodeKey::new(NodeKind::Def, u.name.clone());
        g.edge(EdgeInput {
            source: dk,
            target: owner_for(&owners, u.span, &document),
            kind: "expands",
            reason: format!("@{}", u.name),
            file: Some(d.path.clone()),
            span: Some(u.span),
            evidence: Evidence::Proven,
        });
    }
    for u in feed.components {
        let ck = NodeKey::new(NodeKind::Component, u.name.clone());
        g.edge(EdgeInput {
            source: ck,
            target: owner_for(&owners, u.span, &document),
            kind: "expands",
            reason: format!("::use{{{}}}", u.name),
            file: Some(d.path.clone()),
            span: Some(u.span),
            evidence: Evidence::Proven,
        });
    }
    for gate in feed.gates {
        let is_occasion = d.input.snapshot().occasions.contains_key(&gate.target);
        let engine_owned = !gate.target.contains("visited") && !is_occasion;
        let target = if is_occasion {
            NodeKey::new(NodeKind::Occasion, gate.target.clone())
        } else if engine_owned {
            NodeKey::new(NodeKind::Engine, gate.target.clone())
        } else {
            NodeKey::new(NodeKind::Scene, gate.target.clone())
        };
        g.edge(EdgeInput {
            source: target,
            target: owner_for(&owners, gate.span, &document),
            kind: if is_occasion { "raises" } else { "gates" },
            reason: gate.reason,
            file: Some(d.path.clone()),
            span: Some(gate.span),
            evidence: if engine_owned {
                Evidence::Unknown
            } else {
                Evidence::Proven
            },
        });
    }
    if let Some(map) = &d.source_map {
        for (k, r) in &map.rewards {
            let rk = NodeKey::new(NodeKind::Reward, k.clone());
            g.node(rk, Some(d.path.clone()), Some(r.span));
        }
    }
}

/// `occasion:<name>` gates the beat or objective that answers it.
fn add_occasion_edge(
    g: &mut SemanticGraph,
    occasion: &str,
    answerer: &NodeKey,
    path: &std::path::Path,
    span: Span,
) {
    g.edge(EdgeInput {
        source: NodeKey::new(NodeKind::Occasion, occasion),
        target: answerer.clone(),
        kind: "gates",
        reason: format!("occasion {occasion}"),
        file: Some(path.to_path_buf()),
        span: Some(span),
        evidence: Evidence::Proven,
    });
}

fn add_choice_nodes(
    g: &mut SemanticGraph,
    d: &ModelDocument,
    doc_id: &str,
    parent: &NodeKey,
    nodes: &[Node],
    owners: &mut Vec<(Span, NodeKey)>,
) {
    for node in nodes {
        match node {
            Node::Branch(branch) => {
                for choice in &branch.choices {
                    if choice.id.is_empty() {
                        continue;
                    }
                    let key = NodeKey::new(
                        NodeKind::Choice,
                        format!("{doc_id}:{}.{}", branch.id, choice.id),
                    );
                    if g.nodes
                        .get(&key)
                        .is_some_and(|node| node.span != Some(choice.span))
                    {
                        g.ambiguous.insert(key.clone());
                    }
                    g.node(key.clone(), Some(d.path.clone()), Some(choice.span));
                    g.edge(EdgeInput {
                        source: parent.clone(),
                        target: key.clone(),
                        kind: "contains",
                        reason: "branch contains authored choice",
                        file: Some(d.path.clone()),
                        span: Some(choice.span),
                        evidence: Evidence::Proven,
                    });
                    owners.push((choice.span, key.clone()));
                    add_choice_nodes(g, d, doc_id, &key, &choice.body, owners);
                }
            }
            Node::Hub(hub) => {
                let hub_id = hub_id(hub);
                for choice in &hub.choices {
                    if choice.id.is_empty() {
                        continue;
                    }
                    let key =
                        NodeKey::new(NodeKind::Choice, format!("{doc_id}:{hub_id}.{}", choice.id));
                    if g.nodes
                        .get(&key)
                        .is_some_and(|node| node.span != Some(choice.span))
                    {
                        g.ambiguous.insert(key.clone());
                    }
                    g.node(key.clone(), Some(d.path.clone()), Some(choice.span));
                    g.edge(EdgeInput {
                        source: parent.clone(),
                        target: key.clone(),
                        kind: "contains",
                        reason: "hub contains authored option",
                        file: Some(d.path.clone()),
                        span: Some(choice.span),
                        evidence: Evidence::Proven,
                    });
                    owners.push((choice.span, key.clone()));
                    add_choice_nodes(g, d, doc_id, &key, &choice.body, owners);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    let body = match arm {
                        lute_syntax::ast::Arm::When { body, .. } => body,
                        lute_syntax::ast::Arm::Otherwise { body, .. } => body,
                    };
                    add_choice_nodes(g, d, doc_id, parent, body, owners);
                }
            }
            Node::Objective(objective) => {
                add_choice_nodes(g, d, doc_id, parent, &objective.body, owners);
            }
            Node::On(on) => add_choice_nodes(g, d, doc_id, parent, &on.body, owners),
            _ => {}
        }
    }
}

/// The id a hub's choices are keyed under: its authored `id=`.
pub(crate) fn hub_id(hub: &lute_syntax::ast::Hub) -> &str {
    hub.attrs
        .iter()
        .find(|attr| attr.key == "id")
        .and_then(|attr| match &attr.value {
            lute_syntax::ast::AttrValue::Str(value) => Some(value.as_str()),
            _ => None,
        })
        .unwrap_or("hub")
}

fn add_slot_dependency_edges(
    g: &mut SemanticGraph,
    owner: &NodeKey,
    path: &std::path::Path,
    slot: &lute_syntax::ast::CelSlot,
) {
    let feed = lute_check::deps::slot_dependencies(&slot.raw, slot.span);
    for read in feed.reads {
        let evidence = if lute_check::cel_paths::is_engine_owned_path(&read.path) {
            Evidence::Unknown
        } else {
            Evidence::Proven
        };
        g.edge(EdgeInput {
            source: NodeKey::new(NodeKind::State, read.path),
            target: owner.clone(),
            kind: "reads",
            reason: read.reason,
            file: Some(path.to_path_buf()),
            span: Some(read.span),
            evidence,
        });
    }
    for query in feed.queries {
        let terms = query
            .pattern
            .args
            .iter()
            .map(|a| a.term.clone())
            .collect::<Vec<_>>();
        let evidence = if query.negated || terms.iter().any(|a| matches!(a, FactTerm::Param(_))) {
            Evidence::Heuristic
        } else {
            Evidence::Proven
        };
        g.edge(EdgeInput {
            source: fact_node(&query.pattern.relation, &terms),
            target: owner.clone(),
            kind: "queries",
            reason: query.reason,
            file: Some(path.to_path_buf()),
            span: Some(query.span),
            evidence,
        });
    }
}

fn resolve_effect_path(
    write: &lute_manifest::schema::WriteDecl,
    dir: &lute_syntax::ast::Directive,
) -> Option<String> {
    let mut parts = vec![write.scope.clone()];
    for segment in &write.path {
        match segment {
            lute_manifest::types::PathSegment::Literal(value) => parts.push(value.clone()),
            lute_manifest::types::PathSegment::FromAttr { from_attr } => {
                let value = dir.attrs.iter().find_map(|attr| {
                    if attr.key != from_attr.name {
                        return None;
                    }
                    match &attr.value {
                        lute_syntax::ast::AttrValue::Str(value) => Some(value.clone()),
                        _ => None,
                    }
                })?;
                parts.push(value);
            }
        }
    }
    Some(lute_check::target_writes::join_path(&parts))
}

fn add_project_dependencies(g: &mut SemanticGraph, model: &ProjectModel) {
    let mut defs_seen = BTreeSet::new();
    let mut occasions_seen = BTreeSet::new();
    for d in model.documents() {
        for (name, body) in &d.folded.def_bodies {
            let Some(path) = d.input.imports().def_origins.get(name).cloned() else {
                continue;
            };
            let Some(origin) = d.folded.env.rel_vocab.origins.defs.get(name) else {
                continue;
            };
            let span = origin.span;
            let def = NodeKey::new(NodeKind::Def, name.clone());
            if !defs_seen.insert(name.clone()) {
                continue;
            }
            g.node(def.clone(), Some(path.clone()), Some(span));
            let deps = lute_check::deps::slot_dependencies(body, span);
            for read in deps.reads {
                let state = NodeKey::new(NodeKind::State, read.path);
                g.edge(EdgeInput {
                    source: state,
                    target: def.clone(),
                    kind: "reads",
                    reason: read.reason,
                    file: Some(path.clone()),
                    span: Some(span),
                    evidence: Evidence::Proven,
                });
            }
            for query in deps.queries {
                let terms = query
                    .pattern
                    .args
                    .iter()
                    .map(|a| a.term.clone())
                    .collect::<Vec<_>>();
                g.edge(EdgeInput {
                    source: fact_node(&query.pattern.relation, &terms),
                    target: def.clone(),
                    kind: "queries",
                    reason: query.reason,
                    file: Some(path.clone()),
                    span: Some(span),
                    evidence: Evidence::Proven,
                });
            }
            for used in deps.defs {
                g.edge(EdgeInput {
                    source: NodeKey::new(NodeKind::Def, used.name.clone()),
                    target: def.clone(),
                    kind: "expands",
                    reason: format!("@{}", used.name),
                    file: Some(path.clone()),
                    span: Some(span),
                    evidence: Evidence::Proven,
                });
            }
        }
        for (name, occasion) in &d.input.snapshot().occasions {
            let Some(raw) = occasion.raised_when.as_deref() else {
                continue;
            };
            if !occasions_seen.insert(name.clone()) {
                continue;
            }
            let Some(origin) = d.input.plugin_origins().gates.get(name) else {
                continue;
            };
            let path = origin.file.clone();
            let span = origin.span;
            let occasion_node = NodeKey::new(NodeKind::Occasion, name.clone());
            g.node(occasion_node.clone(), Some(path.clone()), Some(span));
            let feed = lute_check::deps::slot_dependencies(raw, span);
            for query in feed.queries {
                let terms = query
                    .pattern
                    .args
                    .iter()
                    .map(|a| a.term.clone())
                    .collect::<Vec<_>>();
                g.edge(EdgeInput {
                    source: fact_node(&query.pattern.relation, &terms),
                    target: occasion_node.clone(),
                    kind: "gates",
                    reason: query.reason,
                    file: Some(path.clone()),
                    span: Some(span),
                    evidence: Evidence::Proven,
                });
            }
            for read in feed.reads {
                g.edge(EdgeInput {
                    source: NodeKey::new(NodeKind::State, read.path),
                    target: occasion_node.clone(),
                    kind: "gates",
                    reason: read.reason,
                    file: Some(path.clone()),
                    span: Some(span),
                    evidence: Evidence::Proven,
                });
            }
            for use_ in feed.defs {
                g.edge(EdgeInput {
                    source: NodeKey::new(NodeKind::Def, use_.name),
                    target: occasion_node.clone(),
                    kind: "gates",
                    reason: format!("@{name}"),
                    file: Some(path.clone()),
                    span: Some(span),
                    evidence: Evidence::Proven,
                });
            }
        }
    }
    let Some(config) = model.manifest() else {
        return;
    };
    for (index, chain) in config.defaults.chapters().iter().enumerate() {
        let Some(occasion) =
            (!chain.on.is_empty()).then(|| NodeKey::new(NodeKind::Occasion, chain.on.clone()))
        else {
            continue;
        };
        let Some(origin) = config.chapter_origins.get(index) else {
            continue;
        };
        g.reference(&occasion, Some(&origin.file), origin.on);
        for scene_id in &chain.scenes {
            let scene = NodeKey::new(NodeKind::Scene, scene_id.clone());
            let Some(span) = origin.scenes.get(scene_id).copied() else {
                continue;
            };
            g.edge(EdgeInput {
                source: occasion.clone(),
                target: scene,
                kind: "raises",
                reason: format!("occasion {} raises answering scene", chain.on),
                file: Some(origin.file.clone()),
                span: Some(span),
                evidence: Evidence::Proven,
            });
        }
    }
}

/// 0.52.0 §8.2 (#210): the `[accept]` and `[raises]` edges of each root's
/// scenario graph ([`crate::RootScenario::graph`]), which `lute scenario`
/// draws, as `accepts` / `raises` edges from the source node to the
/// dependent one (both mapped by [`scenario_node_keys`]), anchored where the source node is
/// declared in this graph. An `accepts` edge is `Proven`. A `raises` edge is `Proven`
/// when any resolved raise site backing it (its source and answering node,
/// [`crate::RootScenario::raise_sites`]) has a target known without running
/// — static or untargeted — else `Heuristic`: every backing site raises
/// `occasion.target`, which stands for every answerer of the occasion.
fn add_scenario_alternatives(g: &mut SemanticGraph, model: &ProjectModel) {
    use lute_check::connectivity::EdgeKind;
    use lute_check::raises::RaiseTarget;
    let keys = scenario_node_keys(model);
    // Every scenario node is a declaration `add_document` already minted a
    // node for: an unmapped endpoint is an internal fault, never a new node.
    let resolve = |g: &SemanticGraph, id| {
        let key = keys.get(id);
        debug_assert!(
            key.is_some_and(|key| g.nodes.contains_key(key)),
            "scenario node {id} has no semantic node"
        );
        key.filter(|key| g.nodes.contains_key(key)).cloned()
    };
    for scenario in model.reconciled().scenarios.values() {
        let conn = &scenario.graph;
        for (source, deps) in &conn.edges {
            for dep in deps {
                let Some(kinds) = conn.edge_kinds_for(source, dep) else {
                    continue;
                };
                if !kinds.iter().copied().any(EdgeKind::is_alternative) {
                    continue;
                }
                let (Some(from), Some(to)) = (resolve(g, source), resolve(g, dep)) else {
                    continue;
                };
                let declared = g.nodes.get(&from);
                let file = declared.and_then(|n| n.file.clone());
                let span = declared.and_then(|n| n.span);
                if kinds.contains(&EdgeKind::Accept) {
                    g.edge(EdgeInput {
                        source: from.clone(),
                        target: to.clone(),
                        kind: "accepts",
                        reason: format!("{source} accepts {dep}"),
                        file: file.clone(),
                        span,
                        evidence: Evidence::Proven,
                    });
                }
                if kinds.contains(&EdgeKind::Raises) {
                    let known = scenario.raise_sites.iter().any(|site| {
                        &site.source == source
                            && &site.answerer == dep
                            && site.target != RaiseTarget::Dynamic
                    });
                    let (reason, evidence) = if known {
                        (format!("{source} raises {dep}"), Evidence::Proven)
                    } else {
                        (
                            format!(
                                "{source} may raise {dep} (target `occasion.target`, every \
                                 answerer)"
                            ),
                            Evidence::Heuristic,
                        )
                    };
                    g.edge(EdgeInput {
                        source: from.clone(),
                        target: to,
                        kind: "raises",
                        reason,
                        file,
                        span,
                        evidence,
                    });
                }
            }
        }
    }
}

/// The one mapping from a scenario-graph node to the semantic node
/// [`add_document`] minted for the same declaration (0.52.0 §8.2), built
/// from the documents: a scene by its connectivity key (authored `id:`, or
/// the legacy `{character}.{episodeId}`) to the document's scene node (its
/// `id:` or root-relative path); a bundle beat by `<bundle id>.<beat id>` to
/// `<document id>.<beat id>`; a quest and a lore entry by id. A repeated key
/// keeps its first document, as connectivity anchors it.
fn scenario_node_keys(model: &ProjectModel) -> BTreeMap<lute_check::connectivity::NodeId, NodeKey> {
    use lute_check::connectivity::{NodeId, bundle_id, scene_key};
    let mut keys = BTreeMap::new();
    for d in model.documents() {
        let doc_id = document_id(model, d);
        if d.folded.doc_kind == lute_check::DocKind::Scene
            && let Some(key) = scene_key(&d.folded.typed)
        {
            keys.entry(NodeId::Scene(key))
                .or_insert_with(|| NodeKey::new(NodeKind::Scene, doc_id.clone()));
        }
        for q in &d.doc.quests {
            keys.entry(NodeId::Quest(q.id.clone()))
                .or_insert_with(|| NodeKey::new(NodeKind::Quest, q.id.clone()));
        }
        for e in &d.doc.entries {
            keys.entry(NodeId::Entry(e.id.clone()))
                .or_insert_with(|| NodeKey::new(NodeKind::Entry, e.id.clone()));
        }
        if let Some(bundle) = bundle_id(&d.folded.typed) {
            for b in &d.doc.beats {
                keys.entry(NodeId::Beat(lute_check::bundles::bundle_beat_key(
                    &bundle, &b.id,
                )))
                .or_insert_with(|| NodeKey::new(NodeKind::Beat, format!("{doc_id}.{}", b.id)));
            }
        }
    }
    keys
}

/// Return source spans of host lines carrying an authored `code` attribute.
/// The compiler allocates omitted codes after lowering, so checking the
/// preserved syntax tree is the only way to retain authored-vs-fallback
/// provenance without changing the serialized IR.
fn authored_line_spans(doc: &lute_syntax::ast::Document) -> BTreeSet<(usize, usize)> {
    fn walk(nodes: &[Node], out: &mut BTreeSet<(usize, usize)>) {
        for node in nodes {
            match node {
                Node::Line(line) => {
                    if line.attrs.iter().any(|attr| attr.key == "code") {
                        out.insert((line.span.byte_start, line.span.byte_end));
                    }
                }
                Node::Branch(branch) => {
                    for choice in &branch.choices {
                        walk(&choice.body, out);
                    }
                }
                Node::Hub(hub) => {
                    for body in hub.bodies() {
                        walk(body, out);
                    }
                    if let Some(on_return) = &hub.on_return {
                        walk(&on_return.body, out);
                    }
                }
                Node::Match(m) => {
                    for arm in &m.arms {
                        match arm {
                            Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                                walk(body, out);
                            }
                        }
                    }
                }
                Node::Objective(objective) => walk(&objective.body, out),
                Node::On(on) => walk(&on.body, out),
                Node::Directive(_)
                | Node::Set(_)
                | Node::Timeline(_)
                | Node::Assert(_)
                | Node::Retract(_) => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    for shot in &doc.sections {
        walk(&shot.body, &mut out);
    }
    for quest in &doc.quests {
        walk(&quest.body, &mut out);
    }
    for entry in &doc.entries {
        walk(&entry.body, &mut out);
    }
    for beat in &doc.beats {
        walk(&beat.body, &mut out);
    }
    out
}

/// Resolve component-local source coordinates to the outer host use site.
/// Begin/end/body markers are compile provenance, not inferred span overlap.
fn component_use_sites(
    map: Option<&lute_compile::source_map::SourceMap>,
) -> BTreeMap<String, Span> {
    use lute_compile::source_map::ComponentBoundary;
    let mut sites = BTreeMap::new();
    let Some(map) = map else { return sites };
    let mut stack: Vec<(Span, bool)> = Vec::new();
    let mut unit = "";
    for (addr, info) in &map.by_addr {
        let current_unit = addr.split('.').next().unwrap_or(addr);
        if current_unit != unit {
            stack.clear();
            unit = current_unit;
        }
        for marker in &info.before {
            match marker.component {
                Some(ComponentBoundary::Begin) => {
                    let host = stack.first().map_or(marker.span, |(span, _)| *span);
                    stack.push((host, false));
                }
                Some(ComponentBoundary::End) => {
                    stack.pop();
                }
                Some(ComponentBoundary::Body) => {
                    if let Some((_, body)) = stack.last_mut() {
                        *body = true;
                    }
                }
                Some(ComponentBoundary::BodyEnd) => {
                    if let Some((_, body)) = stack.last_mut() {
                        *body = false;
                    }
                }
                None => {}
            }
        }
        if let Some((span, false)) = stack.last() {
            sites.insert(addr.clone(), *span);
        }
    }
    sites
}
fn owner_for(owners: &[(Span, NodeKey)], span: Span, fallback: &NodeKey) -> NodeKey {
    owners
        .iter()
        .filter(|(candidate, _)| {
            candidate.byte_start <= span.byte_start && candidate.byte_end >= span.byte_end
        })
        .min_by_key(|(candidate, _)| candidate.byte_end - candidate.byte_start)
        .map_or_else(|| fallback.clone(), |(_, key)| key.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lute_semantic::fact_overlap;
    use std::path::PathBuf;

    #[test]
    fn component_source_offsets_do_not_steal_host_dependency_owners() {
        fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let target = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy_tree(&entry.path(), &target);
                } else {
                    std::fs::copy(entry.path(), target).unwrap();
                }
            }
        }
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("lute-component-owners");
        copy_tree(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/games/seven-days"),
            &root,
        );
        let before =
            ProjectModel::build_single_root(&root, &crate::ModelOptions::default()).unwrap();
        let file = root.join("lore/post.lute");
        let source = std::fs::read_to_string(&file).unwrap();
        let shifted = source.replacen(
            "\n<beat ",
            &format!("\n// {}\n<beat ", "layout".repeat(64)),
            1,
        );
        std::fs::write(&file, shifted).unwrap();
        let after =
            ProjectModel::build_single_root(&root, &crate::ModelOptions::default()).unwrap();
        let projection = |model: &ProjectModel| {
            model
                .graph()
                .edges
                .iter()
                .map(|edge| {
                    (
                        edge.source.clone(),
                        edge.target.clone(),
                        edge.kind.clone(),
                        edge.reason.clone(),
                    )
                })
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(projection(&before), projection(&after));
        let graph = after.graph();
        assert!(graph.edges.iter().any(|edge| {
            edge.kind == "queries"
                && edge.source == NodeKey::new(NodeKind::Relation, "present")
                && edge.target == NodeKey::new(NodeKind::Beat, "post.machine")
        }));
        assert!(graph.edges.iter().any(|edge| {
            edge.kind == "contains"
                && edge.source == NodeKey::new(NodeKind::Beat, "post.mum")
                && edge.target
                    == NodeKey::new(NodeKind::Line, "post.mum.postcard#use-001.narrator_0010")
        }));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fact_overlap_distinguishes_ground_and_parameterized_terms() {
        assert_eq!(
            fact_overlap("slew(regent)", "slew(regent)"),
            Some(Evidence::Proven)
        );
        assert_eq!(
            fact_overlap("slew(_)", "slew(regent)"),
            Some(Evidence::Proven)
        );
        assert_eq!(
            fact_overlap("slew(@foe)", "slew(regent)"),
            Some(Evidence::Heuristic)
        );
        assert_eq!(fact_overlap("slew(eel)", "slew(regent)"), None);
    }
    #[test]
    fn slot_dependency_edges_classify_engine_and_parameter_evidence() {
        let owner = NodeKey::new(NodeKind::Beat, "scene.b");
        let mut graph = SemanticGraph::default();
        let path = std::path::Path::new("scene.lute");
        let span = Span {
            byte_start: 0,
            byte_end: 1,
            line: 1,
            column: 1,
            utf16_range: (0, 1),
        };
        let slot = lute_syntax::ast::CelSlot::raw(
            lute_syntax::ast::CelKind::Condition,
            "quest.q.state == 'active' && holds('knows', [@who])".into(),
            span,
        );
        add_slot_dependency_edges(&mut graph, &owner, path, &slot);
        assert!(graph.edges.iter().any(|edge| {
            edge.source.key == "quest.q.state" && edge.evidence == Evidence::Unknown
        }));
        assert!(graph.edges.iter().any(|edge| {
            edge.source.key == "knows(@who)" && edge.evidence == Evidence::Heuristic
        }));
    }
    #[test]
    fn authored_choice_key_survives_insertion_before_it() {
        let parent = NodeKey::new(NodeKind::Shot, "scene:shot");
        let existing = NodeKey::new(NodeKind::Choice, "scene:branch.coffee");
        let inserted = NodeKey::new(NodeKind::Choice, "scene:branch.before");
        let mut graph = SemanticGraph::default();
        graph.edge(EdgeInput {
            source: parent.clone(),
            target: existing.clone(),
            kind: "contains",
            reason: "branch contains authored choice",
            file: Some("scene.lute".into()),
            span: None,
            evidence: Evidence::Proven,
        });
        let before = graph
            .edges
            .iter()
            .find(|edge| edge.target == existing)
            .cloned()
            .unwrap();
        graph.edge(EdgeInput {
            source: parent,
            target: inserted,
            kind: "contains",
            reason: "branch contains authored choice",
            file: Some("scene.lute".into()),
            span: None,
            evidence: Evidence::Proven,
        });
        assert_eq!(
            graph
                .edges
                .iter()
                .find(|edge| edge.target == existing)
                .cloned(),
            Some(before)
        );
    }

    #[test]
    fn duplicate_authored_key_is_marked_ambiguous() {
        let key = NodeKey::new(NodeKind::Choice, "scene:branch.coffee");
        let span = |start| Span {
            byte_start: start,
            byte_end: start + 1,
            line: 1,
            column: u32::try_from(start).unwrap() + 1,
            utf16_range: (
                u32::try_from(start).unwrap(),
                u32::try_from(start).unwrap() + 1,
            ),
        };
        let mut graph = SemanticGraph::default();
        graph.node(key.clone(), Some("scene.lute".into()), Some(span(1)));
        graph.node(key.clone(), Some("scene.lute".into()), Some(span(9)));
        assert!(graph.ambiguous.contains(&key));
    }
}
