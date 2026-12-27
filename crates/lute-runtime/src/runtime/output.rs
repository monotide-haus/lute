//! What the runtime answers: events, the pending await, rejections, query results.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use super::{EVENT_VERSION, Input, Seed};

/// An execution record or session-level notification.
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Event {
    #[serde(rename = "record")]
    Record { document: String, record: Json },
    #[serde(rename = "presentation")]
    Presentation {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occasion: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        beat: String,
        document: String,
        kind: String,
    },
    #[serde(rename = "presentationEnd")]
    PresentationEnd {
        beat: String,
        document: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    #[serde(rename = "quest")]
    Quest {
        document: String,
        commands: Vec<Json>,
    },
    #[serde(rename = "clock")]
    Clock {
        from: Json,
        to: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passed: Option<Json>,
    },
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Await {
    #[serde(rename = "awaitChoice")]
    Choice { request: u64, menu: MenuAwait },
    /// dsl 0.41.0 §5.5: a plugin call suspended for its bridge results.
    #[serde(rename = "awaitBridge")]
    Bridge {
        request: u64,
        tag: String,
        document: String,
        position: String,
        /// The call's attributes as the runtime executes it: the IR
        /// command's `fields`, `occasion.target` bound to the raise's
        /// member (`{}` when none).
        attrs: BTreeMap<String, Json>,
        /// 0.49.0 §3.1: the IR command's plugin stamps (its `stamps`
        /// object), beside and never merged into `attrs`; omitted when the
        /// command carries none.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        stamps: BTreeMap<String, Json>,
        /// Each result field content reads, with its declared type.
        results: BTreeMap<String, lute_manifest::types::Type>,
    },
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "ended")]
    Ended { reason: String },
    #[serde(rename = "halted")]
    Halted {
        kind: String,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        site: Option<String>,
    },
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuAwait {
    pub construct: String,
    pub id: String,
    pub document: String,
    pub position: String,
    pub presentation: usize,
    /// The prompt as rendered at this presentation (dsl 0.52.0 §6.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The prompt's translations, locale → rendered text (dsl 0.52.0 §6.3).
    #[serde(
        rename = "promptTexts",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub prompt_texts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    pub options: Vec<MenuOptionAwait>,
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuOptionAwait {
    pub id: String,
    /// The label as rendered at this presentation (dsl 0.52.0 §6.3).
    pub text: String,
    /// The label's translations, locale → rendered text (dsl 0.52.0 §6.3).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    pub verdict: String,
    pub exit: bool,
    pub once: bool,
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    #[serde(rename = "eventVersion")]
    pub event_version: String,
    pub events: Vec<Event>,
    #[serde(rename = "await")]
    pub await_: Await,
}

/// One line of the `--events` JSONL stream.
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StreamLine {
    Seed { seed: Seed, output: Output },
    Input { input: Input, output: Output },
    InputRejected { input: Input, rejected: Rejected },
    SeedRejected { seed: Seed, rejected: Rejected },
}

impl Output {
    pub(crate) fn new(events: Vec<Event>, await_: Await) -> Self {
        Self {
            event_version: EVENT_VERSION.into(),
            events,
            await_,
        }
    }
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rejected {
    pub code: String,
    pub message: String,
}

/// The answer of a read-only condition query, `evaluate` or `def`
/// (dsl 0.41.0 §5.1).
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Evaluation {
    /// The typed value: `bool`, `int`, `double`, `str` or `unknown` — never
    /// `error`, which is the rejection `E-RUNTIME-EVAL`.
    pub value: crate::Value,
    /// Why an `unknown` value is unknown, one reason per unresolved read;
    /// omitted for a decided value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<String>,
}

/// dsl 0.41.0 §5.2: the answer of the `gate` query — whether a
/// `raiseOccasion` of the occasion (for its target) with no writes would
/// pass the seam now.
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    /// The raise would be made.
    pub open: bool,
    /// Why the gate is undecided, one reason per unresolved read (as
    /// [`Evaluation::unresolved`]); omitted when it is decided.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<String>,
}
