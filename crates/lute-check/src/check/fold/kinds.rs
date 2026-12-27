//! The document kind and frontmatter kind of a parsed document.

use crate::check::{Diagnostic, Document};

/// The document kind (which body walk applies) and frontmatter kind (which
/// keys the meta parse admits) for `doc`, plus the kind diagnostics (dsl 0.2.0
/// §3.1). Unresolved defaults to `Scene`, the degrade-safe path; a fragment
/// opened standalone takes its import role from its shape. One rule for
/// [`fold_env`](crate::check::fold_env) and every caller that lifts frontmatter on its own
/// ([`crate::ProjectDocs::parse`]), so both see the same typed metadata.
pub(crate) fn resolve_kinds(
    doc: &Document,
    defaults: &lute_manifest::project::MetaDefaults,
) -> (crate::meta::DocKind, crate::meta::MetaKind, Vec<Diagnostic>) {
    use crate::meta::{DocKind, MetaKind};
    let (resolved_kind, kind_diags) =
        crate::meta::resolve_doc_kind_with_defaults(&doc.meta, defaults);
    let has_body = !doc.sections.is_empty()
        || !doc.quests.is_empty()
        || !doc.entries.is_empty()
        || !doc.beats.is_empty();
    match resolved_kind {
        Some(DocKind::Scene) => (DocKind::Scene, MetaKind::Scene, kind_diags),
        Some(DocKind::Quest) => (DocKind::Quest, MetaKind::Quest, kind_diags),
        // dsl 0.19.0 §2: a lore document takes the quest-document frontmatter
        // keys (`MetaKind::Lore` mirrors `MetaKind::Quest`'s key set).
        Some(DocKind::Lore) => (DocKind::Lore, MetaKind::Lore, kind_diags),
        None => match crate::meta::infer_meta_kind_from_shape(&doc.meta, has_body) {
            // A fragment opened standalone: validate in its import role, drop the
            // root-only E-KIND-MISSING/E-META-MISSING false positives. Any body
            // (e.g. a component's `## Scene`) still walks as `DocKind::Scene` —
            // the same degrade-safe shape as the genuine-missing-kind default.
            Some(mk) => (DocKind::Scene, mk, Vec::new()),
            None => (DocKind::Scene, MetaKind::Scene, kind_diags), // genuine missing kind
        },
    }
}
