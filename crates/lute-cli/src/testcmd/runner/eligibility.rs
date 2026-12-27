//! Whether a presented entry, beat or scene was eligible, and why not.

use crate::testcmd::{BTreeSet, TraceReport, trace_beat_with_check, trace_entries_with_check};

/// The `expected` text of the `eligible` expectation a test carries
/// implicitly for a presented entry / beat / scene whose `when` is false
/// (dsl 0.26.0 §7, T1-7).
pub(crate) const IMPLICIT_ELIGIBLE: &str = "an eligible presentation, or an `eligible:` assertion";

/// Prerelease N3, round-5 T3-12: the premise that makes presented `id`
/// ineligible, named for the miss line — an entry an earlier read spent
/// (which read), else the verdict the session's eligibility rule gave it
/// ([`TraceReport::premises`]: its `when`, its `after:` / `after=` with the
/// mocks it needs, a spent `once`, a holding `spentBy`), else its `when`.
pub(crate) fn ineligible_why(report: &TraceReport, id: &str) -> String {
    let entry_heads: Vec<Option<&String>> = report
        .steps
        .iter()
        .filter_map(|s| match s {
            lute_trace::Step::Entry { id: e, spent, .. } if e == id => Some(spent.as_ref()),
            _ => None,
        })
        .collect();
    if let Some(at) = entry_heads.iter().position(Option::is_some) {
        let once = entry_heads[at].map_or("", String::as_str);
        let flag = if once == "run" { "read" } else { "everRead" };
        let by = if at > 0 {
            "an earlier presentation in this test read it".to_string()
        } else if once == "run" {
            format!("the mocked `entriesRead: {{ run: [{id}] }}` read it")
        } else {
            format!("the mocked `entriesRead:` (`{{ user: [{id}] }}` or `run:`) read it")
        };
        return format!("it is `once=\"{once}\"` and already spent — {by} (`entry.{id}.{flag}`)");
    }
    match report.premises.get(id) {
        Some(why) => why.clone(),
        None => "its `when` is false".to_string(),
    }
}

/// Every presented lore entry / bundle beat — and the traced scene itself
/// (dsl 0.26.0 §7, T1-7) — with its eligibility verdict, in presentation
/// order: `Some(true)` eligible (or no `when`), `Some(false)` not, `None`
/// undecided under the mocks.
pub(crate) fn presented_eligibility(report: &TraceReport) -> Vec<(String, Option<bool>)> {
    report
        .scene_eligible
        .iter()
        .cloned()
        .chain(report.steps.iter().filter_map(|s| match s {
            lute_trace::Step::Entry { id, eligible, .. }
            | lute_trace::Step::Beat { id, eligible, .. } => Some((id.clone(), *eligible)),
            _ => None,
        }))
        .collect()
}

/// Does the test's `expect.eligible` assert the verdict of the presented
/// `id`? The scalar form covers every presented one, the map form the ids
/// it names (dsl 0.24.0, T3-5).
pub(crate) fn eligibility_asserted(id: &str, asserted: Option<&yaml_serde::Value>) -> bool {
    match asserted {
        None => false,
        Some(yaml_serde::Value::Mapping(m)) => m
            .keys()
            .filter_map(yaml_serde::Value::as_str)
            .any(|k| names_presented(id, k)),
        Some(_) => true,
    }
}

/// Does the `expect.eligible` key `id` name the presented entry / beat `p`
/// (a local id matches its canonical `<document id>.<id>`)?
pub(crate) fn names_presented(p: &str, id: &str) -> bool {
    p == id || p.ends_with(&format!(".{id}"))
}

/// `checked` (dsl 0.24.0, T3-5): the entry / bundle beat of `input`'s
/// document is presented alone, from the mocked start, and its head's
/// verdict read back. Empty when the document declares no such entry or
/// beat.
pub(crate) fn eligibility_alone(
    doc: &lute_syntax::ast::Document,
    input: &lute_check::CheckInput,
    checked: &lute_check::CheckResult,
    mocks: &lute_trace::mock::MockSet,
    id: &str,
    project_asserts: Option<&BTreeSet<String>>,
) -> Option<TraceReport> {
    let checked = checked.clone();
    let (report, _) = if doc.entries.iter().any(|e| e.id == id) {
        trace_entries_with_check(input, checked, mocks.clone(), &[id], project_asserts)
    } else if doc
        .beats
        .iter()
        .any(|b| names_presented(id, &b.id) || b.id == id)
    {
        trace_beat_with_check(input, checked, mocks.clone(), id, project_asserts)
    } else {
        return None;
    };
    Some(report)
}

/// A note for every presented entry / bundle beat / scene whose `when` is
/// undecided under the test's mocks — trace presents it anyway — unless the
/// test's `expect.eligible` asserts that verdict. A `when` that is false is
/// no note: the test fails on it (dsl 0.26.0 §7, T1-7).
pub(crate) fn ineligible_notes(
    report: &TraceReport,
    asserted: Option<&yaml_serde::Value>,
) -> Vec<String> {
    presented_eligibility(report)
        .into_iter()
        // A scene's undecided `when` is the trace's own beat-`when` note.
        .filter(|(id, _)| report.scene_eligible.as_ref().is_none_or(|(s, _)| s != id))
        .filter(|(id, eligible)| eligible.is_none() && !eligibility_asserted(id, asserted))
        .map(|(id, _)| {
            let local = id.rsplit('.').next().unwrap_or(&id);
            format!(
                "`{id}` may not be eligible under these mocks (its `when` is undecided); the \
                 test presents it anyway — assert it with `expect: {{ eligible: {{ {local}: \
                 true|false }} }}` or supply what its `when` reads"
            )
        })
        .collect()
}
