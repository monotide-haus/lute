//! `lute doctor` (dsl 0.22.0 §13): the checklist reports what the project's
//! documents actually activate — plugins, occasions and the beats answering
//! them, play scripts, scenario tests — and warns when the `lute-lsp` an
//! editor would launch from `PATH` is not this toolchain's version.

use crate::support;

use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn write_at(dir: &Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// A project activating one occasions plugin: `hubVisit` answered by a scene
/// beat and a lore entry beat, `talk` answered by nothing.
fn occasions_project(tag: &str) -> lute_scratch::ScratchDir {
    let proj = lute_scratch::ScratchDir::named(tag);
    write_at(
        &proj,
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { demo.occasions: true }\n",
    );
    write_at(
        &proj,
        "plugins/demo.occasions/plugin.yaml",
        "id: demo.occasions\nversion: 0.3.0\nkind: capability\ndepends: [ { id: lute.core, range: \"^0.0.1\" } ]\nexports:\n  occasions: occasions/\n",
    );
    write_at(
        &proj,
        "plugins/demo.occasions/occasions/game.yaml",
        "occasions:\n  hubVisit: { select: first }\n  talk: { select: first, target: true }\n",
    );
    write_at(
        &proj,
        "scenes/welcome.lute",
        "---\nkind: scene\nid: hub.welcome\non: hubVisit\n---\n\n## Welcome\n\n@narrator: Welcome back.\n",
    );
    write_at(
        &proj,
        "lore/barks.lute",
        "---\nkind: lore\nid: lore.barks\n---\n\n<entry id=\"idle\" on=\"hubVisit\" category=\"bark\">\n  @narrator: The fire crackles.\n</entry>\n",
    );
    write_at(
        &proj,
        "plays/first.play.yaml",
        "steps:\n  - occasion: hubVisit\n",
    );
    write_at(
        &proj,
        "tests/welcome.test.yaml",
        "file: ../scenes/welcome.lute\n",
    );
    proj
}

fn doctor(dir: &Path, path_env: &Path) -> String {
    let out = Command::new(BIN)
        .arg("doctor")
        .arg("--project")
        .arg(dir)
        .env("PATH", path_env)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// The checklist line whose label is `label` (`  <mark> <label>: <detail>`).
fn line<'a>(text: &'a str, label: &str) -> &'a str {
    text.lines()
        .find(|l| l.contains(&format!(" {label}: ")))
        .unwrap_or_else(|| panic!("no `{label}` line:\n{text}"))
}

#[test]
fn doctor_reports_plugins_occasions_plays_and_tests() {
    let proj = occasions_project("occasions");
    let empty_path = lute_scratch::ScratchDir::named("occasions-path");
    let text = doctor(&proj, &empty_path);

    assert_eq!(
        line(&text, "active plugins").trim(),
        "• active plugins: demo.occasions 0.3.0",
        "{text}"
    );
    assert_eq!(
        line(&text, "occasions (beats answering)").trim(),
        "• occasions (beats answering): 2 declared, 2 beat(s) — hubVisit (2), talk (0)",
        "{text}"
    );
    assert!(
        line(&text, "play scripts").ends_with("1 `*.play.yaml`"),
        "{text}"
    );
    assert!(
        line(&text, "scenario tests").ends_with("1 `*.test.yaml`"),
        "{text}"
    );
    // A project without a pinned catalog is not "core-only": it has a plugin.
    assert!(
        line(&text, "provider snapshots").ends_with("no pinned provider snapshots"),
        "{text}"
    );
    assert!(!text.contains("core-only project"), "{text}");
}

/// dsl 0.23.0 §4: a lore `<beat>` bundle answers its occasion like an entry
/// beat, so doctor counts it.
#[test]
fn doctor_counts_bundle_beats_answering_an_occasion() {
    let proj = occasions_project("bundle");
    write_at(
        &proj,
        "lore/talks.lute",
        "---\nkind: lore\nid: lore.talks\n---\n\n<beat id=\"greet\" on=\"talk\" target=\"npc.mara\">\n  @mara: Hi.\n</beat>\n",
    );
    let text_scratch = lute_scratch::ScratchDir::named("bundle-path");
    let text = doctor(&proj, &text_scratch);
    assert_eq!(
        line(&text, "occasions (beats answering)").trim(),
        "• occasions (beats answering): 2 declared, 3 beat(s) — hubVisit (2), talk (1)",
        "{text}"
    );
}

/// A scene whose `on:` the manifest's `chapters:` derives answers that
/// occasion, so doctor counts it.
#[test]
fn doctor_counts_scenes_a_chain_puts_on_an_occasion() {
    let proj = occasions_project("chapters");
    write_at(
        &proj,
        "lute.project.yaml",
        "pluginsDir: plugins/\ndefaultProfile: game\nprofiles:\n  game:\n    plugins: { demo.occasions: true }\n\
         chapters:\n  - on: hubVisit\n    scenes: [ch.one, ch.two]\n",
    );
    for id in ["one", "two"] {
        write_at(
            &proj,
            &format!("scenes/{id}.lute"),
            &format!("---\nkind: scene\nid: ch.{id}\n---\n\n## One\n\n@narrator: {id}.\n"),
        );
    }
    let text_scratch = lute_scratch::ScratchDir::named("chapters-path");
    let text = doctor(&proj, &text_scratch);
    assert_eq!(
        line(&text, "occasions (beats answering)").trim(),
        "• occasions (beats answering): 2 declared, 4 beat(s) — hubVisit (4), talk (0)",
        "{text}"
    );
}

/// Write an executable `lute-lsp` into a fresh directory that prints `stdout`
/// — standing in for whatever build an editor would find on `PATH`.
#[cfg(unix)]
fn fake_lsp(tag: &str, stdout: &str) -> lute_scratch::ScratchDir {
    let dir = lute_scratch::ScratchDir::named(tag);
    write_exe(
        &dir.join("lute-lsp"),
        &format!("#!/bin/sh\nprintf '{stdout}'\n"),
    );
    dir
}

/// Write an executable script and launch it once. macOS scans a new
/// executable on its first launch, which under a loaded test run can outlast
/// doctor's `--version` grace period and read as "no version"; paying that
/// here keeps the checks below about what the script prints.
#[cfg(unix)]
fn write_exe(path: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    Command::new(path)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
}

#[cfg(unix)]
#[test]
fn doctor_flags_a_lute_lsp_whose_version_differs() {
    let proj = occasions_project("lsp");
    let ours = env!("CARGO_PKG_VERSION");

    let stale = fake_lsp("lsp-stale", "lute-lsp 0.17.1\\n");
    let text = doctor(&proj, &stale);
    let l = line(&text, "lute-lsp on PATH");
    assert!(
        l.contains('✗') && l.contains("0.17.1") && l.contains(&format!("differs from lute {ours}")),
        "{text}"
    );

    // A pre-0.22 server prints nothing for `--version`.
    let silent = fake_lsp("lsp-silent", "");
    let text = doctor(&proj, &silent);
    let l = line(&text, "lute-lsp on PATH");
    assert!(
        l.contains('✗') && l.contains("reports no version"),
        "{text}"
    );

    let current = fake_lsp("lsp-current", &format!("lute-lsp {ours}\\n"));
    let text = doctor(&proj, &current);
    let l = line(&text, "lute-lsp on PATH");
    assert!(l.contains('✓') && l.contains(ours), "{text}");
}

/// seven-days F27: the editor's `lute-lsp` keeps running the build it was
/// started from. Doctor lists running servers and flags one whose binary
/// reports another version or was replaced after it started.
///
/// macOS only: the fake server is a shell script, and on Linux the process
/// table (and `/proc/<pid>/exe`) names the interpreter, not the script — a
/// real `lute-lsp` is a native binary, so that is an artefact of the fake.
#[cfg(target_os = "macos")]
#[test]
fn doctor_flags_a_running_lute_lsp_of_another_build() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;
    let proj = occasions_project("running");
    let ours = env!("CARGO_PKG_VERSION");
    let dir = lute_scratch::ScratchDir::named("running-lsp");
    let exe = dir.join("lute-lsp");
    let script = |version: &str| {
        format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'lute-lsp {version}'; exit 0; fi\necho ready\nsleep 30\n"
        )
    };
    std::fs::write(&exe, script(ours)).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut server = Command::new(&exe).stdout(Stdio::piped()).spawn().unwrap();
    let pid = format!("pid {} ({})", server.id(), exe.display());
    let mut ready_line = String::new();
    BufReader::new(server.stdout.take().unwrap())
        .read_line(&mut ready_line)
        .unwrap();
    assert_eq!(ready_line.trim(), "ready");
    let running = |text: &str| {
        line(text, "running lute-lsp")
            .split("; ")
            .find(|part| part.contains(&pid))
            .map_or_else(|| panic!("{pid} not listed:\n{text}"), str::to_string)
    };
    let text_scratch = lute_scratch::ScratchDir::named("running-path");
    let text = doctor(&proj, &text_scratch);
    assert_eq!(
        running(&text).rsplit(": ").next().unwrap(),
        format!("{pid} {ours}"),
        "{text}"
    );

    // Reinstalled over the running server: the file on disk is newer.
    std::fs::write(&exe, script(ours)).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&exe)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(10))
        .unwrap();
    let text_scratch2 = lute_scratch::ScratchDir::named("running-path2");
    let text = doctor(&proj, &text_scratch2);
    let l = line(&text, "running lute-lsp");
    assert!(l.contains('✗'), "{text}");
    assert!(
        running(&text).contains("started before its binary was replaced"),
        "{text}"
    );
    assert!(text.contains("restart the editor"), "{text}");

    let _ = server.kill();
    let _ = server.wait();
}

/// Round-3 SU N10: a side-by-side install — a prerelease `lute` beside its
/// own `lute-lsp`, a global build of the same version first on `PATH`. The
/// `PATH` check alone passes; the sibling check says the editor runs
/// another build, and passes once `PATH` holds the sibling's build.
#[cfg(unix)]
#[test]
fn doctor_compares_the_lute_lsp_beside_lute_with_the_one_on_path() {
    let proj = occasions_project("sibling");
    let ours = env!("CARGO_PKG_VERSION");
    let bin = lute_scratch::ScratchDir::named("sibling-bin");
    let lute = bin.join("lute");
    std::fs::copy(BIN, &lute).unwrap();
    let sibling = bin.join("lute-lsp");
    write_exe(
        &sibling,
        &format!("#!/bin/sh\n# prerelease build\nprintf 'lute-lsp {ours}\\n'\n"),
    );
    let global = fake_lsp("sibling-global", &format!("lute-lsp {ours}\\n"));
    let run = |path: &Path| {
        let out = Command::new(&lute)
            .arg("doctor")
            .arg("--project")
            .arg(&proj)
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    let text = run(&global);
    assert!(line(&text, "lute-lsp on PATH").contains('✓'), "{text}");
    let l = line(&text, "lute-lsp beside lute");
    assert!(
        l.contains('✗') && l.contains("another build than"),
        "{text}"
    );

    let text = run(&bin);
    let l = line(&text, "lute-lsp beside lute");
    assert!(l.contains('✓') && l.contains("the build on PATH"), "{text}");
}

/// Round-5 OT-F5: a bun/npm global install puts the package's `lsp-bin.js`
/// launcher (a symlink into `node_modules/@lute-lang/lute/`) on `PATH`,
/// while `lute` runs the native binary beside its own `lute-lsp`. Doctor
/// compares the binary the launcher starts: the sibling's bytes pass,
/// another build of the same version fails. A launcher that starts nothing
/// doctor can find is judged by the version it reports, and says so.
#[cfg(unix)]
#[test]
fn doctor_accepts_the_npm_launcher_reporting_this_version_beside_lute() {
    let proj = occasions_project("launcher");
    let ours = env!("CARGO_PKG_VERSION");
    let native = lute_scratch::ScratchDir::named("launcher-native");
    let lute = native.join("lute");
    std::fs::copy(BIN, &lute).unwrap();
    let sibling = native.join("lute-lsp");
    write_exe(
        &sibling,
        &format!("#!/bin/sh\nprintf 'lute-lsp {ours}\\n'\n"),
    );
    let launcher_at = |tag: &str, version: &str, starts: Option<&[u8]>| {
        let root = lute_scratch::ScratchDir::named(tag);
        let pkg = root.join("node_modules/@lute-lang/lute");
        std::fs::create_dir_all(&pkg).unwrap();
        let script = pkg.join("lsp-bin.js");
        write_exe(
            &script,
            &format!("#!/bin/sh\nprintf 'lute-lsp {version}\\n'\n"),
        );
        if let Some(bytes) = starts {
            std::fs::create_dir_all(pkg.join("bin")).unwrap();
            std::fs::write(pkg.join("bin/lute-lsp"), bytes).unwrap();
        }
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(&script, bin.join("lute-lsp")).unwrap();
        (root, bin)
    };
    let run = |path: &Path| {
        let out = Command::new(&lute)
            .arg("doctor")
            .arg("--project")
            .arg(&proj)
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    let text = run(&launcher_at("launcher-current", ours, None).1);
    let l = line(&text, "lute-lsp beside lute");
    assert!(
        l.contains('✓')
            && l.contains("npm launcher")
            && l.contains("compared by reported version only"),
        "{text}"
    );

    let text = run(&launcher_at("launcher-stale", "0.17.1", None).1);
    let l = line(&text, "lute-lsp beside lute");
    assert!(
        l.contains('✗') && l.contains("0.17.1") && l.contains(&format!("differs from lute {ours}")),
        "{text}"
    );

    let same = std::fs::read(&sibling).unwrap();
    let text = run(&launcher_at("launcher-same", ours, Some(&same)).1);
    let l = line(&text, "lute-lsp beside lute");
    assert!(
        l.contains('✓') && l.contains("starts the same build"),
        "{text}"
    );

    // Another build that reports this very version: only the bytes tell.
    let other = format!("#!/bin/sh\n# another build\nprintf 'lute-lsp {ours}\\n'\n");
    let text = run(&launcher_at("launcher-other", ours, Some(other.as_bytes())).1);
    let l = line(&text, "lute-lsp beside lute");
    assert!(
        l.contains('✗')
            && l.contains("another build than")
            && !l.contains("compared by reported version"),
        "{text}"
    );
}

/// `telemetry.detail` says what turned local telemetry off (dsl 0.43.0 §6.5).
#[test]
fn doctor_json_says_what_turned_telemetry_off() {
    let proj = occasions_project("telemetry-off");
    let out = Command::new(BIN)
        .args(["doctor", "--json", "--project"])
        .arg(&*proj)
        .env("LUTE_TELEMETRY", "0")
        .env_remove("DO_NOT_TRACK")
        .output()
        .unwrap();
    let data = support::data(&out);
    assert_eq!(
        data["checks"]["telemetry"]["detail"], "off (LUTE_TELEMETRY)",
        "{data}"
    );
}
