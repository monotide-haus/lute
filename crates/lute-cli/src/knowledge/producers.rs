//! Who makes an atom true: asserting sites, seed facts, the engine and rules.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use lute_check::RelVocab;
use lute_syntax::ast::{Document, Node};

use super::guards::queried;
use super::pattern::{Pattern, concludes, fact_args};
use super::rel_path;
use crate::DocGroup;

/// Who asserts what: a producer label per asserting site, with the pattern
/// its `::assert` writes.
pub(crate) type Asserters = Vec<(String, Pattern)>;

/// The component documents of one root, by component name.
pub(crate) fn components(group: &DocGroup) -> BTreeMap<&str, &Document> {
    group
        .iter()
        .filter_map(|(_, d, f)| Some((f.typed.component.as_deref()?, d)))
        .collect()
}

/// Every fact a component asserts at each `::use` of it in `nodes` — its
/// `::assert`s and directive calls, with the call's arguments bound (a
/// param the call does not give stays a variable) — as `(component,
/// pattern)`. A component used inside a component is followed with the
/// outer call's arguments, a few levels deep.
pub(crate) fn component_asserts(
    nodes: &[Node],
    components: &BTreeMap<&str, &Document>,
    effects: &lute_check::directive_facts::EffectDirectives,
) -> Vec<(String, lute_manifest::fact::FactPattern)> {
    fn uses(
        nodes: &[Node],
        components: &BTreeMap<&str, &Document>,
        effects: &lute_check::directive_facts::EffectDirectives,
        outer: &BTreeMap<String, String>,
        depth: u8,
        out: &mut Vec<(String, lute_manifest::fact::FactPattern)>,
    ) {
        use lute_manifest::fact::FactTerm;
        use lute_syntax::ast::AttrValue;
        if depth > 8 {
            return;
        }
        lute_check::directive_facts::for_each_call(nodes, &mut |d| {
            if d.tag != "use" {
                return;
            }
            let args: BTreeMap<String, String> = d
                .attrs
                .iter()
                .filter_map(|a| {
                    let AttrValue::Str(s) = &a.value else {
                        return None;
                    };
                    let v = match s.strip_prefix('@') {
                        Some(p) => outer.get(p)?.clone(),
                        None => s.clone(),
                    };
                    Some((a.key.clone(), v))
                })
                .collect();
            let Some((name, doc)) = args
                .get("component")
                .and_then(|n| components.get_key_value(n.as_str()))
            else {
                return;
            };
            for shot in &doc.sections {
                let mut sites = Vec::new();
                lute_check::connectivity::collect_asserted(&shot.body, effects, &mut sites);
                for p in sites.into_iter().filter(|p| !p.relation.is_empty()) {
                    let mut p = p.into_owned();
                    for arg in &mut p.args {
                        if let FactTerm::Param(param) = &arg.term
                            && let Some(v) = args.get(param)
                        {
                            arg.term = FactTerm::Ident(v.clone());
                        }
                    }
                    out.push((name.to_string(), p));
                }
                uses(&shot.body, components, effects, &args, depth + 1, out);
            }
        });
    }
    let mut out = Vec::new();
    uses(nodes, components, effects, &BTreeMap::new(), 0, &mut out);
    out
}

/// Every asserting site in one root: ``scene `key` (path)``, ``quest `id` ``,
/// ``entry `id` ``, ``beat `doc.id` ``, with the pattern it asserts — an
/// `::assert`'s, or (dsl 0.27.0 §4) a directive call's declared one. A
/// component asserts at each `::use` of it, with the call's arguments:
/// ``component `c` via scene `key` (path)``.
pub(crate) fn asserters(root: &Path, group: &DocGroup) -> Asserters {
    let mut out = Asserters::new();
    let effects = lute_check::directive_facts::root_table(group.iter().map(|(_, _, f)| f));
    let components = components(group);
    let mut record = |nodes: &[Node], label: String| {
        let used: Vec<(String, Pattern)> = component_asserts(nodes, &components, &effects)
            .into_iter()
            .map(|(component, p)| {
                let pattern = Pattern {
                    rel: p.relation.clone(),
                    args: fact_args(&p),
                };
                (component, pattern)
            })
            .collect();
        let mut sites = Vec::new();
        lute_check::connectivity::collect_asserted(nodes, &effects, &mut sites);
        for p in sites {
            if !p.relation.is_empty() {
                let pattern = Pattern {
                    rel: p.relation.clone(),
                    args: fact_args(&p),
                };
                // A component's write at its use is named once, as the
                // component's (a `<beat use>` template's included).
                if !used.iter().any(|(_, u)| *u == pattern) {
                    out.push((label.clone(), pattern));
                }
            }
        }
        for (component, pattern) in used {
            out.push((format!("component `{component}` via {label}"), pattern));
        }
    };
    let mut rewarded = Asserters::new();
    for (path, doc, folded) in group {
        // A component asserts where it is used, never on its own.
        if folded.typed.component.is_some() {
            continue;
        }
        let document = rel_path(root, path);
        let scene = lute_check::connectivity::scene_key(&folded.typed)
            .map_or_else(|| "scene".to_string(), |k| format!("scene `{k}`"));
        for shot in &doc.sections {
            record(&shot.body, format!("{scene} ({document})"));
        }
        for q in &doc.quests {
            record(&q.body, format!("quest `{}` ({document})", q.id));
            // 0.50.0 §5.4: a reward kind's `effects.asserts`.
            for grant in lute_check::reward_effects::quest_grants(q, &folded.snapshot.reward_kinds)
            {
                if let Some((p, true)) = grant.fact() {
                    rewarded.push((
                        reward_site(grant.kind(), &q.id),
                        Pattern {
                            rel: p.relation.clone(),
                            args: fact_args(p),
                        },
                    ));
                }
            }
        }
        for e in &doc.entries {
            record(&e.body, format!("entry `{}` ({document})", e.id));
        }
        let bundle = lute_check::connectivity::bundle_id(&folded.typed);
        for b in &doc.beats {
            let id = match &bundle {
                Some(d) => lute_check::bundle_beat_key(d, &b.id),
                None => b.id.clone(),
            };
            record(&b.body, format!("beat `{id}` ({document})"));
        }
    }
    out.extend(rewarded);
    out
}

/// How a reward effect's producer site starts ([`reward_site`]).
const REWARD_SITE: &str = "reward ";

/// ``reward BADGE of quest `firstVisit` ``: a fact a reward of `kind`
/// produces through its kind's `effects` (0.50.0 §5.4).
pub(crate) fn reward_site(kind: &str, quest: &str) -> String {
    format!("{REWARD_SITE}{kind} of quest `{quest}`")
}

/// The root's relational vocabulary: every document of one root folds the
/// same imported vocabulary (the `lute scenario` facts section's rule).
pub(crate) fn vocab(group: &DocGroup) -> RelVocab {
    group
        .iter()
        .map(|(_, _, f)| &*f.env.rel_vocab)
        .find(|v| !v.relations.is_empty())
        .cloned()
        .unwrap_or_default()
}

/// The immediate producers of `p` — asserting sites, seed facts, the
/// engine, the rules whose head can conclude it — each restricted to what
/// can match `p`; the rules are traced by the caller. Empty: nothing
/// produces it.
pub(crate) fn producer_parts(p: &Pattern, vocab: &RelVocab, asserted: &Asserters) -> Vec<String> {
    let sites: BTreeSet<&str> = asserted
        .iter()
        .filter(|(_, a)| p.unifies(&a.rel, &a.args))
        .map(|(label, _)| label.as_str())
        .collect();
    producers(p, vocab, &sites.into_iter().collect::<Vec<_>>())
}

/// [`producer_parts`] over already-chosen asserting `sites`.
fn producers(p: &Pattern, vocab: &RelVocab, sites: &[&str]) -> Vec<String> {
    let Some(decl) = vocab.relations.get(&p.rel) else {
        return vec!["undeclared relation".to_string()];
    };
    let mut parts = Vec::new();
    let (rewards, asserts): (Vec<&str>, Vec<&str>) =
        sites.iter().partition(|s| s.starts_with(REWARD_SITE));
    if !asserts.is_empty() {
        parts.push(format!("asserted by {}", asserts.join(", ")));
    }
    if !rewards.is_empty() {
        parts.push(format!("produced by {}", rewards.join(", ")));
    }
    let seeds: Vec<&str> = vocab
        .facts
        .iter()
        .filter(|f| p.unifies(&f.fact.relation, &fact_args(&f.fact)))
        .map(|f| f.raw.as_str())
        .collect();
    if !seeds.is_empty() {
        parts.push(format!("seed facts {}", seeds.join(", ")));
    }
    if decl.reserved {
        parts.push("reserved — the engine asserts it".to_string());
    }
    if decl.derive {
        let rules = vocab
            .rules
            .iter()
            .filter(|r| concludes(p, &r.rule.head))
            .count();
        parts.push(match rules {
            0 => "derived, but no rule can conclude it".to_string(),
            1 => "derived by 1 rule".to_string(),
            n => format!("derived by {n} rules"),
        });
    }
    parts
}

/// The words for "nothing produces it", read positively.
const NO_PRODUCER: &str = "NO PRODUCER — nothing asserts it, no seed fact, not reserved, no rule";

/// [`producer_parts`] as one line for a queried (positive) atom.
pub(crate) fn producer_line(p: &Pattern, vocab: &RelVocab, asserted: &Asserters) -> String {
    let parts = producer_parts(p, vocab, asserted);
    if parts.is_empty() {
        NO_PRODUCER.to_string()
    } else {
        parts.join("; ")
    }
}

/// A whole relation's producers in this view's words — `lute scenario
/// envelope`'s facts section (T3-2: one wording across both reports),
/// `sites` being the documents that assert it.
pub(crate) fn relation_producers(rel: &str, vocab: &RelVocab, sites: &[&str]) -> String {
    let arity = vocab.relations.get(rel).map_or(0, |d| d.args.len());
    let p = Pattern {
        rel: rel.to_string(),
        args: vec![None; arity],
    };
    let parts = producers(&p, vocab, sites);
    if parts.is_empty() {
        NO_PRODUCER.to_string()
    } else {
        parts.join("; ")
    }
}

/// T3-20 (`lute scenario reach --endings`): the fact atoms condition
/// `expanded` (after `@def` expansion) queries, each as `(atom, negated,
/// producers, asserting sites)` in this view's words — a site matched with
/// its arguments, a `::use`d component's and a directive call's included.
/// A site `own` names (the beat the condition gates, and what its content
/// `::use`s) is not counted: a beat does not produce its own condition.
pub(crate) fn condition_atoms(
    root: &Path,
    group: &DocGroup,
    expanded: &str,
    own: Option<&str>,
) -> Vec<(String, bool, String, Vec<String>)> {
    let reads = queried(expanded);
    if reads.is_empty() {
        return Vec::new();
    }
    let vocab = vocab(group);
    let mut asserted = asserters(root, group);
    if let Some(own) = own {
        let via = format!(" via {own}");
        asserted.retain(|(label, _)| label != own && !label.ends_with(&via));
    }
    reads
        .into_iter()
        .map(|r| {
            let line = producer_line(&r.pattern, &vocab, &asserted);
            let sites: BTreeSet<&str> = asserted
                .iter()
                .filter(|(_, a)| r.pattern.unifies(&a.rel, &a.args))
                .map(|(label, _)| label.as_str())
                .collect();
            let sites = sites.into_iter().map(str::to_string).collect();
            (r.pattern.text(), r.negated, line, sites)
        })
        .collect()
}

/// The label [`condition_atoms`] gives the asserting sites of a beat's own
/// content: ``scene `k` (path)``, ``entry `id` (path)``, ``beat `id` (path)``.
pub(crate) fn site_label(kind: &str, id: &str, root: &Path, path: &Path) -> String {
    format!("{kind} `{id}` ({})", rel_path(root, path))
}
