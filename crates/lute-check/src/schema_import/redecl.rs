//! What an `extends` re-declaration of a kind, enum or relation may change.

use std::collections::BTreeSet;

use lute_manifest::relations::{KindShape, RelationDecl};

/// D5's `extends`-growth check for an entity kind or `enums:` re-declaration:
/// `child` MUST be a superset re-listing of `base` (same shape); a missing
/// base member, or a `members:`/`open:` shape flip, is the mismatch reported
/// as `E-EXTENDS-RELATION-SIG`. `None` when the re-declaration is legal.
pub(crate) fn kind_shape_mismatch(child: &KindShape, base: &KindShape) -> Option<String> {
    match (child, base) {
        (KindShape::Members(c), KindShape::Members(b)) => {
            let missing = missing_members(c, b);
            if missing.is_empty() {
                None
            } else {
                Some(format!("is missing base member(s) {missing:?}"))
            }
        }
        (KindShape::Open, KindShape::Open) => None,
        _ => Some("changes shape between `members:` and `open:`".to_string()),
    }
}

/// `base`'s members not re-listed in `child` — the D5 superset check shared
/// by entity kinds and `enums:` entries.
pub(crate) fn missing_members(child: &[String], base: &[String]) -> Vec<String> {
    let child_set: BTreeSet<&String> = child.iter().collect();
    base.iter()
        .filter(|m| !child_set.contains(m))
        .cloned()
        .collect()
}

/// D5's `extends`-growth check for a relation re-declaration: the child must
/// match the base's FULL decl (`args`+`tier`+`derive`+`reserved`+`key`, and
/// dsl 0.25.0 §1's `excludes` and §6's `changedOn` as sets; `malformed_fields`
/// excluded — it is not part of the declared signature).
/// Returns the differing field names, empty when identical.
pub(crate) fn relation_sig_diff(child: &RelationDecl, base: &RelationDecl) -> Vec<&'static str> {
    let mut out = Vec::new();
    if child.args != base.args {
        out.push("args");
    }
    if child.tier.as_deref().unwrap_or("run") != base.tier.as_deref().unwrap_or("run") {
        out.push("tier");
    }
    if child.derive != base.derive {
        out.push("derive");
    }
    if child.reserved != base.reserved {
        out.push("reserved");
    }
    if child.key != base.key {
        out.push("key");
    }
    let set = |v: &[String]| v.iter().cloned().collect::<std::collections::BTreeSet<_>>();
    if set(&child.excludes) != set(&base.excludes) {
        out.push("excludes");
    }
    if set(&child.changed_on) != set(&base.changed_on) {
        out.push("changedOn");
    }
    out
}
