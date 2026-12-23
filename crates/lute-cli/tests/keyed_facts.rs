//! dsl 0.3.0 §5: asserting a fact of a relation with `key:` supersedes the
//! live fact on the same key, wherever the fact is asserted.

mod support;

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
