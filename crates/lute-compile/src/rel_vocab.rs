//! Lowering the relational vocabulary: kinds, enums, relations, facts, rules.

use std::collections::BTreeMap;

use lute_ir::{
    AtomEntry, BodyEntry, CelPair, EntityKindEntry, EnumEntry, RelationEntry, RuleEntry,
    SeedFactEntry, TermEntry,
};
use lute_manifest::relations::KindShape;

use crate::CelPairExt;

/// Lower the checker's merged relational vocabulary (0.3.0 T7's
/// `RelVocab`, threaded via `Env.rel_vocab`) to the artifact's DATA entry
/// types (D1 — declarations only, no evaluation). `vocab`'s maps are
/// `BTreeMap`s (name-sorted, deterministic); facts/rules keep vocabulary
/// (import-then-inline union) order. `KindShape::Invalid` kinds and
/// malformed-parse-sentinel facts/rules never reach this function — compile
/// only runs past the D6 check gate (`compile`, above) on a clean check, and
/// every such shape is an Error diagnostic that gate would have caught.
#[expect(
    clippy::type_complexity,
    reason = "each Vec is a distinct artifact axis the caller destructures by position; the declaration is the readable form and a `type` alias buys nothing"
)]
pub(crate) fn rel_entries(
    vocab: &lute_check::RelVocab,
) -> (
    Vec<EntityKindEntry>,
    Vec<EnumEntry>,
    Vec<RelationEntry>,
    Vec<SeedFactEntry>,
    Vec<RuleEntry>,
) {
    let entities = vocab
        .kinds
        .iter()
        .map(|(name, decl)| match &decl.shape {
            KindShape::Members(members) => EntityKindEntry {
                name: name.clone(),
                members: Some(members.clone()),
                open: false,
                labels: decl
                    .labels
                    .iter()
                    .map(|(m, l)| (m.clone(), l.text.clone()))
                    .collect(),
                label_forms: lute_ir::LabelForms::of(&decl.labels),
            },
            KindShape::Open => EntityKindEntry {
                name: name.clone(),
                members: None,
                open: true,
                labels: BTreeMap::new(),
                label_forms: BTreeMap::new(),
            },
            KindShape::Invalid => unreachable!(
                "dsl 0.3.0 §3.1: an invalid entity-kind shape is E-ENTITY-KIND-SHAPE, an \
                 Error diagnostic the D6 check gate rejects before compile ever runs"
            ),
        })
        .collect();
    let enums = vocab
        .enums
        .iter()
        .map(|(name, members)| EnumEntry {
            name: name.clone(),
            members: members.clone(),
            labels: vocab.enum_labels.get(name).cloned().unwrap_or_default(),
        })
        .collect();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an authored `key:` index (`lute check` refuses one outside the args with \
                  E-RELATION-DOMAIN); a negative one wraps, as before"
    )]
    let relations = vocab
        .relations
        .iter()
        .map(|(name, decl)| RelationEntry {
            name: name.clone(),
            args: decl.args.clone(),
            tier: vocab.tier_of(decl).map(str::to_string),
            derive: decl.derive,
            reserved: decl.reserved,
            key: decl.key.iter().map(|&k| k as usize).collect(),
            excludes: vocab
                .relations
                .keys()
                .filter(|other| vocab.excludes(name, other))
                .cloned()
                .collect(),
        })
        .collect();
    let seed_facts = vocab
        .facts
        .iter()
        .map(|f| SeedFactEntry {
            relation: f.fact.relation.clone(),
            args: f
                .fact
                .args
                .iter()
                .map(|a| fact_term_string(&a.term))
                .collect(),
        })
        .collect();
    // dsl 0.24.0 §3: a rule reading `run.approval[P]` is emitted grounded,
    // one instance per member, so every IR guard stays CEL over ground terms.
    let rules = lute_check::evaluable_rules(vocab)
        .iter()
        .map(|r| RuleEntry {
            head: atom_entry(&r.rule.head),
            body: r.rule.body.iter().map(body_entry).collect(),
            raw: r.raw.clone(),
        })
        .collect();
    (entities, enums, relations, seed_facts, rules)
}

/// `FactTerm -> String` (D15 seed-fact arg lowering): `Ident` verbatim,
/// `Bool` as `"true"`/`"false"`. `Wildcard` never occurs in a seed fact
/// (D12/`E-RETRACT-WILDCARD-ASSERT` — check-gated) but lowers to `"_"`
/// rather than panic, matching every other node here's total discipline.
fn fact_term_string(t: &lute_manifest::fact::FactTerm) -> String {
    use lute_manifest::fact::FactTerm;
    match t {
        FactTerm::Ident(s) => s.clone(),
        FactTerm::Bool(b) => b.to_string(),
        FactTerm::Wildcard => "_".to_string(),
        FactTerm::Param(p) => format!("@{p}"),
        FactTerm::Target => lute_manifest::semantics::beats::OCCASION_TARGET.to_string(),
    }
}

/// `RuleTerm -> TermEntry` (§7.1): `Var`/`Const` verbatim; `Bool` lowers to
/// `Const` with a `"true"`/`"false"` value (ir.rs `TermEntry` doc).
fn term_entry(t: &lute_syntax::datalog::RuleTerm) -> TermEntry {
    use lute_syntax::datalog::RuleTerm;
    match t {
        RuleTerm::Var(name) => TermEntry::Var { name: name.clone() },
        RuleTerm::Const(value) => TermEntry::Const {
            value: value.clone(),
        },
        RuleTerm::Bool(b) => TermEntry::Const {
            value: b.to_string(),
        },
    }
}

/// `RuleAtom -> AtomEntry` (§7.1).
fn atom_entry(a: &lute_syntax::datalog::RuleAtom) -> AtomEntry {
    AtomEntry {
        relation: a.relation.clone(),
        terms: a.terms.iter().map(term_entry).collect(),
    }
}

/// `BodyLiteral -> BodyEntry` (§7.1): `Pos`/`Neg` share `Atom{negated}`;
/// `Guard`/`Cmp` map field-for-field.
fn body_entry(l: &lute_syntax::datalog::BodyLiteral) -> BodyEntry {
    use lute_syntax::datalog::BodyLiteral;
    match l {
        BodyLiteral::Pos(a) => BodyEntry::Atom {
            atom: atom_entry(a),
            negated: false,
        },
        BodyLiteral::Neg(a) => BodyEntry::Atom {
            atom: atom_entry(a),
            negated: true,
        },
        BodyLiteral::Guard { cel, .. } => {
            let slot = lute_syntax::ast::CelSlot::raw(
                lute_syntax::ast::CelKind::Condition,
                cel.clone(),
                lute_core_span::Span {
                    byte_start: 0,
                    byte_end: 0,
                    line: 0,
                    column: 0,
                    utf16_range: (0, 0),
                },
            );
            BodyEntry::Guard {
                cel: CelPair::from_slot(&slot),
            }
        }
        BodyLiteral::Cmp {
            lhs, rhs, negated, ..
        } => BodyEntry::Cmp {
            lhs: term_entry(lhs),
            rhs: term_entry(rhs),
            negated: *negated,
        },
        BodyLiteral::Count {
            atom,
            distinct,
            op,
            n,
            ..
        } => BodyEntry::Count {
            atom: atom_entry(atom),
            distinct: distinct.clone(),
            op: op.as_str().into(),
            n: *n,
        },
    }
}
