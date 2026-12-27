//! Atom patterns: the relation and constants a query, assert, seed or rule head names.

use std::collections::BTreeMap;

use lute_check::GroundFact;
use lute_syntax::datalog::RuleTerm;

/// An atom as queried, asserted, seeded or concluded: its relation and, per
/// argument, the constant it names (`None`: a variable or `_`, matching
/// anything). Tracing a query through a rule binds the head's variables, so
/// `holds(trusted(ada))` follows `trusted(P) :- met(P)` to `met(ada)`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Pattern {
    pub(crate) rel: String,
    pub(crate) args: Vec<Option<String>>,
}

impl Pattern {
    pub(crate) fn text(&self) -> String {
        let args: Vec<&str> = self
            .args
            .iter()
            .map(|a| a.as_deref().unwrap_or("_"))
            .collect();
        format!("{}({})", self.rel, args.join(", "))
    }

    pub(crate) fn of(g: &GroundFact) -> Pattern {
        Pattern {
            rel: g.relation.clone(),
            args: g.args.iter().cloned().map(Some).collect(),
        }
    }

    /// Some ground instance satisfies both: same relation and arity, and no
    /// argument where both name different constants.
    pub(crate) fn unifies(&self, rel: &str, args: &[Option<String>]) -> bool {
        self.rel == rel
            && self.args.len() == args.len()
            && self.args.iter().zip(args).all(|(a, b)| match (a, b) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            })
    }
}

/// A queried atom and whether the guard reads it under `!` (`!holds(X)`).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Read {
    pub(crate) pattern: Pattern,
    pub(crate) negated: bool,
}

pub(crate) fn fact_args(p: &lute_manifest::fact::FactPattern) -> Vec<Option<String>> {
    use lute_manifest::fact::FactTerm;
    p.args
        .iter()
        .map(|a| match &a.term {
            FactTerm::Ident(s) => Some(s.clone()),
            FactTerm::Bool(b) => Some(b.to_string()),
            FactTerm::Wildcard | FactTerm::Param(_) | FactTerm::Target => None,
        })
        .collect()
}

/// A rule atom's arguments under `bound` (head variable -> constant).
pub(crate) fn rule_args(
    terms: &[lute_syntax::datalog::RuleTerm],
    bound: &BTreeMap<&str, String>,
) -> Vec<Option<String>> {
    terms
        .iter()
        .map(|t| match t {
            RuleTerm::Var(v) => bound.get(v.as_str()).cloned(),
            RuleTerm::Const(c) => Some(c.clone()),
            RuleTerm::Bool(b) => Some(b.to_string()),
        })
        .collect()
}

/// A rule with this head can conclude `p`.
pub(crate) fn concludes(p: &Pattern, head: &lute_syntax::datalog::RuleAtom) -> bool {
    p.unifies(&head.relation, &rule_args(&head.terms, &BTreeMap::new()))
}

pub(crate) fn ground_text(g: &GroundFact) -> String {
    format!("{}({})", g.relation, g.args.join(", "))
}
