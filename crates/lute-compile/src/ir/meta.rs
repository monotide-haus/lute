//! Envelope `meta` of each document kind, and the scene beat.

use std::collections::BTreeMap;

use serde::Serialize;

use lute_ir::{AdvanceSpec, BeatOnce, CelPair, ForKind, TargetKind};

/// Kind-polymorphic envelope `meta` (dsl 0.2.0, IR addendum §1; dsl 0.15.0
/// §2): untagged so the wire shape is exactly `SceneMeta`'s, `QuestMeta`'s,
/// or `LoreMeta`'s own fields — the consumer reads `ExecutionIr.kind` to know
/// which. Since IR
/// `0.15.0` the discriminator for a scene is `SceneMeta.id` (always present,
/// the resolved canonical scene key); legacy `character`/`season`/`episode`/
/// `episodeId` demote to optional (skipped when unauthored on an authored-
/// `id:` document, retained resolved-as-today on the derived-key path — dsl
/// 0.15.0 §2 wire contract).
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
#[expect(
    clippy::large_enum_variant,
    reason = "serialized IR metadata remains inline to preserve its wire shape"
)]
pub enum ArtifactMeta {
    Scene(SceneMeta),
    Quest(QuestMeta),
    /// dsl 0.19.0 §7: lore documents carry [`LoreMeta`].
    Lore(LoreMeta),
}

/// Scene-kind envelope meta (dsl 0.15.0 §2/§3). Field DECLARATION ORDER is
/// the serialized order (byte-stability contract):
///
///   `id` -> `character` -> `season` -> `episode` -> `episodeId` -> `title`
///   -> `meta` -> `plugin` -> `beat`
///
/// `id` is ALWAYS present — either the authored canonical scene key
/// (`TypedMeta.id`) or the derived `{character}.{episodeId}` join
/// ([`lute_check::meta::canonical_scene_key`]). The four legacy identity
/// fields (`character`/`season`/`episode`/`episodeId`) demote to optional
/// per dsl 0.15.0 §2; the derived-key path still emits all four verbatim
/// (with `episodeId` resolved as in 0.14.0) so a document that has not
/// migrated to `id:` stays wire-compatible field-for-field beyond the added
/// `id`. On the authored-`id:` path only the AUTHORED legacy keys survive
/// into the artifact (the raw frontmatter is the source of truth — a
/// project-level `defaults:` fallback SHOULD NOT resurrect a key the author
/// dropped, dsl 0.15.0 §4).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneMeta {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// dsl 0.15.0 §3: free descriptive `extra:` block, JSON-ready
    /// (`TypedMeta.extra_block`), key-sorted (`BTreeMap`) and skipped when
    /// empty so a document without the block stays byte-identical to
    /// pre-0.15 output.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
    /// plugin-owned top-level frontmatter keys the checker admitted past
    /// `E-META-UNKNOWN-KEY` and validated against the declaring plugin's
    /// `frontmatter/*.yaml` schema (`E-FRONTMATTER-SCHEMA`, plugin-system
    /// 0.0.1 §6.8 / 0.0.2 §3), passed through verbatim as JSON
    /// (plugin-system 0.0.4 §2). `BTreeMap` for deterministic (key-sorted)
    /// serialization; skipped entirely when the document authors no
    /// plugin-owned key, so a document with no active plugin's frontmatter
    /// stays byte-identical to pre-0.0.4 output.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub plugin: BTreeMap<String, serde_json::Value>,
    /// dsl 0.21.0 §3.1/§8: the scene's beat declaration, present only when
    /// the frontmatter names an occasion (`on:`) — a scene that answers no
    /// occasion is byte-identical to its 0.20 artifact.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beat: Option<BeatIr>,
}

/// A scene beat (dsl 0.21.0 §3.1, `docs/runtime/beats-and-occasions.md`): the
/// occasion the scene answers, an optional target restriction, the
/// `@def`-expanded `when` eligibility slot, the resolved priority (unauthored
/// → `0`), and the repetition policy (unauthored → `run`). Field declaration
/// order is serialized order (byte-stability contract).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeatIr {
    pub on: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<CelPair>,
    pub priority: i64,
    pub once: BeatOnce,
    /// dsl 0.23.0 §3: `also: true` — presented after the `select: first`
    /// winner, in addition to it. Serialized only when true, so every other
    /// beat is byte-identical to its 0.22 artifact.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub also: bool,
    /// dsl 0.25.0 §2: the shared-spend key — presenting any beat of the key
    /// spends every beat of it for their (common) `once` period. Omitted
    /// when not authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<String>,
    /// dsl 0.26.0 §5: with `target: "kind:<kind>"`, the members the beat
    /// answers. Omitted for any other target (byte-stability).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<TargetKind>,
    /// dsl 0.27.0 §3 (T2-10): a scene's `for: "kind:<kind>"` — presented
    /// once per member, as [`EntryCmd::for_kind`](super::EntryCmd::for_kind). Omitted when not authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_kind: Option<ForKind>,
    /// `spentBy` (dsl 0.27.0 §5, 0.28.0 §6): the beat is spent by this
    /// `@def`-expanded condition instead of by being presented — once it
    /// has held, for the beat's `once` period (`run` unless written), even
    /// if it turns false again. Omitted when not authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spent_by: Option<CelPair>,
    /// dsl 0.31.0 §1: clock movement performed when the beat is presented.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advances: Option<AdvanceSpec>,
}

/// Quest-kind envelope meta (dsl 0.2.0 §6.1, IR addendum §1; dsl 0.15.0 §3
/// adds the descriptive `extra:` block; dsl 0.19.0 §2.1 the optional document
/// `id`): MAY serialize as `{}` when none of id/title/contentLang/extra/plugin
/// are authored. Every field is skipped when unauthored, so `id` — declared
/// first, as on [`SceneMeta`] — leaves a quest document without an `id:`
/// byte-identical to its 0.18 artifact.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestMeta {
    /// dsl 0.19.0 §2.1: the document's authored `id:` verbatim (the bundle
    /// name, `[A-Za-z0-9_.-]+`); also its `ProjectIndex` key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_lang: Option<String>,
    /// See [`SceneMeta::meta`] — same predicate, same shape, same
    /// skip-when-empty discipline. dsl 0.15.0 §3 sanctions the block on
    /// quest roots too.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
    /// See [`SceneMeta::plugin`] — same predicate, same shape, same
    /// skip-when-empty discipline.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub plugin: BTreeMap<String, serde_json::Value>,
}

/// Lore-kind envelope meta (dsl 0.19.0 §7). Field DECLARATION ORDER is the
/// serialized order: `id` -> `title` -> `series` -> `contentLang` -> `extra`
/// -> `plugin`, each skipped when unauthored exactly as on [`QuestMeta`].
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoreMeta {
    /// dsl 0.19.0 §2.1: the document's authored `id:` verbatim; also its
    /// `ProjectIndex` key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// dsl 0.19.0 §2.1 (D-K): the document-level `series:` every entry
    /// belongs to. Each `entry` record already carries its resolved
    /// `series`/`order`; this names the bundle's series for a consumer that
    /// reads the envelope alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_lang: Option<String>,
    /// See [`QuestMeta::extra`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
    /// See [`QuestMeta::plugin`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub plugin: BTreeMap<String, serde_json::Value>,
}
