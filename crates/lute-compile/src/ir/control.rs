//! Records of the control family: choice, hub, match, jump, end, barrier.

use std::collections::BTreeMap;

use serde::Serialize;

use lute_ir::CelPair;

use super::{Placeholder, Stamp};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceCmd {
    pub position: String,
    pub branch_id: String,
    pub selection_key: String,
    pub options: Vec<ChoiceOption>,
    pub converge: String,
    /// dsl 0.11.0: the choice-situation sentence for the UI. Absent unless
    /// authored (skip-if-empty, matching `ChoiceOption::when`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// dsl 0.47.0 §3.1: the prompt's lineId, `{prefix}.{branchId}.prompt`
    /// (the prefix its options' lineIds use). Present exactly when `prompt`
    /// is, so a prompt-less record is byte-identical.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_line_id: Option<String>,
    /// dsl 0.47.0 §3.1: merged locale texts for `prompt`, locale tag →
    /// translated prompt, keyed on `promptLineId`. See `LineCmd::texts`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub prompt_texts: BTreeMap<String, String>,
    /// dsl 0.52.0 §6.2: `{{…}}` interpolations in `prompt`, built as an
    /// option's `placeholders` are. Absent when the prompt has none, so
    /// every marker-less record is byte-identical.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prompt_placeholders: Vec<Placeholder>,
    /// dsl 0.11.0: the countdown, in whole seconds (dsl 0.37.0 §5.3
    /// `timeout`). Absent unless authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u32>,
    /// dsl 0.40.0 §2.1: the direct option selected when the countdown expires.
    /// It is serialized only with `timeout`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(flatten)]
    pub stamp: Stamp,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceOption {
    pub id: String,
    pub text: String,
    pub line_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<CelPair>,
    pub target: String,
    /// IR A3: `{{…}}` interpolations in `text`, in left-to-right order. Absent
    /// when the text has none (skip-if-empty). The text stays verbatim.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub placeholders: Vec<Placeholder>,
    /// Merged locale texts (dsl 0.8.0 §7), locale tag → translated option
    /// text, keyed on this option's `lineId`. See `LineCmd::texts`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    /// 0.50.0 §3.5: the plugin stamps the `<choice>` authors (`on:` naming
    /// `choice`), typed by their declarations. Absent when it authors none,
    /// so an option without stamps is byte-identical to 0.49. Serialized
    /// last.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub stamps: BTreeMap<String, serde_json::Value>,
}

/// `<hub>` (§7.3.2, IR A2): structurally a `choice` plus revisit flags. The
/// hub record is the loop head; re-presentation is a RUNTIME property of the
/// `hub` kind, so no backward jump is emitted (D2/§3.2).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubCmd {
    pub position: String,
    pub id: String,
    pub selection_key: String,
    pub options: Vec<HubOption>,
    pub converge: String,
    /// dsl 0.23.0 §4: the prompt line shown with the hub's options. Absent
    /// unless authored, so every other hub record is byte-identical.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// dsl 0.47.0 §3.1: the prompt's lineId, `{prefix}.{hubId}.prompt`.
    /// Present exactly when `prompt` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_line_id: Option<String>,
    /// dsl 0.47.0 §3.1: merged locale texts for `prompt`, keyed on
    /// `promptLineId`. See `LineCmd::texts`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub prompt_texts: BTreeMap<String, String>,
    /// dsl 0.52.0 §6.2: `{{…}}` interpolations in `prompt`, built as an
    /// option's `placeholders` are. Absent when the prompt has none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prompt_placeholders: Vec<Placeholder>,
    /// dsl 0.28.0 §5: the start of the hub's `<return>` segment — run each
    /// time a non-`exit` option's segment ends, before the hub is judged
    /// and presented again. It is a segment boundary like an option
    /// target. Absent unless authored, so every other hub record is
    /// byte-identical.
    #[serde(rename = "return", skip_serializing_if = "Option::is_none")]
    pub on_return: Option<String>,
    #[serde(flatten)]
    pub stamp: Stamp,
}

/// One `<hub>` option: a `<choice>` option plus always-present `once`/`exit`
/// revisit flags. `when` is a single CEL slot object when the choice is guarded.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubOption {
    pub id: String,
    pub text: String,
    pub line_id: String,
    pub once: bool,
    pub exit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<CelPair>,
    pub target: String,
    /// IR A3: `{{…}}` interpolations in `text`, in left-to-right order. Absent
    /// when the text has none (skip-if-empty). The text stays verbatim.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub placeholders: Vec<Placeholder>,
    /// Merged locale texts (dsl 0.8.0 §7), locale tag → translated option
    /// text, keyed on this option's `lineId`. See `LineCmd::texts`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    /// 0.50.0 §3.5: the `<choice>`'s plugin stamps, as on
    /// [`ChoiceOption::stamps`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub stamps: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchCmd {
    pub position: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<CelPair>,
    pub arms: Vec<MatchArm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub otherwise: Option<String>,
    pub converge: String,
    #[serde(flatten)]
    pub stamp: Stamp,
}

#[derive(Clone, Debug, Serialize)]
pub struct MatchArm {
    /// The authored `is=` shorthand, when this arm came from that form.
    /// Unlike `test.authored`, this is semantic IR data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is: Option<String>,
    pub test: CelPair,
    pub target: String,
}

/// A `jump` record: an authored `::jump{to [max]}` or the converge jump of a
/// branch, match or hub arm.
#[derive(Clone, Debug, Serialize)]
pub struct JumpCmd {
    pub position: String,
    pub target: String,
    /// dsl 0.51.0 §3.6: a bounded backward jump's `max` — how many times it
    /// may be taken before control falls through (`lute.core.boundedJump/1`).
    /// Absent on every other jump, which stays byte-identical to 0.50.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<u8>,
    /// dsl 0.52.0 §5.2: how many hub option or `<return>` bodies a forward
    /// `::jump` leaves (`lute.core.hubLeave/1`): the runtime ends that many
    /// hub visits. Absent on every jump that stays in its range body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaves: Option<lute_check::next_labels::HubLeave>,
}

/// `::end{reason?}` (dsl 0.8.0 §5): terminate the walk at this record.
/// A NEW command kind, so an engine that does not implement 0.8 must refuse
/// the artifact rather than silently fall through (execution-model version
/// policy: an unknown `kind` is a hard error). `reason` is a free-form
/// author string the host may surface (`completed` / `error` / a custom
/// ending id); absent when unauthored.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndCmd {
    pub position: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(flatten)]
    pub stamp: Stamp,
}

#[derive(Clone, Debug, Serialize)]
pub struct BarrierCmd {
    pub position: String,
    pub timeline: u32,
    pub at: f64,
}
