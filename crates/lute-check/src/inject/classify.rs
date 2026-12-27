//! The staging meaning of a node: its record kind and resolved record fields.

use std::collections::BTreeMap;

use lute_manifest::schema::Lowering;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_syntax::ast::{AttrValue, Directive, Node};

/// A resolved declarative-lowering field. Only string and boolean record
/// fields are bindable; absent or malformed sources stay absent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedRecordField {
    String(String),
    Bool(bool),
}

impl ResolvedRecordField {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            Self::Bool(_) => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::String(_) => None,
        }
    }
}

pub type ResolvedRecordFields = BTreeMap<String, ResolvedRecordField>;

/// Resolve a declarative lowering's `fromAttr`/literal fields. This is shared
/// by the compiler's record construction and the staging reducer's view, so
/// stage state cannot drift from the emitted artifact.
pub fn resolve_record_fields(
    record: &str,
    fields: &yaml_serde::Value,
    directive: &Directive,
) -> ResolvedRecordFields {
    let Some(table) = lute_manifest::validate::lower_record_fields(record) else {
        return BTreeMap::new();
    };
    let yaml_serde::Value::Mapping(map) = fields else {
        return BTreeMap::new();
    };
    let mut resolved = BTreeMap::new();
    for (key, source) in map {
        let Some(target) = key.as_str() else { continue };
        let Some((_, kind)) = table.iter().find(|(name, _)| *name == target) else {
            continue;
        };
        let value = if let Some(attr_name) = source.get("fromAttr").and_then(|value| value.as_str())
        {
            directive
                .attrs
                .iter()
                .find(|attr| attr.key == attr_name)
                .and_then(|attr| match kind {
                    lute_manifest::validate::LowerFieldKind::Str => {
                        Some(ResolvedRecordField::String(attr_value_string(&attr.value)?))
                    }
                    lute_manifest::validate::LowerFieldKind::Bool => {
                        Some(ResolvedRecordField::Bool(attr.value.flag()?))
                    }
                })
        } else {
            match (kind, source) {
                (
                    lute_manifest::validate::LowerFieldKind::Str,
                    yaml_serde::Value::String(value),
                ) => Some(ResolvedRecordField::String(value.clone())),
                (lute_manifest::validate::LowerFieldKind::Bool, yaml_serde::Value::Bool(value)) => {
                    Some(ResolvedRecordField::Bool(*value))
                }
                _ => None,
            }
        };
        if let Some(value) = value {
            resolved.insert(target.to_string(), value);
        }
    }
    resolved
}

/// The staging meaning of one AST node. `core` distinguishes the core lowering
/// rules (notably actor exits by the action domain) from plugin record fields
/// (actor exits by the resolved `exit` field).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageKind {
    Actor {
        fields: ResolvedRecordFields,
        core: bool,
    },
    Bg {
        fields: ResolvedRecordFields,
        core: bool,
    },
    Music {
        fields: ResolvedRecordFields,
        core: bool,
    },
    Clear,
    Other,
}

impl StageKind {
    pub fn is_actor(&self) -> bool {
        matches!(self, Self::Actor { .. })
    }
}

/// Classify a directive by the record it lowers to, including resolved plugin
/// fields. Builtin hooks are expected to have been canonicalized to core tags.
pub fn classify_node(node: &Node, snapshot: &CapabilitySnapshot) -> StageKind {
    let Node::Directive(directive) = node else {
        return StageKind::Other;
    };
    let tag = match snapshot.directive(&directive.tag).map(|decl| &decl.lower) {
        Some(Lowering::Builtin { name, .. }) => {
            crate::builtin_lowering::core_tag(name).unwrap_or(directive.tag.as_str())
        }
        _ => directive.tag.as_str(),
    };
    match tag {
        lute_manifest::core::ACTOR_DIRECTIVE => StageKind::Actor {
            fields: core_fields(directive, &["character", "anchor", "action", "emotion"]),
            core: true,
        },
        "bg" => StageKind::Bg {
            fields: core_fields(directive, &["location", "assetId"]),
            core: true,
        },
        "music" => StageKind::Music {
            fields: core_fields(directive, &["mood", "playback"]),
            core: true,
        },
        lute_manifest::core::CLEAR_DIRECTIVE => StageKind::Clear,
        _ => match snapshot.directive(&directive.tag).map(|decl| &decl.lower) {
            Some(Lowering::Record { record, fields }) => {
                let fields = resolve_record_fields(record, fields, directive);
                match record.as_str() {
                    "actor" => StageKind::Actor {
                        fields,
                        core: false,
                    },
                    "bg" => StageKind::Bg {
                        fields,
                        core: false,
                    },
                    "music" => StageKind::Music {
                        fields,
                        core: false,
                    },
                    _ => StageKind::Other,
                }
            }
            _ => StageKind::Other,
        },
    }
}

fn core_fields(directive: &Directive, names: &[&str]) -> ResolvedRecordFields {
    names
        .iter()
        .filter_map(|name| {
            directive
                .attrs
                .iter()
                .find(|attr| attr.key == *name)
                .and_then(|attr| {
                    attr_value_string(&attr.value)
                        .map(ResolvedRecordField::String)
                        .or_else(|| attr.value.flag().map(ResolvedRecordField::Bool))
                })
                .map(|value| ((*name).to_string(), value))
        })
        .collect()
}

fn attr_value_string(value: &AttrValue) -> Option<String> {
    match value {
        AttrValue::Str(value) => Some(value.clone()),
        AttrValue::Ref(slot) => Some(slot.raw.clone()),
        AttrValue::BoolTrue => Some("true".to_string()),
    }
}
