//! `bridges:`: the answers to plugin calls, parsed and checked against what content reads.

use std::collections::{BTreeMap, BTreeSet};

use lute_check::FoldedEnv;
use lute_core_span::Diagnostic;
use lute_manifest::types::type_accepts;

use super::diagnostics::{E_TRACE_MOCK_TYPE, E_TRACE_MOCK_UNDECLARED, mock_diag};
use super::parse::scalar_to_text;
use super::state::coerce_state_literal;
use super::{BridgeAnswer, MockSet};

/// Parse a `bridges:` value (dsl 0.24.0 §5) — `{ <tag>: [ {<field>: value},
/// … ] }` — shared by the mock grammar and `lute play`'s per-step key.
///
/// # Errors
///
/// [`BridgesError`], whose text is the reason, unprefixed.
pub fn parse_bridges(
    v: &yaml_serde::Value,
) -> Result<BTreeMap<String, Vec<BridgeAnswer>>, BridgesError> {
    let yaml_serde::Value::Mapping(m) = v else {
        return Err(BridgesError::Shape);
    };
    let mut out = BTreeMap::new();
    for (tag, answers) in m {
        let (Some(tag), yaml_serde::Value::Sequence(answers)) = (tag.as_str(), answers) else {
            return Err(BridgesError::Shape);
        };
        let mut list = Vec::with_capacity(answers.len());
        for (i, answer) in answers.iter().enumerate() {
            let yaml_serde::Value::Mapping(fields) = answer else {
                return Err(BridgesError::AnswerNotMapping {
                    tag: tag.to_string(),
                    answer: i + 1,
                });
            };
            let mut one = Vec::with_capacity(fields.len());
            for (field, value) in fields {
                let (Some(field), Some(lit)) = (field.as_str(), scalar_to_text(value)) else {
                    return Err(BridgesError::FieldNotScalar {
                        tag: tag.to_string(),
                        answer: i + 1,
                    });
                };
                one.push((field.to_string(), lit));
            }
            list.push(one);
        }
        out.insert(tag.to_string(), list);
    }
    Ok(out)
}

/// Why [`parse_bridges`] refused a `bridges:` value. `answer` is 1-based.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgesError {
    /// Not a mapping of directive tag to a list of answers.
    Shape,
    /// Answer `answer` of `bridges.<tag>` is not a mapping.
    AnswerNotMapping { tag: String, answer: usize },
    /// Answer `answer` of `bridges.<tag>` maps a field to a non-scalar.
    FieldNotScalar { tag: String, answer: usize },
}

impl std::fmt::Display for BridgesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BridgesError::Shape => f.write_str(
                "`bridges:` must be a mapping of plugin directive tag -> a list of answers, \
                 each a mapping of bridge result field -> literal",
            ),
            BridgesError::AnswerNotMapping { tag, answer } => write!(
                f,
                "`bridges.{tag}` answer {answer} must be a mapping of bridge result field -> \
                 literal, e.g. `{{ passed: true }}`"
            ),
            BridgesError::FieldNotScalar { tag, answer } => write!(
                f,
                "`bridges.{tag}` answer {answer} must map field names to scalar literals \
                 (bool/number/string)"
            ),
        }
    }
}

impl std::error::Error for BridgesError {}

/// dsl 0.25.0 §7: the state paths a document's content may read — every
/// dotted identifier chain (`scene.check.guards.margin`) in its source
/// `text` outside its comments ([`lute_check::document_read_view`]), and in
/// the body of every `@def` it names, transitively (`def_bodies`,
/// [`FoldedEnv::def_bodies`]). Textual on purpose, like
/// `W-RELATION-UNREAD`'s scan: a chain in a string is counted too, which only
/// ever keeps a bridge result field required (the 0.24 rule), never lets a
/// read one go unanswered.
pub fn content_read_paths(text: &str, def_bodies: &BTreeMap<String, String>) -> BTreeSet<String> {
    let view = lute_check::document_read_view(text);
    let mut paths = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut todo = vec![view.as_str()];
    while let Some(text) = todo.pop() {
        let b = text.as_bytes();
        let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let mut i = 0;
        while i < b.len() {
            if !ident(b[i]) || (i > 0 && (ident(b[i - 1]) || b[i - 1] == b'.')) {
                i += 1;
                continue;
            }
            let start = i;
            let joins = |i: usize| b[i] == b'.' && b.get(i + 1).is_some_and(|c| ident(*c));
            while i < b.len() && (ident(b[i]) || joins(i)) {
                i += 1;
            }
            let chain = &text[start..i];
            if start > 0 && b[start - 1] == b'@' {
                if let Some(body) = def_bodies.get(chain)
                    && seen.insert(chain)
                {
                    todo.push(body);
                }
            } else if chain.contains('.') {
                paths.insert(chain.to_string());
            }
        }
    }
    paths
}

/// dsl 0.25.0 §7: the fields of `writes` ([`lute_runtime::bridge_result_writes`] of one
/// directive) content reads — those some path in `reads`
/// ([`content_read_paths`]) is a slot of. Per tag, not per call: answers
/// queue per tag, so a field one call's result is read at is required of
/// every answer to the tag. What a `bridges:` answer must give and its hint
/// lists.
pub fn bridge_fields_read<'d>(
    writes: &[(&'d str, &lute_manifest::schema::WriteDecl)],
    reads: &BTreeSet<String>,
) -> BTreeSet<&'d str> {
    writes
        .iter()
        .filter(|(_, w)| reads.iter().any(|p| write_lands_on(w, p)))
        .map(|(f, _)| *f)
        .collect()
}

/// Whether declared state path `path` is a slot `write` can land on: its
/// scope and literal segments match, a `fromAttr` segment matches any one.
fn write_lands_on(write: &lute_manifest::schema::WriteDecl, path: &str) -> bool {
    let mut segs = path.split('.');
    if segs.next() != Some(write.scope.as_str()) {
        return false;
    }
    let rest: Vec<&str> = segs.collect();
    rest.len() == write.path.len()
        && write.path.iter().zip(&rest).all(|(p, s)| match p {
            lute_manifest::types::PathSegment::Literal(l) => l == s,
            lute_manifest::types::PathSegment::FromAttr { .. } => true,
        })
}

/// dsl 0.24.0 §5 / 0.25.0 §7: every `bridges:` answer against the plugin
/// directive it answers. The tag names a directive whose effects read a
/// `bridgeResult`; an answer gives no field those effects do not read, and
/// every field content reads — one some path in `reads` ([`content_read_paths`])
/// lands a write of ([`write_lands_on`]); each value fits the declared type of
/// every state slot this document's calls of the tag write it to. A field no
/// content reads MAY be left out. A tag, field or slot miss is
/// [`E_TRACE_MOCK_UNDECLARED`]; a value that does not fit, or an answer
/// missing a read field, is [`E_TRACE_MOCK_TYPE`] — the `state:` codes, since
/// an answer is a supplied value of those slots. Each is anchored at the
/// offending tag key, answer or field key in the mock's text ([`MOCK_TEXT`](super::MOCK_TEXT)).
pub fn validate_bridges(
    mocks: &MockSet,
    folded: &FoldedEnv,
    snapshot: &lute_manifest::snapshot::CapabilitySnapshot,
    reads: &BTreeSet<String>,
) -> Vec<Diagnostic> {
    let at = &mocks.bridge_spans;
    let mut out = Vec::new();
    for (tag, answers) in &mocks.bridges {
        let reads_of = snapshot
            .directives
            .get(tag)
            .map_or_default(lute_runtime::bridge_result_writes);
        if reads_of.is_empty() {
            let bridged = snapshot
                .directives
                .values()
                .filter(|d| !lute_runtime::bridge_result_writes(d).is_empty())
                .map(|d| d.name.as_str());
            let sugg = lute_manifest::suggest::nearest(tag, bridged, 2)
                .map_or_default(|k| format!(" — did you mean `{k}`?"));
            out.push(mock_diag(
                E_TRACE_MOCK_UNDECLARED,
                format!(
                    "`bridges.{tag}` answers no plugin call: no resolved directive `::{tag}` \
                     reads a bridge result{sugg}"
                ),
                at.tag(tag),
            ));
            continue;
        }
        let fields: Vec<&str> = reads_of.iter().map(|(f, _)| *f).collect();
        let slot_type = |write: &lute_manifest::schema::WriteDecl| {
            folded
                .env
                .state
                .iter()
                .find(|(p, _)| write_lands_on(write, p))
                .map(|(_, d)| &d.ty)
        };
        let required = bridge_fields_read(&reads_of, reads);
        let shape = lute_runtime::bridge_answer_shape(
            reads_of
                .iter()
                .filter(|(f, _)| required.contains(f))
                .map(|(f, w)| (*f, slot_type(w))),
        );
        for (i, answer) in answers.iter().enumerate() {
            let n = i + 1;
            for (field, _) in answer {
                if !fields.contains(&field.as_str()) {
                    out.push(mock_diag(
                        E_TRACE_MOCK_UNDECLARED,
                        format!(
                            "`bridges.{tag}` answer {n} gives `{field}`, which no effect of \
                             `::{tag}` reads (it reads: {})",
                            fields.join(", ")
                        ),
                        at.field(tag, i, field),
                    ));
                }
            }
            let mut lacked = BTreeSet::new();
            for (field, write) in &reads_of {
                let Some((_, lit)) = answer.iter().find(|(f, _)| f == field) else {
                    if required.contains(field) && lacked.insert(*field) {
                        out.push(mock_diag(
                            E_TRACE_MOCK_TYPE,
                            format!(
                                "`bridges.{tag}` answer {n} lacks `{field}`, which content reads \
                                 — an answer gives every bridge result `::{tag}` content reads: \
                                 `{shape}`"
                            ),
                            at.answer(tag, i),
                        ));
                    }
                    continue;
                };
                let slots: Vec<_> = folded
                    .env
                    .state
                    .iter()
                    .filter(|(p, _)| write_lands_on(write, p))
                    .collect();
                if slots.is_empty() {
                    out.push(mock_diag(
                        E_TRACE_MOCK_UNDECLARED,
                        format!(
                            "`bridges.{tag}` answers `{field}`, but no `::{tag}` call of this \
                             document writes it to a declared state slot — nothing reads the \
                             answer"
                        ),
                        at.field(tag, i, field),
                    ));
                    continue;
                }
                for (path, decl) in slots {
                    let ok = coerce_state_literal(&decl.ty, lit)
                        .is_some_and(|l| type_accepts(&decl.ty, &l));
                    if !ok {
                        out.push(mock_diag(
                            E_TRACE_MOCK_TYPE,
                            format!(
                                "`bridges.{tag}` answer {n}: `{field}: {lit}` is not compatible \
                                 with `{path}`'s declared type"
                            ),
                            at.field(tag, i, field),
                        ));
                    }
                }
            }
        }
    }
    out
}
