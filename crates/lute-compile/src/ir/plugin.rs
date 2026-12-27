//! The plugin-directive record and what its effects resolve to.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{Placeholder, Stamp};

/// A resolved plugin state-write binding (IR A12): where a bridge result /
/// increment / literal lands, with `fromAttr` templates already substituted at
/// compile time. The runtime applies these to its state store after the bridge
/// call — no manifest lookup, no per-plugin knowledge.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effect {
    /// Fully-resolved dotted state path (scope + segments, `fromAttr` substituted),
    /// e.g. `scene.serve.debut.rank`.
    pub path: String,
    pub from: EffectSource,
}

/// The origin of an [`Effect`]'s value.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum EffectSource {
    /// `{ "bridgeResult": "<key>" }` — read the named key off the bridge result.
    BridgeResult {
        #[serde(rename = "bridgeResult")]
        bridge_result: String,
    },
    /// `{ "op": "increment", "by": 1 }` — a state mutation; `by` is integral-collapsed.
    Op { op: String, by: serde_json::Value },
    /// A bare literal value (scalar/array/object), integral-collapsed.
    Literal(serde_json::Value),
}

/// dsl 0.27.0 §4: one fact a plugin call's declared `effects.asserts` /
/// `retracts` writes, `@attr`s already substituted — the `relation` + `args`
/// shape of an [`AssertCmd`](super::AssertCmd) / [`RetractCmd`](super::RetractCmd) (`"_"` a retract wildcard).
#[derive(Clone, Debug, Serialize)]
pub struct FactRecord {
    pub relation: String,
    pub args: Vec<String>,
}

/// 0.51.0 §4.6 (#170): one occasion a plugin call or a granted reward
/// declares the host raises (`effects.raises`), resolved at compile: an
/// `@attr` bound to the attribute's compiled value (its declared `default:`
/// when omitted), a domain prefix applied (`scene.chapter2`). `target` is
/// omitted for an untargeted occasion; a value reading `occasion.target`
/// keeps the reference, prefix applied (`scene.occasion.target`), and is
/// marked `dynamic: true` — the runtime binds a dynamic target only.
/// Descriptive: the runtime raises nothing.
#[derive(Clone, Debug, Serialize)]
pub struct RaiseRecord {
    pub occasion: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dynamic: bool,
}

impl From<lute_check::raises::WireRaise> for RaiseRecord {
    fn from(r: lute_check::raises::WireRaise) -> Self {
        RaiseRecord {
            occasion: r.occasion,
            target: r.target,
            dynamic: r.dynamic,
        }
    }
}

/// Plugin-directive passthrough (plan spec-gap note 1): `kind: "plugin"`,
/// the authored tag, and its attrs typed via the manifest `AttrDecl`s.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCmd {
    pub position: String,
    pub tag: String,
    /// Owning plugin id for a resolved plugin directive. Core and unknown
    /// directives omit this field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    pub fields: BTreeMap<String, serde_json::Value>,
    /// IR A12: resolved plugin state-write bindings from the manifest directive's
    /// `effects.writes`. Absent when the directive declares none (skip-if-empty).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    /// dsl 0.27.0 §4: the facts the call retracts, applied after `effects`
    /// (skip-if-empty, appended: an artifact without them is byte-identical).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retracts: Vec<FactRecord>,
    /// dsl 0.27.0 §4: the facts the call asserts, applied after `retracts`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asserts: Vec<FactRecord>,
    /// 0.51.0 §5.4: each `text` attribute's localization, keyed by attribute
    /// name (skip-if-empty: a directive without `text` attributes is
    /// byte-identical). Descriptive, no semantic id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub localized: BTreeMap<String, LocalizedText>,
    #[serde(flatten)]
    pub stamp: Stamp,
    /// 0.51.0 §4.6: the occasions the call's `effects.raises` names, in list
    /// order (skip-if-empty, appended last: an artifact without them is
    /// byte-identical).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub raises: Vec<RaiseRecord>,
    /// 0.51.0 §5.3: where the call's directive text identity comes from —
    /// its authored `code` and its source position — for the addressing
    /// pass. Never serialized: the code reaches the artifact only inside
    /// `localized.<attr>.lineId`.
    #[serde(skip)]
    pub text_identity: Option<TextIdentity>,
}

/// 0.51.0 §5.4: one `text` attribute's localization. `fields.<attr>` keeps
/// the source-language string, `{{…}}` markers as authored.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalizedText {
    /// `{prefix}~{tag}~{code}~{attr}`, outside the `lineId` template.
    pub line_id: String,
    /// The value's `{{…}}` interpolations, as an option label's.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub placeholders: Vec<Placeholder>,
    /// Translations by locale, filled by the locale merge.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
}

/// 0.51.0 §5.3: the identity inputs of a call with `text` attributes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextIdentity {
    /// The authored `code`, trimmed; `None` when the call is untagged.
    pub code: Option<String>,
    /// The call's source byte offset: an untagged call's back-filled code
    /// follows source order, as `lute tag` writes it.
    pub at: usize,
}
