//! `check_atom`, the one closure checker of a relation atom or pattern.

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Span};
use lute_manifest::fact::{FactArg, FactTerm};
use lute_manifest::relations::KindShape;
use lute_manifest::snapshot::Domain;

use super::codes::diag;
use crate::rel_schema::{
    E_FACT_DOMAIN, E_RELATION_ARITY, E_RELATION_UNKNOWN, E_RETRACT_WILDCARD_ASSERT, RelVocab,
};

/// The ONE atom/pattern closure checker (§4's closure checks, D10 included):
/// shared by seed `facts:` (here), rule atoms (Task 8), `::assert`/
/// `::retract` writes (Task 10), and CEL fact queries (Task 11).
/// `wildcard_ok` gates `_` (true for a retract pattern, false everywhere
/// else — a seed, an assert, a rule atom, a query pattern); returns
/// diagnostics only, never mutates.
pub fn check_atom(
    vocab: &RelVocab,
    domains: &BTreeMap<String, Domain>,
    relation: &str,
    args: &[FactArg],
    wildcard_ok: bool,
    span: Span,
) -> Vec<Diagnostic> {
    // D13 sentinel: a malformed `::assert`/`::retract`/`facts:` entry already
    // parsed to relation == "" and was already diagnosed at parse — never
    // double-report.
    if relation.is_empty() {
        return Vec::new();
    }
    let Some(decl) = vocab.relations.get(relation) else {
        let hint = if vocab.kinds.contains_key(relation) {
            " (an entity kind is a rule-body predicate, not an assertable fact, dsl 0.3.0 §3.1)"
                .to_string()
        } else {
            // dsl 0.5.0 §2.2 "did you mean": `relations:` is a CLOSED declared
            // set, so this is the cheapest suggestion in the language to
            // compute — and it was the one identifier class without one (#35,
            // T4.6). Advisory text only: no new code, no severity change.
            // `lute_manifest::suggest::nearest` is the workspace's ONE
            // Levenshtein, and `relations` is a `BTreeMap`, so the tie-break
            // is deterministic. The entity-kind branch keeps precedence: a
            // name that IS a declared kind gets the categorical explanation,
            // because that author's mistake is not a typo.
            match lute_manifest::suggest::nearest(
                relation,
                vocab.relations.keys().map(String::as_str),
                2,
            ) {
                Some(sugg) => format!(" — did you mean `{sugg}`?"),
                None => String::new(),
            }
        };
        return vec![diag(
            E_RELATION_UNKNOWN,
            format!("unknown relation `{relation}`{hint} (dsl 0.3.0 §4)"),
            span,
        )];
    };
    if args.len() != decl.args.len() {
        return vec![diag(
            E_RELATION_ARITY,
            format!(
                "relation `{relation}` expected {} argument(s), got {} (dsl 0.3.0 §4/§5)",
                decl.args.len(),
                args.len()
            ),
            span,
        )];
    }
    let mut out = Vec::new();
    for (i, (arg, dname)) in args.iter().zip(decl.args.iter()).enumerate() {
        if let FactTerm::Param(p) = &arg.term {
            out.push(diag(
                E_FACT_DOMAIN,
                format!(
                    "relation `{relation}` argument {i} is `@{p}`, a component param: only an \
                     `effects: true` component body may use one, and each `::use` binds it to \
                     a constant (dsl 0.24.0 §4)"
                ),
                span,
            ));
            continue;
        }
        if matches!(arg.term, FactTerm::Wildcard) {
            if !wildcard_ok {
                out.push(diag(
                    E_RETRACT_WILDCARD_ASSERT,
                    format!(
                        "relation `{relation}` argument {i} is `_`; only a retract pattern may contain a wildcard (dsl 0.3.0 §5)"
                    ),
                    span,
                ));
            }
            continue;
        }
        if dname.as_str() == "bool" {
            if !matches!(arg.term, FactTerm::Bool(_)) {
                out.push(diag(
                    E_FACT_DOMAIN,
                    format!(
                        "relation `{relation}` argument {i} must be `true`/`false` (declared `bool`, dsl 0.3.0 §4)"
                    ),
                    span,
                ));
            }
            continue;
        }
        if let Some(kind) = vocab.kinds.get(dname) {
            match &kind.shape {
                KindShape::Members(members) => {
                    let FactTerm::Ident(id) = &arg.term else {
                        out.push(diag(
                            E_FACT_DOMAIN,
                            format!(
                                "relation `{relation}` argument {i} must be a member of entity kind `{dname}` (dsl 0.3.0 §3.1)"
                            ),
                            span,
                        ));
                        continue;
                    };
                    if !members.contains(id) {
                        out.push(diag(
                            E_FACT_DOMAIN,
                            format!(
                                "`{id}` is not a declared member of entity kind `{dname}` (relation `{relation}` argument {i}, dsl 0.3.0 §3.1){}",
                                member_hint(id, members)
                            ),
                            span,
                        ));
                    }
                }
                KindShape::Open => {
                    let FactTerm::Ident(id) = &arg.term else {
                        out.push(diag(
                            E_FACT_DOMAIN,
                            format!(
                                "relation `{relation}` argument {i} must be an id (declared `open` entity kind `{dname}`, dsl 0.3.0 §3.1)"
                            ),
                            span,
                        ));
                        continue;
                    };
                    // D10: an open kind's membership is engine-deferred, never
                    // statically checked — only the one-id-one-kind cross-check.
                    if let Some(other) = closed_kind_owning(vocab, id) {
                        out.push(diag(
                            E_FACT_DOMAIN,
                            format!(
                                "`{id}` already belongs to entity kind `{other}`; an id belongs to exactly one kind (relation `{relation}` argument {i}, dsl 0.3.0 §3.1)"
                            ),
                            span,
                        ));
                    }
                }
                KindShape::Invalid => {
                    // The decl itself already got E-ENTITY-KIND-SHAPE; never cascade.
                }
            }
            continue;
        }
        if let Some(members) = vocab.enums.get(dname) {
            let FactTerm::Ident(id) = &arg.term else {
                out.push(diag(
                    E_FACT_DOMAIN,
                    format!(
                        "relation `{relation}` argument {i} must be a member of enum `{dname}` (dsl 0.3.0 §4)"
                    ),
                    span,
                ));
                continue;
            };
            if !members.contains(id) {
                out.push(diag(
                    E_FACT_DOMAIN,
                    format!(
                        "`{id}` is not a declared member of enum `{dname}` (relation `{relation}` argument {i}, dsl 0.3.0 §4){}",
                        member_hint(id, members)
                    ),
                    span,
                ));
            }
            continue;
        }
        if let Some(dom) = domains.get(dname) {
            let FactTerm::Ident(id) = &arg.term else {
                out.push(diag(
                    E_FACT_DOMAIN,
                    format!(
                        "relation `{relation}` argument {i} must be a member of domain `{dname}` (dsl 0.3.0 §4)"
                    ),
                    span,
                ));
                continue;
            };
            // An open plugin/core domain gets the SAME D10 treatment as an
            // open entity kind: membership is never statically checked.
            if !dom.open && !dom.members.contains(id) {
                out.push(diag(
                    E_FACT_DOMAIN,
                    format!(
                        "`{id}` is not a declared member of domain `{dname}` (relation `{relation}` argument {i}, dsl 0.3.0 §4){}",
                        member_hint(id, &dom.members)
                    ),
                    span,
                ));
            }
            continue;
        }
        // `dname` resolves to nothing: the DECL already got E-RELATION-DOMAIN
        // (build_rel_vocab's merged check (a)) — never cascade onto every use site.
    }
    out
}

/// dsl 0.26.0 §8 (T3-7): ` — did you mean `x`?` for a member typo, empty
/// when nothing is close.
pub fn member_hint(id: &str, members: &[String]) -> String {
    lute_manifest::suggest::nearest(id, members.iter().map(String::as_str), 3)
        .map_or_else(String::new, |near| format!(" — did you mean `{near}`?"))
}

/// The name of a CLOSED entity kind that already claims `id` as a member, if
/// any (§3.1 one-id-one-kind, D10's cross-check for an open-kind arg).
fn closed_kind_owning<'a>(vocab: &'a RelVocab, id: &str) -> Option<&'a str> {
    vocab
        .kinds
        .iter()
        .find_map(|(name, decl)| match &decl.shape {
            KindShape::Members(members) if members.iter().any(|m| m.as_str() == id) => {
                Some(name.as_str())
            }
            _ => None,
        })
}
