//! One translatable unit and its sort keys.

/// One translatable unit extracted from a document, carrying the byte offset
/// used to sort the export deterministically.
pub(crate) enum Unit {
    Line {
        file: String,
        line: u32,
        byte: usize,
        outer_byte: usize,
        source: Option<(String, u32)>,
        /// The compile-stable content join, or `None` when it cannot be
        /// reproduced from source alone (module doc, "`lineId`").
        line_id: Option<String>,
        code: Option<String>,
        speaker: String,
        text: String,
        source_hash: String,
    },
    /// A choice/hub option label, or (`prompt`) a branch/hub prompt — the
    /// same row shape under `kind: "prompt"` (dsl 0.47.0 §3.1).
    Choice {
        file: String,
        line: u32,
        byte: usize,
        outer_byte: usize,
        source: Option<(String, u32)>,
        line_id: Option<String>,
        key: String,
        text: String,
        source_hash: String,
        prompt: bool,
    },
    /// One `text` attribute of a directive call (0.51.0 §5.5): `key` is
    /// `{tag}.{attr}`, `lineId` `{prefix}~{tag}~{code}~{attr}`.
    Directive {
        file: String,
        line: u32,
        byte: usize,
        outer_byte: usize,
        source: Option<(String, u32)>,
        line_id: Option<String>,
        code: Option<String>,
        key: String,
        text: String,
        source_hash: String,
    },
}

impl Unit {
    pub(crate) fn file(&self) -> &str {
        match self {
            Unit::Line { file, .. } | Unit::Choice { file, .. } | Unit::Directive { file, .. } => {
                file
            }
        }
    }
    pub(crate) fn byte(&self) -> usize {
        match self {
            Unit::Line { byte, .. } | Unit::Choice { byte, .. } | Unit::Directive { byte, .. } => {
                *byte
            }
        }
    }
    /// Primary sort key: the byte offset in the CALLER. For an authored unit
    /// this is its own offset; for one expanded out of a component it is the
    /// `::use` site's, so the whole expansion sorts where the invocation is
    /// and [`Unit::byte`] — an offset into the COMPONENT file, which would
    /// otherwise interleave nonsensically among the caller's — only breaks
    /// ties within it.
    pub(crate) fn outer_byte(&self) -> usize {
        match self {
            Unit::Line { outer_byte, .. }
            | Unit::Choice { outer_byte, .. }
            | Unit::Directive { outer_byte, .. } => *outer_byte,
        }
    }
    /// The component file and line this unit was expanded out of, if any.
    pub(crate) fn source(&self) -> Option<&(String, u32)> {
        match self {
            Unit::Line { source, .. }
            | Unit::Choice { source, .. }
            | Unit::Directive { source, .. } => source.as_ref(),
        }
    }
    /// The `sourceHash` column (dsl 0.47.0 §3.2).
    pub(crate) fn source_hash(&self) -> &str {
        match self {
            Unit::Line { source_hash, .. }
            | Unit::Choice { source_hash, .. }
            | Unit::Directive { source_hash, .. } => source_hash,
        }
    }
}
