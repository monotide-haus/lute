//! Ground facts and the `holds` / `count` query patterns that name them.

use std::collections::BTreeSet;
use std::fmt;

use cel_parser::ast::CallExpr;
use lute_manifest::fact::{FactPattern, FactTerm};

/// A relation applied to members of its argument domains (§2):
/// `knows(vesna, manifest)`. A `bool` argument is stored as `true`/`false`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroundFact {
    pub relation: String,
    pub args: Vec<String>,
}

impl GroundFact {
    /// The ground fact an `::assert` / `facts:` pattern names — `None` for the
    /// parse-failed sentinel (empty relation, D13) or a pattern carrying a
    /// wildcard (never ground; already `E-RETRACT-WILDCARD-ASSERT`).
    pub fn from_pattern(p: &FactPattern) -> Option<Self> {
        if p.relation.is_empty() {
            return None;
        }
        let args = p
            .args
            .iter()
            .map(|a| match &a.term {
                FactTerm::Ident(id) => Some(id.clone()),
                FactTerm::Bool(b) => Some(b.to_string()),
                FactTerm::Wildcard | FactTerm::Param(_) | FactTerm::Target => None,
            })
            .collect::<Option<Vec<_>>>()?;
        Some(GroundFact {
            relation: p.relation.clone(),
            args,
        })
    }
}

impl fmt::Display for GroundFact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", self.relation, self.args.join(", "))
    }
}

/// The atom inside a list-form `holds('rel', [args])` / `count('rel', [args])`
/// (§2): a relation with each argument either a ground member or the `_`
/// wildcard (`None`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryPattern {
    pub relation: String,
    pub args: Vec<Option<String>>,
}

impl QueryPattern {
    /// The pattern of a well-shaped list-form fact-query call.
    pub fn from_call(query: &CallExpr) -> Option<Self> {
        let relation = crate::cel_resolve::query_relation(query)?;
        let terms = crate::cel_resolve::pattern_terms(query)?;
        Some(QueryPattern {
            relation: relation.to_string(),
            args: terms
                .into_iter()
                .map(|a| match a.term {
                    FactTerm::Ident(id) => Some(id),
                    FactTerm::Bool(b) => Some(b.to_string()),
                    FactTerm::Wildcard | FactTerm::Param(_) | FactTerm::Target => None,
                })
                .collect(),
        })
    }

    /// The pattern of an `::assert` / `::retract` payload — `None` for the
    /// parse-failed sentinel (empty relation, D13).
    pub fn from_fact_pattern(p: &FactPattern) -> Option<Self> {
        if p.relation.is_empty() {
            return None;
        }
        Some(QueryPattern {
            relation: p.relation.clone(),
            args: p
                .args
                .iter()
                .map(|a| match &a.term {
                    FactTerm::Ident(id) => Some(id.clone()),
                    FactTerm::Bool(b) => Some(b.to_string()),
                    FactTerm::Wildcard | FactTerm::Param(_) | FactTerm::Target => None,
                })
                .collect(),
        })
    }

    /// The ground fact this pattern names, when it carries no wildcard.
    pub fn ground(&self) -> Option<GroundFact> {
        Some(GroundFact {
            relation: self.relation.clone(),
            args: self.args.iter().cloned().collect::<Option<Vec<_>>>()?,
        })
    }

    pub(crate) fn matches_args(&self, args: &[String]) -> bool {
        self.args.len() == args.len()
            && self
                .args
                .iter()
                .zip(args)
                .all(|(q, a)| q.as_ref().is_none_or(|q| q == a))
    }

    /// `true` iff `fact` is an instance of this pattern.
    pub fn matches(&self, fact: &GroundFact) -> bool {
        self.relation == fact.relation && self.matches_args(&fact.args)
    }
}

/// Whether `query`'s pattern reads `occasion.target` with no member bound to
/// it here. Its [`QueryPattern`] then reads `_`, but stands for one member,
/// not for any: only what holds for no member is known about it.
pub fn reads_unbound_target(query: &CallExpr) -> bool {
    crate::cel_resolve::pattern_terms(query)
        .is_some_and(|ts| ts.iter().any(|t| t.term == FactTerm::Target))
}

/// The pattern of `query` as the subject it names in a guard: equal texts
/// are equal values, so an unbound `occasion.target` is kept apart from a
/// `_` ("some member") written at the same position.
pub fn subject_text(query: &CallExpr, pattern: &QueryPattern) -> String {
    let terms = crate::cel_resolve::pattern_terms(query);
    pattern.render(|i| {
        terms
            .as_ref()
            .and_then(|ts| ts.get(i))
            .is_some_and(|t| t.term == FactTerm::Target)
    })
}

/// The subject of a fact query with each unbound `occasion.target` read as
/// `_`: what a member's fact, or its count from below, also establishes
/// about "some member" — never the reverse. `None` for any other subject.
pub fn some_member_text(subject: &str) -> Option<String> {
    if !["('", "holds('", "count('", "countDistinct('"]
        .iter()
        .any(|p| subject.starts_with(p))
    {
        return None;
    }
    let any = subject
        .replace("[occasion.target", "['_'")
        .replace(", occasion.target", ", '_'");
    (any != subject).then_some(any)
}

/// A well-shaped `count(P)` / `countDistinct(P, V)` call (dsl 0.24 T3-9):
/// its pattern — the column `V` names read as `_` — and, for
/// `countDistinct`, that column. `None` for anything else, or a pattern that
/// is not compile-time ground.
pub fn count_query(c: &CallExpr) -> Option<(QueryPattern, Option<usize>)> {
    if !crate::cel_resolve::is_profile_fact_query(c) {
        return None;
    }
    let column = match c.func_name.as_str() {
        "count" => None,
        "countDistinct" => Some(crate::cel_resolve::count_distinct_column(c)?),
        _ => return None,
    };
    let mut q = QueryPattern::from_call(c)?;
    if let Some(col) = column {
        q.args[col] = None;
    }
    Some((q, column))
}

/// How many of `facts` there are — or, with `column`, how many distinct
/// values they carry at that position.
pub(crate) fn tally<'f>(facts: impl Iterator<Item = &'f [String]>, column: Option<usize>) -> usize {
    match column {
        None => facts.count(),
        Some(i) => facts
            .filter_map(|a| a.get(i))
            .collect::<BTreeSet<_>>()
            .len(),
    }
}

impl QueryPattern {
    /// `('rel', [args])`, each argument `unbound` picks written
    /// `occasion.target` instead.
    fn render(&self, unbound: impl Fn(usize) -> bool) -> String {
        let quote = |s: &str| {
            if matches!(s, "true" | "false") {
                s.to_string()
            } else {
                format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
            }
        };
        let args = self
            .args
            .iter()
            .enumerate()
            .map(|(i, a)| match a {
                _ if unbound(i) => "occasion.target".to_string(),
                a => quote(a.as_deref().unwrap_or("_")),
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("('{}', [{}])", self.relation, args)
    }
}

impl fmt::Display for QueryPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render(|_| false))
    }
}
