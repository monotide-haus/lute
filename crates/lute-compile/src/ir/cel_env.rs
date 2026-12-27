//! The CEL environment an artifact declares, and the walk that collects it.

use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CelEnv {
    pub variables: Vec<CelVariable>,
    pub functions: Vec<CelFunction>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CelVariable {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: &'static str,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CelFunction {
    pub name: String,
    pub overloads: Vec<CelOverload>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CelOverload {
    pub params: Vec<&'static str>,
    pub result: &'static str,
}

/// The CEL variables (path roots) and functions an artifact's JSON names
/// inside its expressions (`expr` subtrees).
#[derive(Clone, Debug, Default)]
pub(crate) struct CelNames {
    pub(crate) roots: std::collections::BTreeSet<String>,
    pub(crate) funcs: std::collections::BTreeSet<String>,
}

impl CelNames {
    /// Collect from `v`; `in_expr` once under an `expr` key.
    pub(crate) fn walk(&mut self, v: &serde_json::Value, in_expr: bool) {
        if let Some(obj) = v.as_object() {
            if in_expr {
                for key in ["path", "has"] {
                    if let Some(root) = obj
                        .get(key)
                        .and_then(|v| v.as_str())
                        .and_then(|p| p.split('.').next())
                    {
                        self.roots.insert(root.to_string());
                    }
                }
                if let Some(name) = obj.get("call").and_then(|v| v.as_str())
                    && !matches!(name, "int" | "double")
                {
                    self.funcs.insert(name.to_string());
                }
            }
            for (key, child) in obj {
                self.walk(child, in_expr || key == "expr");
            }
        } else if let Some(items) = v.as_array() {
            for child in items {
                self.walk(child, in_expr);
            }
        }
    }

    pub(crate) fn extend(&mut self, other: &CelNames) {
        self.roots.extend(other.roots.iter().cloned());
        self.funcs.extend(other.funcs.iter().cloned());
    }
}
