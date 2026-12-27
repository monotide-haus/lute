//! One scenario test run as a witness for another command.

use super::DiscoveryNote;
use super::scenario_test::run_one_test;
use super::shared::Shared;
use crate::play::Stop;
use crate::testcmd::{NodeKey, NodeKind, Path, TestResult};

/// Run one scenario test in-process over `memo`'s models and report only a
/// quest completion transition observed by its trace. Seeded `complete`
/// status is not enough.
pub(crate) fn run_test_for_constraint(
    memo: &lute_model::ModelMemo,
    script: &Path,
    quest: &str,
    build: &crate::play::Build<'_>,
) -> bool {
    witness_run(memo, script, build).is_some_and(|result| result.completed_quests.contains(quest))
}

/// Execute one scenario test in-process over `memo`'s models and report
/// whether its trace visited a graph target. This deliberately uses the same
/// trace runner as `constraints --all-scripts`; static YAML mentions are
/// never treated as witnesses.
pub(crate) fn run_test_for_context(
    memo: &lute_model::ModelMemo,
    script: &Path,
    target: &NodeKey,
    build: &crate::play::Build<'_>,
) -> bool {
    witness_run(memo, script, build).is_some_and(|result| result_visits_target(&result, target))
}

/// One witness script's test run over `memo`'s models; `None` when it could
/// not run.
fn witness_run(
    memo: &lute_model::ModelMemo,
    script: &Path,
    build: &crate::play::Build<'_>,
) -> Option<TestResult> {
    let files = [script.to_path_buf()];
    // The command that asked for a witness answers for itself: what stops a
    // script's run is only printed.
    let shared = Shared::for_tests(memo, &files, build)
        .map_err(Stop::print)
        .ok()?;
    // A witness run announces as 0.51 did; only `lute test` knows whether
    // its project was given (0.52.0 §8.4).
    run_one_test(script, build, false, DiscoveryNote::Announce, &shared, None)
        .map_err(Stop::print)
        .ok()
}

/// Everything a witness test run decides, for comparing two runs: its
/// outcome, the trace it observed and its refusal diagnostics.
#[cfg(test)]
pub(crate) fn witness_record(
    memo: &lute_model::ModelMemo,
    script: &Path,
    build: &crate::play::Build<'_>,
) -> String {
    match witness_run(memo, script, build) {
        None => "not run".to_string(),
        Some(r) => format!(
            "passed={} exit={} end={:?} refusal={:?} completed={:?} visited={:?} autopicked={:?} notes={:?} lute={}",
            r.passed,
            r.exit,
            r.end,
            r.refusal,
            r.completed_quests,
            r.visited,
            r.autopicked,
            r.notes,
            r.lute_file
        ),
    }
}

fn result_visits_target(result: &TestResult, target: &NodeKey) -> bool {
    if target.kind == NodeKind::Quest && result.completed_quests.contains(&target.key) {
        return true;
    }
    if target.kind == NodeKind::Choice {
        let Some((document, tail)) = target.key.rsplit_once(':') else {
            return false;
        };
        let Some((parent, option)) = tail.rsplit_once('.') else {
            return false;
        };
        let Some(result_document) = traced_document_id(&result.lute_file) else {
            return false;
        };
        if result_document != document {
            return false;
        }
        let suffix = format!(":{parent}:{option}");
        return result.visited.iter().any(|entry| entry.ends_with(&suffix));
    }
    let suffix = format!(":{}", target.key);
    result
        .visited
        .iter()
        .any(|entry| entry == &target.canonical() || entry.ends_with(&suffix))
}

fn traced_document_id(path: &str) -> Option<String> {
    let source = std::fs::read_to_string(path).ok()?;
    let (document, _) = lute_syntax::parse(&source);
    yaml_serde::from_str::<yaml_serde::Value>(&document.meta.raw_yaml)
        .ok()?
        .get("id")
        .and_then(yaml_serde::Value::as_str)
        .map(str::to_string)
}
