//! The mock diagnostic codes and the spans a diagnostic is anchored at.

use lute_core_span::{Diagnostic, Layer, Severity, Span};

/// `--state`/`--mock` literals and `--choice` targets carry no real source
/// text — every diagnostic [`validate`](fn@super::validate)/[`parse_mock_yaml`](super::parse_mock_yaml) produces is
/// spanned at this zeroed placeholder (the interface's "CLI-arg synthetic
/// span"), mirroring the house zero-then-normalize convention
/// (`lute-check/src/check.rs`'s `zeroed_span`) other ad hoc span producers
/// use — there is simply no source `TextIndex` to normalize against here.
/// The exception is an entry parsed from a mock's text — a `bridges:`,
/// `choose:` or seed entry: its diagnostics are [`MOCK_TEXT`], at the entry.
pub(crate) fn synthetic_span() -> Span {
    Span {
        byte_start: 0,
        byte_end: 0,
        line: 0,
        column: 0,
        utf16_range: (0, 0),
    }
}

/// A `--state`/mock-file path not declared in the resolved schema (§4.3):
/// "state-by-typo MUST fail in mocks exactly as in documents" (0.1 §11.1.1).
pub const E_TRACE_MOCK_UNDECLARED: &str = "E-TRACE-MOCK-UNDECLARED";
/// A mock literal incompatible with the path's declared type (§4.3).
pub const E_TRACE_MOCK_TYPE: &str = "E-TRACE-MOCK-TYPE";
/// A `--fact` naming an undeclared relation, wrong arity, or a foreign arg
/// (§4.3) — every [`lute_check::check_atom`] hit is re-coded here (D18).
pub const E_TRACE_MOCK_FACT: &str = "E-TRACE-MOCK-FACT";
/// `--choice` names an unknown branch/hub/choice id, pre-walk (§4.3); Task 19
/// re-emits this SAME code for the walk-time "forces a false guard" case
/// (§4.4) — this module only ever produces the structural half.
pub const E_TRACE_CHOICE: &str = "E-TRACE-CHOICE";
/// A `--event`/`events:` entry naming a built-in lifecycle event
/// (`questActive`/`questComplete`/`questFailed`) — those are engine-derived
/// transitions the engine fires on the `unset -> active`/completion/failure
/// transition, never impulses a writer fires directly (§4.3/§4.4): a
/// `start`-having quest activates declaratively, a `start`-less one via
/// `--accepted-quest`.
pub const E_TRACE_EVENT: &str = "E-TRACE-EVENT";
/// A `--accepted-quest`/`accepts:` entry naming an unknown quest id, or a
/// quest that carries a `start` predicate — it activates declaratively and
/// needs no accept (§4.3/§4.4).
pub const E_TRACE_ACCEPT: &str = "E-TRACE-ACCEPT";
/// `lute trace --entry <id>` (dsl 0.19.0 §8) on a document that is not
/// `kind: lore`, or naming an id no `<entry>` in the document declares — the
/// `--entry` analogue of [`E_TRACE_ACCEPT`]'s unknown-quest-id refusal.
pub const E_TRACE_ENTRY: &str = "E-TRACE-ENTRY";
/// `lute trace --beat <id>` (dsl 0.23.0 §4) on a
/// document that is not `kind: lore`, or naming an id no `<beat>` in the
/// document declares (neither the local `<beat id>` nor the canonical
/// `<document id>.<beat id>`) — the `--beat` analogue of [`E_TRACE_ENTRY`].
pub const E_TRACE_BEAT: &str = "E-TRACE-BEAT";

/// spec §4 (0.6.1): a WARNING — not a refusal — for a supplied `--fact`/mock-
/// YAML fact whose relation `lute_check::producible::producible()` judges NOT
/// producible. The mocked answer can never arise from authored producers, so a
/// "complete" walk seeded with it proves nothing about reachable play. A
/// `reserved: true` / `open: engine`-argument relation is producible by
/// definition (0.4.0 §4.2, already encoded in `producible()`) and never warns.
/// Surfaced through the §3.1 additive `notes` key (report.rs), NEVER a
/// `Diagnostic` on the Refused path — the exit code is unchanged (D1: the mock
/// is a hypothesis; the checker's `producible()` computes, trace only displays).
pub const W_TRACE_MOCK_UNPRODUCIBLE: &str = "W-TRACE-MOCK-UNPRODUCIBLE";

/// A malformed `--mock` YAML file: bad syntax, or a top-level shape that
/// does not match §4.3's `state:`/`facts:`/`choose:`/`events:` contract.
/// Not an Appendix A code (no worked-example fixture cites it) — the CLI
/// (Task 21) renders it exactly like the four structural mock codes on the
/// Refused (exit 1) path, so it is still a plain `Diagnostic`, just not one
/// of the four the Task 18 interface names.
pub const E_TRACE_MOCK_PARSE: &str = "E-TRACE-MOCK-PARSE";

/// 0.10.0 §8 (#31, D-AC): a `mocks/*.yaml` with no `file:`, a `file:` naming
/// a path that does not exist, or a `file:` that disagrees with the document
/// named on a `lute trace` command line.
///
/// Anchored at the mock file and naming the offending key in its message,
/// never at a line and column: `parse_mock_yaml` deserializes into
/// `yaml_serde::Value`, which retains no position, so a mock entry not
/// re-located in the text ([`yaml_span`](super::yaml_span), [`MOCK_TEXT`]) carries the
/// all-zeros [`synthetic_span`] (D-AB).
pub const E_MOCK_SUBJECT: &str = "E-MOCK-SUBJECT";

/// Build a `Layer::Logic` error diagnostic — mock validation is a
/// schema/graph-level property of the resolved document, the same layer
/// `lute-check/src/rel_schema/`'s checks and the persist-sugar's `persist_diag` use.
pub(crate) fn diag(code: &str, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        message,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
        evidence: None,
    }
}

/// The [`Diagnostic::provenance`] of a mock diagnostic anchored in the
/// mock's OWN text (a `bridges:`, `choose:` or seed entry of a `--mock`
/// file, a `mocks/*.yaml` or a `*.test.yaml`): its span is a position in
/// that file, not in the traced document, and a renderer prints it against
/// the mock's path. Every other mock diagnostic is [`synthetic_span`]-anchored.
pub const MOCK_TEXT: &str = "mock";

/// [`diag`] at `at` in the mock's text ([`MOCK_TEXT`]); at the
/// [`synthetic_span`] when there is no text behind the entry.
pub(crate) fn mock_diag(code: &str, message: String, at: Option<Span>) -> Diagnostic {
    match at {
        Some(span) => Diagnostic {
            provenance: Some(MOCK_TEXT.to_string()),
            ..diag(code, message, span)
        },
        None => diag(code, message, synthetic_span()),
    }
}
