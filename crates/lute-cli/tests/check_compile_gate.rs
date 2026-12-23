//! dsl 0.10.0 §9:962 — *"`lute trace` on a component and `lute check` on the
//! same file stop disagreeing"* (T9.12, issue #23).
//!
//! They disagreed because `check` stopped one pass short of where `trace` and
//! `compile` stop. Both of those run `normalize_document` then
//! `expand_document` AFTER the `check` gate; `check` ran neither, so every
//! `E-COMPILE-*` fault was invisible to it and fatal to them — and `trace`'s
//! refusal line said *"has check error(s) — run `lute check` first"*, advice
//! that could not be followed for a code `check` never computes.
//!
//! This is not a component-only hole. The scene fixtures below carry no
//! component at all and reproduce it exactly. The component case is where it
//! was FILED, and it needs one thing more: a component is not a root document
//! (its `params:` are bound at each `::use`), so `check`'s gate binds the
//! params as a call site would, while `trace`/`compile` refuse the invocation.

use std::path::PathBuf;

use crate::support;

fn run(args: &[&str]) -> std::process::Output {
    support::run_cli(args)
}

/// Every diagnostic line (the `path:line:col: severity [CODE] message` form) a
/// run printed, in order. Comparing these ACROSS commands is the contract:
/// "stop disagreeing" means the same fault, at the same position, worded the
/// same way — not merely "both are red".
fn diag_lines(out: &std::process::Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains(": error [") || l.contains(": warning ["))
        .map(str::to_string)
        .collect()
}

/// A scene whose two `defs:` bodies reference each other. `check` resolves a
/// `@ref` through `decide()`, whose D3 marker path DECLINES an unexpandable
/// reference rather than erroring — correctly, for its own purposes. The
/// compile expander must not decline: its output has to be `@`-free, so the
/// cycle is `E-COMPILE-EXPAND`. Nothing here is a component.
fn scene_with_a_def_cycle(tag: &str, cycle: bool) -> (lute_scratch::ScratchDir, PathBuf) {
    let dir = lute_scratch::ScratchDir::named(tag);
    let file = dir.join("s.lute");
    let b = if cycle { "@a + 1" } else { "1" };
    std::fs::write(
        &file,
        format!(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
             state:\n  run.n: {{ type: int, default: 0 }}\n\
             defs:\n  a:\n    cel: \"@b + 1\"\n    type: int\n\
             \x20 b:\n    cel: \"{b}\"\n    type: int\n---\n\n\
             ## Shot 1.\n::set{{run.n = @a}}\n@x: hi\n"
        ),
    )
    .unwrap();
    (dir, file)
}

/// The general defect, on a scene: `check` reported `ok` while `trace` refused
/// over a fault of the same document and sent the author back to `check`.
///
/// The assertion is on EQUALITY of the two diagnostic streams, not on "check is
/// red". An implementation that reddens `check` with some other diagnostic
/// still leaves the author holding two different stories about one file.
#[test]
fn check_and_trace_report_the_same_compile_gate_fault() {
    let (_dir, file) = scene_with_a_def_cycle("cycle", true);
    let path = file.to_str().unwrap();

    let checked = run(&["check", path]);
    let traced = run(&["trace", path]);

    assert_eq!(
        checked.status.code(),
        Some(1),
        "check must not report `ok` for a document trace refuses over; got:\n{}",
        String::from_utf8_lossy(&checked.stdout)
    );
    assert_eq!(traced.status.code(), Some(1), "trace still refuses");
    assert_eq!(
        diag_lines(&checked),
        diag_lines(&traced),
        "the two legs must report the SAME fault at the SAME position — that is \
         what makes `trace`'s \"run `lute check` first\" followable"
    );
    assert!(
        diag_lines(&checked)
            .iter()
            .any(|l| l.contains("E-COMPILE-EXPAND")
                && l.contains("def expansion cycle: a -> b -> a")),
        "and the fault is the real one; got:\n{:?}",
        diag_lines(&checked)
    );
}

/// The control. Without the cycle the identical fixture is clean in both legs —
/// so the test above is measuring the fault, not a gate that reddens everything
/// it touches.
#[test]
fn a_document_with_no_compile_fault_stays_clean_in_both() {
    let (_dir, file) = scene_with_a_def_cycle("nocycle", false);
    let path = file.to_str().unwrap();

    let checked = run(&["check", path]);
    assert_eq!(
        checked.status.code(),
        Some(0),
        "got:\n{}",
        String::from_utf8_lossy(&checked.stdout)
    );
    assert!(
        diag_lines(&checked).is_empty(),
        "got:\n{:?}",
        diag_lines(&checked)
    );
    assert_eq!(
        run(&["trace", path]).status.code(),
        Some(0),
        "and trace walks it"
    );
}

/// Ordering, which is what makes the two streams byte-identical rather than
/// merely overlapping: both downstream pipelines gate on `check` FIRST and
/// reach `normalize`/`expand` only past it. A document with a check error AND a
/// compile fault must therefore report only the check error, in both legs.
#[test]
fn the_compile_gate_runs_only_past_the_check_gate() {
    let dir = lute_scratch::ScratchDir::named("order");
    let file = dir.join("s.lute");
    // `run.n` is never declared (a check error) AND the defs cycle.
    std::fs::write(
        &file,
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
         defs:\n  a:\n    cel: \"@b + 1\"\n    type: int\n\
         \x20 b:\n    cel: \"@a + 1\"\n    type: int\n---\n\n\
         ## Shot 1.\n::set{run.n = @a}\n@x: hi\n",
    )
    .unwrap();
    let path = file.to_str().unwrap();

    let checked = run(&["check", path]);
    let traced = run(&["trace", path]);
    assert_eq!(diag_lines(&checked), diag_lines(&traced), "same stream");
    assert!(
        diag_lines(&checked)
            .iter()
            .any(|l| l.contains("E-UNDECLARED")),
        "got:\n{:?}",
        diag_lines(&checked)
    );
    assert!(
        !diag_lines(&checked)
            .iter()
            .any(|l| l.contains("E-COMPILE-EXPAND")),
        "the compile gate must not run on a red document — reporting the \
         consequences of errors already printed; got:\n{:?}",
        diag_lines(&checked)
    );
}

/// A component with two declared params — `@pressure` used as a `<match>`
/// subject (legal, and the one logic block a component body admits, dsl
/// 0.4.0 §6.2) and `@code` in a content-line attribute — both unbound only
/// because a standalone file has no call site. When `broken` is set, the
/// attribute reads `@a` instead, one of a genuinely broken `defs:` pair.
fn component(tag: &str, broken: bool) -> (lute_scratch::ScratchDir, PathBuf) {
    let dir = lute_scratch::ScratchDir::named(tag);
    let file = dir.join("c.component.lute");
    let (defs, code) = if broken {
        (
            "defs:\n  a:\n    cel: \"@b\"\n    type: string\n\
             \x20 b:\n    cel: \"@a\"\n    type: string\n",
            "@a",
        )
    } else {
        ("", "@code")
    };
    std::fs::write(
        &file,
        format!(
            "---\ncomponent: interject\nparams:\n  pressure: string\n  code: string\n\
             {defs}---\n\n\
             ## Interjection\n<match subject=\"@pressure\">\n<when is=\"rising\">\n\
             @purser{{code={code}}}: The schedule advances.\n</when>\n\
             <otherwise>\n@purser: Allocation is nominal.\n</otherwise>\n</match>\n"
        ),
    )
    .unwrap();
    (dir, file)
}

/// A component is not a root document: `trace` and `compile` refuse it, and
/// they refuse it for the reason that is TRUE.
///
/// Before, the refusal leaked the expander's internal invariant assertion —
/// `` `@pressure` names no known def body (gate should have caught this) `` —
/// and blamed `check`, which reported the same file `ok`. Both halves are
/// asserted: the assertion must not ship, and the advice must not point at a
/// tool that contradicts it.
#[test]
fn a_component_is_refused_as_a_root_for_the_true_reason() {
    let (_dir, file) = component("root", false);
    let path = file.to_str().unwrap();

    for command in ["trace", "compile"] {
        let out = run(&[command, path]);
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{command} refuses; got:\n{text}"
        );
        assert!(
            text.contains("has no standalone compiled form") && text.contains("`::use`"),
            "{command} must name the real reason; got:\n{text}"
        );
        assert!(
            !text.contains("gate should have caught this"),
            "{command} must not ship an internal invariant assertion at an \
             author; got:\n{text}"
        );
        assert!(
            !text.contains("run `lute check` first"),
            "{command} must not send the author to a tool that reports this \
             same file clean — that IS T9.12; got:\n{text}"
        );
    }

    // And the tool it no longer blames agrees: nothing in this component's own
    // body is broken.
    let checked = run(&["check", path]);
    let text = String::from_utf8_lossy(&checked.stdout);
    assert_eq!(checked.status.code(), Some(0), "got:\n{text}");
    assert!(!text.contains("E-COMPILE-"), "got:\n{text}");
}

/// The discriminating case for the component leg of the gate.
///
/// One component carries BOTH shapes: `@pressure` and `@code`, declared params
/// unbound only because there is no call site, and a read of `@a`, a real
/// fault of the body. `check` must report the second and not the first.
///
/// dsl 0.28.0: a component body reading a def at all is `E-COMPONENT-STATE`
/// in the component's own check (the def reaches the body only as a param
/// default the host passes in), so the body's fault is that read, reported
/// before the `a -> b -> a` cycle behind it could be expanded. Running the
/// gate against the component's raw body — the input `trace` uses — would
/// report the unbound params too, reddening every parameterised component in
/// every corpus over the absence of a caller; the clean half below is what
/// catches that. Only binding the params as `::use` binds them measures the
/// body.
#[test]
fn a_components_own_fault_is_reported_but_its_unbound_params_are_not() {
    let broken = run(&["check", component("broken", true).1.to_str().unwrap()]);
    let lines = diag_lines(&broken);
    assert_eq!(
        broken.status.code(),
        Some(1),
        "a real fault in a component body gates; got:\n{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("E-COMPONENT-STATE") && l.contains("`@a` is a def, not a param")),
        "the body's own fault is reported; got:\n{lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("names no known def body") || l.contains("`@pressure`")),
        "`@pressure` is a DECLARED param, unbound only because a standalone \
         check has no call site — that is not a fault of the component; \
         got:\n{lines:?}"
    );

    // The other direction: the same component reading its param instead is
    // clean, so its unbound params are not reported by any leg — the gate
    // included — and the assertion above is not passing on an implementation
    // that reports every `@` read.
    let clean = run(&["check", component("clean", false).1.to_str().unwrap()]);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "got:\n{:?}",
        diag_lines(&clean)
    );
}

/// dsl 0.21.0 §7b: a scene whose `@ready` comes from an imported schema,
/// declared as `ready_decl`.
fn scene_with_imported_def(tag: &str, ready_decl: &str) -> (lute_scratch::ScratchDir, PathBuf) {
    let dir = lute_scratch::ScratchDir::named(tag);
    std::fs::write(
        dir.join("world.schema.yaml"),
        format!("state:\n  run.n: {{ type: int, default: 0 }}\ndefs:\n  ready: {ready_decl}\n"),
    )
    .unwrap();
    let file = dir.join("s.lute");
    std::fs::write(
        &file,
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nuses: world.schema.yaml\n---\n\n\
         ## Shot 1.\n<match subject=\"run.n\">\n<when test=\"@ready\">\n@x: yes\n</when>\n\
         <otherwise>\n@x: no\n</otherwise>\n</match>\n",
    )
    .unwrap();
    (dir, file)
}

/// The filed defect: a def written as a bare string in an imported schema
/// passed `check`, then `trace` refused with `E-COMPILE-EXPAND … names no
/// known def body (gate should have caught this)`. The bare string is now the
/// legal shorthand, and both legs walk it.
#[test]
fn an_imported_shorthand_def_is_walked_by_check_and_trace() {
    let (_dir, file) = scene_with_imported_def("shorthand", "\"run.n >= 1\"");
    let path = file.to_str().unwrap();
    for command in ["check", "trace"] {
        let out = run(&[command, path]);
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(0), "{command}; got:\n{text}");
        assert!(!text.contains("gate should have caught this"), "{text}");
    }
}

/// Every other malformed def shape is a `check` error, so the compile gate
/// never meets a declared def without a body.
#[test]
fn a_malformed_imported_def_is_caught_by_check_not_compile() {
    let (_dir, file) = scene_with_imported_def("malformed", "5");
    let path = file.to_str().unwrap();
    let checked = run(&["check", path]);
    let traced = run(&["trace", path]);
    let text = String::from_utf8_lossy(&checked.stdout);
    assert_eq!(checked.status.code(), Some(1), "got:\n{text}");
    assert!(text.contains("E-DEF-DECL"), "got:\n{text}");
    assert_eq!(diag_lines(&checked), diag_lines(&traced), "same stream");
    assert!(
        !String::from_utf8_lossy(&traced.stdout).contains("E-COMPILE-EXPAND"),
        "the compile gate must not be reached"
    );
}

/// A fault only lowering computes: `check` of one file reports it where
/// `compile` does.
#[test]
fn an_unset_arm_on_a_computed_subject_fails_check_like_compile() {
    let dir = lute_scratch::ScratchDir::named("check-unset-subject");
    let file = dir.join("a.lute");
    std::fs::write(
        &file,
        "---\nkind: scene\nid: a\nstate:\n  run.n: { type: int, default: 0 }\n---\n## S\n\n\
         <match subject=\"run.n + 1\">\n<when is=\"unset\">\n@narrator: none\n</when>\n\
         <otherwise>\n@narrator: some\n</otherwise>\n</match>\n",
    )
    .unwrap();
    let out = run(&["check", file.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains("a.lute:10:1: error [E-WHEN-UNSET-SUBJECT]"),
        "{text}"
    );
}
