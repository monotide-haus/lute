//! The staging diagnostics the reducer raises.

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::snapshot::Domain;

use crate::inject::Departure;

/// `W-EXIT-INERT`: a content-line `action=` whose value is a member of the
/// resolved `action` domain's `exits:` (dsl 0.10.0 §11.2, **D-X**).
pub const W_EXIT_INERT: &str = "W-EXIT-INERT";

/// Build the `W-EXIT-INERT` staging-layer warning.
///
/// **D-AD**: the message names BOTH remedies, in as many words. §12.3 removes
/// `W-INJECT-CONFLICT` in this same release for having no expressible remedy —
/// there is no `--allow` and no in-source acknowledgement (`0.6.1 §6`,
/// untouched) — so a warning added here must not repeat that defect. The
/// second remedy is also the argument for keeping the warning at all: if a
/// project declares `goUnder` an exit, then in that project `goUnder` MEANS
/// exit, and a pose sharing the name is ambiguous by construction. The
/// ambiguity lives in the vocabulary, which is where it is fixed.
pub(crate) fn exit_inert_diag(speaker: &str, action: &str, span: Span) -> Diagnostic {
    Diagnostic {
        code: W_EXIT_INERT.to_string(),
        severity: Severity::Warning,
        message: format!(
            "`{action}` is a declared exit of the `action` domain, but on a content line it is \
             honoured as an action and does NOT remove `{speaker}` from the stage — the artifact \
             gets no `exit` record. Either write the two-event form (keep this line, then \
             `::actor{{character=\"{speaker}\" action=\"{action}\"}}`), or, if `{action}` is a \
             pose rather than a departure, remove it from the `action` domain's `exits:` \
             (dsl 0.10.0 §11.2)"
        ),
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// `W-STAGE-ABSENT`: a staging event for a character the threaded stage state
/// records as off stage — after an explicit declared exit (dsl 0.10.0 §11.2,
/// **D-X**), a `::bg` auto-hide or a `::clear` (dsl 0.24.0 §4), on some path
/// reaching it (dsl 0.22.0 §12).
pub const W_STAGE_ABSENT: &str = "W-STAGE-ABSENT";

/// The plugin form the `W-STAGE-ABSENT` line hints name beside `::actor`
/// (0.50.0 §7): a directive lowered to the `actor` record stages like
/// `::actor` (0.45.0 §2). Spelled as the loader accepts it — a record
/// lowering needs `fields:`, and an `actor` one binds `character`
/// (`E-LOWER-RECORD-FIELD`) — so the hint never names a rejected spelling.
const ACTOR_LOWERING_HINT: &str =
    "lower: { record: actor, fields: { character: { fromAttr: character } } }";

/// The staging event `W-STAGE-ABSENT` is about.
#[derive(Clone, Copy)]
pub(crate) enum Staged {
    /// A spoken line.
    Line,
    /// Another declared exit — it does nothing (lamplight N15).
    Exit,
}

/// Build the `W-STAGE-ABSENT` staging-layer warning for `what` by a
/// character who left the stage `how`.
///
/// **D-X** keeps this separate from [`W_EXIT_INERT`]: they are different
/// claims. One says an attribute does not do what it looks like; this one says
/// the staging is impossible. `--deny <CODE>` must be able to separate them.
pub(crate) fn stage_absent_diag(
    character: &str,
    how: Departure,
    what: Staged,
    span: Span,
) -> Diagnostic {
    let message = match (what, how) {
        (Staged::Line, Departure::Exit { line }) => format!(
            "`{character}` left the stage on an earlier declared exit (line {line}) on a path \
             that reaches here and has not been shown again, so a spoken line here stages \
             someone who is not present. Show them again with an `::actor` (or a plugin \
             directive declared `{ACTOR_LOWERING_HINT}`) before this point, or remove the \
             earlier exit (dsl 0.10.0 §11.2, 0.22.0 §12)"
        ),
        (Staged::Line, Departure::SceneChange { line, tag }) => format!(
            "`{character}` was auto-hidden by an earlier `::{tag}` scene change (line {line}) on a \
             path that reaches here and has not been shown again, so a spoken line here stages \
             someone who is not present. Show them again with an `::actor` (or a plugin \
             directive declared `{ACTOR_LOWERING_HINT}`) after the `::{tag}` (dsl 0.10.0 \
             §11.2, 0.22.0 §12)"
        ),
        (Staged::Exit, Departure::Exit { line }) => format!(
            "`{character}` already left on the declared exit at line {line} on a path that \
             reaches here and has not been shown again, so this exit does nothing. Delete it, \
             or show them again with an `::actor` before it (dsl 0.10.0 §11.2)"
        ),
        (Staged::Exit, Departure::SceneChange { line, tag }) => format!(
            "`{character}` is already off stage (hidden by the `::{tag}` at line {line}) on a path \
             that reaches here, so this exit does nothing. Move it before the `::{tag}`, or delete \
             it (dsl 0.10.0 §11.2, 0.22.0 §12)"
        ),
        (Staged::Line, Departure::Clear { line }) => format!(
            "`{character}` was taken off stage by an earlier `::clear` (line {line}) on a path \
             that reaches here and has not been shown again, so a spoken line here stages \
             someone who is not present. Show them again with an `::actor` (or a plugin \
             directive declared `{ACTOR_LOWERING_HINT}`) after the `::clear` (dsl 0.24.0 §4)"
        ),
        (Staged::Exit, Departure::Clear { line }) => format!(
            "`{character}` is already off stage (taken off by the `::clear` at line {line}) on a \
             path that reaches here, so this exit does nothing. Move it before the `::clear`, or \
             delete it (dsl 0.24.0 §4)"
        ),
    };
    Diagnostic {
        code: W_STAGE_ABSENT.to_string(),
        severity: Severity::Warning,
        message,
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// Build the `E-DOMAIN-UNKNOWN` error for `auto-anchor-on-show`'s IMPLICIT read
/// of the `anchor` domain (dsl 0.9.0 D-C/D-D), anchored at the `::actor` that
/// carries the dependency — the only span an author can act on, since no
/// attribute exists to point at.
///
/// Why the reducer reports this at all: `auto.anchor` is OPTIONAL, and
/// `check_directive`/`check_domain_member` only validate AUTHORED attrs. So on
/// the no-attribute path nothing else in the pipeline ever names `anchor`, and
/// an undeclared `anchor` slot used to sail through `check` while silently
/// dropping the default-anchor command 0.8.0 injected unconditionally — an
/// undeclared slot turning into a behavior change rather than an error, which is
/// the exact failure dsl 0.9.0 exists to prevent.
///
/// The code is reused, not minted: this IS "a domain slot is used but no source
/// declares the domain", the whole meaning of `E-DOMAIN-UNKNOWN` — merely used
/// implicitly rather than spelled out. A separate code would split one fact
/// across two names and need registering in the CLI's code registry
/// (`crates/lute-cli/src/codes/registry`), where `E-DOMAIN-UNKNOWN` already sits.
pub(crate) fn missing_anchor_domain_diag(
    character: &str,
    span: Span,
    domains: &BTreeMap<String, Domain>,
) -> Diagnostic {
    Diagnostic {
        code: "E-DOMAIN-UNKNOWN".to_string(),
        severity: Severity::Error,
        message: format!(
            "`{character}` is shown without an explicit `anchor`, so this `::actor` uses the \
             `anchor` domain's declared `default:` — but no source declares an `anchor` domain. \
             Declare it in an `enums:` block in this document's own frontmatter, in a project \
             schema reached through `uses:`, or in a plugin's `enums` export, or write an \
             explicit `anchor` here (dsl 0.9.0 D-D)"
        ) + &crate::renames::renamed_domain_hint("anchor", domains),
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}
