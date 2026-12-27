//! Checking the `state:` seeds of a mock against the schema.

use std::collections::BTreeSet;

use lute_check::FoldedEnv;
use lute_core_span::{Diagnostic, Span};
use lute_manifest::types::{Literal, Type, type_accepts};
use lute_syntax::ast::Document;

use super::MockSet;
use super::diagnostics::{E_TRACE_MOCK_TYPE, E_TRACE_MOCK_UNDECLARED, mock_diag};

/// Coerce a raw `--state`/mock literal into a manifest [`Literal`] *in the
/// declared type's domain* so [`type_accepts`] can judge it — the same
/// idiom `lute-check/src/check.rs`'s `persist_literal` uses for the persist
/// sugar's `value` attr, adapted for a bare string (a CLI flag/YAML scalar
/// has no `AttrValue::BoolTrue`/`Ref` shape to distinguish). A `bool` target
/// accepts only the literal strings `"true"`/`"false"`; a `number` target
/// parses the string as `f64`; every other target (`enum`/`str`/`domain`/…)
/// keeps the value VERBATIM as [`Literal::Str`], so an enum member is judged
/// by string membership via `type_accepts` itself. `None` means the value
/// cannot inhabit the target's shape at all (a hard type error).
pub(crate) fn coerce_state_literal(ty: &Type, raw: &str) -> Option<Literal> {
    match ty {
        Type::Bool => match raw {
            "true" => Some(Literal::Bool(true)),
            "false" => Some(Literal::Bool(false)),
            _ => None,
        },
        Type::Int => raw.parse::<i64>().ok().map(Literal::Int),
        Type::Double => raw.parse::<f64>().ok().map(Literal::Double),
        _ => Some(Literal::Str(raw.to_string())),
    }
}

/// §1.1 (dsl 0.5.1): a RESERVED `quest.<id>.state`/`quest.<id>.
/// objectives.<oid>.done` `--state` NEVER takes the ordinary schema-decl
/// branch below — checked FIRST, unconditionally — even when the traced
/// document itself DEFINES `<quest id>`: `check_quest`
/// (`lute-check/src/match_check.rs`) synthesizes a `folded.env.state.decls`
/// entry for a LOCAL quest's OWN reserved paths too (the engine's real
/// `state` enum `[active, complete, failed]`, no `default:`, no `unset`
/// member — `unset` is the pre-activation ABSENCE of a value, never an
/// enum member). Falling through to that decl would (a) admit the mock
/// unconditionally via ordinary schema-declaredness, bypassing §1.1's
/// "document REFERENCES it" gate entirely, and (b) reject a genuinely
/// referenced `--state quest.<id>.state=unset` via `type_accepts` against
/// an enum that has no `unset` member — both wrong. Local and foreign
/// quests are therefore unified into ONE admission rule: does the
/// document reference this exact path
/// ([`crate::quest_refs::collect_referenced_reserved_quest_paths`]),
/// checked against the reserved path's OWN domain (`active|complete|
/// failed|unset` for `.state`, `true|false` for `.objectives.*.done`)
/// rather than the synthesized schema `Type`. A reserved path the
/// document does NOT reference, or an ordinary undeclared path, is
/// unchanged: `E-TRACE-MOCK-UNDECLARED`, identity and message untouched
/// (Appendix A).
pub(crate) fn validate_state(
    mocks: &MockSet,
    folded: &FoldedEnv,
    doc: &Document,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut referenced_reserved: Option<BTreeSet<String>> = None;
    let mut referenced_entry_reads: Option<BTreeSet<String>> = None;
    for (path, literal, at) in &mocks.state {
        // dsl 0.24.0 §1: `clock.*` is derived from the clock's day / slot
        // paths, never stored — a seed of it would contradict them.
        if let Some(clock) = folded
            .env
            .clock
            .as_ref()
            .filter(|_| lute_manifest::clock::is_clock_path(path))
        {
            let message = if path == lute_manifest::clock::CLOCK_ENDED {
                // No day or slot seed ends the clock: only an advance past
                // its last position does, which a play script takes.
                let last = clock
                    .last_at()
                    .map_or_default(|l| format!(" ({})", clock.describe(l)));
                format!(
                    "`--state {path}=…` seeds `{path}`, which turns true only when an `advance:` \
                     ends the clock — no mock may set it, and no day or slot seed makes it true; \
                     check the moment in a `lute play` script that advances past the clock's \
                     last position{last}, with `expect: {{ clock: {{ ended: true }} }}`"
                )
            } else {
                let seedable = match &clock.slot {
                    Some(slot) => format!("`{}` / `{slot}`", clock.day),
                    None => format!("`{}`", clock.day),
                };
                format!(
                    "`--state {path}=…` seeds a path the clock derives from its day and slot, \
                     which no mock may set — seed {seedable} instead"
                )
            };
            out.push(mock_diag(E_TRACE_MOCK_UNDECLARED, message, *at));
            continue;
        }
        if lute_runtime::eval::is_reserved_quest_path(path) {
            let referenced = referenced_reserved.get_or_insert_with(|| {
                let mut set = crate::quest_refs::collect_referenced_reserved_quest_paths(doc);
                // A scene beat's frontmatter `when:` is a read too: trace
                // judges it (the beat-when note), so its seed must be legal.
                if let Some(when) = folded.typed.beat.as_ref().and_then(|b| b.when.as_ref()) {
                    crate::quest_refs::collect_referenced_in_raw(
                        &when.raw,
                        lute_runtime::eval::is_reserved_quest_path,
                        &mut set,
                    );
                }
                // dsl 0.26.0 §7 (T1-7): so is a prerequisite — a scene's
                // `after:`, a bundle beat's `after=` — the eligibility the
                // harness judges reads the quest states it names.
                let afters = folded.typed.after.as_deref().into_iter().chain(
                    doc.beats
                        .iter()
                        .filter_map(|b| b.after.as_ref().map(|(a, _)| a.as_str())),
                );
                for after in afters {
                    crate::quest_refs::collect_prereq_quest_paths(after, &mut set);
                }
                set
            });
            // dsl 0.26.0 §7 (T3-5): a quest document may seed its OWN quests'
            // reserved paths — the walk starts the quest there — read or not;
            // under a resolved project, a quest's status may be seeded for any
            // quest of the project (a save's history, as `accepts:`).
            let own = {
                let id = path.split('.').nth(1).unwrap_or_default();
                doc.quests.iter().any(|q| q.id == id)
                    || (path == &format!("quest.{id}.state")
                        && mocks
                            .project_quests
                            .as_ref()
                            .is_some_and(|p| p.contains(id)))
            };
            if own || referenced.contains(path) {
                if !reserved_quest_literal_valid(path, literal) {
                    out.push(mock_diag(
                        E_TRACE_MOCK_TYPE,
                        format!(
                            "`--state {path}={literal}` is not compatible with `{path}`'s reserved \
                             domain ({})",
                            reserved_quest_domain_text(path)
                        ),
                        *at,
                    ));
                }
                continue;
            }
            out.push(reserved_quest_unreferenced_diag(path, *at));
            continue;
        }
        // dsl 0.19.0 §5 / 0.22.0 §7: an entry's read flags
        // (`entry.<id>.read` / `.everRead`, an `entriesRead:` seed) are
        // admitted when the document declares that entry OR reads either
        // flag of it from any CEL slot — the reserved-quest-path rule above,
        // checked against the reserved `bool` domain. A save that read the
        // entry is one fact with two tiers, so both flags go together.
        if let Some(id) = lute_manifest::semantics::cel_paths::reserved_entry_id(path) {
            let referenced = folded.env.state.contains(path)
                || doc.entries.iter().any(|e| e.id == id)
                || referenced_entry_reads
                    .get_or_insert_with(|| {
                        crate::quest_refs::collect_referenced_entry_read_paths(doc)
                            .iter()
                            .filter_map(|p| {
                                lute_manifest::semantics::cel_paths::reserved_entry_id(p)
                                    .map(str::to_string)
                            })
                            .collect()
                    })
                    .contains(id);
            if !referenced {
                out.push(undeclared_diag(path, *at));
            } else if !matches!(literal.as_str(), "true" | "false") {
                out.push(mock_diag(
                    E_TRACE_MOCK_TYPE,
                    format!(
                        "`--state {path}={literal}` is not compatible with `{path}`'s reserved \
                         domain (true, false)"
                    ),
                    *at,
                ));
            }
            continue;
        }
        if let Some(decl) = folded.env.state.get(path) {
            let ok = coerce_state_literal(&decl.ty, literal)
                .is_some_and(|lit| type_accepts(&decl.ty, &lit));
            // dsl 0.27.0 §2 (T1-2): a `{ domain: K }` / `{ entity: K }` path
            // over a closed `K` takes a member of `K` — the rule `::set` and
            // `lute play` apply — and a refused enum literal names its members.
            let not_member = state_member_problem(&folded.env.state, path, literal);
            if !ok || not_member.is_some() {
                out.push(mock_diag(
                    E_TRACE_MOCK_TYPE,
                    format!(
                        "`--state {path}={literal}` is not compatible with `{path}`'s declared \
                         type{}",
                        not_member.map_or_default(|why| format!(": {why}"))
                    ),
                    *at,
                ));
            }
            continue;
        }
        out.push(undeclared_diag(path, *at));
    }
    out
}

/// Why `literal` is no member of the finite string domain declared at
/// `path` — a `{ domain: K }` / `{ entity: K }` path's closed `K`, or an
/// inline enum — naming the members and the nearest one; `None` when it is
/// one, or the path has no such domain.
pub fn state_member_problem(
    schema: &lute_check::StateView,
    path: &str,
    literal: &str,
) -> Option<String> {
    let (domain, members) = match schema.domain_members(path) {
        Some((domain, members)) => (domain.as_str(), members.as_slice()),
        // An inline `{ enum: […] }` has no name of its own: its path is it.
        None => (path, schema.string_members(path)?),
    };
    lute_runtime::session::member_of(domain, members, literal)
        .err()
        .map(|e| e.to_string())
}

/// `E-TRACE-MOCK-UNDECLARED` for `path` (dsl 0.4.0 §4.3, 0.1 §11.1.1) —
/// shared by [`validate_state`]'s two "no admissible schema/reserved
/// entry" exits (ordinary undeclared path; reserved path the document
/// does not reference) so the message stays byte-identical either way.
fn undeclared_diag(path: &str, at: Option<Span>) -> Diagnostic {
    mock_diag(
        E_TRACE_MOCK_UNDECLARED,
        format!(
            "`--state {path}=…` names a state path not declared in the resolved schema \
             (a typo in a mock fails exactly as it does in a document)"
        ),
        at,
    )
}

/// A seed of a reserved quest path (a `quests:` entry, or `state:` /
/// `--state` on `quest.<id>.…`) that no condition of this document reads.
fn reserved_quest_unreferenced_diag(path: &str, at: Option<Span>) -> Diagnostic {
    mock_diag(
        E_TRACE_MOCK_UNDECLARED,
        format!(
            "the seed of `{path}` (a `quests:` entry or `state:`/`--state` seed) is refused: \
             no condition in this document — body slot, beat `when:` or `after:` — reads it, so the \
             seed could not change the walk"
        ),
        at,
    )
}

/// `true` iff `literal` inhabits the reserved path's own domain (§1.1):
/// `active|complete|failed|unset` for `quest.<id>.state`, `true|false` for
/// `quest.<id>.objectives.<oid>.done` (and dsl 0.24.0 §2's `.failed`), the
/// failure reasons for `quest.<id>.failedBy`.
fn reserved_quest_literal_valid(path: &str, literal: &str) -> bool {
    if lute_runtime::eval::is_reserved_quest_objective_done_path(path) {
        matches!(literal, "true" | "false")
    } else if lute_runtime::eval::is_reserved_quest_failed_by_path(path) {
        matches!(
            literal,
            "unset" | "fail" | "by" | "until" | "subquest" | "cascade" | "superseded"
        )
    } else {
        matches!(literal, "active" | "complete" | "failed" | "unset")
    }
}

fn reserved_quest_domain_text(path: &str) -> &'static str {
    if lute_runtime::eval::is_reserved_quest_objective_done_path(path) {
        "true, false"
    } else if lute_runtime::eval::is_reserved_quest_failed_by_path(path) {
        "unset, fail, by, until, subquest, cascade, superseded"
    } else {
        "active, complete, failed, unset"
    }
}
