//! The host-facing, resumable runtime API (scenario DSL 0.38.0 §§3, 5–9).
//!
//! A suspended input is resumed by replaying the input from its pre-input
//! world with the answers already supplied.  This deliberately keeps the
//! execution engine and the public state model independent of any host UI.

use std::sync::Arc;

use serde_json::Value as Json;

use crate::index::Bundle;
use crate::session::ExecProject;

mod input;
mod output;
mod query;
mod replay;
mod state;
mod step;
mod writes;

pub use input::{
    AdvanceBy, ClockPosition, Input, PickInput, SaveInput, Seed, StateWrite, WritesInput,
};
pub use output::{
    Await, Evaluation, Event, Gate, MenuAwait, MenuOptionAwait, Output, Rejected, StreamLine,
};
pub(crate) use state::Answer;
pub use state::{Continuation, Phase, Snapshot, SnapshotJsonInput, State};
pub use writes::{HostWriteError, resolve_bridge_writes};

/// The event contract version outputs and snapshots are stamped with.
pub const EVENT_VERSION: &str = "0.55.0";
/// The execution IR version this runtime executes (major.minor gate).
pub const IR_VERSION: &str = "0.55.0";

/// The loaded executable project and its host-facing operations.
#[derive(Debug)]
pub struct Runtime {
    project: Arc<ExecProject>,
    /// The bundle's identity (spec 0.38.0 §7.2), what snapshots carry.
    fingerprint: String,
}

impl Runtime {
    /// The stable identity of the loaded executable bundle.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn project(&self) -> &ExecProject {
        &self.project
    }

    /// Load a whole-project `lute compile` bundle (spec 0.38.0 §4.1). Rejected with
    /// `E-RUNTIME-IR-VERSION` when the index or an artifact is stamped with
    /// another IR major.minor than [`IR_VERSION`], when a command has a
    /// `kind` this runtime does not execute, when the bundle does not
    /// decode, or when a document is malformed (a loop that can cycle,
    /// dsl 0.51.0 §3.7; a `dynamic` raise that is not its occasion's
    /// `occasion.target` reference, §4.6).
    pub fn load(bundle: Bundle) -> Result<Self, Rejected> {
        let ir_line = |v: &str| v.split('.').take(2).collect::<Vec<_>>().join(".");
        let stamps = std::iter::once(("project.index.json", &bundle.index))
            .chain(bundle.artifacts.iter().map(|(path, a)| (path.as_str(), a)));
        for (path, json) in stamps {
            let stamp = json.get("irVersion").and_then(Json::as_str).unwrap_or("");
            if ir_line(stamp) != ir_line(IR_VERSION) {
                return Err(reject(
                    "E-RUNTIME-IR-VERSION",
                    format!(
                        "{path} is IR `{stamp}`; this runtime executes IR {}.x",
                        ir_line(IR_VERSION)
                    ),
                ));
            }
        }
        let fingerprint = crate::snapshot::fingerprint(&bundle.index, &bundle.artifacts);
        let project = ExecProject::load(bundle)
            .map_err(|(_, messages)| reject("E-RUNTIME-IR-VERSION", messages.join("; ")))?;
        for (path, code) in &project.codes {
            if let Some(kind) = code
                .commands
                .iter()
                .map(|c| c.get("kind").and_then(Json::as_str).unwrap_or(""))
                .find(|kind| !crate::machine::COMMAND_KINDS.contains(kind))
            {
                return Err(reject(
                    "E-RUNTIME-IR-VERSION",
                    format!("{path}: command kind `{kind}` is not one this runtime executes"),
                ));
            }
        }
        Ok(Self {
            project: Arc::new(project),
            fingerprint,
        })
    }

    /// The snapshot of `state` (spec §7.2): `await` is the state's current
    /// await — the pending choice or bridge, or `idle` / `ended` / `halted`.
    pub fn snapshot(&self, state: &State) -> Snapshot {
        Snapshot {
            snapshot_version: EVENT_VERSION.into(),
            project: self.fingerprint.clone(),
            await_: state.current_await(),
            request: state.request,
            world: Arc::clone(&state.world),
            continuation: state.continuation.clone(),
        }
    }

    /// Restore a typed snapshot taken by this bundle and contract minor.
    pub fn restore(&self, snapshot: Snapshot) -> Result<State, Rejected> {
        let major_minor = |s: &str| s.split('.').take(2).collect::<Vec<_>>().join(".");
        if major_minor(&snapshot.snapshot_version) != major_minor(EVENT_VERSION) {
            return Err(reject(
                "E-RUNTIME-SNAPSHOT-VERSION",
                format!(
                    "snapshot version {} is not {EVENT_VERSION}'s major.minor",
                    snapshot.snapshot_version
                ),
            ));
        }
        if snapshot.project != self.fingerprint {
            return Err(reject(
                "E-RUNTIME-SNAPSHOT-PROJECT",
                "snapshot belongs to a different project bundle",
            ));
        }
        let phase = match &snapshot.await_ {
            Await::Ended { .. } => Phase::Ended,
            Await::Halted { kind, message, .. } => Phase::Halted {
                kind: kind.clone(),
                message: message.clone(),
            },
            Await::Idle | Await::Choice { .. } | Await::Bridge { .. } => Phase::Idle,
        };
        Ok(State {
            world: snapshot.world,
            continuation: snapshot.continuation,
            request: snapshot.request,
            phase,
        })
    }
}

fn reject(code: impl Into<String>, message: impl std::fmt::Display) -> Rejected {
    Rejected {
        code: code.into(),
        message: message.to_string(),
    }
}
