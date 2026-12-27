//! One `plugins:` entry of a profile or a scene.

use std::collections::BTreeMap;

use crate::types::Literal;

/// `plugins:` entry, of a profile or a scene, whose value is neither `true`
/// nor an option map (plugin §11). It activates nothing.
pub const E_PROFILE_PLUGIN_VALUE: &str = "E-PROFILE-PLUGIN-VALUE";

/// The option map of one `plugins:` entry (plugin §11): empty for `true`,
/// `None` for a value that is neither `true` nor a mapping
/// ([`E_PROFILE_PLUGIN_VALUE`]).
pub fn plugin_options(value: &yaml_serde::Value) -> Option<BTreeMap<String, Literal>> {
    match value {
        yaml_serde::Value::Bool(true) => Some(BTreeMap::new()),
        yaml_serde::Value::Mapping(_) => Some(match Literal::from_yaml(value) {
            Some(Literal::Map(m)) => m,
            _ => BTreeMap::new(),
        }),
        _ => None,
    }
}

/// The [`E_PROFILE_PLUGIN_VALUE`] sentence for the entry written at `key`.
pub fn plugin_value_message(key: &str, value: &yaml_serde::Value) -> String {
    let written = yaml_serde::to_string(value).unwrap_or_default();
    format!(
        "`{key}` is `{}`; a `plugins:` entry is `true` or a map of option values, and no value \
         switches a plugin off — remove the entry to leave the plugin out (plugin §11)",
        written.trim().replace('\n', " ")
    )
}
