//! The diagnostic codes of the relational schema, and their constructor.

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::relations::KindShape;

pub const E_ENTITY_KIND_SHAPE: &str = "E-ENTITY-KIND-SHAPE"; // §3.1
pub const E_ENTITY_KIND_CLASH: &str = "E-ENTITY-KIND-CLASH"; // §3.1
pub const E_KIND_NAME_CLASH: &str = "E-KIND-NAME-CLASH"; // §4
pub const E_RELATION_DUP: &str = "E-RELATION-DUP"; // §4
pub const E_RELATION_EMPTY: &str = "E-RELATION-EMPTY"; // §4
pub const E_RELATION_DOMAIN: &str = "E-RELATION-DOMAIN"; // §4
pub const E_RELATION_UNKNOWN: &str = "E-RELATION-UNKNOWN"; // §4
pub const E_RELATION_ARITY: &str = "E-RELATION-ARITY"; // §4/§5/§7/§8
pub const E_FACT_DOMAIN: &str = "E-FACT-DOMAIN"; // §3.1/§5
/// Two `facts:` seeds of a `key:` relation on one key that differ elsewhere.
pub const E_FACT_KEY_CONFLICT: &str = "E-FACT-KEY-CONFLICT"; // §5
pub const E_DERIVE_TIER: &str = "E-DERIVE-TIER"; // §4/§7.1
pub const E_RELATION_RESERVED_WRITE: &str = "E-RELATION-RESERVED-WRITE"; // §4/§5
pub const E_RETRACT_WILDCARD_ASSERT: &str = "E-RETRACT-WILDCARD-ASSERT"; // §5
pub const E_EXTENDS_RELATION_SIG: &str = "E-EXTENDS-RELATION-SIG"; // §4.1

/// dsl 0.25.0 §1/§6: a relation declaration whose `excludes` names a
/// relation of other argument kinds, or whose `changedOn` sits on a relation
/// that is not engine-`reserved` or names an undeclared occasion.
pub const E_RELATION_DECL: &str = "E-RELATION-DECL";

/// dsl 0.25.0 §1 (LH N17): a rule whose head relation excludes a relation its
/// positive body requires on the head's arguments — every firing makes both
/// hold.
pub const E_RULE_EXCLUSIVE: &str = "E-RULE-EXCLUSIVE";

/// dsl 0.28.0 §5: a stored (non-`derive`) relation declared without
/// `tier:` — it is run-tier by default, so its facts start over at every new
/// run (from its `facts:` seed, if any), which an engine-owned (`reserved`)
/// relation in particular rarely means.
pub const W_RELATION_TIER_IMPLICIT: &str = "W-RELATION-TIER-IMPLICIT";

/// dsl 0.28.0 (T3-45): one name declared both as an `enums:` domain and an
/// entity kind (in one document or across the schemas it merges).
pub const E_DOMAIN_NAME_CLASH: &str = "E-DOMAIN-NAME-CLASH";

/// [`E_DOMAIN_NAME_CLASH`]'s message: both member lists, and what the clash
/// does.
pub(crate) fn domain_clash_message(
    name: &str,
    enum_members: &[String],
    kind: &KindShape,
) -> String {
    let kind_members = match kind {
        KindShape::Members(ms) => format!(" [{}]", ms.join(", ")),
        _ => String::new(),
    };
    format!(
        "`{name}` is declared as both an enum [{}] and an entity kind{kind_members} — enums and \
         entity kinds share one domain namespace, so the kind's members would replace the enum's \
         wherever `{name}` types a value; rename one of them",
        enum_members.join(", ")
    )
}

/// Build a `Layer::Logic` error diagnostic — rel_schema's checks are
/// schema/graph-level (Global Constraints' layer table).
pub(crate) fn diag(code: &str, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}
