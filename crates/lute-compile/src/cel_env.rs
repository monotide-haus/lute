//! Collecting the CEL variables and functions an artifact needs.

use crate::{ExecutionIr, ir};

/// The CEL environment `ir` needs: every root an expression reads and every
/// function it calls. The state table is walked apart from the rest: its
/// shared rows once per vocab ([`BaseStateEntries`](crate::BaseStateEntries)), its own rows here
/// (spec 0.49.0 §9.4).
pub(crate) fn collect_cel_env(ir: &mut ExecutionIr) -> ir::CelEnv {
    let state = std::mem::take(&mut ir.state);
    let mut names = ir::CelNames::default();
    names.walk(&serde_json::to_value(&*ir).unwrap_or_default(), false);
    ir.state = state;
    names.extend(ir.state.base().cel_names());
    for row in ir.state.own() {
        names.walk(&serde_json::to_value(row).unwrap_or_default(), false);
    }
    let ir::CelNames { roots, funcs } = names;
    let variables = roots
        .into_iter()
        .map(|name| ir::CelVariable {
            name,
            ty: "map(string, dyn)",
        })
        .collect();
    let functions = funcs
        .into_iter()
        .filter_map(|name| {
            let (params, result) = match name.as_str() {
                "holds" => (vec!["string", "list(dyn)"], "bool"),
                "count" => (vec!["string", "list(dyn)"], "int"),
                "countDistinct" => (vec!["string", "list(dyn)", "int"], "int"),
                "validAt" => (vec!["string", "list(dyn)", "int"], "bool"),
                "now" => (vec![], "int"),
                "visited" => (vec!["string"], "bool"),
                _ => return None,
            };
            Some(ir::CelFunction {
                name,
                overloads: vec![ir::CelOverload { params, result }],
            })
        })
        .collect();
    ir::CelEnv {
        variables,
        functions,
    }
}
