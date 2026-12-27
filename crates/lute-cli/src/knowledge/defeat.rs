//! What defeats a negated premise, and why nothing does.

use std::collections::BTreeSet;

use lute_check::{GroundFact, MaySet};
use lute_syntax::datalog::{Rule, RuleAtom};

use super::RootKnowledge;
use super::derivation::{Subst, derivation_text, derivations, joins, term_value};
use super::pattern::{Pattern, concludes, fact_args, ground_text};
use super::producers::producer_parts;

/// What can make a negated premise false: the facts the may set holds that
/// match it, or `Err` (why they cannot be listed).
pub(crate) type Defeat = Result<Vec<GroundFact>, String>;

/// Every fact `may` holds that matches one of `instances`.
pub(crate) fn matching(may: &MaySet, rel: &str, instances: &[Pattern]) -> Defeat {
    if may.is_unbounded(rel) {
        return Err(format!("any `{rel}` tuple may hold"));
    }
    Ok(may
        .instances(rel)
        .into_iter()
        .flatten()
        .filter(|tuple| {
            let args: Vec<Option<String>> = tuple.iter().cloned().map(Some).collect();
            instances.iter().any(|inst| inst.unifies(rel, &args))
        })
        .map(|args| GroundFact {
            relation: rel.to_string(),
            args: args.clone(),
        })
        .collect())
}

/// The negated premise `atom` of `rule` under `bound` (the head's
/// constants), with every constant the rule's positive premises force
/// propagated into it (T3-1: `not liar(W)` reads `not liar(hollis)` when
/// every binding of the positive premises binds `W` to `hollis`), and the
/// facts that defeat it: each binding instantiates the premise, and every
/// held fact matching an instance defeats it.
pub(crate) fn negated(
    rule: &Rule,
    atom: &RuleAtom,
    bound: &Subst,
    k: &RootKnowledge,
) -> (Pattern, Defeat) {
    let may = &k.may;
    let under = |s: &Subst| Pattern {
        rel: atom.relation.clone(),
        args: atom.terms.iter().map(|t| term_value(t, s)).collect(),
    };
    let head = under(bound);
    match joins(rule, bound.clone(), k) {
        Some(substs) if !substs.is_empty() => {
            let instances: Vec<Pattern> = substs.iter().map(under).collect();
            let args = (0..head.args.len())
                .map(|i| {
                    let first = &instances[0].args[i];
                    instances
                        .iter()
                        .all(|p| &p.args[i] == first)
                        .then(|| first.clone())
                        .flatten()
                })
                .collect();
            let p = Pattern {
                rel: atom.relation.clone(),
                args,
            };
            let defeat = matching(may, &atom.relation, &instances);
            (p, defeat)
        }
        // The positive premises never hold together: nothing can reach
        // the negation, so nothing defeats it.
        Some(_) if !may.is_unbounded(&atom.relation) => (head, Ok(Vec::new())),
        // Not enumerable: the premise under the head's constants.
        _ => {
            let defeat = matching(may, &atom.relation, std::slice::from_ref(&head));
            (head, defeat)
        }
    }
}

/// How `p` (a defeating fact, or the pattern of one) comes to hold, each a
/// whole "defeated …" clause: its asserting sites, a seed, the engine.
pub(crate) fn defeat_ways(p: &Pattern, k: &RootKnowledge) -> Vec<String> {
    let text = p.text();
    let mut ways = Vec::new();
    let sites: BTreeSet<&str> = k
        .asserted
        .iter()
        .filter(|(_, a)| p.unifies(&a.rel, &a.args))
        .map(|(label, _)| label.as_str())
        .collect();
    if !sites.is_empty() {
        ways.push(format!(
            "defeated when {text} is asserted by {}",
            sites.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    if k.vocab
        .facts
        .iter()
        .any(|f| p.unifies(&f.fact.relation, &fact_args(&f.fact)))
    {
        ways.push(format!("defeated from the start: {text} is a seed fact"));
    }
    if k.vocab.relations.get(&p.rel).is_some_and(|d| d.reserved) {
        ways.push(format!(
            "defeated when the engine asserts {text} (reserved)"
        ));
    }
    ways
}

/// How one defeating fact defeats: how it is asserted, else every rule
/// instance that derives it (dsl 0.25.0 §9, LH N6 — not only the first:
/// the route a story hinges on may be any of them), as `lute lore` lists.
pub(crate) fn defeated_when(g: &GroundFact, k: &RootKnowledge) -> String {
    let ways = defeat_ways(&Pattern::of(g), k);
    if !ways.is_empty() {
        return ways.join("; or ");
    }
    let routes: Vec<String> = derivations(g, k)
        .iter()
        .map(|d| format!("⇐ {}", derivation_text(d, k)))
        .collect();
    if routes.is_empty() {
        format!("defeated when {} is derived", ground_text(g))
    } else {
        format!(
            "defeated when {} is derived {}",
            ground_text(g),
            routes.join(" / ")
        )
    }
}

/// Why nothing defeats `not p`, inside "always holds (…)".
pub(crate) fn never_produced(p: &Pattern, k: &RootKnowledge) -> String {
    let parts = producer_parts(p, &k.vocab, &k.asserted);
    let text = p.text();
    let rules = k
        .vocab
        .rules
        .iter()
        .filter(|r| concludes(p, &r.rule.head))
        .count();
    if parts.is_empty() {
        format!("nothing produces {text}: no assert, seed fact, engine write or rule")
    } else if parts.len() == 1 && rules > 0 {
        let its = if rules == 1 {
            "its rule".to_string()
        } else {
            format!("none of its {rules} rules")
        };
        let verb = if rules == 1 {
            "never concludes"
        } else {
            "concludes"
        };
        format!("nothing can produce {text}: {its} {verb} it from what the project asserts")
    } else {
        format!(
            "nothing can produce {text}: {}, but none of it yields these arguments from what the \
             project asserts",
            parts.join("; ")
        )
    }
}
