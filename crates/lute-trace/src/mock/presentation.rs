//! The `--entry` / `--beat` ids a walk presents.

use lute_check::FoldedEnv;
use lute_core_span::Diagnostic;
use lute_syntax::ast::Document;

use super::diagnostics::{E_TRACE_BEAT, E_TRACE_ENTRY, diag, synthetic_span};

/// dsl 0.26.0 §7 (T3-10): the local entry id `id` names in `doc` — `id`
/// itself, or the entry an `<document id>.<entry id>` alias names. The
/// document id is the key a project index gives a lore document (dsl
/// 0.19.0 §2.1): its `id:` (`doc_id`), else its first entry's id. An id that
/// names no entry comes back unchanged, for [`validate_entry`] to refuse.
pub fn entry_local_id<'a>(doc: &'a Document, doc_id: Option<&str>, id: &'a str) -> &'a str {
    if doc.entries.iter().any(|e| e.id == id) {
        return id;
    }
    let key = doc_id.or_else(|| doc.entries.first().map(|e| e.id.as_str()));
    key.and_then(|k| id.strip_prefix(k)?.strip_prefix('.'))
        .and_then(|local| doc.entries.iter().find(|e| e.id == local))
        .map_or(id, |e| e.id.as_str())
}

/// `--entry <id>` validation (dsl 0.19.0 §8): the traced document must be
/// `kind: lore` and declare an `<entry id="<id>">` — [`E_TRACE_ENTRY`]
/// otherwise, naming the declared ids so the fix is one copy away.
pub(crate) fn validate_entry(folded: &FoldedEnv, doc: &Document, id: &str) -> Vec<Diagnostic> {
    let span = synthetic_span();
    if folded.doc_kind != lute_check::DocKind::Lore {
        return vec![diag(
            E_TRACE_ENTRY,
            format!(
                "`--entry {id}` needs a `kind: lore` document; this one declares no entries \
                "
            ),
            span,
        )];
    }
    if doc.entries.iter().any(|e| e.id == id) {
        return Vec::new();
    }
    let declared: Vec<&str> = doc.entries.iter().map(|e| e.id.as_str()).collect();
    let canonical = |local: &str| match folded.typed.id.as_deref() {
        Some(doc_id) => lute_check::bundle_beat_key(doc_id, local),
        None => local.to_string(),
    };
    let beats: Vec<String> = doc.beats.iter().map(|b| canonical(&b.id)).collect();
    let is_beat = doc
        .beats
        .iter()
        .any(|b| b.id == id || canonical(&b.id) == id);
    let beat_hint = if is_beat {
        format!(" — `{id}` is a `<beat>`: present it with `--beat {id}`")
    } else if beats.is_empty() {
        String::new()
    } else {
        format!(", and beats (`--beat`): {}", beats.join(", "))
    };
    vec![diag(
        E_TRACE_ENTRY,
        format!(
            "`--entry {id}` names an unknown entry id `{id}`; this document declares entries: \
             {}{beat_hint}",
            if declared.is_empty() {
                "none".to_string()
            } else {
                declared.join(", ")
            }
        ),
        span,
    )]
}

/// `--beat <id>` resolution (dsl 0.23.0 §4): the traced document must be
/// `kind: lore` and declare a `<beat>` whose local id is `id` or whose
/// canonical id `<document id>.<beat id>` is `id`. Returns the beat's index
/// in `doc.beats` and its canonical id; [`E_TRACE_BEAT`] otherwise, naming
/// the declared canonical ids so the fix is one copy away.
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(
        clippy::result_large_err,
        reason = "trace diagnostics are returned directly for source reporting"
    )
)]
pub(crate) fn resolve_beat(
    folded: &FoldedEnv,
    doc: &Document,
    id: &str,
) -> Result<(usize, String), Diagnostic> {
    let span = synthetic_span();
    if folded.doc_kind != lute_check::DocKind::Lore {
        return Err(diag(
            E_TRACE_BEAT,
            format!(
                "`--beat {id}` needs a `kind: lore` document; this one declares no `<beat>` \
                "
            ),
            span,
        ));
    }
    let canonical = |local: &str| match folded.typed.id.as_deref() {
        Some(doc_id) => lute_check::bundle_beat_key(doc_id, local),
        None => local.to_string(),
    };
    let found = doc
        .beats
        .iter()
        .position(|b| b.id == id)
        .or_else(|| doc.beats.iter().position(|b| canonical(&b.id) == id));
    if let Some(i) = found {
        return Ok((i, canonical(&doc.beats[i].id)));
    }
    let declared: Vec<String> = doc.beats.iter().map(|b| canonical(&b.id)).collect();
    let declared = if declared.is_empty() {
        "no `<beat>`".to_string()
    } else {
        declared.join(", ")
    };
    Err(diag(
        E_TRACE_BEAT,
        format!(
            "`--beat {id}` names an unknown beat id `{id}`; this document declares: {declared}"
        ),
        span,
    ))
}
