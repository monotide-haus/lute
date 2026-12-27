//! Rule instances over the may set, and the derived facts they conclude.

use std::collections::{BTreeMap, BTreeSet};

use lute_check::GroundFact;
use lute_syntax::datalog::{BodyLiteral, Rule, RuleTerm};

use super::RootKnowledge;
use super::pattern::{Pattern, fact_args, ground_text};

/// A clause variable binding.
pub(crate) type Subst = BTreeMap<String, String>;

/// More bindings than this and a clause is not enumerated.
const JOIN_CAP: usize = 512;

pub(crate) fn term_value(t: &RuleTerm, s: &Subst) -> Option<String> {
    match t {
        RuleTerm::Var(v) => s.get(v).cloned(),
        RuleTerm::Const(c) => Some(c.clone()),
        RuleTerm::Bool(b) => Some(b.to_string()),
    }
}

/// Every binding of `rule`'s positive premises to the rows the checker's
/// rule evaluation joins them over ([`MaySet::atom_rows`](lute_check::fact_env::MaySet::atom_rows): `may`'s facts,
/// an entity kind's members), extending `seed`, kept when each `=`/`!=`
/// decided on bound values holds. `None`: not enumerable — a positive
/// premise over an unbounded relation or open kind, or more than
/// [`JOIN_CAP`] bindings.
pub(crate) fn joins(rule: &Rule, seed: Subst, k: &RootKnowledge) -> Option<Vec<Subst>> {
    let mut out = vec![seed];
    for lit in &rule.body {
        let BodyLiteral::Pos(atom) = lit else {
            continue;
        };
        let rows = k.may.atom_rows(&k.root_vocab, atom)?;
        let mut next = Vec::new();
        for s in &out {
            for tuple in &rows {
                if let Some(s) = bind(&atom.terms, tuple, s) {
                    next.push(s);
                    if next.len() > JOIN_CAP {
                        return None;
                    }
                }
            }
        }
        out = next;
    }
    for s in &mut out {
        lute_check::fact_env::bind_equalities(&rule.body, s);
    }
    out.retain(|s| {
        rule.body.iter().all(|lit| match lit {
            BodyLiteral::Cmp {
                lhs, rhs, negated, ..
            } => match (term_value(lhs, s), term_value(rhs, s)) {
                (Some(a), Some(b)) => (a == b) != *negated,
                _ => true,
            },
            _ => true,
        })
    });
    Some(out)
}

/// `s` extended so `terms` match `tuple`; `None` when they cannot.
fn bind(terms: &[RuleTerm], tuple: &[impl AsRef<str>], s: &Subst) -> Option<Subst> {
    if terms.len() != tuple.len() {
        return None;
    }
    let mut s = s.clone();
    for (term, v) in terms.iter().zip(tuple.iter().map(AsRef::as_ref)) {
        match term {
            RuleTerm::Var(name) => match s.get(name) {
                Some(b) if b.as_str() != v => return None,
                Some(_) => {}
                None => {
                    s.insert(name.clone(), v.to_string());
                }
            },
            RuleTerm::Const(c) if c.as_str() != v => return None,
            RuleTerm::Bool(b) if b.to_string() != v => return None,
            _ => {}
        }
    }
    Some(s)
}

/// One derived atom the may set holds, as `lute lore`'s "Derived" section
/// lists it (T3-2).
#[derive(serde::Serialize)]
pub(crate) struct DerivedFact {
    pub fact: String,
    /// Each rule instance that can conclude it: its positive premises with
    /// where each comes from (`[entry `x` (doc)]`, `[seed]`, `[derived]`).
    pub from: Vec<String>,
    /// Every asserting site, seed or engine write the conclusion rests on,
    /// through every derivation (the evidence that can open it).
    pub evidence: Vec<String>,
    /// The fact-guarded conditions that read it (not under `!`).
    pub gates: Vec<String>,
}

/// One rule instance over the may set: its ground positive premises, its
/// other premises as written under the same binding (`not liar(tobias)`,
/// `cel("run.aff.ren >= 3")`, `X != S` with values; `_` where unbound), and
/// where the rule is declared ([`rule_at`]).
pub(crate) type Derivation = (Vec<GroundFact>, Vec<String>, Option<String>);

/// Where rule `raw` is declared, `world.schema.yaml:8` — a rule of another
/// schema is followed there.
pub(crate) fn rule_at(raw: &str, k: &RootKnowledge) -> Option<String> {
    let o = k.vocab.origins.rules.get(raw)?;
    // The origin is a resolved (canonical) path; the root may not be.
    let file = match o.file.strip_prefix(&k.root) {
        Ok(rel) => rel.display().to_string(),
        Err(_) => std::fs::canonicalize(&k.root)
            .ok()
            .and_then(|root| {
                o.file
                    .strip_prefix(root)
                    .ok()
                    .map(|r| r.display().to_string())
            })
            .unwrap_or_else(|| o.file.display().to_string()),
    };
    Some(format!("{file}:{}", o.span.line))
}

/// The rule instances that can conclude `g` over the may set.
pub(crate) fn derivations(g: &GroundFact, k: &RootKnowledge) -> Vec<Derivation> {
    let mut out: Vec<Derivation> = Vec::new();
    for r in k
        .vocab
        .rules
        .iter()
        .filter(|r| r.rule.head.relation == g.relation)
    {
        let Some(seed) = bind(&r.rule.head.terms, &g.args, &Subst::new()) else {
            continue;
        };
        for s in joins(&r.rule, seed, k).unwrap_or_default() {
            let value = |t: &RuleTerm| term_value(t, &s).unwrap_or_else(|| "_".to_string());
            let mut pos = Vec::new();
            let mut other = Vec::new();
            for lit in &r.rule.body {
                match lit {
                    // A domain predicate (`suitor(S)`) is membership, not a
                    // fact: written under the binding, with no source.
                    BodyLiteral::Pos(a) if !k.vocab.relations.contains_key(&a.relation) => {
                        let args: Vec<String> = a.terms.iter().map(value).collect();
                        other.push(format!("{}({})", a.relation, args.join(", ")));
                    }
                    BodyLiteral::Pos(a) => {
                        if let Some(args) = a.terms.iter().map(|t| term_value(t, &s)).collect() {
                            pos.push(GroundFact {
                                relation: a.relation.clone(),
                                args,
                            });
                        }
                    }
                    BodyLiteral::Neg(a) => {
                        let args: Vec<String> = a.terms.iter().map(value).collect();
                        other.push(format!("not {}({})", a.relation, args.join(", ")));
                    }
                    // The knowledge tree's substitution: `run.aff[S]` under
                    // `S = ren` reads `run.aff.ren`.
                    BodyLiteral::Guard { cel, .. } => {
                        let at: BTreeMap<&str, &str> =
                            s.iter().map(|(v, c)| (v.as_str(), c.as_str())).collect();
                        let cel = lute_check::rule_index::ground_guard(cel, &at);
                        other.push(format!("cel({cel:?})"));
                    }
                    BodyLiteral::Cmp {
                        lhs, rhs, negated, ..
                    } => {
                        let op = if *negated { "!=" } else { "=" };
                        other.push(format!("{} {op} {}", value(lhs), value(rhs)));
                    }
                    BodyLiteral::Count { .. } => {
                        let bound: BTreeMap<&str, String> =
                            s.iter().map(|(v, c)| (v.as_str(), c.clone())).collect();
                        other.push(count_text(lit, &bound));
                    }
                }
            }
            let d = (pos, other, rule_at(&r.raw, k));
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

/// A derivation's premises with where each positive one comes from, and
/// where its rule is declared.
pub(crate) fn derivation_text((pos, other, at): &Derivation, k: &RootKnowledge) -> String {
    let premises: Vec<String> = pos
        .iter()
        .map(|f| format!("{} [{}]", ground_text(f), fact_source(f, k)))
        .chain(other.iter().cloned())
        .collect();
    let text = if premises.is_empty() {
        "(a rule with no premises)".to_string()
    } else {
        premises.join(", ")
    };
    match at {
        Some(at) => format!("{text}  (rule at {at})"),
        None => text,
    }
}

/// dsl 0.26.0 §6: a rule's `count(…)` / `countDistinct(…)` literal with the
/// bound variables substituted.
pub(crate) fn count_text(lit: &BodyLiteral, bound: &BTreeMap<&str, String>) -> String {
    let BodyLiteral::Count {
        atom,
        distinct,
        op,
        n,
        ..
    } = lit
    else {
        return String::new();
    };
    let args: Vec<String> = atom
        .terms
        .iter()
        .map(|t| match t {
            RuleTerm::Var(v) => bound.get(v.as_str()).cloned().unwrap_or_else(|| {
                if lute_manifest::fact::is_anonymous_var(v) {
                    "_".to_string()
                } else {
                    v.clone()
                }
            }),
            RuleTerm::Const(c) => c.clone(),
            RuleTerm::Bool(b) => b.to_string(),
        })
        .collect();
    let pattern = format!("{}({})", atom.relation, args.join(", "));
    let call = if distinct.is_empty() {
        format!("count({pattern})")
    } else {
        format!("countDistinct({pattern}, {})", distinct.join(", "))
    };
    format!("{call} {} {n}", op.as_str())
}

/// Where a ground fact can come from: its asserting sites, `seed`, the
/// engine, or `derived`.
fn fact_source(g: &GroundFact, k: &RootKnowledge) -> String {
    let p = Pattern::of(g);
    let mut parts: Vec<String> = k
        .asserted
        .iter()
        .filter(|(_, a)| p.unifies(&a.rel, &a.args))
        .map(|(label, _)| label.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if k.vocab
        .facts
        .iter()
        .any(|f| p.unifies(&f.fact.relation, &fact_args(&f.fact)))
    {
        parts.push("seed".to_string());
    }
    if let Some(decl) = k.vocab.relations.get(&g.relation) {
        if decl.reserved {
            parts.push("engine".to_string());
        }
        if decl.derive && parts.is_empty() {
            parts.push("derived".to_string());
        }
    }
    parts.join(", ")
}

/// Every non-derived source `g` rests on, through every derivation.
fn evidence(
    g: &GroundFact,
    k: &RootKnowledge,
    seen: &mut BTreeSet<GroundFact>,
    out: &mut BTreeSet<String>,
) {
    if !seen.insert(g.clone()) {
        return;
    }
    for source in fact_source(g, k).split(", ") {
        match source {
            "" | "derived" => {}
            "seed" => {
                out.insert("seed facts".to_string());
            }
            "engine" => {
                out.insert("the engine".to_string());
            }
            site => {
                out.insert(site.to_string());
            }
        }
    }
    if k.vocab.relations.get(&g.relation).is_some_and(|d| d.derive) {
        for (premises, _, _) in derivations(g, k) {
            for f in &premises {
                evidence(f, k, seen, out);
            }
        }
    }
}

/// Derived atoms the may set holds, per derived relation (byte-sorted),
/// each with how it can be concluded, the evidence it rests on and the
/// conditions it gates — `lute lore`'s "Derived" section (T3-2).
pub(crate) fn derived(k: &RootKnowledge) -> Vec<(String, Vec<DerivedFact>)> {
    k.vocab
        .relations
        .iter()
        .filter(|(_, d)| d.derive)
        .map(|(rel, _)| {
            let facts = k
                .may
                .instances(rel)
                .into_iter()
                .flatten()
                .map(|tuple| {
                    let g = GroundFact {
                        relation: rel.clone(),
                        args: tuple.clone(),
                    };
                    let args: Vec<Option<String>> = tuple.iter().cloned().map(Some).collect();
                    let from = derivations(&g, k)
                        .iter()
                        .map(|d| derivation_text(d, k))
                        .collect();
                    let mut sources = BTreeSet::new();
                    evidence(&g, k, &mut BTreeSet::new(), &mut sources);
                    let gates = k
                        .elements
                        .iter()
                        .filter(|e| {
                            e.reads
                                .iter()
                                .any(|r| !r.negated && r.pattern.unifies(rel, &args))
                        })
                        .map(|e| format!("{} ({})", e.label(), e.document))
                        .collect();
                    DerivedFact {
                        fact: ground_text(&g),
                        from,
                        evidence: sources.into_iter().collect(),
                        gates,
                    }
                })
                .collect();
            (rel.clone(), facts)
        })
        .collect()
}
