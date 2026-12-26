//! End-to-end `lute lint` subcommand (spec §2 / §3).
//!
//! Spawns the built `lute` binary against temp projects and asserts the
//! surface contract: default runs fire built-in rules, `lute.lint.yaml`
//! overrides them, `--deny` promotes non-errors, `--json` emits the
//! `{diagnostics, configDiagnostics}` report under `data`, malformed YAML exits 2,
//! and a plugin's `lints/` export fires when its plugin is active in the
//! project's default profile.

use crate::support;

use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn run(args: &[&str]) -> std::process::Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn write(p: &Path, body: &str) {
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, body).unwrap();
}

/// A scene whose `@bob` line runs past the 40-word default cap and whose
/// first shot opens without a `::bg` (so both `L-DIALOGUE-LENGTH` and
/// `L-SECTION-STARTS-WITH-BACKGROUND` fire by default).
const LONG_LINE: &str = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two twenty-three twenty-four twenty-five twenty-six twenty-seven twenty-eight twenty-nine thirty thirty-one thirty-two thirty-three thirty-four thirty-five thirty-six thirty-seven thirty-eight thirty-nine forty forty-one";

fn scene_with_long_line() -> String {
    format!("---\nkind: scene\n---\n## Shot 1.\n@alice: hi\n@bob: {LONG_LINE}\n")
}

/// A control scene: opens with a `::bg` and has no over-long line, so no
/// default rule fires.
const CLEAN_SCENE: &str = "---\nkind: scene\n---\n## Shot 1.\n::bg{location=\"a\"}\n@alice: hi\n";

/// A tree with a single .lute doc + NO `lute.lint.yaml` runs with built-in
/// defaults and reports the expected `L-DIALOGUE-LENGTH` finding at exit 0
/// (it is warn-level).
#[test]
fn default_run_reports_dialogue_length() {
    let dir = lute_scratch::ScratchDir::named("default");
    write(&dir.join("scene.lute"), &scene_with_long_line());

    let out = run(&["lint", dir.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("L-DIALOGUE-LENGTH"), "{stdout}");
}

/// `rules: { dialogue-length: off }` in `lute.lint.yaml` silences the
/// finding.
#[test]
fn level_off_silences_rule() {
    let dir = lute_scratch::ScratchDir::named("off");
    write(&dir.join("scene.lute"), &scene_with_long_line());
    write(
        &dir.join("lute.lint.yaml"),
        "rules:\n  dialogue-length: off\n",
    );

    let out = run(&["lint", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("L-DIALOGUE-LENGTH"),
        "unexpected: {stdout}"
    );
}

/// A rule promoted to `error` in `lute.lint.yaml` (native, no `--deny`)
/// flips the exit code to 1.
#[test]
fn level_error_flips_exit_code() {
    let dir = lute_scratch::ScratchDir::named("error-level");
    write(&dir.join("scene.lute"), &scene_with_long_line());
    write(
        &dir.join("lute.lint.yaml"),
        "rules:\n  dialogue-length: error\n",
    );

    let out = run(&["lint", dir.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("error [L-DIALOGUE-LENGTH]"), "{stdout}");
}

/// A `custom:` rule declared in `lute.lint.yaml` participates end-to-end:
/// the id becomes `L-<UPPER-KEBAB>` and the CEL predicate resolves.
#[test]
fn custom_rule_fires_from_config() {
    let dir = lute_scratch::ScratchDir::named("custom");
    write(&dir.join("scene.lute"), CLEAN_SCENE);
    write(
        &dir.join("lute.lint.yaml"),
        "custom:\n  \
         - id: too-few-shots\n    \
           target: scene\n    \
           when: \"scene.sections < options.min\"\n    \
           level: warn\n    \
           message: \"only {scene.sections} shots (need {options.min})\"\n    \
           options: { min: 3 }\n",
    );

    let out = run(&["lint", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("L-TOO-FEW-SHOTS"), "{stdout}");
    assert!(stdout.contains("only 1 shots"), "{stdout}");
}

/// `ignore: [drafts/**]` excludes matching documents (root-relative
/// globs). The excluded file's finding must NOT appear; a sibling
/// non-excluded file still fires.
#[test]
fn ignore_glob_excludes_matching_docs() {
    let dir = lute_scratch::ScratchDir::named("ignore");
    write(&dir.join("drafts/skip.lute"), &scene_with_long_line());
    write(&dir.join("keep.lute"), &scene_with_long_line());
    write(&dir.join("lute.lint.yaml"), "ignore: [\"drafts/**\"]\n");

    let out = run(&["lint", dir.to_str().unwrap(), "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let v = support::data(&out);
    let diags = v["diagnostics"].as_array().unwrap();
    let paths: Vec<&str> = diags.iter().map(|d| d["path"].as_str().unwrap()).collect();
    assert!(paths.contains(&"keep.lute"), "{paths:?}");
    assert!(!paths.iter().any(|p| p.starts_with("drafts/")), "{paths:?}");
}

/// `--json` emits the documented shape: `ok`, and `data` with `diagnostics`
/// (with `path`) and `configDiagnostics` — even when empty.
#[test]
fn json_shape_is_stable() {
    let dir = lute_scratch::ScratchDir::named("json");
    write(&dir.join("scene.lute"), &scene_with_long_line());

    let out = run(&["lint", dir.to_str().unwrap(), "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let answer = support::answer(&out);
    assert_eq!(answer["ok"], true);
    let v = &answer["data"];
    assert!(v["diagnostics"].is_array(), "{v}");
    assert!(v["configDiagnostics"].is_array(), "{v}");
    let d = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "L-DIALOGUE-LENGTH")
        .unwrap();
    assert_eq!(d["severity"], "warning");
    assert_eq!(d["path"], "scene.lute");
    assert!(d.get("denied").is_none());
}

/// `--deny L-DIALOGUE-LENGTH` promotes the warning to an error: exit 1,
/// `severity: error`, `denied: true`.
#[test]
fn deny_promotes_lint_code() {
    let dir = lute_scratch::ScratchDir::named("deny");
    write(&dir.join("scene.lute"), &scene_with_long_line());

    let out = run(&[
        "lint",
        dir.to_str().unwrap(),
        "--json",
        "--deny",
        "L-DIALOGUE-LENGTH",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = support::data(&out);
    let d = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "L-DIALOGUE-LENGTH")
        .unwrap();
    assert_eq!(d["severity"], "error");
    assert_eq!(d["denied"], true);
}

/// A typo'd `--deny` code is a clap usage error (exit 2) — parity with
/// `check`'s registry, over the `L-*` / `E-LINT-*` shape.
#[test]
fn unknown_deny_code_is_usage_error() {
    let dir = lute_scratch::ScratchDir::named("bad-deny");
    write(&dir.join("scene.lute"), CLEAN_SCENE);

    let out = run(&["lint", dir.to_str().unwrap(), "--deny", "L-lowercase"]);
    assert_eq!(out.status.code(), Some(2));
}

/// A malformed `lute.lint.yaml` is a hard exit-2 failure with a stderr
/// message (spec §3: "malformed YAML ⇒ exit 2"). Semantic errors go
/// through `E-LINT-CONFIG` instead — those still exit 1 with a
/// diagnostic.
#[test]
fn malformed_yaml_is_exit_2() {
    let dir = lute_scratch::ScratchDir::named("malformed");
    write(&dir.join("scene.lute"), CLEAN_SCENE);
    write(&dir.join("lute.lint.yaml"), "rules: [\n  not: a: mapping\n");

    let out = run(&["lint", dir.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("malformed"), "{stderr}");
}

/// A plugin's `lints/*.yaml` export gets namespaced (`<plugin-id>/<id>`)
/// and fires when the plugin is active in the default profile. Sets up
/// `lute.project.yaml` + `plugins/<id>/plugin.yaml` + `plugins/<id>/lints/*.yaml`
/// and asserts the resulting `L-<PLUGIN>-…` diagnostic.
#[test]
fn plugin_lint_export_fires_end_to_end() {
    let dir = lute_scratch::ScratchDir::named("plugin");
    write(&dir.join("scene.lute"), CLEAN_SCENE);
    write(
        &dir.join("lute.project.yaml"),
        "defaultProfile: core\n\
         profiles:\n  \
           core:\n    \
             plugins:\n      \
               my-plugin: true\n",
    );
    write(
        &dir.join("plugins/my-plugin/plugin.yaml"),
        "id: my-plugin\n\
         version: 0.1.0\n\
         kind: capability\n\
         exports:\n  \
           lints: lints/\n",
    );
    // Fires when the scene has fewer than 3 shots — the fixture has 1.
    write(
        &dir.join("plugins/my-plugin/lints/shots.yaml"),
        "lints:\n  \
         - id: too-few-shots\n    \
           target: scene\n    \
           when: \"scene.sections < 3\"\n    \
           level: warn\n    \
           message: \"only {scene.sections} shots\"\n",
    );

    let out = run(&["lint", dir.to_str().unwrap(), "--json"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout),
    );
    let v = support::data(&out);
    let diags = v["diagnostics"].as_array().unwrap();
    let hit = diags
        .iter()
        .find(|d| d["code"] == "L-MY-PLUGIN-TOO-FEW-SHOTS");
    assert!(
        hit.is_some(),
        "expected namespaced plugin rule; got {diags:?}"
    );
    assert!(
        hit.unwrap()["message"]
            .as_str()
            .unwrap()
            .contains("only 1 shots")
    );
}

/// A scene that gets `on:` only from the manifest's `chapters:` lints as the
/// beat it is — the same document whole-project `check` reads — so its bare shot
/// draws no background finding; a scene no chain lists still does.
#[test]
fn chapters_listed_scene_lints_as_a_beat() {
    let dir = lute_scratch::ScratchDir::named("chapters");
    write(
        &dir.join("lute.project.yaml"),
        "defaultProfile: core\nprofiles: { core: { plugins: {} } }\n\
         chapters:\n  - on: stageClear\n    scenes: [c1s1]\n",
    );
    write(
        &dir.join("c1s1.lute"),
        "---\nkind: scene\nid: c1s1\n---\n## After the fight\n@alice: hi\n",
    );
    write(
        &dir.join("loose.lute"),
        "---\nkind: scene\nid: loose\n---\n## Somewhere\n@alice: hi\n",
    );

    let out = run(&["lint", dir.to_str().unwrap(), "--json"]);
    let v = support::data(&out);
    let bg: Vec<_> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "L-SECTION-STARTS-WITH-BACKGROUND")
        .map(|d| d["path"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(bg.len(), 1, "{v}");
    assert!(bg[0].ends_with("loose.lute"), "{v}");
}

/// A project root with a clean `good.lute` and a sibling `bad.lute` that
/// is not valid UTF-8.
fn root_with_unreadable_sibling(tag: &str) -> lute_scratch::ScratchDir {
    let dir = lute_scratch::ScratchDir::named(tag);
    write(
        &dir.join("lute.project.yaml"),
        "defaultProfile: core\nprofiles: { core: { plugins: {} } }\n",
    );
    write(&dir.join("good.lute"), CLEAN_SCENE);
    std::fs::write(dir.join("bad.lute"), b"---\nkind: scene\n---\n\xff\xfe\n").unwrap();
    dir
}

/// Spec 0.53.0 §3.9 item 1: `lute lint` reads only its operands. On 0.52
/// an unreadable sibling failed `lint good.lute` (exit 2, `cannot load
/// project …`): the manifest came from a model built over every document.
#[test]
fn an_unreadable_sibling_does_not_fail_the_operand() {
    let dir = root_with_unreadable_sibling("lint-sibling");
    let out = run(&["lint", dir.join("good.lute").to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with("ok: "), "{stdout}");
}

/// Spec 0.53.0 §3.9 item 1: an unreadable operand is reported as its own
/// I/O error (exit 2), not as the project wrapper 0.52 printed.
#[test]
fn an_unreadable_operand_reports_its_own_read_error() {
    let dir = root_with_unreadable_sibling("lint-operand");
    let bad = dir.join("bad.lute");
    let out = run(&["lint", bad.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr: {stderr}");
    assert!(
        stderr.starts_with(&format!("lute: cannot read {}: ", bad.display())),
        "{stderr}"
    );
    assert!(!stderr.contains("cannot load project"), "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
}

/// Spec 0.53.0 §3.7: `LUTE_STATS=input-cache` prints the run's cache work
/// as one stderr line; any other value, or none, prints nothing.
#[test]
fn input_cache_stats_line() {
    let dir = lute_scratch::ScratchDir::named("lint-stats");
    write(
        &dir.join("lute.project.yaml"),
        "defaultProfile: core\nprofiles: { core: { plugins: {} } }\n",
    );
    for name in ["a", "b", "c"] {
        write(&dir.join(format!("{name}.lute")), CLEAN_SCENE);
    }
    let lint = |stats: Option<&str>| {
        let mut command = Command::new(BIN);
        command.args(["lint", dir.to_str().unwrap()]);
        command.env_remove("LUTE_STATS");
        if let Some(value) = stats {
            command.env("LUTE_STATS", value);
        }
        let out = command.output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };
    let (plain_out, plain_err) = lint(None);
    let (stats_out, stats_err) = lint(Some("input-cache"));
    assert_eq!(
        stats_err,
        "lute: stats: input-cache bases=1 vocabs=1 assemblies=3\n"
    );
    assert_eq!(stats_out, plain_out);
    assert_eq!(plain_err, "");
    assert_eq!(lint(Some("other")), (plain_out, plain_err));
}

/// #448: a plugin that does not load has lint rules that did not run, so the
/// run is not `ok`: one line names it and points at `lute check`, which says
/// why.
#[test]
fn a_plugin_that_does_not_load_is_named_as_skipped() {
    let dir = lute_scratch::ScratchDir::named("lint-broken-plugin");
    write(
        &dir.join("proj/lute.project.yaml"),
        "pluginsDir: ../shared\ndefaultProfile: g\nprofiles:\n  g:\n    plugins: { p: true }\n",
    );
    write(
        &dir.join("proj/scenes/a.lute"),
        "---\nkind: scene\nid: a\n---\n## Shot 1.\n@narrator: Hi.\n",
    );
    write(
        &dir.join("shared/p/plugin.yaml"),
        "id: p\nversion: 0.1.0\nkind: capability\ndepends: [ { id: lute.core, range: \"^0.0.1\" } ]\n\
         exports:\n  occasions: missing/\n",
    );
    let project = dir.join("proj");
    let project = project.to_str().unwrap();
    let line = format!(
        "lute lint: the lint rules of plugin `p` did not run, since it does not load — see \
         `lute check --project {project}`"
    );

    let out = run(&["lint", "--project", project]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert_eq!(stdout.lines().filter(|l| *l == line).count(), 1, "{stdout}");
    assert!(
        stdout.contains("failed: ") && !stdout.contains("E-PLUGIN"),
        "{stdout}"
    );

    let out = support::run_cli(["lint", "--project", project, "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let answer = support::answer(&out);
    assert_eq!(answer["error"]["code"], "LINT_FAILED", "{answer}");
    assert_eq!(answer["error"]["message"], line.as_str(), "{answer}");
    // The rules that ran still report.
    assert_eq!(
        answer["data"]["diagnostics"][0]["code"], "L-SECTION-STARTS-WITH-BACKGROUND",
        "{answer}"
    );
}

/// #448: a dependency that does not load stops every plugin rule of the
/// profile, so each plugin with rules is named beside it.
#[test]
fn a_dependency_that_does_not_load_names_every_plugin_left_out() {
    let dir = lute_scratch::ScratchDir::named("lint-broken-dep");
    write(&dir.join("scene.lute"), CLEAN_SCENE);
    write(
        &dir.join("lute.project.yaml"),
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: { house: true, quiet: true }\n",
    );
    let manifest = |id: &str, depends: &str, exports: &str| {
        write(
            &dir.join(format!("plugins/{id}/plugin.yaml")),
            &format!(
                "id: {id}\nversion: 0.1.0\nkind: capability\ndepends: [{depends}]\n\
                 exports: {{ {exports} }}\n"
            ),
        );
    };
    manifest("house", "{ id: kit, range: \"^0.1.0\" }", "lints: lints/");
    manifest("kit", "", "occasions: missing/");
    manifest("quiet", "", "");
    write(
        &dir.join("plugins/house/lints/shots.yaml"),
        "lints:\n  - id: too-few-shots\n    target: scene\n    when: \"scene.sections < 3\"\n    \
         level: warn\n    message: \"too few shots\"\n",
    );

    let project = dir.to_str().unwrap();
    let out = run(&["lint", "--project", project]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains(
            "the lint rules of plugins `house`, `kit` did not run, since the profile does not \
             resolve"
        ),
        "{stdout}"
    );
    assert!(!stdout.contains("quiet"), "{stdout}");
}

/// #448: plugins that load but whose profile does not resolve — a `depends`
/// version that does not match, a cycle — are not said to be broken.
#[test]
fn a_profile_that_does_not_resolve_is_not_reported_as_a_plugin_that_does_not_load() {
    for (tag, house, kit) in [
        ("lint-dep-version", "{ id: kit, range: \"^0.2.0\" }", ""),
        (
            "lint-dep-cycle",
            "{ id: kit, range: \"^0.1.0\" }",
            "{ id: house, range: \"^0.1.0\" }",
        ),
    ] {
        let dir = lute_scratch::ScratchDir::named(tag);
        write(&dir.join("scene.lute"), CLEAN_SCENE);
        write(
            &dir.join("lute.project.yaml"),
            "defaultProfile: core\nprofiles:\n  core:\n    plugins: { house: true }\n",
        );
        for (id, depends, exports) in [("house", house, "lints: lints/"), ("kit", kit, "")] {
            write(
                &dir.join(format!("plugins/{id}/plugin.yaml")),
                &format!(
                    "id: {id}\nversion: 0.1.0\nkind: capability\ndepends: [{depends}]\n\
                     exports: {{ {exports} }}\n"
                ),
            );
        }
        write(
            &dir.join("plugins/house/lints/shots.yaml"),
            "lints:\n  - id: too-few-shots\n    target: scene\n    when: \"scene.sections < 3\"\n    \
             level: warn\n    message: \"too few shots\"\n",
        );

        let project = dir.to_str().unwrap();
        let out = run(&["lint", "--project", project]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(1), "{stdout}");
        assert!(
            stdout.contains("did not run, since the profile does not resolve — see"),
            "{stdout}"
        );
        assert!(!stdout.contains("load"), "{stdout}");
    }
}

/// #456: with `extends` in a circle which plugins the profile names cannot be
/// told, and the run still did not use their rules.
#[test]
fn a_profile_that_extends_in_a_circle_does_not_resolve() {
    let dir = lute_scratch::ScratchDir::named("lint-extends-cycle");
    write(&dir.join("scene.lute"), CLEAN_SCENE);
    write(
        &dir.join("lute.project.yaml"),
        "defaultProfile: a\nprofiles:\n  a: { extends: b, plugins: { house: true } }\n  \
         b: { extends: a, plugins: {} }\n",
    );
    write(
        &dir.join("plugins/house/plugin.yaml"),
        "id: house\nversion: 0.1.0\nkind: capability\ndepends: []\nexports: { lints: lints/ }\n",
    );
    write(
        &dir.join("plugins/house/lints/shots.yaml"),
        "lints:\n  - id: too-few-shots\n    target: scene\n    when: \"scene.sections < 3\"\n    \
         level: warn\n    message: \"too few shots\"\n",
    );

    let project = dir.to_str().unwrap();
    let line = format!(
        "lute lint: the plugin lint rules did not run, since the profile does not resolve — see \
         `lute check --project {project}`"
    );
    let out = run(&["lint", "--project", project]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.lines().any(|l| l == line), "{stdout}");
}
