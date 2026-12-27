//! One expect-carrying `*.play.yaml`, scanned and run through `lute play`'s walk.

use super::shared::{Shared, project_dir_of};
use crate::testcmd::{
    ArmRow, BTreeMap, CoverageAccum, ExpectMiss, Path, TestResult, arm_row_key, canonical_key,
    display_path,
};

/// What `lute test` needs to know about a `*.play.yaml` before running it.
pub(crate) enum PlayScan {
    /// No `expect:` anywhere — not a test; `lute play` runs it, `lute test`
    /// does not.
    NoExpect,
    /// Carries an `expect:`; `declares_exit` when the top-level one names
    /// `exit:` (the opt-in for a halted play).
    Expect { declares_exit: bool },
    /// Unreadable or not YAML — reported, never skipped in silence.
    Broken(String),
}

/// Does this play carry any `expect:` — top-level or on any step?
pub(crate) fn scan_play(play_file: &Path) -> PlayScan {
    let text = match std::fs::read_to_string(play_file) {
        Ok(t) => t,
        Err(e) => {
            return PlayScan::Broken(format!(
                "cannot read the play: {}",
                lute_manifest::io_reason(&e)
            ));
        }
    };
    let top: yaml_serde::Value = match yaml_serde::from_str(&text) {
        Ok(v) => v,
        Err(e) => return PlayScan::Broken(format!("malformed play YAML: {e}")),
    };
    let top_expect = top.get("expect");
    let step_expect = top
        .get("steps")
        .and_then(|s| s.as_sequence())
        .is_some_and(|steps| steps.iter().any(|s| s.get("expect").is_some()));
    if top_expect.is_none() && !step_expect {
        return PlayScan::NoExpect;
    }
    PlayScan::Expect {
        declares_exit: top_expect.is_some_and(|e| e.get("end").is_some()),
    }
}

/// Run one expect-carrying play (dsl 0.22.0 §4) through the SAME walk and
/// judge `lute play` uses. `None` for a play without `expect:`. The project
/// is `--project`, else the nearest `lute.project.yaml` above the play. A
/// play that could not run (usage error, no project) is a FAILURE naming
/// why; a play that halted fails unless its top-level `expect:` declares the
/// exit — the rule an incomplete trace follows (T1-13). When `cov` is `Some`,
/// every document, beat and entry the play presented counts as covered, and
/// every branch/hub it answered joins the choice rows (T3-20).
pub(crate) fn run_one_play(
    play_file: &Path,
    no_derive: bool,
    shared: &Shared,
    cov: Option<&mut CoverageAccum>,
) -> Option<TestResult> {
    // One `error:` line per usage error, each plain text.
    let refused = |lute_file: String, why: &str| {
        let lines = why
            .lines()
            .map(|l| format!("error: {}", lute_core_span::plain_message(l)))
            .collect();
        let mut r = TestResult::refused(play_file, lute_file, "invalid", lines);
        r.kind = "play";
        Some(r)
    };
    let declares_exit = match scan_play(play_file) {
        PlayScan::NoExpect => return None,
        PlayScan::Expect { declares_exit } => declares_exit,
        PlayScan::Broken(why) => return refused(String::new(), &why),
    };
    let Some(project_dir) = project_dir_of(play_file) else {
        return refused(
            String::new(),
            "no `lute.project.yaml` above this play — a play runs a project; run `lute \
             test` on a script inside one",
        );
    };
    let project_display = display_path(&project_dir);
    let Some(play_project) = shared.plays.get(&project_dir) else {
        return refused(
            project_display,
            "the project's compiled play input is unavailable",
        );
    };
    let run = match crate::play::run_play_for_test(play_project, play_file, !no_derive) {
        Ok(run) => run,
        Err(why) => return refused(project_display, &why),
    };
    if let Some(cov) = cov {
        cov.plays += 1;
        let mut canonical: BTreeMap<String, String> = BTreeMap::new();
        let mut canon = |doc: &str| -> String {
            canonical
                .entry(doc.to_string())
                .or_insert_with(|| canonical_key(&project_dir.join(doc)))
                .clone()
        };
        for doc in &run.presented_docs {
            let c = canon(doc);
            cov.traced_files.insert(c.clone());
            cov.play_files.insert(c);
        }
        for (doc, id) in &run.presented {
            let unit = (canon(doc), id.clone());
            cov.units.insert(unit.clone());
            cov.play_units.insert(unit);
        }
        for c in &run.choices {
            let file = display_path(&project_dir.join(&c.document));
            let row = cov.choice_row(&canon(&c.document), &file, &c.id);
            row.chosen.extend(c.chose.iter().cloned());
            row.eligible.extend(c.offered.iter().cloned());
            row.total = row.total.max(c.total);
        }
        if let Some(maps) = play_project.coverage_maps() {
            for arm in &run.arms {
                let Some(source) = maps
                    .documents
                    .get(&arm.document)
                    .and_then(|map| map.by_addr.get(&arm.position))
                else {
                    continue;
                };
                let component = source.component.as_ref().and_then(|c| {
                    maps.components
                        .get(&c.name)
                        .map(|path| lute_trace::ComponentSite {
                            name: c.name.clone(),
                            file: project_dir.join(path).display().to_string(),
                            scope: c.scope.clone(),
                        })
                });
                let file = display_path(&project_dir.join(&arm.document));
                let site = lute_trace::report::site_key_in(&source.span, component.as_ref());
                let key = arm_row_key(&file, &site, component.as_ref());
                let row = cov.arms.entry(key).or_insert_with(|| {
                    ArmRow::new(
                        source
                            .authored_id
                            .clone()
                            .unwrap_or_else(|| arm.label.clone()),
                        source.guard,
                    )
                });
                row.total = row.total.max(arm.total);
                row.chosen.insert(if source.guard {
                    if arm.result.starts_with("arm ") {
                        lute_trace::report::GUARD_TAKEN.to_string()
                    } else {
                        lute_trace::report::GUARD_SKIPPED.to_string()
                    }
                } else {
                    arm.result.clone()
                });
            }
        }
    }
    let mut misses = run.misses;
    if run.exit != "complete" && !declares_exit {
        misses.push(ExpectMiss {
            step: None,
            label: None,
            occasion: None,
            repetition: None,
            key: "end".to_string(),
            expected: "complete (a halted play fails unless its top-level `expect:` declares \
                       how it ends, e.g. `expect: { end: incomplete }`)"
                .to_string(),
            actual: run.exit.to_string(),
        });
    }
    Some(TestResult {
        test_file: play_file.to_path_buf(),
        kind: "play",
        lute_file: project_display,
        exit: run.exit.to_string(),
        end: Some(run.end.to_string()),
        passed: misses.is_empty(),
        expectations: Vec::new(),
        misses,
        autopicked: Vec::new(),
        refusal: None,
        unresolved: Vec::new(),
        forced_unknown: Vec::new(),
        visited: run
            .presented
            .iter()
            .flat_map(|(document, id)| {
                [
                    format!("document:{document}"),
                    format!("branch:{document}:{id}"),
                    format!("hub:{document}:{id}"),
                ]
            })
            .chain(run.choices.iter().flat_map(|choice| {
                choice
                    .chose
                    .as_ref()
                    .map(|option| {
                        [
                            format!("choice:{}:{}.{}", choice.document, choice.id, option),
                            format!("branch:{}:{}.{}", choice.document, choice.id, option),
                            format!("hub:{}:{}.{}", choice.document, choice.id, option),
                        ]
                    })
                    .into_iter()
                    .flatten()
            }))
            .collect(),
        completed_quests: run.completed_quests,
        notes: run.notes,
    })
}
