//! Cross-cutting stamps flattened into records: timing, provenance, source.

use std::collections::BTreeMap;

use serde::Serialize;

/// Cross-cutting optional stamps (dsl 0.37.0 §5.2), flattened into every
/// stamped record: the nested `timing` object, injection provenance,
/// component source, and (0.49.0 §3.1) the nested `stamps` object of plugin
/// cross-cutting attrs.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stamp {
    /// Resolved blocking and timing; omitted when every member is absent.
    #[serde(skip_serializing_if = "Timing::is_empty")]
    pub timing: Timing,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<lute_check::Provenance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// The directive as authored — `::bg{location="hall"}`, a plugin
    /// `::portrait{…}` — for the record a directive lowered to. Not wire
    /// data: `lute play` prints it so its transcript reads like the source
    /// (0.23.1); the lowered record is what an engine consumes.
    #[serde(skip)]
    pub authored: Option<String>,
    /// Plugin-declared CROSS-CUTTING attrs (plugin 0.0.2 §14.1 `stampAttrs:`),
    /// serialized as ONE nested object `stamps` (0.49.0 §3.1), keyed by
    /// attribute name, LAST within the stamp and omitted when empty (a record
    /// without a plugin stamp keeps its 0.48.1 bytes). Nesting is what keeps
    /// a stamp named like one of its carrier's keys (`tag`, `speaker`,
    /// `text`, …) from writing that key twice. An engine reads each entry
    /// exactly like a directive `fields` entry — typed by the declaring
    /// plugin's `AttrDecl`, absent when unauthored.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub stamps: BTreeMap<String, serde_json::Value>,
}

/// A record's `timing` object (dsl 0.37.0 §5.2). `duration`, `delay`, and
/// `at` are seconds (finite, >= 0); `timeline` is the zero-based ordinal of
/// the `<timeline>` the record was emitted from — an ordinal, not seconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<u32>,
}

impl Timing {
    /// No member present — the whole `timing` object is omitted.
    pub fn is_empty(&self) -> bool {
        *self == Timing::default()
    }
}

/// `source { component }` on component-expanded records (§4.3, D8).
#[derive(Clone, Debug, Serialize)]
pub struct Source {
    pub component: String,
    /// Complete enclosing component scope, outermost first.
    #[serde(skip)]
    pub scope: String,
    /// False when one or more enclosing uses use the transitional positional
    /// fallback. This metadata is internal; line joins still expose the scope.
    #[serde(skip)]
    pub stable: bool,
}
