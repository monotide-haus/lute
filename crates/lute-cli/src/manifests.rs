//! Manifest discovery + validation for every command that GATES on a walked
//! tree of documents (0.10.0 §7, D-D).
//!
//! Before 0.10.0 a `lute.project.yaml` was only ever opened because some
//! DOCUMENT resolved it as its nearest root (`crate::project_root_for`). Two
//! holes followed. `compile --all --project <dir>` forces every document onto
//! the invoked root, so it opened no nested manifest at all — T1.10's finding:
//! `check-project` refused to proceed over an inner `identity:` block that
//! `compile --all` never read, while prefixing that project's `lineId`s with
//! the outer template. And a manifest in a directory holding no `.lute` file
//! was opened by nothing, in either command.
//!
//! This module is the one walk both use. Every manifest under the tree is
//! loaded EXACTLY ONCE and its diagnostics are anchored at its own path — not
//! replayed per inheriting document, which is also what D-Z requires of
//! `defaults:` (a bad path fails once, at the manifest).
//!
//! `lute scenario` also walks documents but is a report that never gates
//! (`main.rs::run_scenario` always returns `ExitCode::SUCCESS`); §7's "MUST
//! fail" has no meaning for it, so it is deliberately not wired here.

use std::path::{Path, PathBuf};

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_load::resolve_snapshot;
use lute_manifest::project::{load_project, ProjectConfig};

/// The manifest file name, in one place.
pub const MANIFEST_FILE: &str = "lute.project.yaml";

/// Every `lute.project.yaml` at or under `dir`, byte-sorted so a report is
/// deterministic regardless of directory-iteration order. Symlinked
/// DIRECTORIES are not followed — the same rule, for the same reason, as
/// [`crate::find_lute_files`]: a cyclic symlink would otherwise walk forever.
pub fn find_project_manifests(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
            } else if path.file_name().and_then(|n| n.to_str()) == Some(MANIFEST_FILE) {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// One manifest's verdict: where it is, whether it loaded, and every
/// diagnostic it raised.
pub struct ManifestVerdict {
    /// The manifest file itself — what every diagnostic below is anchored at.
    pub path: PathBuf,
    /// Its directory, i.e. the project root it defines.
    pub dir: PathBuf,
    /// `None` when the file could not be read or deserialized at all.
    pub config: Option<ProjectConfig>,
    /// The read/parse failure; its `Display` already carries the path
    /// (`invalid <path>: …`) and is printed as-is rather than minting a
    /// diagnostic code the spec does not define.
    pub load_error: Option<lute_manifest::project::ProjectLoadError>,
    /// Manifest-scoped diagnostics: `E-IDENTITY-TEMPLATE` today, plus
    /// `E-DEFAULTS-KEY` from Task 3 and `W-PROJECT-INERT` from Task 2.
    pub diags: Vec<Diagnostic>,
}

impl ManifestVerdict {
    /// `true` when this manifest is invalid — §7's "MUST fail on an invalid
    /// one". A WARNING-severity diagnostic (`W-PROJECT-INERT`) does not.
    pub fn is_invalid(&self) -> bool {
        self.load_error.is_some() || self.diags.iter().any(|d| d.severity == Severity::Error)
    }
}

/// Lift a manifest-scoped [`lute_manifest::project::ResolveDiag`] into the
/// `Diagnostic` shape the CLI's report/JSON/`--deny` machinery already
/// handles. With a `span` (a byte range of the manifest `text`) the
/// diagnostic is located; without one the zeroed span is the signal to
/// render without a line:column — see [`spanless_line`].
pub fn located_diagnostic(
    text: &str,
    code: &str,
    message: String,
    span: Option<&std::ops::Range<usize>>,
) -> Diagnostic {
    let mut d = as_diagnostic(code, message);
    if let Some(r) = span {
        let idx = lute_core_span::TextIndex::new(text);
        d.span = Span::from_bytes(&idx, r.start, r.end);
    }
    d
}

/// [`located_diagnostic`] with no position.
pub fn as_diagnostic(code: &str, message: String) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: if code.starts_with("E-") {
            Severity::Error
        } else {
            Severity::Warning
        },
        message,
        span: Span {
            byte_start: 0,
            byte_end: 0,
            line: 0,
            column: 0,
            utf16_range: (0, 0),
        },
        layer: Layer::Logic,
        evidence: None,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// Load and validate every manifest under `dir`, once each.
pub fn validate_manifests_under(dir: &Path) -> std::io::Result<Vec<ManifestVerdict>> {
    let mut out = Vec::new();
    for path in find_project_manifests(dir)? {
        let root = path.parent().unwrap_or(dir).to_path_buf();
        let (config, load_error) = match load_project(&root) {
            Ok(cfg) => (cfg, None),
            Err(e) => (None, Some(e)),
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let diags = config
            .as_ref()
            .map(|c| {
                // dsl 0.50.0 §6.1: `E-DIAGNOSTICS-CONFIG`, once per manifest,
                // beside `defaults:`.
                let levels = lute_check::diagnostics_config::diagnostics_config_diags(c);
                c.key_diags
                    .iter()
                    .chain(c.profile_diags.iter())
                    .chain(c.identity_diags.iter())
                    .chain(c.defaults_diags.iter())
                    .chain(levels.iter())
                    .map(|d| located_diagnostic(&text, &d.code, d.message.clone(), d.span.as_ref()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        out.push(ManifestVerdict {
            path,
            dir: root,
            config,
            load_error,
            diags,
        });
    }
    Ok(out)
}

/// The human line for a manifest diagnostic: `path:line:col: severity
/// [CODE] message` when it is located, else `path: severity [CODE]
/// message`. A mock diagnostic (D-AB) has a right FILE and no right line —
/// printing `:0:0` claims a position that does not exist, which is the
/// exact defect §8 opens with (`scenes/wake.lute:0:0`).
///
/// `reported` is how the severity policy shows `d`. Unmarked, a non-error
/// prints `warning` (a manifest row is an error or a warning).
pub fn spanless_line(path: &Path, d: &Diagnostic, reported: crate::output::Reported) -> String {
    let severity = match (reported.severity, reported.marker) {
        (Severity::Error, _) => "error",
        (severity, Some(_)) => crate::output::severity_str(severity),
        (_, None) => "warning",
    };
    let marker = crate::output::marker_str(reported.marker);
    let at = if d.span.line > 0 {
        format!(":{}:{}", d.span.line, d.span.column)
    } else {
        String::new()
    };
    format!(
        "{}{at}: {severity} [{}]{marker} {}",
        path.display(),
        d.code,
        d.text()
    )
}

/// Print every verdict's diagnostics and return `true` when the tree holds an
/// invalid manifest (the caller's exit-1 signal). A malformed `chapters:`
/// is not among them: whole-project `check` reports it located, beside the
/// documents it still checks; a command that builds the project gates on it
/// separately.
pub fn report_and_gate(verdicts: &[ManifestVerdict]) -> bool {
    let mut invalid = false;
    for v in verdicts {
        if let Some(e) = &v.load_error {
            println!("{e}");
        }
        for d in &v.diags {
            println!(
                "{}",
                spanless_line(&v.path, d, crate::output::Reported::native(d))
            );
        }
        invalid |= v.is_invalid();
    }
    invalid
}

/// Every verdict's diagnostics, each at its manifest, for a JSON report: a
/// manifest that did not load is an `E-PROJECT-CONFIG` one.
pub fn verdict_diagnostics(verdicts: &[ManifestVerdict]) -> Vec<(PathBuf, Diagnostic)> {
    let mut out = Vec::new();
    for v in verdicts {
        if let Some(e) = &v.load_error {
            out.push((
                v.path.clone(),
                as_diagnostic("E-PROJECT-CONFIG", e.to_string()),
            ));
        }
        out.extend(v.diags.iter().map(|d| (v.path.clone(), d.clone())));
    }
    out
}

/// Every malformed-`chapters:` diagnostic of `verdicts`, located in its
/// manifest.
pub fn chapter_diagnostics(verdicts: &[ManifestVerdict]) -> Vec<(PathBuf, Diagnostic)> {
    let mut out = Vec::new();
    for v in verdicts {
        let Some(config) = v.config.as_ref().filter(|c| !c.chapter_diags.is_empty()) else {
            continue;
        };
        let text = std::fs::read_to_string(&v.path).unwrap_or_default();
        for d in &config.chapter_diags {
            let span = lute_check::chapters::locate_in_manifest(&text, &d.anchor);
            let d = located_diagnostic(
                &text,
                lute_manifest::project::E_CHAPTERS,
                d.message.clone(),
                Some(&span),
            );
            out.push((v.path.clone(), d));
        }
    }
    out
}

/// dsl 0.28.0 §4: for a command that builds the project (whole-project `compile`,
/// `play`), a malformed `chapters:` is fatal —
/// a chain would silently not apply. Prints each, located, and returns
/// `true` when there is one.
pub fn gate_chapters(verdicts: &[ManifestVerdict]) -> bool {
    let found = chapter_diagnostics(verdicts);
    for (path, d) in &found {
        println!(
            "{}",
            spanless_line(path, d, crate::output::Reported::native(d))
        );
    }
    !found.is_empty()
}

/// 0.10.0 §7 / D-S: a nested `lute.project.yaml` under the invoked root that
/// does NOT govern, **and** that would have resolved a different capability
/// snapshot or different `identity:` templates than the invoked root's.
///
/// Both disjuncts are evaluated and the capability one is the one that fires:
/// measured over `docs/examples`, three of six descendants resolve a
/// different snapshot (`showcase/`, `plugindef-project/`, `arcia-project/` —
/// each declares a `pluginsDir` and activates a plugin the outer root's
/// `core` profile does not), while `haven/`'s two `identity:` templates are
/// the defaults verbatim. The narrowing takes six candidates to three, and
/// that is what makes it a signal rather than noise.
pub const W_PROJECT_INERT: &str = "W-PROJECT-INERT";

/// What a manifest resolves ON ITS OWN — no document profile, no scene-local
/// plugins. That is the comparison D-S names: two MANIFESTS, not two
/// documents. Resolving with a document's frontmatter instead would fold in
/// scene-local plugin options and measure the wrong thing.
///
/// Three surfaces, because §6.5 says a document resolves exactly three things
/// through its governing manifest — "the document, then the governing
/// manifest, then nothing": the capability snapshot, the `identity:`
/// templates, and the `defaults:` block. D-S names the first two; `defaults:`
/// was minted by §6 in this same release and none of the six manifests D-S
/// was measured against declares one, so it was never in the sample. It
/// belongs here on D-S's own terms — the rule fires "where it would have
/// mattered", and a nested `defaults:` matters MORE than the two named: with
/// two roots supplying different `season:`/`character:` defaults, every
/// `lineId` in the inner subtree changes under `--all` and BOTH commands stay
/// at exit 0, which is T1.10's headline sentence with a third cause.
fn manifest_surface(
    cfg: Option<&ProjectConfig>,
) -> (
    String,
    lute_manifest::project::IdentityTemplates,
    lute_manifest::project::MetaDefaults,
) {
    let snapshot = resolve_snapshot(cfg);
    let identity = cfg.map(|c| c.identity.clone()).unwrap_or_default();
    let defaults = cfg.map(|c| c.defaults.clone()).unwrap_or_default();
    (snapshot.version, identity, defaults)
}

/// Push `W-PROJECT-INERT` onto every verdict whose manifest is not
/// `governing` and would have resolved differently. Call ONLY from a forced
/// single-root command; under nearest-root resolution every manifest governs
/// and the warning is unreachable by construction.
pub fn mark_inert_under(verdicts: &mut [ManifestVerdict], governing: &Path) {
    let Some(root) = verdicts.iter().find(|v| v.dir == governing) else {
        // The invoked root has no manifest of its own; nothing to compare to.
        return;
    };
    let (root_version, root_identity, root_defaults) = manifest_surface(root.config.as_ref());
    for v in verdicts.iter_mut() {
        if v.dir == governing || v.config.is_none() {
            continue;
        }
        let (version, identity, defaults) = manifest_surface(v.config.as_ref());
        let why = if version != root_version {
            "a different capability snapshot"
        } else if identity != root_identity {
            "different `identity:` templates"
        } else if defaults != root_defaults {
            "a different `defaults:` block"
        } else {
            continue;
        };
        v.diags.push(as_diagnostic(
            W_PROJECT_INERT,
            format!(
                "this manifest does not govern under `--project {}` and would have resolved \
                 {why}; its settings are not applied to any document. Invoke this root \
                 directly to use them (0.10.0 §7)",
                governing.display()
            ),
        ));
    }
}
