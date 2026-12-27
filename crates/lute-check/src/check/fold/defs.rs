//! The def tables of the fold: params, produced types, bodies and host defs.

use crate::check::{CapabilitySnapshot, Diagnostic, Layer, SchemaImports, Severity, Span, Type};

/// Extract ordered `(param name, Type)` pairs from an inline/imported def's raw
/// YAML value (dsl §8.1). Reads the def's `params:` sub-MAPPING in SOURCE order
/// (`yaml_serde::Mapping` is insertion-ordered), deserializing each value to a
/// `Type` via the same serde path `Type` uses. An absent/non-mapping `params:`
/// or a malformed entry yields no pair — never a panic.
pub fn params_from_yaml(v: &yaml_serde::Value) -> Vec<(String, lute_manifest::types::Type)> {
    let Some(map) = v.get("params").and_then(|p| p.as_mapping()) else {
        return Vec::new();
    };
    map.iter()
        .filter_map(|(k, tv)| {
            let name = k.as_str()?.to_string();
            let ty = yaml_serde::from_value::<lute_manifest::types::Type>(tv.clone()).ok()?;
            Some((name, ty))
        })
        .collect()
}

/// The def tables (dsl §8.1), each merged plugin < imported < inline: the
/// produced types (`E-REF-TYPE`), the ordered params (`@name(args)` arity),
/// and the raw CEL bodies (the D4 expander). A component's declared params
/// are 0-arity value refs of its own body (`params`).
pub(crate) type DefTables = (
    std::collections::BTreeMap<String, Type>,
    std::collections::BTreeMap<String, Vec<(String, Type)>>,
    std::collections::BTreeMap<String, String>,
);

pub(crate) fn def_tables<'a>(
    snapshot: &CapabilitySnapshot,
    defs: impl Iterator<Item = &'a std::collections::BTreeMap<String, yaml_serde::Value>> + Clone,
    params: &[lute_manifest::schema::DefParam],
) -> DefTables {
    let settled = |v: &yaml_serde::Value| {
        v.get("type")
            .filter(|_| !crate::def_decl::is_invalid(v))
            .cloned()
            .and_then(|tv| yaml_serde::from_value::<Type>(tv).ok())
    };
    // Plugin defs are already typed; imported and inline defs are untyped
    // YAML whose `type:` `settle_defs` settled — a def whose type could not
    // be settled has no entry (never a panic); `E-DEF-DECL` names it.
    let mut def_types: std::collections::BTreeMap<String, Type> = snapshot
        .defs
        .iter()
        .map(|(name, d)| (name.clone(), d.ty.clone()))
        .collect();
    let mut def_params: std::collections::BTreeMap<String, Vec<(String, Type)>> = snapshot
        .defs
        .iter()
        .map(|(name, d)| {
            let ps = d.params.iter().map(|p| (p.name.clone(), p.ty.clone()));
            (name.clone(), ps.collect())
        })
        .collect();
    let mut def_bodies: std::collections::BTreeMap<String, String> = snapshot
        .defs
        .iter()
        .map(|(name, d)| (name.clone(), d.cel.clone()))
        .collect();
    for table in defs {
        for (name, v) in table {
            if let Some(t) = settled(v) {
                def_types.insert(name.clone(), t);
            }
            def_params.insert(name.clone(), params_from_yaml(v));
            if let Some(c) = v.get("cel").and_then(|c| c.as_str()) {
                def_bodies.insert(name.clone(), c.to_string());
            }
        }
    }
    // A standalone component body's `@param` use in a typed attr slot is
    // type-checked, and a bare `@p` is well-formed while `@p(x)` is
    // `E-REF-ARITY` — the SAME entries `component_env` seeds for the
    // transitive `::use` path.
    for param in params {
        def_types.insert(param.name.clone(), param.ty.clone());
        def_params.insert(param.name.clone(), Vec::new());
    }
    (def_types, def_params, def_bodies)
}

/// 0.41.0 §3.5: the defs a document sees that declare `host: true` — a
/// schema file's or a plugin's.
pub(crate) fn host_defs(
    snapshot: &CapabilitySnapshot,
    imported: &std::collections::BTreeMap<String, yaml_serde::Value>,
) -> std::collections::BTreeSet<String> {
    snapshot
        .defs
        .values()
        .filter(|d| d.host)
        .map(|d| d.name.clone())
        .chain(
            imported
                .iter()
                .filter(|(_, v)| crate::def_decl::is_host(v))
                .map(|(n, _)| n.clone()),
        )
        .collect()
}

/// The `E-DEF-DECL` of an imported def, reported at the def's schema line
/// and folded across importers (Prerelease N5, dsl 0.26.0 §2.7).
pub(crate) fn imported_def_diag(
    imports: &SchemaImports,
    name: &str,
    message: String,
    at: Span,
) -> Diagnostic {
    crate::rel_schema::at_origin(
        Diagnostic {
            code: crate::def_decl::E_DEF_DECL.to_string(),
            severity: Severity::Error,
            message,
            evidence: None,
            span: at,
            layer: Layer::Content,
            fixits: Vec::new(),
            provenance: None,
            covered: Vec::new(),
            related: Vec::new(),
        },
        imports.rel.origins.defs.get(name),
    )
}

/// Whether a path the document declares is one an imported def body names,
/// or lies above or below one — its type decision may differ from the
/// base's (spec 0.49.0 §9.2 R3).
pub(crate) fn touches_def_reads(
    state: &crate::StateView,
    reads: &std::collections::BTreeSet<String>,
) -> bool {
    state.overlay().decls.keys().any(|path| {
        if reads.contains(&*path) {
            return true;
        }
        let mut end = path.len();
        while let Some(dot) = path[..end].rfind('.') {
            end = dot;
            if reads.contains(&path[..end]) {
                return true;
            }
        }
        let below = format!("{path}.");
        reads
            .range::<str, _>((
                std::ops::Bound::Included(below.as_str()),
                std::ops::Bound::Unbounded,
            ))
            .next()
            .is_some_and(|r| r.starts_with(&below))
    })
}
