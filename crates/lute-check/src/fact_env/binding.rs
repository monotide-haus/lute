//! Binding rule-body terms to values, and deciding a rule-body CEL guard.

use std::borrow::Borrow;
use std::collections::BTreeMap;

use lute_syntax::datalog::{BodyLiteral, RuleTerm};

#[cfg(doc)]
use crate::fact_env::derive_guaranteed;

pub(crate) fn term_value<'a>(t: &'a RuleTerm, b: &BTreeMap<&'a str, &'a str>) -> Option<&'a str> {
    match t {
        RuleTerm::Var(v) => b.get(v.as_str()).copied(),
        RuleTerm::Const(c) => Some(c.as_str()),
        RuleTerm::Bool(true) => Some("true"),
        RuleTerm::Bool(false) => Some("false"),
    }
}

/// `=` binds (dsl 0.3.0 §7.1): a variable compared with a constant or a
/// variable `bound` holds takes that value, until no `=` of `body` binds more
/// — whatever order the literals are written in.
pub fn bind_equalities<'r, S>(body: &'r [BodyLiteral], bound: &mut BTreeMap<S, S>)
where
    S: Ord + Clone + Borrow<str> + From<&'r str>,
{
    let mut grew = true;
    while grew {
        grew = false;
        for lit in body {
            let BodyLiteral::Cmp {
                lhs,
                rhs,
                negated: false,
                ..
            } = lit
            else {
                continue;
            };
            for (var, other) in [(lhs, rhs), (rhs, lhs)] {
                let RuleTerm::Var(name) = var else { continue };
                if bound.contains_key(name.as_str()) {
                    continue;
                }
                let value = match other {
                    RuleTerm::Var(v) => bound.get(v.as_str()).cloned(),
                    RuleTerm::Const(c) => Some(S::from(c.as_str())),
                    RuleTerm::Bool(true) => Some(S::from("true")),
                    RuleTerm::Bool(false) => Some(S::from("false")),
                };
                if let Some(value) = value {
                    bound.insert(S::from(name.as_str()), value);
                    grew = true;
                }
            }
        }
    }
}

/// Extend binding `b` so `terms` matches `row`, or `None` on a clash.
pub(crate) fn unify<'a>(
    terms: &'a [RuleTerm],
    row: &[&'a str],
    b: &BTreeMap<&'a str, &'a str>,
) -> Option<BTreeMap<&'a str, &'a str>> {
    if terms.len() != row.len() {
        return None;
    }
    let mut out = b.clone();
    for (t, v) in terms.iter().zip(row) {
        match t {
            RuleTerm::Var(name) => match out.get(name.as_str()) {
                Some(bound) if bound != v => return None,
                Some(_) => {}
                None => {
                    out.insert(name.as_str(), v);
                }
            },
            _ => {
                if term_value(t, &out) != Some(v) {
                    return None;
                }
            }
        }
    }
    Some(out)
}

/// [`unify`] over a fact's owned arguments.
pub(crate) fn unify_args<'a>(
    terms: &'a [RuleTerm],
    row: &'a [String],
    b: &BTreeMap<&'a str, &'a str>,
) -> Option<BTreeMap<&'a str, &'a str>> {
    if terms.len() != row.len() {
        return None;
    }
    let mut out = b.clone();
    for (t, v) in terms.iter().zip(row) {
        match t {
            RuleTerm::Var(name) => match out.get(name.as_str()) {
                Some(bound) if *bound != v.as_str() => return None,
                Some(_) => {}
                None => {
                    out.insert(name.as_str(), v.as_str());
                }
            },
            _ => {
                if term_value(t, &out) != Some(v.as_str()) {
                    return None;
                }
            }
        }
    }
    Some(out)
}

/// A rule-body CEL guard decided with no state knowledge at all: §3 rule 4
/// reads a guard as satisfiable unless it decides `false` (a literal-false
/// guard, `1 > 2`); the must closure ([`derive_guaranteed`]) only uses a
/// clause whose guard decides `true`.
pub(crate) fn guard_decides(cel: &str, value: bool) -> bool {
    let bodies = BTreeMap::new();
    let def_params = BTreeMap::new();
    let defs = crate::cel_expand::DefTable {
        bodies: &bodies,
        params: &def_params,
    };
    let schema = crate::StateView::default();
    let params = BTreeMap::new();
    let ctx = crate::decide::DecideCtx {
        schema: &schema,
        dollar: None,
        params: &params,
        facts: None,
    };
    crate::decide::decide_slot(cel, &defs, &ctx) == Some(crate::decide::Decided::Bool(value))
}

pub(crate) fn guard_is_dead(cel: &str) -> bool {
    guard_decides(cel, false)
}
