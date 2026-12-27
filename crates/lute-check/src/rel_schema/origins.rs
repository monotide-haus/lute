//! Where imported and plugin declarations live, and re-homing a diagnostic to that place.

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Span};
use lute_manifest::deps::DependencySink;

/// One imported declaration's home (dsl 0.24 T3-6): the schema file and the
/// declaration's span IN THAT FILE (line/column already positioned).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclOrigin {
    pub file: std::path::PathBuf,
    pub span: Span,
}

impl DeclOrigin {
    /// `span` (a document offset of `idx`'s text, clamped to it) in `file`,
    /// positioned.
    pub(crate) fn located(
        file: &std::path::Path,
        idx: &lute_core_span::TextIndex<'_>,
        span: Span,
    ) -> Self {
        let (start, end) = clamped(span, idx.text().len());
        Self {
            file: file.to_path_buf(),
            span: Span::from_bytes(idx, start, end),
        }
    }

    /// [`Self::located`] through `cursor` ([`positioned_by`]).
    pub(crate) fn located_by(
        file: &std::path::Path,
        cursor: &mut lute_core_span::SpanCursor<'_, '_>,
        len: usize,
        span: Span,
    ) -> Self {
        Self {
            file: file.to_path_buf(),
            span: positioned_by(cursor, len, span),
        }
    }
}

/// `span` (a document offset of `cursor`'s text of `len` bytes, clamped to
/// it) positioned, through `cursor`: spans read in file order are
/// positioned in one walk of their lines.
pub(crate) fn positioned_by(
    cursor: &mut lute_core_span::SpanCursor<'_, '_>,
    len: usize,
    span: Span,
) -> Span {
    let (start, end) = clamped(span, len);
    cursor.span(start, end)
}

/// `span`'s byte range inside a text of `len` bytes.
fn clamped(span: Span, len: usize) -> (usize, usize) {
    let end = span.byte_end.min(len);
    (span.byte_start.min(end), end)
}

/// Imported declarations' homes, by kind of declaration (dsl 0.24 T3-6).
/// `rules`/`facts` are keyed by their authored text (`RuleDecl::raw`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeclOrigins {
    pub relations: BTreeMap<String, DeclOrigin>,
    pub kinds: BTreeMap<String, DeclOrigin>,
    pub defs: BTreeMap<String, DeclOrigin>,
    pub rules: BTreeMap<String, DeclOrigin>,
    pub facts: BTreeMap<String, DeclOrigin>,
    /// Every `enums:` / `entities:` domain the schema declares.
    pub domains: BTreeMap<String, DeclOrigin>,
    /// dsl 0.26 §2.1/§2.7: every declared `state:` path, `per:` families
    /// kept whole (spec 0.49.0 §9.3).
    pub state: crate::state_origins::StateOrigins,
    /// Prerelease N4: each member an entity kind's `members:` lists, keyed
    /// [`member_origin_key`] — where a duplicate `add:` names its first line.
    pub members: BTreeMap<String, DeclOrigin>,
    /// dsl 0.26.0 §2.8: each `cast:` entry, at its id key — where an
    /// advisory about a cast entry nobody speaks as is anchored.
    pub cast: BTreeMap<String, DeclOrigin>,
    /// Keys inside an entity kind — its `labels:`, each label key, and each
    /// key the kind does not take — keyed [`kind_key_origin`], so a problem
    /// with one key is reported at that key.
    pub kind_keys: BTreeMap<String, DeclOrigin>,
    /// Keys inside a relation — its `tier:` — keyed [`kind_key_origin`]
    /// (relation name, key), so a bad value is reported at its key.
    pub relation_keys: BTreeMap<String, DeclOrigin>,
    /// Each `labels:` key of an `enums:` domain, keyed [`member_origin_key`].
    pub enum_labels: BTreeMap<String, DeclOrigin>,
    /// Each member an imported `add:` brings, keyed [`member_origin_key`],
    /// at its own line in that `add:` — where a clash it causes is reported.
    pub added: BTreeMap<String, DeclOrigin>,
}

/// dsl 0.27.0 §4: plugin declarations a document's check judges, at their
/// line in the plugin's export file (see [`ProjectBase::plugin_origins`]).
///
/// [`ProjectBase::plugin_origins`]: crate::ProjectBase::plugin_origins
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginOrigins {
    /// Each gated occasion's `raisedWhen:` value.
    pub gates: BTreeMap<String, DeclOrigin>,
    /// Each directive fact effect, keyed [`effect_origin_key`]: the fact's
    /// text in the directive's `effects.asserts` / `retracts`.
    pub effect_facts: BTreeMap<String, DeclOrigin>,
    /// G-6: each occasion payload field, keyed [`effect_origin_key`]`(occasion,
    /// field)`: the field's key inside the occasion's `payload:`.
    pub payloads: BTreeMap<String, DeclOrigin>,
}

/// The [`PluginOrigins::effect_facts`] key of `fact` (as displayed) in
/// directive `directive`'s effects.
pub fn effect_origin_key(directive: &str, fact: &str) -> String {
    format!("{directive}\u{1f}{fact}")
}

/// The [`DeclOrigins::members`] key of `member` of entity kind `kind`.
pub fn member_origin_key(kind: &str, member: &str) -> String {
    format!("{kind}\u{1f}{member}")
}

/// The [`DeclOrigins::kind_keys`] key of the key at `path` inside entity
/// kind `kind` (`["labels"]`, `["labels", member]`, `["lables"]`).
pub fn kind_key_origin(kind: &str, path: &[&str]) -> String {
    let mut key = kind.to_string();
    for seg in path {
        key.push('\u{1f}');
        key.push_str(seg);
    }
    key
}

/// dsl 0.24 T3-6: re-home a diagnostic about an IMPORTED declaration. The
/// importer carries it at its frontmatter start (byte 0, like
/// `E-USES-PARSE`) with the schema file named, and the original — at the
/// declaration's own line in that file — as its `related` entry; the project
/// roll-up then folds the identical copies every importer carries into one
/// report. `None` (a local declaration) returns `d` unchanged.
pub fn at_origin(d: Diagnostic, origin: Option<&DeclOrigin>) -> Diagnostic {
    rehome(d, origin, "schema import")
}

/// dsl 0.27.0 §4: [`at_origin`] for a declaration an installed plugin makes
/// (an occasion's gate, a directive's fact effect) — reported once, at the
/// plugin file's line, instead of at every use.
pub fn at_plugin_origin(d: Diagnostic, origin: Option<&DeclOrigin>) -> Diagnostic {
    rehome(d, origin, "plugin file")
}

/// [`at_origin`] for a default the project manifest supplies (its
/// `defaults.questTier`) — reported once, at the manifest's key.
pub fn at_manifest_origin(d: Diagnostic, origin: Option<&DeclOrigin>) -> Diagnostic {
    rehome(d, origin, "project manifest")
}

fn rehome(d: Diagnostic, origin: Option<&DeclOrigin>, what: &str) -> Diagnostic {
    let Some(origin) = origin else {
        return d;
    };
    let file = origin.file.display().to_string();
    let mut inner = d.clone();
    inner.span = origin.span;
    Diagnostic {
        // The file NAME, not the importer-relative path: the message is the
        // roll-up key, and importers in different directories must fold into
        // one report; the `related` entry carries the full location.
        message: format!(
            "{} (declared in {what} `{}`)",
            d.message,
            origin
                .file
                .file_name()
                .map_or(file.clone(), |n| n.to_string_lossy().into_owned())
        ),
        span: Span {
            byte_start: 0,
            byte_end: 0,
            line: 0,
            column: 0,
            utf16_range: (0, 0),
        },
        related: vec![lute_core_span::RelatedDiagnostic {
            file,
            diagnostic: inner,
        }],
        ..d
    }
}

/// `file` as a message names it (prerelease N4): relative to the nearest
/// ancestor holding a `lute.project.yaml` — the same text from every
/// importer, so the roll-up still folds — else its file name. Each ancestor
/// probe is recorded in `sink`: a cached message names the file this way
/// only while every probed manifest is still present or absent (spec 0.53.0
/// §3.5).
pub(crate) fn origin_display(file: &std::path::Path, sink: &DependencySink) -> String {
    file.ancestors()
        .skip(1)
        .find(|dir| sink.is_file(&dir.join("lute.project.yaml")))
        .and_then(|root| file.strip_prefix(root).ok())
        .map_or_else(
            || {
                file.file_name().map_or_else(
                    || file.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                )
            },
            |rel| {
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            },
        )
}
