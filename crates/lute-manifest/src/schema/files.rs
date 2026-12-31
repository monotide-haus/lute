use super::SchemaError;
use super::directives::{AttrDecl, DirectiveDecl};
use super::vocabulary::{
    BridgeCapability, DefDecl, EventDecl, ProviderDecl, StateShape, StateTemplate,
};
use crate::types::{Literal, Type};
use serde::Deserialize;
// Every struct below that a plugin export file deserializes into denies
// unknown keys (dsl 0.24.0 T1-3): a typo'd key (`selct: all`) or a flow-map
// value split at a comma (`description: Pick one, the player picks one`
// yields a null-valued key `the player picks one`) is an `E-PLUGIN-PARSE`
// naming the key, never a silently defaulted field. The loader
// (`loader::parse_error_msg`) adds the did-you-mean / quoting hint.

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectivesFile {
    pub directives: Vec<DirectiveDecl>,
}

/// A `state/*.yaml` export file: `stateShapes:` and/or `stateTemplates:`.
/// At least one must be present (the loader rejects a file with neither).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateFile {
    #[serde(default, rename = "stateShapes")]
    pub state_shapes: Option<Vec<StateShape>>,
    #[serde(default, rename = "stateTemplates")]
    pub state_templates: Option<Vec<StateTemplate>>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProvidersFile {
    pub providers: Vec<ProviderDecl>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeFile {
    #[serde(rename = "bridgeCapabilities")]
    pub bridge: Vec<BridgeCapability>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefsFile {
    pub defs: Vec<DefDecl>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontmatterFile {
    pub frontmatter: Vec<FrontmatterDecl>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontmatterDecl {
    pub key: String,
    pub schema: Type,
}

/// One `enums:` entry. A bare sequence is shorthand for `{ members: […] }`
/// (dsl 0.9.0 D-D), so every pre-0.9.0 `enums.yaml` keeps parsing byte-for-byte.
/// The long form MAY carry `labels: { <member>: <display text> }` (dsl 0.24.0
/// §1) and `stops: […]` for the reserved `musicPlayback` domain; a non-string
/// label fails this deserialization. Deserialized through
/// shapes an enum takes rather than serde's "did not match any variant".
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "yaml_serde::Value")]
pub enum EnumDecl {
    Members(Vec<String>),
    Long {
        members: Vec<String>,
        #[serde(default)]
        default: Option<String>,
        #[serde(default)]
        exits: Vec<String>,
        #[serde(default)]
        stops: Vec<String>,
        #[serde(default)]
        labels: std::collections::BTreeMap<String, String>,
    },
}

impl TryFrom<yaml_serde::Value> for EnumDecl {
    type Error = SchemaError;

    fn try_from(v: yaml_serde::Value) -> Result<Self, SchemaError> {
        use yaml_serde::Value;
        const SHAPES: &str = "an enum is a list of members `[calm, tense]` or \
             `{ members: [calm, tense], default: calm, exits: [tense], stops: [stop], labels: { calm: Calm } }`";
        let untag = |mut value: Value| {
            while let Value::Tagged(tagged) = value {
                value = tagged.value;
            }
            value
        };
        let misshapen = || {
            SchemaError::Enum(format!(
                "is misshapen: `members:` and `exits:`/`stops:` list member names and `labels:` \
                 maps each member to its text; {SHAPES}"
            ))
        };
        let string_list = |value: Value| -> Result<Vec<String>, SchemaError> {
            match untag(value) {
                Value::Null => Ok(Vec::new()),
                Value::Sequence(items) => items
                    .into_iter()
                    .map(|item| match untag(item) {
                        Value::String(s) => Ok(s),
                        _ => Err(misshapen()),
                    })
                    .collect(),
                _ => Err(misshapen()),
            }
        };
        match v {
            Value::Sequence(items) => items
                .into_iter()
                .map(|item| match untag(item) {
                    Value::String(s) => Ok(s),
                    _ => Err(SchemaError::Enum(format!(
                        "lists something that is not a member name; {SHAPES}"
                    ))),
                })
                .collect::<Result<Vec<_>, _>>()
                .map(EnumDecl::Members),
            Value::Mapping(mut m) => {
                let keys = crate::entities::ENUM_LONG_FORM_KEYS;
                if let Some(key) = m
                    .keys()
                    .find(|k| !k.as_str().is_some_and(|k| keys.contains(&k)))
                {
                    let key = yaml_serde::to_string(key).unwrap_or_else(|_| String::new());
                    let key = key.trim();
                    return Err(SchemaError::Enum(format!(
                        "has no key `{key}`{}; {SHAPES}",
                        crate::suggest::did_you_mean(key, keys)
                    )));
                }
                let Some(raw_members) = m.remove("members") else {
                    return Err(SchemaError::Enum(format!("needs `members:`; {SHAPES}")));
                };
                let members = string_list(raw_members)?;
                let default = match m.remove("default") {
                    None | Some(Value::Null) => None,
                    Some(value) => match untag(value) {
                        Value::String(s) => Some(s),
                        _ => return Err(misshapen()),
                    },
                };
                let exits = match m.remove("exits") {
                    None => Vec::new(),
                    Some(value) => string_list(value)?,
                };
                let stops = match m.remove("stops") {
                    None => Vec::new(),
                    Some(value) => string_list(value)?,
                };
                let labels = match m.remove("labels").map(untag) {
                    None | Some(Value::Null) => std::collections::BTreeMap::new(),
                    Some(Value::Mapping(entries)) => entries
                        .into_iter()
                        .map(|(k, v)| match (untag(k), untag(v)) {
                            (Value::String(k), Value::String(v)) => Ok((k, v)),
                            _ => Err(misshapen()),
                        })
                        .collect::<Result<_, _>>()?,
                    Some(_) => return Err(misshapen()),
                };
                Ok(EnumDecl::Long {
                    members,
                    default,
                    exits,
                    stops,
                    labels,
                })
            }
            _ => Err(SchemaError::Enum(format!("is not an enum; {SHAPES}"))),
        }
    }
}

impl EnumDecl {
    /// The declared members, in order.
    pub fn members(&self) -> &[String] {
        match self {
            EnumDecl::Members(members) | EnumDecl::Long { members, .. } => members,
        }
    }

    /// Project into the shared [`crate::snapshot::Domain`] shape.
    pub fn into_domain(self) -> crate::snapshot::Domain {
        match self {
            EnumDecl::Members(members) => crate::snapshot::Domain {
                members,
                ..Default::default()
            },
            EnumDecl::Long {
                members,
                default,
                exits,
                stops,
                labels,
            } => crate::snapshot::Domain {
                members,
                open: false,
                default,
                exits,
                stops,
                labels,
            },
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnumsFile {
    pub enums: std::collections::BTreeMap<String, EnumDecl>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsFile {
    pub events: Vec<EventDecl>,
}

/// plugin §14.1 stamp-attribute declaration file (export
/// `stampAttrs/*.yaml`).
///
/// Each entry is a [`StampAttrEntry`]: the SAME name/required/type/default
/// surface a directive attr uses, plus the optional `on:` surface list
/// (0.50.0 §3.1). Without `on:` it is admissible on every directive with a
/// stamp carrier AND on content lines; with `on:` exactly on the named
/// surfaces. A stamp lowers into the IR record's stamp (`Stamp.stamps`,
/// serialized as the nested `stamps` object, 0.49.0 §3.1) instead of the
/// record's own fields. A name colliding with a reserved stamp key
/// (`at`/`duration`/`delay`/`wait`/`timeline`/`timing`/`provenance`/`source`)
/// is an assembly-time `E-PLUGIN-RESERVED-STAMP-ATTR` (plugin §14, Appendix
/// C4).
///
/// An unauthored stamp attr is NOT default-injected — absent means absent,
/// so a document that authors none produces a byte-identical artifact.
/// `required: true` needs `on:` (0.50.0 §3.2): a stamp required on every
/// record would make every directive illegal without it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StampAttrsFile {
    #[serde(rename = "stampAttrs")]
    pub stamp_attrs: Vec<StampAttrEntry>,
}

/// One `stampAttrs` entry as written: the [`AttrDecl`] fields repeated (serde
/// cannot combine `flatten` with `deny_unknown_fields`, and `on:` is not an
/// [`AttrDecl`] key, so a directive attribute with `on:` stays
/// `E-PLUGIN-KEY`) plus `on:`, kept as the raw YAML value so the loader can
/// word each fault of its shape (0.50.0 §3.2).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StampAttrEntry {
    pub name: String,
    #[serde(default)]
    pub required: bool,
    #[serde(rename = "type")]
    pub ty: Type,
    #[serde(default)]
    pub default: Option<Literal>,
    /// `Some(Null)` for an `on:` written without a value.
    #[serde(default, deserialize_with = "present")]
    pub on: Option<yaml_serde::Value>,
}

impl StampAttrEntry {
    /// The entry's [`AttrDecl`] and its raw `on:` value.
    pub fn into_parts(self) -> (AttrDecl, Option<yaml_serde::Value>) {
        (
            AttrDecl {
                name: self.name,
                required: self.required,
                ty: self.ty,
                default: self.default,
            },
            self.on,
        )
    }
}

/// A key that is present deserializes to `Some`, even when its value is
/// null; an absent key falls back to `#[serde(default)]`'s `None`.
fn present<'de, D>(d: D) -> Result<Option<yaml_serde::Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <yaml_serde::Value as Deserialize>::deserialize(d).map(Some)
}

/// plugin `lints/*.yaml` export file (lint-system design §6): a top-level
/// `lints:` sequence of [`crate::lint::LintRuleDecl`]. Mirrors
/// [`StampAttrsFile`]'s shape — the loader reads each file with the same
/// `read_kind` machinery, and a per-package duplicate id is caught by the
/// shared `merge_named` path (key = raw rule id).
///
/// Excluded from [`crate::snapshot::CapabilitySnapshot`] and
/// `capabilitySnapshot` by construction: neither ever references this
/// file (or [`crate::loader::LoadedPlugin::lints`]), so a plugin can add,
/// remove, or change lints without perturbing artifact identity.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintsFile {
    pub lints: Vec<crate::lint::LintRuleDecl>,
}
