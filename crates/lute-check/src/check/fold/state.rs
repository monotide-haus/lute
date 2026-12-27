//! State declarations: inline merges, `prev.run` mirrors and state reports.

use crate::check::{CapabilitySnapshot, Diagnostic, Layer, SchemaImports, Severity, Span};

/// dsl 0.23.0 §6: the reserved, read-only `prev.run.<path>` mirror of every
/// declared `run.<path>` among `decls` — same type, no default. A `run.*`
/// family's mirror is the `prev.run.*` family over the same members.
pub(crate) fn prev_run_mirrors(decls: &crate::meta::StateDecls) -> crate::meta::StateDecls {
    let mirror = |decl: &crate::meta::StateDecl| crate::meta::StateDecl {
        ty: decl.ty.clone(),
        default: None,
        namespace: crate::meta::Namespace::User,
        owner: Some(lute_manifest::types::Owner::Engine),
    };
    let mut out = crate::meta::StateDecls::default();
    for (path, family) in decls.families() {
        // `<path>.<m>` is a `run.*` path exactly when `path` is `run` or a
        // `run.*` path.
        if path == "run" || path.starts_with("run.") {
            out.insert_family(
                format!("prev.{path}"),
                family.map_decl(mirror),
                crate::meta::Precedence::Replace,
            );
        }
    }
    for (path, decl) in decls.explicit() {
        if let Some(prev) = lute_manifest::semantics::cel_paths::prev_run_path(path) {
            out.insert(prev, mirror(decl));
        }
    }
    out
}

/// An `E-STATE-DECL` / `E-DOMAIN-UNKNOWN` at `span`.
pub(crate) fn state_decl_report(code: &str, message: &str, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        message: message.to_string(),
        evidence: None,
        span,
        layer: Layer::Content,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// The plugin directives storing results under `value` (dsl 0.28.0 T3-45).
pub(crate) fn results_under(snapshot: &CapabilitySnapshot, value: &str) -> Vec<String> {
    snapshot
        .directives
        .iter()
        .filter(|(_, d)| {
            d.state.iter().flat_map(|s| &s.declares).any(|slot| {
                let mut base = slot.scope.clone();
                for seg in &slot.path {
                    let lute_manifest::types::PathSegment::Literal(s) = seg else {
                        break;
                    };
                    base = format!("{base}.{s}");
                }
                base == value
                    || base.starts_with(&format!("{value}."))
                    || value.starts_with(&format!("{base}."))
            })
        })
        .map(|(tag, _)| tag.clone())
        .collect()
}

/// Merges one inline state declaration into `schema` (dsl §9.2). Precedence
/// depends on where the imported declaration came from
/// ([`SchemaImports::is_overridable`]): a `uses`-peer path may not be
/// redeclared (`E-STATE-REDECLARE`, the imported one stays), an
/// `extends`-base path is refined by the inline declaration (a type change
/// is `E-EXTENDS-STATE-TYPE`: persisted state keeps a stable type), and a
/// path no import declares joins the document's state.
pub(crate) fn merge_inline_decl(
    schema: &mut crate::StateView,
    imports: &SchemaImports,
    path: &str,
    decl: &crate::meta::StateDecl,
    at: Span,
    diags: &mut Vec<Diagnostic>,
) {
    let report = |code: &str, message: String| Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span: at,
        layer: Layer::Content,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    };
    match imports.state.decls.get(path) {
        Some(imported) if imports.is_overridable(path) => {
            if decl.ty != imported.ty {
                diags.push(report(
                    "E-EXTENDS-STATE-TYPE",
                    format!(
                        "state path `{path}` overrides base declared type {:?} with {:?}; persisted state must keep a stable type",
                        imported.ty, decl.ty
                    ),
                ));
            }
            schema.insert(path.to_string(), decl.clone());
        }
        Some(_) => diags.push(report(
            "E-STATE-REDECLARE",
            format!(
                "state path `{path}` is declared by an imported schema (§9.2); a scene must not redeclare or override it"
            ),
        )),
        None => schema.insert(path.to_string(), decl.clone()),
    }
}
