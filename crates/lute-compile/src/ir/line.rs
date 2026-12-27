//! The content line record, its placeholders and presentation runs.

use std::collections::BTreeMap;

use serde::Serialize;

use lute_ir::CelPair;

use super::{CelPairExt, Stamp};

/// `:line` role (dsl 0.37.0 D6): the authored delivery name. Every role
/// carries a `voiceKey` — a key is a join, not a recording obligation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Dialogue,
    Narration,
    Mono,
    Os,
    Vo,
}

/// One `{{…}}` interpolation placeholder (IR A3): the runtime substitutes it
/// against live state, while `text`/`label` keep the verbatim `{{…}}` marker.
/// Kind-keyed referent — `{"kind":"path","path":…}`, `{"kind":"ref","ref":…}`,
/// `{"kind":"reserved","token":…}`, `{"kind":"occasionTarget","entityKind":…}`
/// — matching the A3 example and the C1 `ExprNode` kind-keyed convention.
/// Entries appear in left-to-right order.
///
/// dsl 0.24.0 §4: a placeholder carries the interpolation's format hint as
/// `format` (`{{user.deaths:ordinal}}` → `"format":"ordinal"`), omitted when
/// the author wrote none — the engine renders the value in that format
/// (runtime/state-lifecycle.md). The number hints are `ordinal`,
/// `ordinalWord` (dsl 0.25.0 §8), `cardinalWord` (`one` … `twenty`) and
/// `plural` (dsl 0.27.0 §7); the text hints — on a `path`, `ref`,
/// `reserved` or `occasionTarget` placeholder — are `capitalize`, `start`
/// (a label's declared `start` form, else capitalized) and `indefinite` (a
/// label's declared `indefinite` form, else `a` / `an` + the text; the
/// forms ride on `entities[].labelForms` / `state[].labelForms`). The
/// checker rejects any other hint, a number hint on a non-number and a text
/// hint on a number or bool. A `plural` placeholder carries its `forms`
/// (`["lantern", "lanterns"]`: the singular, then the plural; in a form `#`
/// stands for the number, `#word` for it as a cardinal word and `#Word` for
/// that word capitalized) so the engine can localize the count.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Placeholder {
    /// A state-path read (`{{run.coins}}` → `{"kind":"path","path":"run.coins"}`).
    Path {
        path: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        forms: Option<Vec<String>>,
    },
    /// A `@def` / `@fn(args)` reference; the referent includes the leading `@`.
    /// `expr` is the def body inlined at compile time (the artifact carries no
    /// defs table), so an engine renders the value by evaluating it like any
    /// other `{cel, expr}` slot. Filled by `expand::inline_ref_placeholders`;
    /// always present in a compiled artifact. A family read indexed by the
    /// raised member (`user.bond[occasion.target]`, dsl 0.27.0 §3) is a `ref`
    /// too: its referent has no `@` and `expr` is the read itself.
    Ref {
        #[serde(rename = "ref")]
        reference: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        expr: Option<CelPair>,
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        forms: Option<Vec<String>>,
    },
    /// A host token (`userName`, or one a plugin's `hostTokens` declares;
    /// 0.50.0 §4.3), with its format hint. The engine substitutes it; the
    /// runtime keeps the marker verbatim.
    Reserved {
        token: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<String>,
    },
    /// dsl 0.26.0 §5 (prerelease N8): `{{occasion.target}}` in a beat or
    /// entry targeting a kind — the member the occasion was raised for, a
    /// member of `entityKind` (the beat's `target="kind:<kind>"`, as its
    /// `targetKind.kind`). The engine renders the member's display text —
    /// its kind label, else its cast `name:`, else the id — in `format`
    /// when a text hint is written.
    #[serde(rename = "occasionTarget", rename_all = "camelCase")]
    OccasionTarget {
        entity_kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<String>,
    },
}

/// Map one syntactic [`Interp`](lute_syntax::ast::Interp) to its typed IR
/// [`Placeholder`]. Shared by the content-line lowering ([`crate::lower`]) and
/// the option-label lowering ([`crate::stage`]) — the single kind→referent
/// match, never duplicated. The referent is the interp's verbatim trimmed `raw`.
/// A `Ref`'s `expr` is left empty here; the CEL-expansion pass inlines it.
pub(crate) fn placeholder_from_interp(i: &lute_syntax::ast::Interp) -> Placeholder {
    use lute_syntax::ast::InterpKind;
    match i.kind {
        // dsl 0.27.0 §3: `{{user.bond[occasion.target]}}` is a computed read,
        // so it ships as CEL an engine evaluates like any `ref` body.
        InterpKind::Path if lute_check::cel_paths::occasion_indexed_family(&i.raw).is_some() => {
            let slot = lute_syntax::ast::CelSlot::raw(
                lute_syntax::ast::CelKind::AttrValue,
                i.raw.clone(),
                i.span,
            );
            Placeholder::Ref {
                reference: i.raw.clone(),
                expr: Some(CelPair::from_slot(&slot)),
                format: i.format.clone(),
                forms: i.forms.clone(),
            }
        }
        // `{{run.visits["lab-b2"]}}` ships its canonical dotted path.
        InterpKind::Path => Placeholder::Path {
            path: lute_cel::path::parse_path_text(&i.raw).map_or_else(
                || i.raw.clone(),
                |segs| lute_manifest::text::render_path(&segs),
            ),
            format: i.format.clone(),
            forms: i.forms.clone(),
        },
        InterpKind::Ref => Placeholder::Ref {
            reference: i.raw.clone(),
            expr: None,
            format: i.format.clone(),
            forms: i.forms.clone(),
        },
        InterpKind::Reserved => Placeholder::Reserved {
            token: i.raw.clone(),
            format: i.format.clone(),
        },
    }
}

/// One run of a modified line's presentation (dsl 0.37.0 §3.6): coalesced
/// text carrying the active text styles (outermost first) and the innermost
/// `speed` rate, or a `pause` leaf in seconds. Absent members are omitted.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Segment {
    Text {
        text: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        styles: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rate: Option<f64>,
    },
    Pause {
        pause: f64,
    },
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineCmd {
    pub position: String,
    pub role: Role,
    pub speaker: String,
    /// The plain-text derivation of the authored text (dsl 0.37.0 §3.6):
    /// modifier delimiters and attributes removed, escapes decoded, `{{…}}`
    /// markers verbatim. lute 0.47.1 §3: a literal `{{` is written `\{{`
    /// and each literal backslash directly before a `{{` doubled — n
    /// backslashes before `{{` read as ⌊n/2⌋ backslashes and a literal `{{`
    /// (n odd) or a marker (n even). The same encoding holds in `segments`
    /// runs, `texts` and `localeSegments`.
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emotion: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_motion: Option<String>,
    #[serde(rename = "as", skip_serializing_if = "Option::is_none")]
    pub as_label: Option<String>,
    pub line_id: String,
    /// The voice asset join (dsl 0.37.0 D6): present on EVERY line, any role.
    pub voice_key: String,
    /// IR A3: `{{…}}` interpolations found in `text`, in left-to-right order.
    /// Absent when the line has no interpolation (byte-stability: skip-if-empty).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub placeholders: Vec<Placeholder>,
    /// dsl 0.37.0 §3.6: the line's presentation runs — present only when the
    /// authored text carries an inline modifier.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
    /// Merged locale texts (dsl 0.8.0 §7, 0.37.0 §6), locale tag → the
    /// translation's plain-text derivation, keyed on this record's `lineId`.
    /// Populated only when `compile --locale-bundle` was given a locale bundle;
    /// `text` always remains the SOURCE-language string. Absent when empty.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    /// dsl 0.37.0 §6: locale tag → the translation's [`Segment`]s, for a
    /// line whose source carries an inline modifier. Absent when empty.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub locale_segments: BTreeMap<String, Vec<Segment>>,
    /// The source text's inline modifier multiset
    /// ([`lute_syntax::ast::inline_modifier_multiset`]) — what a translation
    /// must match (`E-L10N-MODIFIERS`). Internal, NEVER serialized.
    #[serde(skip)]
    pub modifiers: BTreeMap<String, usize>,
    /// Authored (or back-filled) per-speaker `code` — feeds `lineId`/`voiceKey`
    /// in the addressing pass, NEVER serialized (3-id model, §4.2).
    #[serde(skip)]
    pub code: Option<String>,
    #[serde(flatten)]
    pub stamp: Stamp,
}
