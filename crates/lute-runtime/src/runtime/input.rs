//! The host's inputs and the initial world seed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::session::Pick as SessionPick;

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateWrite {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<f64>,
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WritesInput {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state: Vec<StateWrite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retract: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accept: Vec<String>,
}
impl WritesInput {
    pub(crate) fn is_empty(&self) -> bool {
        self.state.is_empty()
            && self.facts.is_empty()
            && self.retract.is_empty()
            && self.accept.is_empty()
    }
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PickInput {
    Pass(String),
    Beat { beat: String },
}

impl PickInput {
    pub(crate) fn session(&self) -> Result<SessionPick, String> {
        match self {
            PickInput::Pass(s) if s == "pass" => Ok(SessionPick::Pass),
            PickInput::Beat { beat } => Ok(SessionPick::Beat(beat.clone())),
            PickInput::Pass(s) => Err(format!("pick must be `pass`, not `{s}`")),
        }
    }
}

/// The seven inputs in §5.1.
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Input {
    #[serde(rename = "raiseOccasion")]
    RaiseOccasion {
        occasion: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        payload: BTreeMap<String, Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pick: Option<PickInput>,
        #[serde(default, skip_serializing_if = "WritesInput::is_empty")]
        writes: WritesInput,
    },
    #[serde(rename = "timeout")]
    Timeout { request: u64 },
    #[serde(rename = "choose")]
    Choose { request: u64, option: String },
    /// dsl 0.41.0 §5.3: the answer to the pending `awaitBridge` — the
    /// result `fields` content reads, and the host's own `writes`, applied
    /// at the call after its declared effects.
    #[serde(rename = "bridgeResult")]
    BridgeResult {
        request: u64,
        fields: BTreeMap<String, Json>,
        #[serde(default, skip_serializing_if = "WritesInput::is_empty")]
        writes: WritesInput,
    },
    #[serde(rename = "advanceClock")]
    AdvanceClock {
        by: AdvanceBy,
        #[serde(default, skip_serializing_if = "WritesInput::is_empty")]
        writes: WritesInput,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pick: Option<PickInput>,
    },
    #[serde(rename = "hostWrite")]
    HostWrite { writes: WritesInput },
    #[serde(rename = "worldEvent")]
    WorldEvent { name: String },
    #[serde(rename = "newRun")]
    NewRun {
        #[serde(default, skip_serializing_if = "WritesInput::is_empty")]
        writes: WritesInput,
    },
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AdvanceBy {
    Named(String),
    Slots(u32),
    ToSlot { to: String },
    To { to: ClockPosition },
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClockPosition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekday: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

/// The initial world seed (§5.1).
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state: Vec<StateWrite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<String>,
    #[serde(default = "default_true")]
    pub derive: bool,
    #[serde(default, skip_serializing_if = "SaveInput::is_empty")]
    pub save: SaveInput,
}
impl Default for Seed {
    fn default() -> Self {
        Self {
            state: Vec::new(),
            facts: Vec::new(),
            derive: true,
            save: SaveInput::default(),
        }
    }
}

fn default_true() -> bool {
    true
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveInput {
    #[serde(default)]
    pub visited: Vec<String>,
    #[serde(default)]
    pub presented: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub quests: BTreeMap<String, String>,
    #[serde(default)]
    #[serde(rename = "questInstances")]
    pub quest_instances: BTreeMap<String, u64>,
    #[serde(default)]
    #[serde(rename = "entriesRead")]
    pub entries_read: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    #[serde(rename = "questFacts")]
    pub quest_facts: BTreeMap<String, Vec<String>>,
}
impl SaveInput {
    fn is_empty(&self) -> bool {
        self.visited.is_empty()
            && self.presented.is_empty()
            && self.quests.is_empty()
            && self.quest_instances.is_empty()
            && self.entries_read.is_empty()
            && self.quest_facts.is_empty()
    }
}
