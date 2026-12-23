//! 0.10.0 §9 rule 2: one diagnostic per PROBLEM, not per caller. Eleven modules
//! importing one broken component must not produce eleven identical messages.
//!
//! `validate_components` runs once per importing document, so N callers of one
//! broken component produce N separate `check()` runs and N byte-identical
//! diagnostics, each at line 1 column 1 of a file that is entirely correct. The
//! roll-up happens where those runs meet — `run_check_project`.
//!
//! The fixture is T6.3's exact shape, which is what §9 exists for: the
//! component's own `uses:` accepts the authored `emotion`, so the STANDALONE leg
//! is clean, while the vocabulary that actually applies at each `::use` site
//! rejects it. `write_two_callers_one_specific` then gives the two callers
//! DIFFERENT vocabularies, so the same authored line yields two different
//! messages — the caller-independent / caller-specific boundary, made
//! observable. §9 rule 4's suite reuses both builders: with a single caller,
//! rule 4's intersection over call sites and a union are indistinguishable.

use crate::support;

use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

/// The component's path relative to a fixture root, shared by every builder in
/// this file. §9 rule 4's tests resolve the component as
/// `dir.join(COMPONENT_REL)`; one spelling, one place to change it.
pub const COMPONENT_REL: &str = "components/interject.component.lute";

/// A fresh unique temp dir (no `tempfile` dev-dep needed for these small tests).
pub fn temp_dir(tag: &str) -> lute_scratch::ScratchDir {
    lute_scratch::ScratchDir::named(tag)
}

/// The component body's fault: `emotion="smug"` on a content line. Its own
/// `uses:` DECLARES `smug`, so a standalone check of this file resolves clean —
/// the one vocabulary that never applies at runtime (0.9.0 §6.1). `E-BAD-ENUM`'s
/// message enumerates the resolved domain, so two callers with different
/// vocabularies produce two different messages for this one authored line.
const COMPONENT: &str = "---\ncomponent: interject\nuses: [../vocab-own.yaml]\n---\n\
## Interjection\n@purser{emotion=\"smug\"}: Allocation is nominal.\n";

/// The component's OWN vocabulary: `smug` is a member here and nowhere else.
pub const VOCAB_OWN: &str = "enums:\n  emotion: [level, wry, smug]\n";
/// The `emotion` vocabulary every caller shares in the identical-report case.
pub const VOCAB_A: &str = "enums:\n  emotion: [level, wry]\n";
/// A DIFFERENT `emotion` vocabulary: the same authored `smug` fails here too,
/// but the message enumerates a different member list.
pub const VOCAB_B: &str = "enums:\n  emotion: [level, calm]\n";

fn scene(episode: u32, vocab: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: {episode}\n\
uses: [{vocab}]\ncomponents: [../{COMPONENT_REL}]\n---\n\
## Shot 1.\n::use{{component=\"interject\"}}\n"
    )
}

fn write_project(
    tag: &str,
    vocabs: &[(&str, &str)],
    scenes: &[(&str, String)],
) -> lute_scratch::ScratchDir {
    let dir = temp_dir(tag);
    std::fs::create_dir_all(dir.join("components")).unwrap();
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(dir.join(COMPONENT_REL), COMPONENT).unwrap();
    std::fs::write(dir.join("vocab-own.yaml"), VOCAB_OWN).unwrap();
    for (name, text) in vocabs {
        std::fs::write(dir.join(name), text).unwrap();
    }
    for (name, text) in scenes {
        std::fs::write(dir.join("scenes").join(name), text).unwrap();
    }
    dir
}

/// A project with one component carrying a body fault and THREE callers, every
/// caller resolving the SAME vocabulary — so all three messages are
/// byte-identical.
pub fn write_three_callers(tag: &str) -> lute_scratch::ScratchDir {
    write_project(
        tag,
        &[("vocab-a.yaml", VOCAB_A)],
        &[
            ("a.lute", scene(1, "../vocab-a.yaml")),
            ("b.lute", scene(2, "../vocab-a.yaml")),
            ("c.lute", scene(3, "../vocab-a.yaml")),
        ],
    )
}

/// Two callers whose vocabularies DIFFER, so the same authored line produces two
/// different messages. Rule 2 must not fold them, and rule 4's intersection over
/// call sites must report neither.
pub fn write_two_callers_one_specific(tag: &str) -> lute_scratch::ScratchDir {
    write_project(
        tag,
        &[("vocab-a.yaml", VOCAB_A), ("vocab-b.yaml", VOCAB_B)],
        &[
            ("a.lute", scene(1, "../vocab-a.yaml")),
            ("b.lute", scene(2, "../vocab-b.yaml")),
        ],
    )
}

pub fn run(args: &[&str]) -> std::process::Output {
    Command::new(BIN).args(args).output().unwrap()
}

/// Every `(path, code, message)` a `whole-project check --json` run reports for a
/// document under `scenes/` — i.e. the CALLERS, excluding the component file's
/// own standalone verdict, which §9 rule 4 owns separately.
fn caller_diags(dir: &Path, code: &str) -> Vec<(String, String)> {
    let out = run(&["check", "--project", dir.to_str().unwrap(), "--json"]);
    let v = support::data(&out);
    let mut hits = Vec::new();
    for f in v["files"].as_array().unwrap() {
        let path = f["path"].as_str().unwrap_or_default().to_string();
        if !path.contains("scenes") {
            continue;
        }
        for d in f["diagnostics"].as_array().into_iter().flatten() {
            if d["code"] == code {
                hits.push((
                    path.clone(),
                    d["message"].as_str().unwrap_or_default().to_string(),
                ));
            }
        }
    }
    hits
}

/// Fixture wiring, pinned: every caller RESOLVES the component. A mis-rooted
/// `components:` path would make each caller report `E-COMPONENT-PARSE` instead,
/// and the roll-up assertion below would then pass on a fixture where the
/// duplication it claims to fold never existed.
#[test]
fn every_caller_resolves_the_component() {
    let dir = write_three_callers("rollup-wiring");
    let unresolved = caller_diags(&dir, "E-COMPONENT-PARSE");
    assert!(
        unresolved.is_empty(),
        "the fixture's `components:` path must resolve from every caller; got {unresolved:#?}"
    );
}

#[test]
fn identical_caller_reports_roll_up_to_one() {
    let dir = write_three_callers("rollup");
    let hits = caller_diags(&dir, "E-BAD-ENUM");
    assert_eq!(
        hits.len(),
        1,
        "one diagnostic per problem, not per caller; got {hits:#?}"
    );
    assert!(
        hits[0].1.ends_with("(+2 more callers)"),
        "the remaining callers must be summarised, not silently dropped; got {}",
        hits[0].1
    );
}

/// The roll-up folds identical problems only. A caller-SPECIFIC fault stays with
/// its own caller, where the caller is visible — that is rule 4's boundary and
/// the roll-up must not erase it.
#[test]
fn a_caller_specific_fault_is_not_rolled_up() {
    let dir = write_two_callers_one_specific("specific");
    let hits = caller_diags(&dir, "E-BAD-ENUM");
    assert_eq!(
        hits.len(),
        2,
        "two different problems stay two, one per caller; got {hits:#?}"
    );
    assert!(
        hits.iter().all(|(_, m)| !m.contains("more callers")),
        "two different problems are not one problem; got {hits:#?}"
    );
}

// --- 0.10.0 §9 rule 4 and D-W ----------------------------------------------

/// One caller whose vocabulary rejects the body's `emotion` — `/tmp/l9`'s shape,
/// i.e. T6.3's: the component's own `uses:` admits `smug`, the caller's does not.
fn write_component_bad_for_its_caller(tag: &str) -> (lute_scratch::ScratchDir, PathBuf) {
    let dir = write_project(
        tag,
        &[("vocab-a.yaml", VOCAB_A)],
        &[("a.lute", scene(1, "../vocab-a.yaml"))],
    );
    let component = dir.join(COMPONENT_REL);
    (dir, component)
}

/// The same component with NO caller: the project's one scene does not `::use` it.
fn write_component_with_no_caller(tag: &str) -> (lute_scratch::ScratchDir, PathBuf) {
    let dir = write_project(tag, &[("vocab-a.yaml", VOCAB_A)], &[]);
    std::fs::write(
        dir.join("scenes").join("a.lute"),
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@x: hi\n",
    )
    .unwrap();
    let component = dir.join(COMPONENT_REL);
    (dir, component)
}

/// Any minimal scene in its own project root.
fn write_plain_scene(tag: &str) -> (lute_scratch::ScratchDir, PathBuf) {
    let dir = temp_dir(tag);
    let scene = dir.join("plain.lute");
    std::fs::write(
        &scene,
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n@x: hi\n",
    )
    .unwrap();
    (dir, scene)
}

/// 0.10.0 §9 rule 4: a standalone component check WITH a caller in the resolved
/// project runs the caller-resolved check and reports what holds at every call
/// site, anchored inside the component. This is what makes `lute trace`'s
/// "run `lute check` first" followable: the two legs stop disagreeing.
#[test]
fn standalone_component_with_a_caller_reports_the_caller_resolved_fault() {
    let (dir, component) = write_component_bad_for_its_caller("rule4");
    let out = run(&[
        "check",
        component.to_str().unwrap(),
        "--project",
        dir.to_str().unwrap(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("E-BAD-ENUM"),
        "the standalone leg must not report `ok` for a component that cannot work \
         with any of its callers; got:\n{text}"
    );
    assert_eq!(out.status.code(), Some(1), "and it must gate; got:\n{text}");
    assert!(
        !text.contains("W-COMPONENT-UNVERIFIED"),
        "a caller IS in scope, so the verdict is not unverified; got:\n{text}"
    );
    // Anchored INSIDE the component, at the offending line, without the
    // `component `x` (path):` prefix — here the component IS the document.
    assert!(
        text.contains(&format!("{}:6:", component.display())),
        "the fault is anchored at the component's own line 6; got:\n{text}"
    );
    assert!(
        !text.contains("component `interject` ("),
        "the caller-facing prefix is redundant here; got:\n{text}"
    );
}

/// **D-W**: with NO caller in scope, the check must not report a bare `ok`.
#[test]
fn standalone_component_with_no_caller_is_unverified_not_ok() {
    let (dir, component) = write_component_with_no_caller("dw");
    let out = run(&[
        "check",
        component.to_str().unwrap(),
        "--project",
        dir.to_str().unwrap(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("W-COMPONENT-UNVERIFIED"),
        "no caller in scope must not be a bare `ok`; got:\n{text}"
    );
    assert!(
        text.contains("Whole-project `check`"),
        "the message must name the deciding leg; got:\n{text}"
    );
    assert!(
        text.contains("::use"),
        "the message must say the component's own imports are discarded at `::use`; got:\n{text}"
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "it is a WARNING, not an error; got:\n{text}"
    );
}

/// A non-component document is untouched: `W-COMPONENT-UNVERIFIED` is about the
/// one document kind whose declared vocabulary never applies at runtime.
#[test]
fn a_scene_never_reports_component_unverified() {
    let (dir, scene) = write_plain_scene("plain");
    let out = run(&[
        "check",
        scene.to_str().unwrap(),
        "--project",
        dir.to_str().unwrap(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!text.contains("W-COMPONENT-UNVERIFIED"), "got:\n{text}");
}

/// §9 rule 4 says *"every diagnostic that holds at **every** call site"*. That
/// is an INTERSECTION — and with one caller an intersection and a union are the
/// same set, so none of the three tests above can tell a correct implementation
/// from one that unions: they all use one caller.
///
/// This is the discriminating case. `write_two_callers_one_specific` gives one
/// component two callers whose vocabularies differ, so the component-body
/// message differs between them and **neither problem holds at both sites**. The
/// intersection is therefore empty and rule 4 reports nothing; a union reports
/// both. Nothing is lost either way — whole-project `check` still reports both, which
/// is exactly what rule 4 means by *"stays with whole-project `check`, where the caller
/// is visible"*.
#[test]
fn rule_4_reports_only_what_holds_at_every_call_site() {
    // Two callers, two DIFFERENT problems: the intersection is empty.
    let dir = write_two_callers_one_specific("rule4-intersect");
    let component = dir.join(COMPONENT_REL);
    let out = run(&[
        "check",
        component.to_str().unwrap(),
        "--project",
        dir.to_str().unwrap(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        !text.contains("E-BAD-ENUM"),
        "neither fault holds at EVERY call site, so rule 4 reports neither — a \
         union would report both, and with one caller no other test can tell \
         the difference; got:\n{text}"
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "an empty intersection is not an error; got:\n{text}"
    );
    assert!(
        !text.contains("W-COMPONENT-UNVERIFIED"),
        "two callers ARE in scope and the caller-resolved check DID run — the \
         verdict is not unverified, it is that both faults are caller-specific; \
         got:\n{text}"
    );

    // And nothing was swallowed: the deciding leg still reports both.
    assert_eq!(
        caller_diags(&dir, "E-BAD-ENUM").len(),
        2,
        "a caller-specific fault stays with whole-project `check`, one per caller"
    );

    // The other direction, so an implementation that returns Vec::new() and
    // calls it an intersection does not pass: the three-caller fixture is ONE
    // problem at three sites, so the intersection is non-empty.
    let dir = write_three_callers("rule4-common");
    let component = dir.join(COMPONENT_REL);
    let out = run(&[
        "check",
        component.to_str().unwrap(),
        "--project",
        dir.to_str().unwrap(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("E-BAD-ENUM"),
        "one problem at three call sites DOES hold at every call site; got:\n{text}"
    );
    assert_eq!(out.status.code(), Some(1), "and it gates; got:\n{text}");
}

/// The one `W-COMPONENT-UNVERIFIED` message a `lute check` run printed, or
/// `None`. Read from `--json` so the assertion sees the message the builder
/// produced, not a line-wrapped rendering of it.
fn unverified_message(args: &[&str]) -> Option<String> {
    let mut argv = vec!["check"];
    argv.extend_from_slice(args);
    argv.push("--json");
    let out = run(&argv);
    let v = support::data(&out);
    v["files"][0]["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|d| d["code"] == "W-COMPONENT-UNVERIFIED")
        .map(|d| d["message"].as_str().unwrap_or_default().to_string())
}

/// **D-W**, second disjunct: *"With no caller in scope — **no project
/// resolved**, or no document in the project imports this component — the check
/// MUST NOT report a bare `ok`."*
///
/// The fixture is deliberately the one that DOES have a caller
/// (`write_component_bad_for_its_caller`): with `--project` this same file
/// reports `E-BAD-ENUM` and gates. Drop the flag and nothing is resolved, so
/// nothing can be concluded — and this is the invocation an author actually
/// types, there being no manifest auto-discovery.
#[test]
fn standalone_component_with_no_project_is_unverified_not_ok() {
    let (_dir, component) = write_component_bad_for_its_caller("dw-noproject");
    let out = run(&["check", component.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("W-COMPONENT-UNVERIFIED"),
        "no project resolved must not be a bare `ok`; got:\n{text}"
    );
    assert!(
        text.contains("::use") && text.contains("`lute check --project <dir>`"),
        "the message must still say what the verdict covers, that the component's \
         own imports are discarded at `::use`, and who decides; got:\n{text}"
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "it is a WARNING, not an error; got:\n{text}"
    );
}

/// The two disjuncts are two different situations and MUST NOT share a message.
///
/// This is the discriminating test. Wiring the no-project leg to the existing
/// no-importer message satisfies every `contains("W-COMPONENT-UNVERIFIED")`
/// assertion above while telling an author who merely forgot `--project` that
/// their component is unused — a false claim about a search that never ran. So
/// the assertion is on the DIFFERENCE, on one component, with only the flag
/// changing.
#[test]
fn the_two_no_caller_disjuncts_do_not_share_a_message() {
    let (dir, component) = write_component_with_no_caller("dw-disjuncts");
    let file = component.to_str().unwrap().to_string();
    let root = dir.to_str().unwrap().to_string();

    let no_project = unverified_message(&[&file]).expect("no project resolved must warn");
    let no_importer =
        unverified_message(&[&file, "--project", &root]).expect("no importer must warn");

    assert_ne!(
        no_project, no_importer,
        "the tool could not look, versus the tool looked and found nothing — \
         one message for both is a false claim in whichever case it does not describe"
    );
    assert!(
        no_project.contains("--project"),
        "the no-project leg must name the missing flag, which is the author's \
         next step; got:\n{no_project}"
    );
    assert!(
        !no_project.contains("searched") && !no_project.contains("unused"),
        "nothing was searched, so the message must not claim a search or an \
         unused component; got:\n{no_project}"
    );
    assert!(
        no_importer.contains("searched"),
        "the no-importer leg DID search the project and must say so, because \
         that is what makes `unused` a supported claim; got:\n{no_importer}"
    );
}

/// Rule 4's three cases on one component, in one place: the two no-caller
/// disjuncts warn, and a real importer stays silent. The third row is the
/// control — an implementation that warns whenever the document is a component
/// passes both rows above and fails here.
#[test]
fn rule_4_three_case_matrix() {
    // (1) no `--project` at all.
    let (with_caller_dir, component) = write_component_bad_for_its_caller("dw-matrix");
    assert!(
        unverified_message(&[component.to_str().unwrap()]).is_some(),
        "no project resolved: unverified"
    );

    // (2) `--project` resolves and nothing under it imports the component.
    let (no_caller_dir, no_caller_component) = write_component_with_no_caller("dw-matrix-none");
    assert!(
        unverified_message(&[
            no_caller_component.to_str().unwrap(),
            "--project",
            no_caller_dir.to_str().unwrap(),
        ])
        .is_some(),
        "project resolved, no importer: unverified"
    );

    // (3) `--project` resolves and a document under it DOES `::use` it. Rule 4
    //     ran the caller-resolved check, so the verdict is computed and the
    //     warning must not fire — the fault it reports instead is the proof the
    //     caller enumeration actually found the caller.
    let out = run(&[
        "check",
        component.to_str().unwrap(),
        "--project",
        with_caller_dir.to_str().unwrap(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        !text.contains("W-COMPONENT-UNVERIFIED"),
        "a caller IS in scope; got:\n{text}"
    );
    assert!(
        text.contains("E-BAD-ENUM"),
        "and the caller-resolved leg is what ran; got:\n{text}"
    );
}

/// The no-project leg is scoped to components, exactly as the `--project` leg
/// is: a scene checked with no project resolved is the single most common
/// invocation in the toolchain and must be untouched.
#[test]
fn a_scene_with_no_project_never_reports_component_unverified() {
    let (_dir, scene) = write_plain_scene("plain-noproject");
    let out = run(&["check", scene.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!text.contains("W-COMPONENT-UNVERIFIED"), "got:\n{text}");
    assert_eq!(out.status.code(), Some(0), "got:\n{text}");
}

// --- round-5 T3-4: a folded fault is headed where it is --------------------

/// Every document gets both components through `defaults: components:`; only
/// the scene `::use`s `bump`, whose line 10 guard reads `run.aff.@who`.
fn write_defaults_components(tag: &str) -> lute_scratch::ScratchDir {
    let dir = temp_dir(tag);
    std::fs::create_dir_all(dir.join("components")).unwrap();
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("lute.project.yaml"),
        "defaultProfile: game\nprofiles:\n  game:\n    plugins: {}\ndefaults:\n  \
         uses: [world.schema.yaml]\n  components:\n    - components/aaa.component.lute\n    \
         - components/bump.component.lute\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("world.schema.yaml"),
        "state:\n  run.aff: { type: int, default: 0, per: suitor }\n\
         entities:\n  suitor: { members: [ren, kai] }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("components/aaa.component.lute"),
        "---\ncomponent: aaa\n---\n\n## A\n\n@narrator: Unrelated.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("components/bump.component.lute"),
        "---\ncomponent: bump\nparams:\n  who: speaker\n---\n\n## Bump\n\n@narrator: Before.\n\
         @narrator{when=\"run.aff.@who > 1\"}: High.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("scenes/one.lute"),
        "---\nkind: scene\nid: one\n---\n\n## One\n\n::use{component=\"bump\" who=\"ren\"}\n",
    )
    .unwrap();
    dir
}

/// `(path suffix, ok, [(code, line, message)])` per file of a `whole-project check
/// --json` run, plus the project-wide `(path suffix, code, line, message)`.
#[expect(
    clippy::type_complexity,
    reason = "a test helper whose two report shapes the assertions destructure in place"
)]
fn project_report(
    dir: &Path,
) -> (
    Vec<(String, bool, Vec<(String, u64, String)>)>,
    Vec<(String, String, u64, String)>,
) {
    let out = run(&["check", "--project", dir.to_str().unwrap(), "--json"]);
    let v = support::data(&out);
    let tail = |p: &serde_json::Value| {
        let p = p.as_str().unwrap_or_default();
        p.rsplit_once(dir.file_name().unwrap().to_str().unwrap())
            .map_or(p, |(_, t)| t)
            .trim_start_matches('/')
            .to_string()
    };
    let diag = |d: &serde_json::Value| {
        (
            d["code"].as_str().unwrap_or_default().to_string(),
            d["span"]["line"].as_u64().unwrap_or_default(),
            d["message"].as_str().unwrap_or_default().to_string(),
        )
    };
    let files = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                tail(&f["path"]),
                f["ok"].as_bool().unwrap(),
                f["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(diag)
                    .collect(),
            )
        })
        .collect();
    let project = v["project_diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let (code, line, message) = diag(d);
            (tail(&d["path"]), code, line, message)
        })
        .collect();
    (files, project)
}

/// OT-F4: the body fault is reported once, in the component, at its real
/// line; the component nobody `::use`s from and the `::use`ing scene both
/// stay clean — neither carries a copy headed at its `1:1`. The message
/// names the real cause and its fix.
#[test]
fn a_component_body_fault_is_headed_in_the_component() {
    let dir = write_defaults_components("t3-4-body");
    let (files, project) = project_report(&dir);
    assert!(project.is_empty(), "{project:#?}");
    for (path, ok, diags) in &files {
        if path.ends_with("bump.component.lute") {
            assert!(!ok, "{files:#?}");
            assert_eq!(diags.len(), 1, "one fault, reported once: {files:#?}");
            let (code, line, message) = &diags[0];
            assert_eq!((code.as_str(), *line), ("E-CEL-PARSE", 10), "{files:#?}");
            assert!(
                message.contains(
                    "a path segment cannot be a param — index the family: `run.aff[@who]`"
                ),
                "{message}"
            );
        } else {
            assert!(
                *ok && diags.is_empty(),
                "{path} carries no copy: {files:#?}"
            );
        }
    }
    assert_eq!(files.len(), 3, "{files:#?}");

    // The component's own check reports it once, at the same line.
    let component = dir.join("components/bump.component.lute");
    let out = run(&["check", component.to_str().unwrap(), "--json"]);
    let v = support::data(&out);
    let lines: Vec<_> = v["files"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == "error")
        .map(|d| (d["code"].clone(), d["span"]["line"].clone()))
        .collect();
    assert_eq!(
        lines,
        vec![(serde_json::json!("E-CEL-PARSE"), serde_json::json!(10))],
        "{v:#}"
    );
}

/// SG-F16: a broken schema every document imports is reported once, at the
/// schema's own line, and no importer is `failed` while another is `ok`.
#[test]
fn a_schema_fault_is_headed_at_the_schema_line() {
    let dir = write_defaults_components("t3-4-schema");
    std::fs::write(
        dir.join("world.schema.yaml"),
        "state:\n  user.n: { type: int, default: { a: 1 } }\n  \
         run.aff: { type: int, default: 0, per: suitor }\n\
         entities:\n  suitor: { members: [ren, kai] }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("components/bump.component.lute"),
        "---\ncomponent: bump\nparams:\n  who: speaker\n---\n\n## Bump\n\n@narrator: Fine.\n",
    )
    .unwrap();
    let (files, project) = project_report(&dir);
    assert!(
        files.iter().all(|(_, ok, diags)| *ok && diags.is_empty()),
        "every importer is judged on its own content: {files:#?}"
    );
    assert_eq!(project.len(), 1, "{project:#?}");
    let (path, code, line, message) = &project[0];
    assert_eq!(
        (path.as_str(), code.as_str(), *line),
        ("world.schema.yaml", "E-STATE-DECL", 2),
        "{project:#?}"
    );
    assert!(message.ends_with("(imported by 3 documents)"), "{message}");
}
