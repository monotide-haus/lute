//! The project-wide fold stages over the imports, run once per vocab.

use super::defs::{def_tables, imported_def_diag};
use super::rel::rel_stage;
use super::state::{prev_run_mirrors, results_under, state_decl_report};
use crate::check::{CelArena, DefTable, SchemaImports, Type};

/// The project-wide fold stages over `imports`, run once per vocab (spec
/// 0.49.0 §9.2): what [`fold_env`](crate::check::fold_env) reuses for a document that changes none
/// of their inputs. The frontmatter-reading stages run against an empty
/// frontmatter spanning [`crate::vocab::KEY_PLACEHOLDER`]; a diagnostic that
/// carries it depends on the document, and the stage is then rerun per
/// document.
/// `sink` records the filesystem probes the stages make (a message naming
/// an imported schema): the vocab memo keeps them with its entry.
pub(crate) fn base_fold(
    base: &crate::vocab::ProjectBase,
    imports: &SchemaImports,
    sink: &lute_manifest::deps::DependencySink,
) -> crate::vocab::BaseFold {
    use crate::schema_import::AT_PLACEHOLDER;
    use crate::vocab::KEY_PLACEHOLDER;
    use std::sync::Arc;
    let snapshot = &*base.snapshot;
    let meta = lute_syntax::ast::Meta {
        raw_yaml: String::new(),
        span: KEY_PLACEHOLDER,
    };
    let typed = crate::meta::TypedMeta::default();
    let (domains_pre_clock, mut rel, rel_diags) = rel_stage(
        snapshot,
        imports,
        &base.plugin_origins,
        &typed,
        &meta,
        AT_PLACEHOLDER,
        sink,
    );
    let mut state = imports.state.clone();
    let mirrors = prev_run_mirrors(&state.decls);
    state.decls.append(mirrors);
    // The clock the imports declare, settled over the base state: its enums
    // join the domains a document that changes nothing sees.
    let clocks = imported_clocks(imports);
    let view = crate::StateView::from(state);
    let (clock, _) = crate::clock::check_clock(
        &clocks,
        &view,
        &domains_pre_clock,
        &snapshot.occasions,
        AT_PLACEHOLDER,
    );
    let mut state = view.into_overlay();
    let mut domains = domains_pre_clock.clone();
    if let Some(clock) = &clock {
        for (name, domain) in crate::clock::clock_domains(clock) {
            domains.entry(name).or_insert(domain);
        }
    }
    state.resolve_domains(&domains);
    // By domain, the explicit paths and the families typed with it.
    let by_domain = |decls: &mut dyn Iterator<Item = (&String, &crate::meta::StateDecl)>| {
        let mut out: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for (path, decl) in decls {
            if let Type::Domain(name) | Type::Entity(name) = &decl.ty {
                out.entry(name.clone()).or_default().push(path.clone());
            }
        }
        out
    };
    let paths_by_domain = by_domain(&mut state.decls.explicit().iter());
    let families_by_domain = by_domain(
        &mut state
            .decls
            .families()
            .iter()
            .map(|(path, family)| (path, family.decl())),
    );
    let view = crate::StateView::over(Arc::new(state));
    // The imported defs, settled against the base state.
    let mut imported_defs = imports.defs.clone();
    let (imported_def_msgs, _) = crate::def_decl::settle_defs(
        &mut imported_defs,
        &mut std::collections::BTreeMap::new(),
        snapshot.defs.iter().map(|(n, d)| (n.clone(), d.ty.clone())),
        &view,
    );
    let def_diags = imported_def_msgs
        .into_iter()
        .map(|(name, msg)| imported_def_diag(imports, &name, msg, AT_PLACEHOLDER))
        .collect();
    let mut def_reads = std::collections::BTreeSet::new();
    for v in imports.defs.values() {
        let Some(cel) = v.get("cel").and_then(|c| c.as_str()) else {
            continue;
        };
        let mut arena = CelArena::default();
        if let Some(root) =
            lute_cel::parse_slot_marked_refs(&mut arena, cel).and_then(|h| arena.get(h))
        {
            crate::cel_paths::every_static_path(&root.expr, &mut def_reads);
        }
    }
    let (def_types, def_params, def_bodies) =
        def_tables(snapshot, std::iter::once(&imported_defs), &[]);
    let pre_guard_rules = rel.rules.clone();
    let guards_use_defs = rel.rules.iter().any(|r| {
        r.rule.body.iter().any(|lit| {
            matches!(lit, lute_syntax::datalog::BodyLiteral::Guard { cel, .. } if cel.contains('@'))
        })
    });
    let guard_diags = crate::cel_resolve::expand_rule_guards(
        &mut rel,
        &DefTable {
            bodies: &def_bodies,
            params: &def_params,
        },
    );
    let origins = &imports.rel.origins.state;
    let value_prefix = crate::state_decls::value_prefix_by_path(
        &view,
        &crate::state_decls::ValuePrefixSite {
            declared: &|path| origins.contains_key(path),
            results_under: &|value| results_under(snapshot, value),
            locate: &|path, message| {
                let origin = origins.get(path)?;
                let d = state_decl_report("E-STATE-DECL", message, AT_PLACEHOLDER);
                Some(crate::rel_schema::at_origin(d, Some(&origin)))
            },
        },
    );
    let domain_types = crate::state_decls::domain_types_by_at(
        &view,
        &domains,
        &rel.indexed_state,
        &|path, _, message, code| {
            // Its schema line, or the first member's for a `per:` family.
            let origin = origins.at_or_under(path)?;
            let d = state_decl_report(code, message, AT_PLACEHOLDER);
            Some(crate::rel_schema::at_origin(d, Some(&origin)))
        },
    );
    // Guard expansion reads no frontmatter: its diagnostics are the rules'.
    let rel_shared = !crate::vocab::carries_span(&rel_diags, KEY_PLACEHOLDER);
    let mut template_domains = snapshot.domains.clone();
    template_domains.extend(imports.domains.clone());
    crate::vocab::BaseFold {
        domains_pre_clock: Arc::new(domains_pre_clock),
        domains: Arc::new(domains),
        clock,
        rel: Arc::new(rel),
        pre_guard_rules,
        guards_use_defs,
        rel_diags,
        guard_diags,
        rel_shared,
        view,
        paths_by_domain,
        families_by_domain,
        imported_defs: Arc::new(imported_defs),
        def_diags,
        def_reads,
        def_types,
        def_params,
        def_bodies,
        value_prefix,
        domain_types,
        template_domains: Arc::new(template_domains),
    }
}

/// The clocks the imports declare, each with where it is declared.
pub(crate) fn imported_clocks(
    imports: &SchemaImports,
) -> Vec<(crate::clock::ClockSite, lute_manifest::clock::ClockDecl)> {
    imports
        .clock
        .iter()
        .map(|(path, c, at)| {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            let at = Some((path.display().to_string(), *at));
            (crate::clock::ClockSite { name, at }, c.clone())
        })
        .collect()
}
