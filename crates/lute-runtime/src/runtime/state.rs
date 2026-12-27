//! The resumable state and its serialized snapshot.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::session::World;

use super::{Await, EVENT_VERSION, Input, Rejected, WritesInput, reject};

mod arc_world {
    use super::{Arc, Deserialize, Serialize};
    pub fn serialize<S: serde::Serializer>(
        v: &Arc<crate::session::World>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        v.as_ref().serialize(s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Arc<crate::session::World>, D::Error> {
        Ok(Arc::new(crate::session::World::deserialize(d)?))
    }
}

/// A serialized, resumable runtime state.
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    #[serde(rename = "snapshotVersion")]
    pub snapshot_version: String,
    pub project: String,
    #[serde(rename = "await")]
    pub await_: Await,
    pub request: u64,
    #[serde(with = "arc_world")]
    #[cfg_attr(feature = "json-schema", schemars(with = "crate::session::World"))]
    pub world: Arc<World>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation: Option<Continuation>,
}

/// A typed JSON input accepted by [`Snapshot::from_json`].
pub trait SnapshotJsonInput {
    fn into_json(self) -> Result<Json, Rejected>;
}

impl SnapshotJsonInput for Json {
    fn into_json(self) -> Result<Json, Rejected> {
        Ok(self)
    }
}

impl SnapshotJsonInput for &str {
    fn into_json(self) -> Result<Json, Rejected> {
        serde_json::from_str(self).map_err(|e| reject("E-RUNTIME-SNAPSHOT-VERSION", e.to_string()))
    }
}

impl SnapshotJsonInput for String {
    fn into_json(self) -> Result<Json, Rejected> {
        self.as_str().into_json()
    }
}

impl Snapshot {
    /// Decode a snapshot while preserving the version rejection semantics.
    pub fn from_json<T: SnapshotJsonInput>(value: T) -> Result<Self, Rejected> {
        let value = value.into_json()?;
        let version = value
            .get("snapshotVersion")
            .and_then(Json::as_str)
            .ok_or_else(|| reject("E-RUNTIME-SNAPSHOT-VERSION", "snapshotVersion is missing"))?;
        let major_minor = |s: &str| s.split('.').take(2).collect::<Vec<_>>().join(".");
        if major_minor(version) != major_minor(EVENT_VERSION) {
            return Err(reject(
                "E-RUNTIME-SNAPSHOT-VERSION",
                format!("snapshot version {version} is not {EVENT_VERSION}'s major.minor"),
            ));
        }
        serde_json::from_value(value).map_err(|e| {
            reject(
                "E-RUNTIME-SNAPSHOT-VERSION",
                format!("invalid snapshot: {e}"),
            )
        })
    }
}

/// A resumable runtime state.
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    #[cfg_attr(feature = "json-schema", schemars(with = "crate::session::World"))]
    #[serde(with = "arc_world")]
    pub world: Arc<World>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation: Option<Continuation>,
    pub request: u64,
    pub phase: Phase,
}

impl State {
    /// What the state waits for: the pending await of a suspended input,
    /// else `idle`, `ended` or `halted` by its phase.
    pub fn current_await(&self) -> Await {
        if let Some(c) = &self.continuation {
            return c.pending.clone();
        }
        match &self.phase {
            Phase::Idle => Await::Idle,
            Phase::Ended => Await::Ended {
                reason: "terminal".into(),
            },
            Phase::Halted { kind, message } => Await::Halted {
                kind: kind.clone(),
                message: message.clone(),
                site: None,
            },
        }
    }
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Continuation {
    #[cfg_attr(feature = "json-schema", schemars(with = "crate::session::World"))]
    #[serde(with = "arc_world")]
    pub before: Arc<World>,
    pub input: Input,
    pub(crate) answers: Vec<Answer>,
    pub pending: Await,
    pub(crate) delivered: usize,
    /// The stage at the pending await; the `world` of a suspended state is
    /// the world before its input (dsl 0.40.0 §4.2).
    pub stage: crate::Stage,
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Ended,
    Halted { kind: String, message: String },
}

#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Answer {
    Choice {
        id: String,
        option: String,
    },
    Bridge {
        tag: String,
        fields: BTreeMap<String, Json>,
        /// dsl 0.41.0 §5.3: the host's writes with the answer, re-applied
        /// on replay.
        #[serde(default, skip_serializing_if = "WritesInput::is_empty")]
        writes: WritesInput,
    },
}
