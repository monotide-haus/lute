use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};

/// One conjunctive capability-permission layer.
///
/// An absent field is unrestricted. An explicit empty set denies every member
/// of that category. `true` for a boolean category is likewise unrestricted,
/// while `false` denies it.
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionSet {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directives: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_writes: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact_writes: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bridges: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rewards: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quests: Option<bool>,
    /// The document kinds ([`DOCUMENT_KINDS`]) a document may declare.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kinds: Option<BTreeSet<String>>,
}

/// The document kinds `permissions.kinds` may name.
pub const DOCUMENT_KINDS: &[&str] = &["scene", "quest", "lore", "screen"];

/// Hand-written so a set without `kinds` prints exactly as it did before the
/// category existed: `capabilitySnapshot` hashes the `Debug` of every
/// restrictive layer.
impl std::fmt::Debug for PermissionSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = f.debug_struct("PermissionSet");
        s.field("directives", &self.directives);
        s.field("state_writes", &self.state_writes);
        s.field("fact_writes", &self.fact_writes);
        s.field("bridges", &self.bridges);
        s.field("rewards", &self.rewards);
        s.field("quests", &self.quests);
        if self.kinds.is_some() {
            s.field("kinds", &self.kinds);
        }
        s.finish()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawPermissionSet {
    #[serde(default, deserialize_with = "deserialize_directives")]
    directives: Option<BTreeSet<String>>,
    #[serde(default, deserialize_with = "deserialize_state_writes")]
    state_writes: Option<BTreeSet<String>>,
    #[serde(default, deserialize_with = "deserialize_fact_writes")]
    fact_writes: Option<BTreeSet<String>>,
    #[serde(default, deserialize_with = "deserialize_bridges")]
    bridges: Option<BTreeSet<String>>,
    #[serde(default, deserialize_with = "deserialize_present_bool")]
    rewards: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_present_bool")]
    quests: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_kinds")]
    kinds: Option<BTreeSet<String>>,
}

impl<'de> Deserialize<'de> for PermissionSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawPermissionSet::deserialize(deserializer)?;
        Ok(Self {
            directives: raw.directives,
            state_writes: raw.state_writes,
            fact_writes: raw.fact_writes,
            bridges: raw.bridges,
            rewards: raw.rewards,
            quests: raw.quests,
            kinds: raw.kinds,
        }
        .normalized())
    }
}

fn deserialize_present_bool<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    bool::deserialize(deserializer).map(Some)
}

fn deserialize_directives<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BTreeSet<String>>, D::Error> {
    deserialize_set(deserializer, "directive", valid_directive, "")
}

fn deserialize_state_writes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BTreeSet<String>>, D::Error> {
    deserialize_set(deserializer, "state-write pattern", valid_state_pattern, "")
}

fn deserialize_fact_writes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BTreeSet<String>>, D::Error> {
    deserialize_set(deserializer, "relation", valid_relation, "")
}

fn deserialize_bridges<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BTreeSet<String>>, D::Error> {
    deserialize_set(deserializer, "bridge", valid_bridge, "")
}

fn deserialize_kinds<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BTreeSet<String>>, D::Error> {
    let expected = format!(" (the kinds are {}, or `*`)", DOCUMENT_KINDS.join(", "));
    deserialize_set(deserializer, "document kind", valid_kind, &expected)
}

fn valid_kind(value: &str) -> bool {
    value == "*" || DOCUMENT_KINDS.contains(&value)
}

fn deserialize_set<'de, D: Deserializer<'de>>(
    deserializer: D,
    kind: &str,
    valid: fn(&str) -> bool,
    expected: &str,
) -> Result<Option<BTreeSet<String>>, D::Error> {
    let values = Vec::<String>::deserialize(deserializer)?;
    let mut set = BTreeSet::new();
    for value in values {
        if !valid(&value) {
            return Err(serde::de::Error::custom(format!(
                "invalid permission {kind} `{value}`{expected}"
            )));
        }
        set.insert(value);
    }
    Ok(Some(set))
}

/// A directive or bridge name: a letter, then letters, digits, `_` or `-`.
fn valid_hyphenated(value: &str) -> bool {
    let mut bytes = value.bytes();
    matches!(bytes.next(), Some(c) if c.is_ascii_alphabetic())
        && bytes.all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

fn valid_directive(value: &str) -> bool {
    value == "*" || valid_hyphenated(value)
}

fn valid_relation(value: &str) -> bool {
    value == "*" || crate::ident::is_name(value)
}

fn valid_state_path(value: &str, require_dot: bool) -> bool {
    let mut count = 0usize;
    for segment in value.split('.') {
        if !crate::ident::is_name(segment) {
            return false;
        }
        count += 1;
    }
    !require_dot || count >= 2
}

fn valid_state_pattern(value: &str) -> bool {
    if value == "*" {
        return true;
    }
    match value.strip_suffix(".*") {
        Some(prefix) => valid_state_path(prefix, false),
        None => valid_state_path(value, true),
    }
}

fn valid_bridge(value: &str) -> bool {
    if value == "*" {
        return true;
    }
    let Some((service, operation)) = value.split_once('/') else {
        return false;
    };
    !operation.contains('/') && valid_hyphenated(service) && valid_hyphenated(operation)
}

impl PermissionSet {
    fn normalized(mut self) -> Self {
        normalize_wildcard(&mut self.directives);
        normalize_wildcard(&mut self.state_writes);
        normalize_wildcard(&mut self.fact_writes);
        normalize_wildcard(&mut self.bridges);
        normalize_wildcard(&mut self.kinds);
        if self.rewards == Some(true) {
            self.rewards = None;
        }
        if self.quests == Some(true) {
            self.quests = None;
        }
        self
    }

    fn is_unrestricted(&self) -> bool {
        set_is_unrestricted(&self.directives)
            && set_is_unrestricted(&self.state_writes)
            && set_is_unrestricted(&self.fact_writes)
            && set_is_unrestricted(&self.bridges)
            && set_is_unrestricted(&self.kinds)
            && self.rewards != Some(false)
            && self.quests != Some(false)
    }
}

fn normalize_wildcard(set: &mut Option<BTreeSet<String>>) {
    if set.as_ref().is_some_and(|values| values.contains("*")) {
        *set = None;
    }
}

fn set_is_unrestricted(set: &Option<BTreeSet<String>>) -> bool {
    set.as_ref().is_none_or(|values| values.contains("*"))
}

/// Effective permissions represented as a conjunction of retained layers.
///
/// Keeping the layers avoids unsound attempts to intersect wildcard path
/// patterns. A candidate is allowed only when every layer allows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    pub layers: Vec<PermissionSet>,
}

impl Permissions {
    pub fn is_unrestricted(&self) -> bool {
        self.layers.iter().all(PermissionSet::is_unrestricted)
    }

    pub fn allows_directive(&self, name: &str) -> bool {
        self.layers
            .iter()
            .all(|layer| allows_exact(&layer.directives, name))
    }

    pub fn allows_state_write(&self, path: &str) -> bool {
        self.layers
            .iter()
            .all(|layer| allows_state(&layer.state_writes, path))
    }

    pub fn allows_fact_write(&self, relation: &str) -> bool {
        self.layers
            .iter()
            .all(|layer| allows_exact(&layer.fact_writes, relation))
    }

    pub fn allows_bridge(&self, service: &str, operation: &str) -> bool {
        self.layers.iter().all(|layer| {
            layer.bridges.as_ref().is_none_or(|allowed| {
                allowed.contains("*")
                    || allowed.iter().any(|candidate| {
                        candidate
                            .split_once('/')
                            .is_some_and(|(s, o)| s == service && o == operation)
                    })
            })
        })
    }

    pub fn allows_rewards(&self) -> bool {
        self.layers.iter().all(|layer| layer.rewards != Some(false))
    }

    pub fn allows_quests(&self) -> bool {
        self.layers.iter().all(|layer| layer.quests != Some(false))
    }

    /// Whether a document of `kind` ([`DOCUMENT_KINDS`]) is allowed.
    pub fn allows_kind(&self, kind: &str) -> bool {
        self.layers
            .iter()
            .all(|layer| allows_exact(&layer.kinds, kind))
    }

    /// Add every restrictive layer in `other` to this conjunction.
    pub fn restrict(&mut self, other: &Permissions) {
        for layer in &mut self.layers {
            *layer = std::mem::take(layer).normalized();
        }
        self.layers.retain(|layer| !layer.is_unrestricted());
        self.layers.extend(
            other
                .layers
                .iter()
                .cloned()
                .map(PermissionSet::normalized)
                .filter(|layer| !layer.is_unrestricted()),
        );
    }

    pub(crate) fn normalized(&self) -> Self {
        let mut normalized = Self::default();
        normalized.restrict(self);
        normalized
    }

    pub(crate) fn push(&mut self, layer: PermissionSet) {
        let layer = layer.normalized();
        if !layer.is_unrestricted() {
            self.layers.push(layer);
        }
    }
}

fn allows_exact(set: &Option<BTreeSet<String>>, candidate: &str) -> bool {
    set.as_ref()
        .is_none_or(|allowed| allowed.contains("*") || allowed.contains(candidate))
}

fn allows_state(set: &Option<BTreeSet<String>>, path: &str) -> bool {
    set.as_ref().is_none_or(|allowed| {
        allowed.contains("*")
            || allowed.iter().any(|pattern| {
                if let Some(prefix) = pattern.strip_suffix(".*") {
                    path.len() > prefix.len()
                        && path.starts_with(prefix)
                        && path.as_bytes().get(prefix.len()) == Some(&b'.')
                } else {
                    pattern == path
                }
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(yaml: &str) -> PermissionSet {
        yaml_serde::from_str(yaml).unwrap()
    }

    #[test]
    fn absent_and_wildcard_fields_are_unrestricted() {
        assert!(Permissions::default().is_unrestricted());
        let mut permissions = Permissions::default();
        permissions.push(parse(
            "directives: ['*']\nstateWrites: ['*', scene.dialogue]\nrewards: true\n",
        ));
        assert!(permissions.is_unrestricted());
        assert!(permissions.allows_directive("anything"));
        assert!(permissions.allows_state_write("scene.anything"));
        assert!(permissions.allows_rewards());
    }

    #[test]
    fn explicit_empty_set_denies_its_category() {
        let mut permissions = Permissions::default();
        permissions.push(parse("directives: []\nfactWrites: []\nbridges: []\n"));
        assert!(!permissions.allows_directive("bg"));
        assert!(!permissions.allows_fact_write("foundClue"));
        assert!(!permissions.allows_bridge("dialogue", "respond"));
        assert!(permissions.allows_state_write("scene.line"));
    }

    #[test]
    fn exact_wildcard_and_descendant_state_patterns_match() {
        let mut permissions = Permissions::default();
        permissions.push(parse(
            "directives: [camera, use]\nstateWrites: [scene.line, scene.dialogue.*]\nfactWrites: [foundClue]\nbridges: [dialogue/respond]\n",
        ));
        assert!(permissions.allows_directive("camera"));
        assert!(!permissions.allows_directive("bg"));
        assert!(permissions.allows_state_write("scene.line"));
        assert!(permissions.allows_state_write("scene.dialogue.current"));
        assert!(!permissions.allows_state_write("scene.dialogue"));
        assert!(!permissions.allows_state_write("scene.dialogueOther.current"));
        assert!(permissions.allows_fact_write("foundClue"));
        assert!(!permissions.allows_fact_write("other"));
        assert!(permissions.allows_bridge("dialogue", "respond"));
        assert!(!permissions.allows_bridge("dialogue", "other"));
    }

    #[test]
    fn malformed_unknown_and_null_permission_config_is_rejected() {
        for yaml in [
            "directive: [bg]",
            "directives: null",
            "rewards: null",
            "directives: bg",
            "directives: ['::bg']",
            "stateWrites: [scene]",
            "stateWrites: [scene.*.value]",
            "factWrites: [found.clue]",
            "factWrites: [-found]",
            "bridges: [dialogue.respond]",
            "bridges: [dialogue/respond/extra]",
        ] {
            assert!(
                yaml_serde::from_str::<PermissionSet>(yaml).is_err(),
                "must reject {yaml:?}"
            );
        }
    }

    #[test]
    fn serialized_permission_names_are_camel_case_and_sets_are_sorted() {
        let set = parse("stateWrites: [scene.z, scene.a]\nfactWrites: [zRelation, aRelation]\n");
        let json = serde_json::to_value(&set).unwrap();
        assert_eq!(
            json["stateWrites"],
            serde_json::json!(["scene.a", "scene.z"])
        );
        assert_eq!(
            json["factWrites"],
            serde_json::json!(["aRelation", "zRelation"])
        );
        assert!(json.get("state_writes").is_none());
    }

    #[test]
    fn kinds_conjoin_across_layers() {
        let mut permissions = Permissions::default();
        permissions.push(parse("kinds: [scene, screen]\n"));
        permissions.push(parse("kinds: [screen, quest]\n"));
        assert!(permissions.allows_kind("screen"));
        assert!(!permissions.allows_kind("scene"));
        assert!(!permissions.allows_kind("quest"));
        assert!(!permissions.allows_kind("lore"));
        assert!(
            permissions.allows_directive("bg"),
            "kinds restrict kinds only"
        );
        assert!(parse("kinds: ['*', scene]\n").is_unrestricted());
    }

    #[test]
    fn an_unknown_kind_is_rejected_with_the_kinds_that_exist() {
        let message = yaml_serde::from_str::<PermissionSet>("kinds: [screens]\n")
            .unwrap_err()
            .to_string();
        assert!(message.contains("`screens`"), "{message}");
        assert!(message.contains("scene, quest, lore, screen"), "{message}");
    }

    /// `capabilitySnapshot` hashes a layer's `Debug`, and the IR serializes
    /// the set: neither changes for a set that names no `kinds`.
    #[test]
    fn a_set_without_kinds_prints_and_serializes_as_before() {
        let set = parse("quests: false\n");
        assert_eq!(
            format!("{set:?}"),
            "PermissionSet { directives: None, state_writes: None, fact_writes: None, \
             bridges: None, rewards: None, quests: Some(false) }"
        );
        assert_eq!(
            serde_json::to_value(&set).unwrap(),
            serde_json::json!({ "quests": false })
        );
    }
}
