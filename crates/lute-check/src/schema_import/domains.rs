//! Uniting the project's declared domains with the plugin/core vocabulary.

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Span};
use lute_manifest::relations::KindShape;
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};

use super::uses_diag;
use crate::meta::TypedMeta;
use crate::schema_import::SchemaImports;
#[cfg(doc)]
use crate::schema_import::{RelImports, resolve_imports};

/// Union the PROJECT's declared domains with the plugin/core baseline already
/// on `snapshot` ([`CapabilitySnapshot::domains`], A2) — the ACTUAL merged
/// domain vocabulary a later checker task (A4) resolves `Type::Domain(name)`
/// against, mirroring how `check.rs::fold_env` unions `input.snapshot().defs`
/// with `input.imports().defs`.
///
/// The project side has TWO sources, and both are the identical two-step
/// projection of the same YAML shape — `parse_enums`, then
/// `.extend(kinds_to_domains(..))`:
///
/// * `imports.domains` — every file reached via `uses:`/`extends:`, projected
///   by [`resolve_imports`] from the depth-resolved [`RelImports`].
/// * `inline.domains` — THIS document's own `enums:`/`entities:`, projected by
///   `parse_meta` ([`TypedMeta::domains`]). `enums:` is in `UNIVERSAL_KEYS`, so
///   an inline block is deliberately legal syntax in any document; before dsl
///   0.9.0 it parsed and was then dropped here, and `E-DOMAIN-UNKNOWN` told the
///   author to declare a domain they had already declared.
///
/// Neither is re-derived: each source hands over the projection it already
/// built, because two projections of one YAML shape drift.
///
/// Precedence, inline vs imported: the INLINE declaration wins, and a
/// non-superset re-declaration is decision D5's `E-EXTENDS-RELATION-SIG`. That
/// is not a choice made here — it is [`resolve_imports`]'s own shallowest-wins
/// rule (`pick_winner`) applied to a document that is depth 0 to any import's
/// depth >= 1, and it is exactly what `rel_schema::build_rel_vocab` already
/// does for the same names in `RelVocab::enums`/`kinds` one line below the
/// `merge_domains` call in `check.rs`. Those two maps MUST NOT disagree about
/// which member list is in force. The D5 diagnostic stays `build_rel_vocab`'s
/// alone — one owner, no duplicate — so this function only applies the
/// precedence.
///
/// A name declared on both the project and plugin/core sides — a
/// plugin/project clash, inline or imported alike — is reported via the SAME
/// `E-DOMAIN-DUP` code `assemble.rs`'s `merge_map` uses for a cross-plugin
/// collision (data-catalog foundation design: "a plugin/project name clash is
/// an error, never a silent shadow"); the plugin/core entry wins (first owner
/// wins, matching `merge_map`'s drop-and-report semantics) and the project
/// entry is dropped, not merged/overridden. `E-DOMAIN-DUP` is NOT reachable
/// for a project-project collision: decision D2 splits those into
/// `E-USES-DUP-RELATION` / `E-KIND-NAME-CLASH`, raised where the collision is
/// seen. Pure and total; never panics.
pub fn merge_domains(
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    inline: &TypedMeta,
    at: Span,
) -> (BTreeMap<String, Domain>, Vec<Diagnostic>) {
    let mut merged = snapshot.domains.clone();
    let mut diags = Vec::new();
    let mut project = imports.domains.clone();
    for (name, dom) in &inline.domains {
        project.insert(name.clone(), dom.clone());
    }
    for (name, dom) in &project {
        if merged.contains_key(name) {
            diags.push(uses_diag(
                "E-DOMAIN-DUP",
                format!(
                    "domain `{name}` is declared by this project — in a document's own \
                     `enums:` frontmatter or in a project schema reached through \
                     `uses:`/`extends:` — but already exists in the plugin/core vocabulary; \
                     a domain name must be declared by exactly one source, so drop the \
                     project declaration or the plugin's `enums` export (the plugin's wins)"
                ),
                at,
            ));
            continue;
        }
        // dsl 0.9.0 D-D — ONE rule, but it needs PROVENANCE: a domain
        // occupying a semantics-bearing slot must be able to CARRY that
        // slot's semantics, and only an `enums:` decl can. Do not collapse
        // this branch back into one `validate_domain` call: each source's
        // `domains` fuses `enums:` and `entities:` (see above) and an
        // `EntityKindDecl` can express only `members` or `open` — an authored
        // `exits:`/`default:` key on it is discarded — so the shared
        // validator's generic "declare `exits:`" names a fix that cannot
        // exist for a kind-derived value, while skipping the check would let
        // an `action` slot with no exits through silently (the exact behavior
        // loss 0.9.0 removes).
        //
        // Provenance comes from the WINNING projection, not from whichever
        // map happens to contain the name: each source builds its `domains` as
        // the enum projection `.extend`ed with `kinds_to_domains`, so when one
        // name is declared under both `entities:` and `enums:`, BOTH maps
        // retain it and the KIND entry is the `Domain` in hand. Hence:
        // kind-derived (any name `kinds_to_domains` projects —
        // `KindShape::Invalid` is skipped there, so such a name reaching here
        // is the enum entry) → point the author at `enums:`; otherwise the
        // value is enum-derived and goes to the SHARED validator
        // `assemble.rs` runs on the plugin path (no duplicated rule set).
        //
        // Which source's kinds map to read follows the same precedence as the
        // value itself: an inline declaration overrode the imported one above,
        // so its provenance overrides too.
        let kinds = if inline.domains.contains_key(name) {
            &inline.rel_kinds.kinds
        } else {
            &imports.rel.kinds
        };
        let kind_derived = matches!(
            kinds.get(name).map(|decl| &decl.shape),
            Some(KindShape::Members(_) | KindShape::Open)
        );
        // An imported domain's problem is the schema's: reported at its
        // declaration there (dsl 0.24 T3-6), so the roll-up folds importers.
        let origin = (!inline.domains.contains_key(name))
            .then(|| imports.rel.origins.domains.get(name))
            .flatten();
        if !kind_derived {
            for issue in lute_manifest::validate::validate_domain(name, dom) {
                let d = uses_diag(issue.code(), issue.message(), at);
                // A label for a non-member is the label key's problem.
                let label = match (&issue, origin) {
                    (
                        lute_manifest::validate::DomainIssue::LabelNotMember { value, .. },
                        Some(_),
                    ) => imports
                        .rel
                        .origins
                        .enum_labels
                        .get(&crate::rel_schema::member_origin_key(name, value)),
                    _ => None,
                };
                diags.push(crate::rel_schema::at_origin(d, label.or(origin)));
            }
        } else if let Some(key) = missing_slot_semantics_key(name) {
            diags.push(uses_diag(
                "E-ENUM-MISSING-SEMANTICS",
                format!(
                    "domain `{name}` is declared as an `entities:` kind, which cannot \
                     express the `{key}:` member semantics this slot requires; declare \
                     `{name}` with `enums:` instead (dsl 0.9.0 D-D)"
                ),
                at,
            ));
        }
        merged.insert(name.clone(), dom.clone());
    }
    (merged, diags)
}

/// The member-semantics key a domain named `name` is REQUIRED to declare but
/// cannot, given it arrived from an `entities:` kind projection — `None` only
/// when the name is not a semantics-bearing slot (dsl 0.9.0 D-D
/// `SLOT_REQUIRES_EXITS`/`SLOT_REQUIRES_DEFAULT`).
///
/// Deliberately NOT exempting an open domain, unlike
/// [`lute_manifest::validate::validate_domain`]: that escape is right for
/// MEMBERSHIP rules (a registry-style domain has no static member list, so a
/// rule about its members is vacuous) and wrong here. A slot's semantics are
/// a compiler INPUT, not a statement about members — the compiler reads
/// `action`'s exits and `anchor`'s default — so openness cannot make the
/// requirement vacuous. It makes it unsatisfiable: an open domain cannot
/// enumerate its exits at all, so `entities: { action: { open: engine } }` is
/// not merely unvalidated, it is unworkable, and `enums:` is the only fix.
fn missing_slot_semantics_key(name: &str) -> Option<&'static str> {
    if lute_manifest::validate::SLOT_REQUIRES_EXITS.contains(&name) {
        Some("exits")
    } else if lute_manifest::validate::SLOT_REQUIRES_DEFAULT.contains(&name) {
        Some("default")
    } else {
        None
    }
}
