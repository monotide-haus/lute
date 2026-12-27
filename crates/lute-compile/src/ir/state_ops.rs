//! Records that write state or facts.

use serde::Serialize;

use lute_ir::CelPair;

use super::Stamp;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetCmd {
    pub position: String,
    pub path: String,
    pub op: String,
    pub value: CelPair,
    #[serde(flatten)]
    pub stamp: Stamp,
}

/// One asserted delta (dsl 0.3.0 §5): the engine applies it as a positive
/// write to the relation's fact set. Emitted as DATA only (D1) — Lute
/// performs no evaluation, no fact store, no timestamps.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssertCmd {
    pub position: String,
    pub relation: String,
    /// Ground literals; bools as "true"/"false". Never "_" (checker-enforced
    /// `E-RETRACT-WILDCARD-ASSERT`).
    pub args: Vec<String>,
    #[serde(flatten)]
    pub stamp: Stamp,
}

/// One retracted delta (dsl 0.3.0 §5 RetractPattern): the engine applies it
/// as a negative write. `_` positions are a bulk wildcard the engine
/// resolves; Lute emits the pattern verbatim, no evaluation (D1).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetractCmd {
    pub position: String,
    pub relation: String,
    /// Ground literals or "_" wildcards (§5 RetractPattern).
    pub args: Vec<String>,
    #[serde(flatten)]
    pub stamp: Stamp,
}
