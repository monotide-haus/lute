//! Checks a declaration passes as its export file is read.

use std::collections::BTreeMap;
use std::path::Path;

use crate::schema::{AssetKindDecl, ID_SHAPES, OccasionBody, OccasionTarget, ProviderDecl};
use crate::types::{Type, type_str};

use super::locate::key_at;
use super::{LoadError, Source};

/// The `Type` variants a segment position actually enforces
/// (`crate::asset::validate_segments`'s non-catch-all arms): `enum`
/// (membership), `int` (parses as integer), `string` (accepts anything),
/// and `providerRef` (resolved against a provider snapshot — plugin-system
/// 0.0.1 §7 names this the asset-kind-segment case explicitly, alongside
/// attribute and frontmatter positions). Nothing else is admitted; see
/// [`check_asset_segment_types`] for why each remaining `Type` variant is
/// excluded.
fn segment_type_admitted(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Enum(_) | Type::Int | Type::Str | Type::ProviderRef(_)
    )
}

/// Reject every asset-kind segment in `kinds` whose declared `Type` is not
/// [`segment_type_admitted`], pushing one [`LoadError::AssetSegmentType`] per
/// offending segment, anchored at `file` (the INDIVIDUAL `assetkinds/*.yaml`
/// declaration file `kinds` was deserialized from — matching how
/// [`LoadError::Parse`] anchors at the file it failed to parse; spanned YAML
/// is not in scope here, same as there). Runs before [`merge_named`](super::merge::merge_named) folds
/// `kinds` into the loaded package, so a rejected declaration still contributes its `errs` entry
/// (which fails the whole package, `load_plugin_dir`'s `Err` path) but never
/// reaches assembly or a document check.
///
/// `AssetSegment.ty` (`crate::schema::AssetSegment`) is the SAME shared
/// `Type` enum every typed position uses, so EVERY variant parses
/// syntactically here; the plugin-system closed `Type ::=` production
/// (0.0.1 §7, `docs/proposals/plugin-system/0.0.1.md:379-390`) plus its own
/// per-variant notes settle which ones are semantically legitimate in a
/// segment position:
///
/// - `domain`: absent from the closed production entirely. 0.0.3 §2 later
///   admits `{ domain: … }` only for directive attributes and content-line
///   slots (dsl 0.9.0 §2) — never for a segment. This is the reported
///   defect: `AssetSegment.ty` accepted it anyway, purely because it shares
///   the general `Type` enum, and `validate_segments`'s catch-all arm then
///   enforced nothing against it.
/// - `enumFromOption`, `slotId`: the production itself scopes both to
///   "attribute types only" (§7 lines 385/387) — never a segment.
/// - `narrativeTime`: also absent from the closed production. `types.rs`
///   documents it as opaque and "NEVER author-declarable" — no `Literal`,
///   and by the same reasoning no segment string, ever inhabits it.
/// - `list`, `record`, `map`: admitted by the production for SOME typed
///   position, but structurally incompatible with a segment specifically —
///   §6.9 defines a segment's value as the single string token produced by
///   splitting the composed id on `sep` (`crate::asset::decompose`); there is
///   no serialization of a compound/multi-field value into one token.
/// - `assetKind`: the production's own elaboration (§7 lines 398-401)
///   describes it as validating a value AS a complete authored id, itself
///   decomposed against ANOTHER kind's segment grammar — the inverse of
///   being one token WITHIN an id. Nesting a whole nested-kind decomposition
///   inside a single split token has no defined meaning.
/// - `bool`: a single token (`"true"`/`"false"`) like `number`, so not
///   excluded by shape alone — but §6.9's own segment example
///   (0.0.1.md:277-280, `const`/`providerRef`/`string` only) and the four
///   types `validate_segments` actually enforces never extend to it.
///   Admitting it here would recreate the exact "declared and enforces
///   nothing" shape as `domain`, just for a different variant — the second
///   hole this function exists to close.
pub(crate) fn check_asset_segment_types(
    kinds: &[AssetKindDecl],
    file: &str,
    errs: &mut Vec<LoadError>,
) {
    for kind in kinds {
        for seg in &kind.segments {
            if let Some(ty) = &seg.ty
                && !segment_type_admitted(ty)
            {
                errs.push(LoadError::AssetSegmentType {
                    file: file.to_string(),
                    kind: kind.kind.clone(),
                    segment: seg.name.clone(),
                    found: type_str(ty),
                });
            }
        }
    }
}

/// A name a plugin declares — an occasion, an event, an enum and its
/// members, a def — follows the one name rule, and a def's param is an
/// identifier its body reads bare: `fault` (the slot's verdict) is refused
/// at `offset` (its declaration in `src`).
pub(crate) fn check_name(
    fault: Option<String>,
    offset: Option<usize>,
    src: &Source,
    errs: &mut Vec<LoadError>,
) {
    if let Some(msg) = fault {
        errs.push(LoadError::Parse {
            file: src.file.display().to_string(),
            at: offset.map(|o| crate::yaml_text::line_col(src.text, o)),
            msg,
        });
    }
}

/// plugin §6.4: a provider's `idShape` is one of [`ID_SHAPES`], refused at its
/// value.
pub(crate) fn check_id_shapes(providers: &[ProviderDecl], src: &Source, errs: &mut Vec<LoadError>) {
    use crate::yaml_text::YamlStep;
    for (i, p) in providers.iter().enumerate() {
        let Some(shape) = p.id_shape.as_deref().filter(|s| !ID_SHAPES.contains(s)) else {
            continue;
        };
        let steps = [
            YamlStep::Key("providers"),
            YamlStep::Item(i),
            YamlStep::Key("idShape"),
            YamlStep::Value,
        ];
        let at = crate::yaml_text::yaml_span(src.text, &steps).map(|s| s.byte_start);
        let msg = format!(
            "provider `{}` declares `idShape: \"{shape}\"`, which is not an id shape (shapes: {}) \
             — write one of them, or drop `idShape:` to admit any id",
            p.name,
            ID_SHAPES.join(", ")
        );
        check_name(Some(msg), at, src, errs);
    }
}

/// Why `name` cannot be a host token (0.50.0 §4.1): it is written bare
/// inside `{{…}}`, so it is an identifier, not merely a name.
pub(crate) fn host_token_fault(name: &str) -> Option<String> {
    (!crate::ident::is_ident(name)).then(|| {
        format!(
            "host token `{name}` is not an identifier (letters, digits and `_`, not starting \
             with a digit)"
        )
    })
}

/// Byte offset of the first whole-word occurrence of `word` in `text` at or
/// after `from` (a word ends at anything but a letter, digit, `_`, `-`).
pub(crate) fn word_offset(text: &str, from: usize, word: &str) -> Option<usize> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut at = from;
    while let Some(i) = text.get(at..)?.find(word) {
        let start = at + i;
        let end = start + word.len();
        let before = text[..start].chars().next_back().is_some_and(is_word);
        let after = text[end..].chars().next().is_some_and(is_word);
        if !before && !after {
            return Some(start);
        }
        at = end;
    }
    None
}

/// An occasion target domain's `members:` list (the member subset) must name
/// at least one member, each once. Whether each listed member belongs to the
/// domain's entity kind is the checker's to judge: entity kinds are project
/// vocabulary (`entities:`), unknown to a plugin package. Reported as a
/// [`LoadError::Parse`] at the list in `file` (whose text is `text`).
pub(crate) fn check_occasion_members(
    occasions: &BTreeMap<String, OccasionBody>,
    file: &Path,
    text: &str,
    errs: &mut Vec<LoadError>,
) {
    for (name, body) in occasions {
        let OccasionTarget::Domain {
            entity,
            members: Some(members),
            ..
        } = &body.target
        else {
            continue;
        };
        let msg = if members.is_empty() {
            format!(
                "occasion `{name}`'s `target.members` is empty; list at least one member of \
                 entity kind `{entity}`, or drop `members` to draw targets from the whole kind"
            )
        } else if let Some(dup) = members
            .iter()
            .enumerate()
            .find_map(|(i, m)| members[..i].contains(m).then_some(m))
        {
            format!("occasion `{name}`'s `target.members` lists `{dup}` more than once")
        } else {
            continue;
        };
        errs.push(LoadError::Parse {
            file: file.display().to_string(),
            at: key_at(text, &["occasions", name, "target", "members"]),
            msg,
        });
    }
}

/// dsl 0.27.0 §4: an occasion's `raisedWhen:` is a condition string. A YAML
/// scalar that is not a string (`raisedWhen: true`, a number) would be read
/// as its text; it is refused like a non-string `terminal:`.
pub(crate) fn check_gate_types(text: &str, file: &Path, errs: &mut Vec<LoadError>) {
    let Ok(doc) = yaml_serde::from_str::<yaml_serde::Value>(text) else {
        return;
    };
    let Some(occasions) = doc.get("occasions").and_then(|o| o.as_mapping()) else {
        return;
    };
    for (name, body) in occasions {
        let Some(gate) = body.get("raisedWhen") else {
            continue;
        };
        if gate.is_string() || gate.is_null() {
            continue;
        }
        let name = name.as_str().unwrap_or_default();
        let shown = yaml_serde::to_string(gate).unwrap_or_default();
        let shown = shown.trim();
        errs.push(LoadError::Parse {
            file: file.display().to_string(),
            at: key_at(text, &["occasions", name, "raisedWhen"]),
            msg: format!(
                "occasion `{name}`'s `raisedWhen: {shown}` is not a condition string — quote it \
                 (`raisedWhen: \"{shown}\"`), or drop `raisedWhen` for an occasion the engine \
                 may always raise"
            ),
        });
    }
}
