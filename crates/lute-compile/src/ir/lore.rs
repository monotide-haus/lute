//! Declaration heads of lore units: `<entry>` and bundle `<beat>`.

use serde::Serialize;

use lute_ir::{AdvanceSpec, BeatOnce, CelPair, ForKind, TargetKind};

use super::Stamp;

/// `<entry>` declaration head (dsl 0.19.0 §7, `docs/runtime/lore-entries.md`).
/// Like [`OnCmd`](super::OnCmd), its `body` addresses the entry's body segment, which
/// follows this record and is addressed/terminated exactly as an `<on>` body
/// (an empty body resolves to the entry unit's one-past-end). Field
/// declaration order is serialized order (byte-stability contract).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryCmd {
    pub position: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_line_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<CelPair>,
    pub body: String,
    /// dsl 0.21.0 §3.2: the occasion this entry answers, making it a beat.
    /// Appended after `body` and skipped when unauthored, so an entry that
    /// is not a beat is byte-identical to its 0.20 record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// dsl 0.21.0 §3.2: the authored beat priority; unauthored → omitted
    /// (the engine reads an absent priority as `0`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<i64>,
    /// dsl 0.22.0 §7: an entry beat's repetition policy — `"run"` (not
    /// eligible while `entry.<id>.read`), `"user"` (not eligible once
    /// `entry.<id>.everRead`). Omitted = repeatable, as in 0.21.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub once: Option<BeatOnce>,
    /// dsl 0.25.0 §2: the shared-spend key, as [`BeatIr::share`](super::BeatIr::share). Omitted
    /// when not authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<String>,
    /// dsl 0.26.0 §5: as [`BeatIr::target_kind`](super::BeatIr::target_kind).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<TargetKind>,
    /// dsl 0.27.0 §3 (T2-10): `for="kind:<kind>"` — presented once per
    /// member. Omitted when not authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_kind: Option<ForKind>,
    /// dsl 0.27.0 §5: as [`BeatIr::spent_by`](super::BeatIr::spent_by).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spent_by: Option<CelPair>,
    /// dsl 0.31.0 §1: clock movement performed when the beat is presented.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advances: Option<AdvanceSpec>,
    #[serde(flatten)]
    pub stamp: Stamp,
}

/// A bundle beat's declaration head (dsl 0.23.0 §4): a scene-like beat
/// written in a lore document. Like [`EntryCmd`] it is the FIRST record of
/// its own addressing unit and its `body` addresses the body segment that
/// follows it (to the next `entry`/`beat` record or the artifact end); the
/// body is lowered exactly like a scene shot. `id` is the canonical
/// `<document id>.<beat id>` — the `ProjectIndex.beats` row id, the
/// `visited()` key, and the identity prefix of its `lineId`s. The beat
/// fields mirror a scene's [`BeatIr`](super::BeatIr) (resolved `priority`, `once`
/// defaulting to `run`, `also` only when true). Field declaration order is
/// serialized order (byte-stability contract).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeatCmd {
    pub position: String,
    pub id: String,
    pub on: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_line_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<CelPair>,
    pub priority: i64,
    pub once: BeatOnce,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub also: bool,
    /// dsl 0.25.0 §2: the shared-spend key, as [`BeatIr::share`](super::BeatIr::share).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<String>,
    /// dsl 0.25.0 §3: the raw `after=` prerequisite (the restricted
    /// `visited` / `completed` / `active` grammar, a scene `after:`'s) — an
    /// eligibility conjunct; the artifact's `prereqEdges` carries the same
    /// text as the beat's scenario edge. Omitted when not authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// dsl 0.26.0 §5: as [`BeatIr::target_kind`](super::BeatIr::target_kind).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<TargetKind>,
    /// dsl 0.27.0 §3 (T2-10): as [`EntryCmd::for_kind`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_kind: Option<ForKind>,
    /// dsl 0.27.0 §5: as [`BeatIr::spent_by`](super::BeatIr::spent_by).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spent_by: Option<CelPair>,
    /// dsl 0.31.0 §1: clock movement performed when the beat is presented.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advances: Option<AdvanceSpec>,
    pub body: String,
    #[serde(flatten)]
    pub stamp: Stamp,
}
