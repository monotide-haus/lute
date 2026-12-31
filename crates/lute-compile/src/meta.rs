//! Lowering a document's frontmatter to the envelope `meta`.

use std::collections::BTreeMap;

use lute_check::meta::{canonical_episode_id, canonical_scene_key};
use lute_check::{DefTable, FoldedEnv};
use lute_core_span::Diagnostic;
use lute_ir::{CelPair, ForKind, TargetKind};
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::{Literal, type_accepts};
use lute_syntax::ast::Document;

use crate::state_table::literal_json;
use crate::{
    BeatIr, CelPairExt, ForKindExt, LoreMeta, QuestMeta, SceneMeta, TargetKindExt, expand,
};

/// Envelope meta (§4.1 + A4; dsl 0.15.0 §2/§3; plugin-owned keys per
/// plugin-system 0.0.4 §2).
///
/// [`SceneMeta::id`] is the canonical scene key resolved via the shared
/// [`lute_check::meta::canonical_scene_key`] helper (authored `id:`
/// verbatim, else the derived `{character}.{episodeId}` join). `check()`
/// gates a document that yields `None` from this helper (missing `id:` AND
/// missing legacy triad), so an artifact that reaches lowering always has
/// a resolvable canonical key; `unwrap_or_default` is a totality guard
/// rather than a real branch.
///
/// The four legacy identity fields are emitted according to the dsl 0.15.0
/// §2 wire contract: on the AUTHORED-`id:` path (`TypedMeta.id` is
/// `Some`), only the legacy keys the author WROTE (raw frontmatter lookup)
/// carry through — a project-level `defaults:` fallback must not resurrect
/// a key the author dropped (dsl 0.15.0 §4). On the DERIVED-key path
/// (`TypedMeta.id` is `None`, canonical key = `{character}.{episodeId}`),
/// all four fields carry through with `episodeId` resolved exactly as
/// 0.14.0 did (via [`canonical_episode_id`]) so a legacy document's 0.15
/// artifact differs from its 0.14 artifact ONLY by the added `id` line
/// (dsl 0.15.0 §7 compatibility).
///
/// `title` and `episodeId` continue to live in the raw frontmatter (neither
/// is lifted into `TypedMeta` for its own sake, though `TypedMeta.episode_id`
/// backs `canonical_scene_key`), read from the mapping here. Plugin-owned
/// top-level keys route through [`plugin_frontmatter`] as before. The
/// authored descriptive `extra:` block (dsl 0.15.0 §3) is copied verbatim
/// from `TypedMeta.extra_block` — the checker already validated the shape
/// and stripped nested maps / mixed lists.
pub(crate) fn artifact_meta(
    doc: &Document,
    folded: &FoldedEnv,
    snapshot: &CapabilitySnapshot,
    beat: Option<BeatIr>,
) -> SceneMeta {
    let raw = yaml_serde::from_str::<yaml_serde::Mapping>(&doc.meta.raw_yaml).ok();
    let lookup_str = |key: &str| -> Option<String> {
        raw.as_ref()?
            .get(yaml_serde::Value::String(key.to_string()))?
            .as_str()
            .map(String::from)
    };
    let lookup_i64 = |key: &str| -> Option<i64> {
        raw.as_ref()?
            .get(yaml_serde::Value::String(key.to_string()))?
            .as_i64()
    };
    let title = lookup_str("title");
    let id = canonical_scene_key(&folded.typed).unwrap_or_default();
    let (character, season, episode, episode_id) = if folded.typed.id.is_some() {
        // Authored-id path: only the legacy keys the author WROTE carry
        // through, read straight from the raw frontmatter so a project-level
        // `defaults:` fallback can never resurrect a dropped key (dsl 0.15.0
        // §4). Each survives its own `skip_serializing_if = Option::is_none`
        // gate — a doc that authored only `id:` emits `id` alone from this
        // legacy block.
        (
            lookup_str("character"),
            lookup_i64("season"),
            lookup_i64("episode"),
            lookup_str("episodeId"),
        )
    } else {
        // Derived-key path: emit all four legacy fields resolved exactly as
        // 0.14.0 did (defaults-merged via `TypedMeta`, `episodeId` via
        // `canonical_episode_id`) so a pre-0.15 document's artifact differs
        // from its 0.14 shape ONLY by the added `id` line + version strings
        // (dsl 0.15.0 §7 compatibility, verified end-to-end by the compile
        // test suite's byte-diff assertion).
        let character = folded.typed.character.clone().unwrap_or_default();
        let season = folded.typed.season.unwrap_or(0);
        let episode = folded.typed.episode.unwrap_or(0);
        let episode_id = canonical_episode_id(season, episode, lookup_str("episodeId").as_deref());
        (
            Some(character),
            Some(season),
            Some(episode),
            Some(episode_id),
        )
    };
    let plugin = raw
        .as_ref()
        .map_or_default(|m| plugin_frontmatter(m, snapshot));
    SceneMeta {
        id,
        character,
        season,
        episode,
        episode_id,
        title,
        extra: folded.typed.extra_block.clone(),
        plugin,
        beat: beat.map(Box::new),
    }
}

/// dsl 0.21.0 §3.1/§8: the checker-validated scene beat (`TypedMeta.beat`,
/// `Some` only when `on:` names a valid occasion identifier) lowered to
/// [`BeatIr`] for `SceneMeta.beat`. Its `when` expands exactly as a quest
/// `start` does ([`expand::expand_beat_when`]) and lowers to the `{raw,
/// expr}` pair; `priority` / `once` arrive already defaulted (`0` / `run`).
pub(crate) fn scene_beat(
    folded: &FoldedEnv,
    defs: &DefTable<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<BeatIr> {
    let beat = folded.typed.beat.as_ref()?;
    let expand = |slot: &lute_syntax::ast::CelSlot, diags: &mut Vec<Diagnostic>| {
        let mut slot = slot.clone();
        diags.extend(expand::expand_beat_when(&mut slot, defs));
        CelPair::from_slot(&slot)
    };
    let when = beat.when.as_ref().map(|slot| expand(slot, diags));
    // dsl 0.27.0 §5: `spentBy` expands like `when`.
    let spent_by = beat.spent_by.as_ref().map(|slot| expand(slot, diags));
    Some(BeatIr {
        on: beat.on.clone(),
        target: beat.target.clone(),
        when,
        priority: beat.priority,
        once: beat.once.clone(),
        also: beat.also,
        share: beat.share.clone(),
        target_kind: TargetKind::resolve(
            &beat.on,
            beat.target.as_deref(),
            &folded.occasions,
            &folded.env.rel_vocab.kinds,
        ),
        for_kind: ForKind::resolve(
            &beat.on,
            beat.for_kind.as_ref().map(|(f, _)| f.as_str()),
            beat.target.is_some(),
            &folded.occasions,
            &folded.env.rel_vocab.kinds,
        ),
        spent_by,
        advances: beat.advances,
    })
}

/// plugin-system 0.0.4 §2: fold the raw frontmatter mapping's plugin-owned
/// top-level keys into the artifact envelope's `meta.plugin`. A key counts
/// only when it is BOTH declared by an active plugin (`snapshot.frontmatter`,
/// plugin-system 0.0.1 §6.8 — a key present there is, by construction of
/// snapshot resolution, owned by an active plugin) AND its authored value
/// passes that declaration's schema — the SAME `Literal::from_yaml` +
/// `type_accepts` predicate `lute_check::meta::parse_meta_kind_with_defaults`
/// gates `E-FRONTMATTER-SCHEMA` on (`crates/lute-check/src/meta.rs`).
///
/// `compile`/`compile_with_check` only reach this point past the D6 check
/// gate on the SAME `snapshot`, so on every ordinary call
/// (`compile(input)` = `compile_with_check(input, check(input), _)`) this
/// predicate already holds for every candidate key — the checker would have
/// refused the document otherwise. The re-check here is defense in depth for
/// the `compile_with_check` seam, where a caller supplies its OWN
/// `CheckResult` (the project-aware CLI gate, `compile_with_check`'s own
/// doc comment): a value the checker would reject can never leak into the
/// artifact by construction, never by trusting the caller's `ok`. A core key,
/// an unknown key, or a key with no active plugin owner is silently skipped
/// rather than asserted impossible, keeping this function total regardless of
/// which gate ran. `BTreeMap` key order is the serialized order
/// (deterministic, plugin §11.3 "first owner wins" does not apply here — this
/// reads the ALREADY-merged snapshot, never resolves ownership itself).
fn plugin_frontmatter(
    map: &yaml_serde::Mapping,
    snapshot: &CapabilitySnapshot,
) -> BTreeMap<String, serde_json::Value> {
    let mut out = BTreeMap::new();
    for (k, v) in map {
        let Some(key) = k.as_str() else { continue };
        let Some(ty) = snapshot.frontmatter.get(key) else {
            continue;
        };
        let Some(lit) = Literal::from_yaml(v) else {
            continue;
        };
        if !type_accepts(ty, &lit) {
            continue;
        }
        out.insert(key.to_string(), literal_json(&lit));
    }
    out
}

/// Quest-kind envelope meta (dsl 0.2.0 §6.1, IR addendum §1; dsl 0.15.0 §3
/// adds the descriptive `extra:` block; plugin-owned keys per plugin-system
/// 0.0.4 §2; dsl 0.19.0 §2.1 the optional document `id`): `title`/
/// `contentLang` live only in the raw frontmatter (mirrors `artifact_meta`'s
/// `title` lookup); `id` is the checker-validated `TypedMeta.id`; `extra` is
/// the JSON-ready block the checker lifted into `TypedMeta.extra_block`. MAY
/// serialize as `{}` when none of id/title/contentLang/extra/plugin are
/// authored (all five carry `skip_serializing_if`).
pub(crate) fn quest_meta(
    doc: &Document,
    folded: &FoldedEnv,
    snapshot: &CapabilitySnapshot,
) -> QuestMeta {
    let raw = yaml_serde::from_str::<yaml_serde::Mapping>(&doc.meta.raw_yaml).ok();
    let lookup = |key: &str| -> Option<String> {
        raw.as_ref()?
            .get(yaml_serde::Value::String(key.to_string()))?
            .as_str()
            .map(String::from)
    };
    let plugin = raw
        .as_ref()
        .map_or_default(|m| plugin_frontmatter(m, snapshot));
    QuestMeta {
        id: folded.typed.id.clone(),
        title: lookup("title"),
        content_lang: lookup("contentLang"),
        extra: folded.typed.extra_block.clone(),
        plugin,
    }
}

/// Lore-kind envelope meta (dsl 0.19.0 §7): the [`quest_meta`] fields plus
/// the document-level `series:` (§2.1), the checker-validated
/// `TypedMeta.series`.
pub(crate) fn lore_meta(
    doc: &Document,
    folded: &FoldedEnv,
    snapshot: &CapabilitySnapshot,
) -> LoreMeta {
    let QuestMeta {
        id,
        title,
        content_lang,
        extra,
        plugin,
    } = quest_meta(doc, folded, snapshot);
    LoreMeta {
        id,
        title,
        series: folded.typed.series.clone(),
        content_lang,
        extra,
        plugin,
    }
}
