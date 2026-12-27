//! `lute test`'s run: the scripts selected, run in parallel and reported.

mod eligibility;
mod play_test;
mod quest_outcomes;
mod scenario_test;
mod shared;
mod witness;
mod yaml_spelling;

use crate::envelope::{self, CliError, Outcome, outputs};
use crate::testcmd::{
    BTreeSet, CoverageAccum, CoverageUnit, ExitCode, IntoParallelRefIterator, ParallelIterator,
    Path, PathBuf, StderrLine, canonical_key, captured, coverage_units, find_files_with_suffix,
    render_human, render_json, replay, stderr_line,
};
use play_test::{PlayScan, run_one_play, scan_play};
use scenario_test::run_one_test;
use shared::{Shared, project_dir_of};

pub(crate) use eligibility::IMPLICIT_ELIGIBLE;
pub(crate) use scenario_test::IMPLICIT_EXIT;
#[cfg(test)]
pub(crate) use witness::witness_record;
pub(crate) use witness::{run_test_for_constraint, run_test_for_context};
pub(crate) use yaml_spelling::{yaml_atom_hint, yaml_atom_hints};

/// `lute test`'s flags (0.48.0 §3.14), resolved by the dispatcher.
pub struct TestOptions<'a> {
    /// The project directory: the walk root when no operand is given, and
    /// the coverage denominator.
    pub project: &'a Path,
    /// `[<PATH>]…`: a script file, or a directory walked for scripts.
    pub paths: &'a [PathBuf],
    pub json: bool,
    pub coverage: bool,
    pub no_derive: bool,
    /// [`DiscoveryNote::Silent`] when `--project` was given.
    pub note: DiscoveryNote,
    pub build: crate::play::Build<'a>,
}

/// Whether a scenario test announces the project it resolves its document
/// against (0.52.0 §8.4): `lute test` announces it only when it discovered
/// the project (no `--project`), as the file commands do
/// ([`crate::project::discover_project`]). Resolution is the same either
/// way: each test resolves against its nearest manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryNote {
    Announce,
    Silent,
}

/// Collect the scripts `operands` select (the project directory when none):
/// a `*.test.yaml` / `*.play.yaml` file, or a directory walked for both.
/// `Err` is the exit code of the refusal.
fn select_scripts(
    project: &Path,
    operands: &[PathBuf],
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), ExitCode> {
    let walk_default = [project.to_path_buf()];
    let operands = if operands.is_empty() {
        &walk_default[..]
    } else {
        operands
    };
    let mut test_files: Vec<PathBuf> = Vec::new();
    let mut play_files: Vec<PathBuf> = Vec::new();
    for operand in operands {
        if operand.is_file() {
            let name = operand.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.ends_with(".test.yaml") {
                test_files.push(operand.clone());
            } else if name.ends_with(".play.yaml") {
                play_files.push(operand.clone());
            } else {
                let given = operand.display().to_string();
                return Err(envelope::fail(
                    CliError::usage(format!(
                        "lute test: {} is not a directory, a `*.test.yaml` or a `*.play.yaml`",
                        envelope::shown(&given, "<PATH>")
                    ))
                    .with_argument("PATH"),
                ));
            }
        } else {
            match (
                find_files_with_suffix(operand, ".test.yaml"),
                find_files_with_suffix(operand, ".play.yaml"),
            ) {
                (Ok(t), Ok(p)) => {
                    test_files.extend(t);
                    play_files.extend(p);
                }
                (Err(e), _) | (_, Err(e)) => {
                    let kind = e.kind();
                    let e = lute_manifest::io_reason(&e);
                    return Err(envelope::fail(CliError::io(
                        operand,
                        kind,
                        format!("lute: cannot walk {}: {e}", operand.display()),
                    )));
                }
            }
        }
    }
    // One run per script however many operands reach it.
    let mut seen = BTreeSet::new();
    test_files.retain(|f| seen.insert(canonical_key(f)));
    let mut seen = BTreeSet::new();
    play_files.retain(|f| seen.insert(canonical_key(f)));
    Ok((test_files, play_files))
}

pub fn run_test(options: &TestOptions) -> ExitCode {
    let TestOptions {
        project: dir,
        paths,
        json,
        coverage,
        no_derive,
        note,
        build,
    } = options;
    let (dir, json, coverage, no_derive, note) = (*dir, *json, *coverage, *no_derive, *note);
    let providers = build.providers;
    let (test_files, play_files) = match select_scripts(dir, paths) {
        Ok(files) => files,
        Err(code) => return code,
    };

    // T2-1: the project is loaded and analysed once for the whole run —
    // every test's project producer set / quest ids before the tests, the
    // plays' compiled project before the plays — and the tests, then the
    // plays, run in parallel (`RAYON_NUM_THREADS` respected). Each one's
    // stderr is captured and replayed, and its result folded, in the order
    // the sequential run reported them; the first usage/I-O failure still
    // stops the run with nothing after it printed.
    let mut results = Vec::new();
    let mut cov = CoverageAccum::default();
    let mut noted: BTreeSet<PathBuf> = BTreeSet::new();
    // Every model this run builds, once: the tests' analysis, the gates,
    // quest ids, producer sets and the plays' compile read the same project.
    // With plays the one build is the plays' compiled model, whose
    // analysis-only results the tests read (spec 0.49.0 §9.6): one
    // reconciliation per root (0.53.0 §3.10).
    let memo = if !play_files
        .iter()
        .any(|p| matches!(scan_play(p), PlayScan::Expect { .. }))
    {
        lute_model::ModelMemo::default()
    } else {
        lute_model::ModelMemo::selecting(crate::play::model_options(build))
    };
    let mut shared = match Shared::for_tests(&memo, &test_files, build) {
        Ok(shared) => shared,
        Err(stop) => return stop.answer(),
    };
    // — then the run is refused, instead of one failed test (and one
    // `<doc>:1:1` copy) per document that imports it.
    let play_roots: BTreeSet<PathBuf> = play_files
        .iter()
        .filter_map(|p| project_dir_of(p))
        .collect();
    for root in play_roots {
        shared.gates.entry(root.clone()).or_insert_with(|| {
            lute_model::reconciled_project_results_in(
                &memo,
                &root,
                providers,
                build.permission_profile,
            )
            .ok()
        });
    }
    let faults: Vec<String> = shared
        .gates
        .iter()
        .filter_map(|(root, rec)| Some(rec.as_ref()?.schema_faults(root)))
        .flatten()
        .collect();
    if !faults.is_empty() {
        for line in &faults {
            println!("{line}");
        }
        eprintln!(
            "lute test: {} schema or plugin error(s) every importing document shares; \
             refusing to run the tests",
            faults.len()
        );
        return ExitCode::from(1);
    }

    let runs: Vec<_> = test_files
        .par_iter()
        .map(|test_file| {
            let mut local = CoverageAccum::default();
            let (r, lines) = captured(|| {
                run_one_test(
                    test_file,
                    build,
                    no_derive,
                    note,
                    &shared,
                    coverage.then_some(&mut local),
                )
            });
            (r, local, lines)
        })
        .collect();
    for (r, local, lines) in runs {
        replay(lines, &mut noted);
        match r {
            Ok(r) => {
                results.push(r);
                cov.merge(local);
            }
            // A malformed test yaml or an unreadable referenced document is a
            // refusal — never a silent skip that would let a broken suite
            // report "all passed".
            Err(stop) => return stop.answer(),
        }
    }

    shared.compile_plays(&memo, &play_files, build);
    let runs: Vec<_> = play_files
        .par_iter()
        .map(|play_file| {
            let mut local = CoverageAccum::default();
            let (r, lines) = captured(|| {
                run_one_play(
                    play_file,
                    no_derive,
                    &shared,
                    coverage.then_some(&mut local),
                )
            });
            (r, local, lines)
        })
        .collect();
    for (r, local, lines) in runs {
        replay(lines, &mut noted);
        if let Some(r) = r {
            results.push(r);
            cov.merge(local);
        }
    }

    let passed = results.iter().filter(|r| r.passed).count();
    let failed = results.len() - passed;

    // #24's denominator, at beat granularity since T3-20: every coverage
    // unit ([`coverage_units`]) under the PROJECT root that no test
    // presented and no play presented, MINUS the component documents. The
    // root is the project directory — the
    // tests conventionally live in `tests/`, and measuring against the walk
    // root there made `every testable document … is named` vacuously true
    // (T1-13). `find_lute_files` is the SAME byte-sorted, symlink-deduped
    // walk whole-project `check` uses, so the two surfaces agree about what a
    // document is. Compared on canonical paths, printed as the walk spelled
    // them.
    //
    // A component is filtered out because it is UNTESTABLE, not untested: it
    // is reached only by `::use` from an importer, it is never the `file:` of
    // a `*.test.yaml`, and it produces no artifact anyone can execute
    // (`compile_all::is_component_file`'s own doc makes the identical call for
    // `--all`). Listing it would print a line no author can ever discharge,
    // which is the exact shape of the wound this release exists to close. The
    // component case already has its own honest surface, and it is not this
    // one: `W-COMPONENT-UNVERIFIED` (dsl 0.10.0 §9 rule 4, D-W) says the
    // component's contract was not verified, and says who decides.
    let coverage_root = dir.to_path_buf();
    let units: Vec<CoverageUnit> = if coverage {
        match coverage_units(&coverage_root) {
            Ok(units) => units,
            Err(e) => {
                let e = lute_manifest::io_reason(&e);
                eprintln!(
                    "lute: cannot walk {} for the untested set: {e}",
                    coverage_root.display()
                );
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };

    // T3-15: the whole report is rendered first and written once, so a
    // closed pipe (`lute test … | head`) is an exit code rather than a panic.
    let outcome = Outcome::passed(failed == 0);
    let covered = coverage.then_some((&cov, coverage_root.as_path()));
    if json {
        let payload = render_json(&results, covered, &units);
        envelope::emit_report(&outputs::TEST, outcome, &payload)
    } else {
        envelope::emit_text(&render_human(dir, &results, covered, &units), outcome)
    }
}
