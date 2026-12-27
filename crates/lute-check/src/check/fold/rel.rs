//! The relational stage: the merged domains and relational vocabulary.

use crate::check::{CapabilitySnapshot, Diagnostic, Domain, SchemaImports, Span, merge_domains};

/// Whether the document declares anything `build_rel_vocab` /
/// `merge_domains` read beside the imports: inline vocabulary, an inline
/// `per:` family over its own kind, or a name whose imported origin it
/// shadows. A document that declares none of them gets the vocab's result.
pub(crate) fn changes_rel(typed: &crate::meta::TypedMeta, imports: &SchemaImports) -> bool {
    let k = &typed.rel_kinds;
    let r = &typed.rel_relations;
    !(k.kinds.is_empty()
        && k.order.is_empty()
        && k.dups.is_empty()
        && k.adds.is_empty()
        && k.add_labels.is_empty()
        && k.label_problems.is_empty()
        && r.relations.is_empty()
        && r.dups.is_empty()
        && typed.domains.is_empty()
        && typed.rel_rules.is_empty()
        && typed.rel_facts.is_empty()
        && typed.rel_rule_failed_heads.is_empty()
        && typed.state_index.is_empty())
        || typed
            .defs
            .keys()
            .any(|n| imports.rel.origins.defs.contains_key(n))
        || typed
            .state
            .decls
            .keys()
            .any(|p| imports.rel.origins.state.contains_key(&p))
}

/// The relational stage (dsl 0.3.0 §3/§4, data-catalog foundation A4): the
/// merged domains and the merged, validated relational vocabulary, with the
/// per-rule Datalog checks and the stratification. Returns the domain map,
/// the vocab (rule guards not yet expanded) and the diagnostics in fold
/// order.
pub(crate) fn rel_stage(
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    plugin_origins: &crate::rel_schema::PluginOrigins,
    typed: &crate::meta::TypedMeta,
    meta: &lute_syntax::ast::Meta,
    at: Span,
    sink: &lute_manifest::deps::DependencySink,
) -> (
    std::collections::BTreeMap<String, Domain>,
    crate::rel_schema::RelVocab,
    Vec<Diagnostic>,
) {
    // The FULL merged domain vocabulary: `snapshot.domains` (core baseline +
    // active-plugin `enums`) UNION the project's domains — the schema
    // imports AND this document's inline `enums:`/`entities:` projection
    // (`typed.domains`), the same value `build_rel_vocab` gets, so the domain
    // map and `RelVocab` never disagree about a name (A3's `merge_domains`).
    let (mut domains, mut diags) = merge_domains(snapshot, imports, typed, at);
    let (mut vocab, rel_diags) =
        crate::rel_schema::build_rel_vocab(imports, typed, &domains, meta, sink);
    vocab.effect_directives = crate::directive_facts::effect_directives(snapshot);
    vocab.effect_origins = plugin_origins.effect_facts.clone();
    // dsl 0.26.0 §2.3: a project kind's domain is the kind's final member
    // list — this document's `add:`s and sub-kinds included — and (dsl 0.27.0
    // §7) its final labels, so a `{ domain: K }` path renders them.
    for (name, decl) in &vocab.kinds {
        if let (lute_manifest::relations::KindShape::Members(ms), Some(d)) =
            (&decl.shape, domains.get_mut(name))
            && !snapshot.domains.contains_key(name)
        {
            if d.members.len() != ms.len() {
                d.members = ms.clone();
            }
            let labels: std::collections::BTreeMap<String, String> = decl
                .labels
                .iter()
                .map(|(m, l)| (m.clone(), l.text.clone()))
                .collect();
            if d.labels != labels {
                d.labels = labels;
            }
        }
    }
    diags.extend(rel_diags);
    // Per-rule Datalog checks (dsl 0.3.0 §7.1/§7.2): heads, body atoms,
    // safety — over the MERGED rule set.
    diags.extend(crate::datalog_check::check_rules(&vocab, &domains));
    // Negation-cycle stratification + the guard-taint closure; fills
    // `guard_tainted` before the vocab is frozen into `Env`'s `Arc`.
    diags.extend(crate::datalog_check::check_stratification(&mut vocab));
    (domains, vocab, diags)
}
