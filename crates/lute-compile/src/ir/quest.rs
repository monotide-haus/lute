//! Quest-layer records: quest, objective, `<on>` and `::accept`.

use serde::Serialize;

use lute_ir::CelPair;

use super::{RewardEntry, Stamp};

/// `::accept{quest}` (dsl 0.21.0 §7a.3): the player accepts an accept-driven
/// quest (one with no `start`) at this point. The engine activates the quest
/// if it is `unset` and ignores the record otherwise. Declaration data only —
/// Lute evaluates nothing (D1). Mirrors [`AssertCmd`](super::AssertCmd)'s shape.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptCmd {
    pub position: String,
    pub quest: String,
    /// dsl 0.24.0 §2: `"nextRun"` for `::accept{… at="nextRun"}` (named
    /// `applies` on the wire: `at` is the flattened `Stamp` offset) — the
    /// acceptance is queued and applies after the next run-start reset.
    /// Omitted for an immediate accept (byte-stable 0.23 records).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applies: Option<AcceptAt>,
    #[serde(flatten)]
    pub stamp: Stamp,
}

/// When a queued `::accept` applies (dsl 0.24.0 §2) — only the non-default
/// `nextRun` is ever serialized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AcceptAt {
    NextRun,
}

/// `<quest>` declaration head (dsl 0.2.0 §6.3, IR addendum §3.1). A
/// declaration head like `HubCmd`: carries no executable body of its own —
/// the objective table is inlined (mirrors `HubCmd.options`); objective
/// completion bodies + `<on>` arms follow as their own addressed records,
/// referenced by `ObjectiveEntry.body`/`OnCmd.body` targets.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestCmd {
    pub position: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_line_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<CelPair>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fail: Option<CelPair>,
    pub objectives: Vec<ObjectiveEntry>,
    /// Owner-declared `<reward/>` entries (dsl 0.16.0 §2/§3) in declaration
    /// order. Grants at quest complete/failed transitions per spec D-D;
    /// serialized only when authored so pre-0.16.0 rewardless quests stay
    /// byte-identical (`Vec::is_empty`, append-only field placement — after
    /// `objectives`, before the flattened `stamp`, preserving every prior
    /// field's index — the file-header byte-stability contract).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rewards: Vec<RewardEntry>,
    /// dsl 0.22.0 §7: `"run"` for a `<quest tier="run">` — its status and
    /// objectives reset to `unset` when a run starts. Omitted for the default
    /// `user` tier (status persists across runs), so every 0.21 quest record
    /// is byte-identical. Appended after `rewards` (byte-stability contract).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<QuestTier>,
    /// dsl 0.24.0 §2: `"accept"` for a `<quest activate="accept">` subquest
    /// child — it does not activate with its parent but waits for an
    /// accept while the parent is active. Omitted by default (byte-stable).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activate: Option<QuestActivate>,
    /// dsl 0.24.0 §2: `"any"` for a `<quest complete="any">` — ANY required
    /// objective done completes the quest and its other still-active
    /// children fail `superseded`. Omitted for the default `all`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete: Option<QuestComplete>,
    /// dsl 0.25.0 §5: `"external"` for a `<quest accept="external">` — the
    /// quest is accepted outside the script (a quest board, a menu, a UI):
    /// the engine offers it and activates it whenever the player takes it
    /// (while its parent is active, for a child). Omitted by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accept: Option<QuestAccept>,
    /// dsl 0.27.0 §5: `rearm` — when this `@def`-expanded condition goes
    /// false→true the quest returns to `unset` (objectives, `failedBy`
    /// cleared) and can be taken again. Omitted when not authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rearm: Option<CelPair>,
    #[serde(flatten)]
    pub stamp: Stamp,
}

/// A quest's lifetime tier (dsl 0.22.0 §7, 0.27.0 §5) — only the
/// non-default ones are ever serialized: `"run"` (reset at `newRun`) and
/// `"season:<name>"` (reset when the season opens).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestTier {
    Run,
    Season(String),
}

impl Serialize for QuestTier {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            QuestTier::Run => serializer.serialize_str("run"),
            QuestTier::Season(name) => {
                serializer.serialize_str(&format!("{}{name}", lute_manifest::season::SEASON_PREFIX))
            }
        }
    }
}

/// A subquest child's activation mode (dsl 0.24.0 §2) — only the
/// non-default `accept` is ever serialized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestActivate {
    Accept,
}

/// A quest's completion mode (dsl 0.24.0 §2) — only the non-default `any`
/// is ever serialized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestComplete {
    Any,
}

/// Who accepts an accept-driven quest besides `::accept` (dsl 0.25.0 §5) —
/// only `external` exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestAccept {
    External,
}

/// One objective inlined in `QuestCmd.objectives` (dsl 0.2.0 §6.4, IR
/// addendum §3.1). Declaration data only — the engine derives the lifecycle
/// (all non-`optional` objectives `done` ⇒ quest `complete`); the compiler
/// emits no control flow for completion. `body` targets the objective's
/// completion-body segment (§3.2); `null` (always serialized, never
/// omitted) when the body is empty.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectiveEntry {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_line_id: Option<String>,
    pub done: CelPair,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<CelPair>,
    pub optional: bool,
    /// dsl 0.2.0 IR addendum §3.1/§3.2: `body` is ALWAYS present in the
    /// inlined objective entry — `null` (never omitted) when the objective
    /// body is empty. Unlike the sibling `Option` fields above (which are
    /// genuinely optional-authored attrs, omitted when absent), `body` is a
    /// declaration-shape field the engine always expects to find (final
    /// review F1).
    pub body: Option<String>,
    /// Subquest reference (2026-08-31 subquest design, IR §3): the
    /// child-quest id this objective's completion is bound to (§2.1 —
    /// `done.raw` is the synthesized `quest.<child>.state == 'complete'`).
    /// Serialized ONLY for subquest objectives (`skip_serializing_if`):
    /// artifacts without the feature are BYTE-IDENTICAL to pre-subquest
    /// output, and the field is appended AFTER `body` so field-declaration
    /// order (the byte-stability contract, this file's header) is
    /// preserved for every existing objective. The journal tree is
    /// derivable from this field alone across artifacts — no new edge
    /// table, no new command kind (design doc §3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quest: Option<String>,
    /// Owner-declared `<reward/>` entries (dsl 0.16.0 §2/§3) in declaration
    /// order — objective grants fire once at first `done` (spec D-D), before
    /// any quest-level grants. `outcome=` is never legal here (checker
    /// rejects it, compiler never emits it). Appended AFTER `quest` so every prior
    /// objective serializes byte-identically (`Vec::is_empty`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rewards: Vec<RewardEntry>,
    /// dsl 0.21.0 §7a.2: the occasion at which this objective is judged —
    /// the engine evaluates `done` only when it raises this occasion while
    /// the quest is `active`. Appended after `rewards` and skipped when
    /// unauthored, so every objective without it is byte-identical.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// dsl 0.23.0 §2, 0.24.0 §2.1: `by=` — while the objective is not done,
    /// the first time this condition is true the objective FAILS (a
    /// required objective fails its quest). Judged at every lifecycle
    /// settle, `on=` or not — a deadline is a moment, not a place.
    /// Appended and skipped when unauthored (byte-stability).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<CelPair>,
    /// dsl 0.23.0 §2: with `on`, the objective is judged only when the
    /// occasion is raised for this target (the beat target rule).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// dsl 0.24.0 §2.1: `until=` — the place-bound deadline: judged only
    /// when the objective's `on` occasion (and `target`) is raised, after
    /// its `done`; the first time it is true there the objective FAILS.
    /// Appended and skipped when unauthored (byte-stability).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<CelPair>,
}

/// `<on>` event-condition-action record (dsl 0.2.0 §4, §6.6, IR addendum
/// §3.3): an independent event rule (NOT part of the quest's declaration
/// table, unlike an objective), so it is its own standalone record.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnCmd {
    pub position: String,
    pub event: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<CelPair>,
    pub body: String,
    /// dsl 0.24.0 §2: with a `target`, the handler fires only when the
    /// same-named occasion is raised for that target. Appended after `body`
    /// and omitted when unauthored (byte-stable).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(flatten)]
    pub stamp: Stamp,
}
