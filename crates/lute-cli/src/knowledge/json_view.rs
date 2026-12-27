//! The `--json` view: per root, the guarded elements and the relations reached from them.

use std::collections::BTreeSet;

use lute_syntax::datalog::BodyLiteral;
use serde_json::{Map, Value as Json, json};

use super::{collect, select};
use crate::ByRoot;

/// The `--json` view: per root, the elements (with the relations
/// they read) and one producer record per relation reached from them.
pub(crate) fn json(by_root: &ByRoot, node: Option<&str>) -> Result<Json, String> {
    let roots = collect(by_root);
    let picked = select(&roots, node)?;
    let roots_json: Vec<Json> = picked
        .into_iter()
        .map(|(k, elements)| {
            let (root, vocab, asserted) = (&k.root, &k.vocab, &k.asserted);
            let mut reached: BTreeSet<String> = BTreeSet::new();
            let mut stack: Vec<String> = elements
                .iter()
                .flat_map(|g| g.reads.iter().map(|r| r.pattern.rel.clone()))
                .collect();
            while let Some(rel) = stack.pop() {
                if !reached.insert(rel.clone()) {
                    continue;
                }
                for r in vocab.rules.iter().filter(|r| r.rule.head.relation == rel) {
                    for lit in &r.rule.body {
                        if let BodyLiteral::Pos(a) | BodyLiteral::Neg(a) = lit
                            && !vocab.kinds.contains_key(&a.relation) {
                                stack.push(a.relation.clone());
                            }
                    }
                }
            }
            let relations: Map<String, Json> = reached
                .iter()
                .map(|rel| {
                    let decl = vocab.relations.get(rel);
                    let rules: Vec<Json> = vocab
                        .rules
                        .iter()
                        .filter(|r| &r.rule.head.relation == rel)
                        .map(|r| {
                            let premises: Vec<Json> = r
                                .rule
                                .body
                                .iter()
                                .filter_map(|lit| match lit {
                                    BodyLiteral::Pos(a)
                                        if vocab.kinds.contains_key(&a.relation) =>
                                    {
                                        Some(json!({ "entityKind": a.relation }))
                                    }
                                    BodyLiteral::Neg(a)
                                        if vocab.kinds.contains_key(&a.relation) =>
                                    {
                                        Some(json!({ "entityKind": a.relation, "negated": true }))
                                    }
                                    BodyLiteral::Pos(a) => Some(json!({ "relation": a.relation })),
                                    BodyLiteral::Neg(a) => {
                                        Some(json!({ "relation": a.relation, "negated": true }))
                                    }
                                    BodyLiteral::Guard { cel, .. } => Some(json!({ "cel": cel })),
                                    BodyLiteral::Cmp { .. } => None,
                                    BodyLiteral::Count { atom, distinct, op, n, .. } => Some(json!({
                                        "relation": atom.relation,
                                        "count": { "op": op.as_str(), "n": n, "distinct": distinct },
                                    })),
                                })
                                .collect();
                            json!({ "rule": r.raw.trim(), "premises": premises })
                        })
                        .collect();
                    let seeds: Vec<&str> = vocab
                        .facts
                        .iter()
                        .filter(|f| &f.fact.relation == rel)
                        .map(|f| f.raw.as_str())
                        .collect();
                    (
                        rel.clone(),
                        json!({
                            "declared": decl.is_some(),
                            "derived": decl.is_some_and(|d| d.derive),
                            "reserved": decl.is_some_and(|d| d.reserved),
                            "assertedBy": asserted
                                .iter()
                                .filter(|(_, a)| &a.rel == rel)
                                .map(|(label, _)| label.as_str())
                                .collect::<BTreeSet<_>>(),
                            "seedFacts": seeds,
                            "rules": rules,
                        }),
                    )
                })
                .collect();
            let elements: Vec<Json> = elements
                .iter()
                .map(|g| {
                    let slots: Map<String, Json> = g
                        .slots
                        .iter()
                        .map(|(s, _, c)| (s.to_string(), json!(c)))
                        .collect();
                    let reads: Vec<String> = g
                        .reads
                        .iter()
                        .map(|r| {
                            let t = r.pattern.text();
                            if r.negated {
                                format!("!{t}")
                            } else {
                                t
                            }
                        })
                        .collect();
                    let mut e = json!({
                        "node": g.name,
                        "document": g.document,
                        "for": g.handles,
                        "conditions": slots,
                        "reads": reads,
                    });
                    if let (Some(line), Json::Object(m)) = (g.line, &mut e) {
                        m.insert("line".into(), json!(line));
                    }
                    e
                })
                .collect();
            json!({
                "root": root.display().to_string(),
                "elements": elements,
                "relations": relations,
            })
        })
        .collect();
    Ok(json!({ "roots": roots_json }))
}
