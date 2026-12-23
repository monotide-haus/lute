//! dsl 0.3.0 §5: asserting a fact of a relation with `key:` supersedes the
//! live fact on the same key, wherever the fact is asserted.

use crate::support;

use support::{run_cli, TempProject};

/// `outcome` is keyed on `(pr, phase)`: one verdict each. The schema seeds a
/// failed review and a failed merge; `s.review` asserts two verdicts for the
/// review of `pr1`.
fn project(tag: &str) -> TempProject {
    let dir = TempProject::new(tag);
    dir.write(
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n",
    );
    dir.write(
        "world.schema.yaml",
        "entities:\n  pr: { members: [pr1, pr2] }\n  phase: { members: [review, merge] }\n  \
         verdict: { members: [failed, pending, passed] }\nrelations:\n  \
         outcome: { args: [pr, phase, verdict], tier: run, key: [0, 1] }\nfacts:\n  \
         - \"outcome(pr1, review, failed)\"\n  - \"outcome(pr1, merge, failed)\"\n",
    );
    dir.write(
        "review.lute",
        "---\nkind: scene\nid: s.review\non: talk\nuses: [world.schema.yaml]\n---\n\n## Review\n\
         ::assert{ outcome(pr1, review, pending) }\n::assert{ outcome(pr1, review, passed) }\n\
         @narrator: Done.\n",
    );
    dir
}

#[test]
fn play_supersedes_seeded_asserted_and_engine_facts() {
    let dir = project("keyed-play");
    let script = dir.write(
        "s.play.yaml",
        r#"facts: ["outcome(pr2, review, failed)", "outcome(pr2, review, passed)"]
steps:
  - occasion: talk
    expect:
      facts: ["outcome(pr1, review, passed)", "outcome(pr1, merge, failed)", "outcome(pr2, review, passed)"]
      notFacts: ["outcome(pr1, review, failed)", "outcome(pr1, review, pending)", "outcome(pr2, review, failed)"]
  - engine: { facts: ["outcome(pr1, merge, passed)"] }
    expect:
      facts: ["outcome(pr1, merge, passed)", "outcome(pr1, review, passed)"]
      notFacts: ["outcome(pr1, merge, failed)"]
"#,
    );
    let out = run_cli([
        "play".as_ref(),
        "--project".as_ref(),
        dir.path().as_os_str(),
        "--script".as_ref(),
        script.as_os_str(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    // The transcript retracts what each assert superseded, before it: a host
    // mirroring facts from the records stays in step.
    let mut rest: &str = &text;
    for line in [
        "retract outcome(pr1, review, failed)",
        "assert outcome(pr1, review, pending)",
        "retract outcome(pr1, review, pending)",
        "assert outcome(pr1, review, passed)",
        "retract outcome(pr1, merge, failed)",
        "assert outcome(pr1, merge, passed)",
    ] {
        let at = rest
            .find(line)
            .unwrap_or_else(|| panic!("`{line}` missing or out of order:\n{text}"));
        rest = &rest[at + line.len()..];
    }
}

#[test]
fn a_test_walk_supersedes_mocked_and_seeded_facts() {
    let dir = project("keyed-test");
    dir.write(
        "review.test.yaml",
        r#"file: review.lute
facts: ["outcome(pr2, review, failed)", "outcome(pr2, review, passed)"]
expect:
  end: complete
  facts: ["outcome(pr1, review, passed)", "outcome(pr1, merge, failed)", "outcome(pr2, review, passed)"]
  notFacts: ["outcome(pr1, review, failed)", "outcome(pr1, review, pending)", "outcome(pr2, review, failed)"]
"#,
    );
    let out = run_cli([
        "test".as_ref(),
        "--project".as_ref(),
        dir.path().as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn two_seeds_on_one_key_are_refused() {
    let dir = project("keyed-seeds");
    // The first seed repeats the schema's, the second shares its key and
    // differs, the third has a key of its own.
    let scene = dir.write(
        "clash.lute",
        "---\nkind: scene\nid: s.clash\nuses: [world.schema.yaml]\nfacts:\n  \
         - \"outcome(pr1, review, failed)\"\n  - \"outcome(pr1, merge, passed)\"\n  \
         - \"outcome(pr2, merge, passed)\"\n---\n\n## Clash\n@narrator: Done.\n",
    );
    let out = run_cli([
        "check".as_ref(),
        scene.as_os_str(),
        "--project".as_ref(),
        dir.path().as_os_str(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{text}");
    let conflicts: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("[E-FACT-KEY-CONFLICT]"))
        .collect();
    assert_eq!(conflicts.len(), 1, "{text}");
    assert!(
        conflicts[0].contains("clash.lute:7:")
            && conflicts[0].contains("outcome(pr1, merge, failed)` in `world.schema.yaml`"),
        "{text}"
    );
}

#[test]
fn calendar_notes_a_fact_axis_that_another_replaces() {
    let dir = project("keyed-calendar");
    let out = run_cli([
        "calendar".as_ref(),
        "--project".as_ref(),
        dir.path().as_os_str(),
        "--axis".as_ref(),
        "holds(outcome(pr2, merge, failed))=true".as_ref(),
        "--axis".as_ref(),
        "holds(outcome(pr2, merge, passed))=true".as_ref(),
        "--json".as_ref(),
    ]);
    assert!(out.status.success(), "{out:?}");
    let notes = support::data(&out)["cells"][0]["notes"].to_string();
    assert!(
        notes.contains("holds(outcome(pr2, merge, failed)) settled to false"),
        "{notes}"
    );
}

/// Two scenes seed one key of `outcome` with different verdicts. A
/// component's seeds reach no artifact, so they meet neither.
fn two_seeding_scenes(tag: &str) -> TempProject {
    let dir = project(tag);
    for (name, verdict) in [("a", "failed"), ("b", "passed")] {
        dir.write(
            format!("{name}.lute"),
            &format!(
                "---\nkind: scene\nid: s.{name}\nuses: [world.schema.yaml]\nfacts:\n  \
                 - \"outcome(pr2, merge, {verdict})\"\n---\n\n## Seeded\n@narrator: Seeded.\n"
            ),
        );
    }
    dir.write(
        "c.component.lute",
        "---\ncomponent: c\nuses: [world.schema.yaml]\nfacts:\n  \
         - \"outcome(pr2, merge, pending)\"\n---\n\n## C\n@narrator: C.\n",
    );
    dir
}

#[test]
fn check_project_refuses_two_documents_seeding_one_key() {
    let dir = two_seeding_scenes("keyed-two-check");
    let out = run_cli([
        "check".as_ref(),
        "--project".as_ref(),
        dir.path().as_os_str(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{text}");
    let conflicts: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("[E-FACT-KEY-CONFLICT]"))
        .collect();
    assert_eq!(conflicts.len(), 1, "{text}");
    assert!(
        conflicts[0].contains("b.lute:6:")
            && conflicts[0].contains("outcome(pr2, merge, failed)` in `a.lute`"),
        "{text}"
    );
}

#[test]
fn compile_project_refuses_two_documents_seeding_one_key() {
    let dir = two_seeding_scenes("keyed-two-compile");
    let target = dir.path().join("out");
    let out = run_cli([
        "compile".as_ref(),
        "--project".as_ref(),
        dir.path().as_os_str(),
        "-o".as_ref(),
        target.as_os_str(),
    ]);
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{errors}");
    assert!(
        errors.contains("as the earlier seed `outcome(pr2, merge, failed)` in `a.lute`"),
        "{errors}"
    );
}

#[test]
fn calendar_notes_a_fact_axis_the_settle_replaces() {
    let dir = project("keyed-settle");
    // Something has to produce the failed merge, or the check refuses the quest.
    dir.write(
        "retry.lute",
        "---\nkind: scene\nid: s.retry\non: wrapup\nuses: [world.schema.yaml]\n---\n\n## Retry\n\
         ::assert{ outcome(pr2, merge, failed) }\n@narrator: Again.\n",
    );
    // Holding the failed merge completes the quest, which records it passed.
    dir.write(
        "redo.lute",
        "---\nkind: quest\nuses: [world.schema.yaml]\n---\n\n\
         <quest id=\"redo\" tier=\"run\" title=\"Redo\" start=\"true\">\n  \
         <objective id=\"lost\" title=\"Lost\" \
         done=\"holds('outcome', ['pr2', 'merge', 'failed'])\"/>\n  \
         <on event=\"questComplete\">\n    ::assert{ outcome(pr2, merge, passed) }\n  </on>\n\
         </quest>\n",
    );
    let out = run_cli([
        "calendar".as_ref(),
        "--project".as_ref(),
        dir.path().as_os_str(),
        "--axis".as_ref(),
        "holds(outcome(pr2, merge, failed))=true".as_ref(),
        "--json".as_ref(),
    ]);
    assert!(out.status.success(), "{out:?}");
    let notes = support::data(&out)["cells"][0]["notes"].to_string();
    assert!(
        notes.contains("holds(outcome(pr2, merge, failed)) settled to false"),
        "{notes}"
    );
}
