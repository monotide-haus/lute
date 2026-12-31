//! The `--mock` surface (dsl 0.4.0 §4.3): parsing a `--mock <file.yaml>`
//! document, composing it with the CLI's own `--state`/`--fact`/`--choice`/
//! `--event` flags, and STRUCTURAL pre-walk validation — ids, arity, types,
//! declaredness.
//!
//! [`validate`](fn@validate) deliberately does NOT evaluate a forced choice's GUARD: §4.4
//! eligibility depends on in-flow writes the walk (Task 19) has not applied
//! yet, so a `--choice` naming a real branch/hub + choice id passes here
//! regardless of what that choice's `when=` would decide once the walk
//! actually reaches it. Only an id that is entirely absent from the walked
//! document is `E-TRACE-CHOICE` at this stage (§4.3's own text: "a forced
//! choice's *guard* is deliberately NOT evaluated here").
//!
//! D18: `E-TRACE-MOCK-FACT` reuses [`lute_check::check_atom`] — the ONE atom/
//! pattern closure checker (`lute-check/src/rel_schema/atom.rs`) — for the
//! unknown-relation/arity/foreign-arg checks a `--fact` needs, re-coding
//! every diagnostic it produces under this module's one code. `check_atom`
//! ALONE (never `lute_check::check_assert`'s write-policy layer, which is
//! what rejects a document's OWN `::assert` of a `derive:true`/`reserved:
//! true` relation) is exactly why such a relation is a LEGAL mock fact — a
//! mock is a *supplied answer*, never a content write (§4.3).

use std::collections::BTreeMap;

use lute_core_span::Span;
pub use lute_manifest::yaml_text::{YamlStep, yaml_span};

mod bridges;
mod diagnostics;
mod merge;
mod parse;
mod presentation;
mod state;
mod validate;

pub use bridges::{
    BridgesError, bridge_fields_read, content_read_paths, parse_bridges, validate_bridges,
};
pub(crate) use diagnostics::synthetic_span;
pub use diagnostics::{
    E_MOCK_SUBJECT, E_TRACE_ACCEPT, E_TRACE_BEAT, E_TRACE_CHOICE, E_TRACE_ENTRY, E_TRACE_EVENT,
    E_TRACE_MOCK_FACT, E_TRACE_MOCK_PARSE, E_TRACE_MOCK_TYPE, E_TRACE_MOCK_UNDECLARED, MOCK_TEXT,
    W_TRACE_MOCK_UNPRODUCIBLE,
};
pub use merge::merge;
pub use parse::{MOCK_TOP_KEYS, mock_subject, parse_mock_surfaces, parse_mock_yaml, state_key};
pub use presentation::entry_local_id;
pub(crate) use presentation::{resolve_beat, validate_entry};
pub use state::state_member_problem;
pub use validate::validate;

/// Runtime mock data with trace-local YAML source metadata.
pub type MockSet = lute_runtime::MockSet<BridgeSpans, ChooseSpans>;
type BridgeAnswer = lute_runtime::BridgeAnswer;

/// Span of one bridge answer and the spans of its field keys.
pub type BridgeAnswerSpan = (Span, BTreeMap<String, Span>);

/// Span of a bridge tag key paired with the spans of each of its answers.
pub type BridgeTagSpans = (Span, Vec<BridgeAnswerSpan>);

/// Where each `bridges:` entry of a mock document sits in its text (dsl
/// 0.24.0 §5): per tag, the tag key and, per answer, the answer itself and
/// each of its field keys. Empty for answers with no text behind them; a
/// diagnostic about one then renders at [`synthetic_span`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BridgeSpans(BTreeMap<String, BridgeTagSpans>);

impl BridgeSpans {
    /// Locate every entry of `bridges` (parsed from `text`) in `text`.
    fn locate(text: &str, bridges: &BTreeMap<String, Vec<BridgeAnswer>>) -> Self {
        use YamlStep::{Item, Key};
        let mut out = BTreeMap::new();
        for (tag, answers) in bridges {
            let Some(at) = yaml_span(text, &[Key("bridges"), Key(tag)]) else {
                continue;
            };
            let mut spans = Vec::with_capacity(answers.len());
            for (i, answer) in answers.iter().enumerate() {
                let item = [Key("bridges"), Key(tag), Item(i)];
                let fields = answer
                    .iter()
                    .filter_map(|(f, _)| {
                        let path = [Key("bridges"), Key(tag), Item(i), Key(f)];
                        Some((f.clone(), yaml_span(text, &path)?))
                    })
                    .collect();
                spans.push((yaml_span(text, &item).unwrap_or(at), fields));
            }
            out.insert(tag.clone(), (at, spans));
        }
        BridgeSpans(out)
    }

    fn tag(&self, tag: &str) -> Option<Span> {
        self.0.get(tag).map(|(at, _)| *at)
    }

    fn answer(&self, tag: &str, i: usize) -> Option<Span> {
        let (at, answers) = self.0.get(tag)?;
        Some(answers.get(i).map_or(*at, |(a, _)| *a))
    }

    fn field(&self, tag: &str, i: usize, field: &str) -> Option<Span> {
        let key = self.0.get(tag)?.1.get(i).and_then(|(_, f)| f.get(field));
        key.copied().or_else(|| self.answer(tag, i))
    }
}

/// Where each `choose:` entry of a mock document sits in its text: per
/// branch/hub id, its key and, for a list, each choice id (round-5 T3-13).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChooseSpans(BTreeMap<String, (Span, Vec<Span>)>);

impl ChooseSpans {
    /// Locate every entry of `choose` (parsed from `text`) in `text`.
    fn locate(text: &str, choose: &BTreeMap<String, Vec<String>>) -> Self {
        use YamlStep::{Item, Key};
        let mut out = BTreeMap::new();
        for (id, choices) in choose {
            let Some(at) = yaml_span(text, &[Key("choose"), Key(id)]) else {
                continue;
            };
            let items = (0..choices.len())
                .map_while(|i| yaml_span(text, &[Key("choose"), Key(id), Item(i)]))
                .collect();
            out.insert(id.clone(), (at, items));
        }
        ChooseSpans(out)
    }

    /// The `choose:` key `id`.
    fn key(&self, id: &str) -> Option<Span> {
        self.0.get(id).map(|(at, _)| *at)
    }

    /// The `i`-th choice id under `id` (its key when written as a scalar).
    fn choice(&self, id: &str, i: usize) -> Option<Span> {
        let (at, items) = self.0.get(id)?;
        Some(items.get(i).copied().unwrap_or(*at))
    }
}
