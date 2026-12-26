//! `lute lint` — the CLI surface over `lute_lint::lint` (spec §2).
//!
//! Grouping mirrors whole-project `check`: `.lute` files discovered under `PATH`
//! are grouped by nearest ancestor `lute.project.yaml` (roots without a
//! manifest fall back to `PATH` itself or, for a bare file, its parent
//! directory). Each root loads `lute.lint.yaml` (or `--config PATH`),
//! resolves its default profile's plugin activation for plugin-published
//! lint rules, loads the pinned provider catalog, and calls the engine
//! ONCE per root with [`LintScope::Full`].
//!
//! The run reads only its operands, plus the manifests, plugins, providers
//! and imports they reach, through ONE [`InputCache`]: every project base
//! and vocabulary is built once per key, however many documents share it,
//! and no checked project model is built (spec 0.53.0 §3.2).
//!
//! The engine's diagnostics carry `LintDocInput.path` back verbatim; we
//! feed it a project-root-relative display path so `ignore:` globs match
//! spec §3 (and the printed diagnostics stay short).
//!
//! Exit codes (spec §Surfaces): `0` clean / only sub-error findings, `1`
//! any Error-severity lint diagnostic (native or `--deny`-promoted,
//! including `E-LINT-CONFIG`/`E-LINT-EXPR`), or a plugin of the profile
//! that does not load, so that its rules did not run; `2` I/O, malformed
//! YAML, or usage.

use crate::SeverityPolicy;
use crate::envelope::{self, CliError, ErrorCode, Outcome, outputs};
use crate::output::{Reported, count_reported, suppressed_tail};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use lute_check::{CheckInput, Mode};
use lute_core_span::{Diagnostic, Severity, Span, TextIndex};
use lute_lint::{LintConfig, LintDocInput, LintScope, lint, parse_config};
use lute_load::{
    BuiltInput, InputCache, SharedManifest, assemble_input_with_mode, find_lute_files,
    nearest_manifest_dir, project_root_for, read_document,
};
use lute_manifest::lint::namespace_active_lints;
use lute_manifest::loader::load_plugins_dir;
use lute_manifest::project::ProjectConfig;
use lute_manifest::resolve::{InstalledPlugins, resolve_activation};
/// clap `value_parser` for `lute lint --deny <CODE>`.
///
/// Lint diagnostic codes are dynamic (`L-*` derived from plugin/custom rule
/// ids), so the code registry ([`crate::codes`]) `check`/whole-project `check`
/// use cannot enumerate them. Instead accept any code matching
/// `^(L-[A-Z0-9-]+|E-LINT-(CONFIG|EXPR|RULE))$`, plus the native
/// `W-DISPLAY-NAME-DUP`. Anything else is a clap usage error (exit 2),
/// matching the "a typo'd `--deny` MUST NOT silently protect nothing"
/// contract (spec §5).
pub(crate) fn parse_lint_deny_code(raw: &str) -> Result<String, String> {
    if is_lint_deniable(raw) {
        Ok(raw.to_string())
    } else {
        Err("unknown diagnostic code (expected `L-<CODE>` or \
             `E-LINT-CONFIG`/`E-LINT-EXPR`/`E-LINT-RULE`/`W-DISPLAY-NAME-DUP`); a typo'd `--deny` \
             would silently protect nothing"
            .to_string())
    }
}

fn is_lint_deniable(code: &str) -> bool {
    match code {
        "E-LINT-CONFIG" | "E-LINT-EXPR" | "E-LINT-RULE" => true,
        // dsl 0.26.0 §2.8: the one native project-level lint.
        lute_check::display_names::W_DISPLAY_NAME_DUP => true,
        s if s.starts_with("L-") && s.len() > 2 => s[2..]
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-'),
        _ => false,
    }
}

/// Resolve `<root>/lute.lint.yaml` (or `explicit` when the user passed
/// `--config`). Returns `Ok(None)` on an absent file (defaults are fine);
/// `Err(exit 2)` on a read failure or malformed YAML; `Ok(Some(...))` on a
/// parsed config plus non-fatal `E-LINT-CONFIG` diagnostics.
#[expect(
    clippy::type_complexity,
    reason = "the one caller destructures the config tuple at once; an alias for a single private use adds a name and no clarity"
)]
fn read_root_config(
    root: &Path,
    explicit: Option<&Path>,
) -> Result<Option<(PathBuf, LintConfig, Vec<Diagnostic>, Span)>, ExitCode> {
    let path = match explicit {
        Some(p) => p.to_path_buf(),
        None => root.join("lute.lint.yaml"),
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && explicit.is_none() => {
            return Ok(None);
        }
        Err(e) => {
            let kind = e.kind();
            let e = lute_manifest::io_reason(&e);
            return Err(envelope::fail(CliError::io(
                &path,
                kind,
                format!("lute: cannot read {}: {e}", path.display()),
            )));
        }
    };
    let idx = TextIndex::new(&text);
    let span = Span::from_bytes(&idx, 0, text.len());
    match parse_config(&text, span) {
        Ok((cfg, diags)) => Ok(Some((path, cfg, diags, span))),
        Err(e) => Err(envelope::fail(CliError::input(
            &path,
            format!("lute: malformed {}: {e}", path.display()),
        ))),
    }
}

/// Plugin lint rules a root's run left out, if any: the plugins they belong to
/// (none when the profile's `extends` chain is itself broken) and whether the
/// profile resolves. It does when the only fault is a plugin that does not
/// load.
type LeftOut = Option<(Vec<String>, bool)>;

/// v1 simplification (spec §6 point 3): resolve the DEFAULT profile's
/// activation for the project root and use that ONE rule set for every
/// document. Per-document profile activation is a spec'd future refinement.
///
/// Also answers what was [`LeftOut`]. What the fault is stays `lute check`'s
/// to report.
fn plugin_rules_for_root(
    project: Option<&ProjectConfig>,
) -> (Vec<(String, lute_manifest::lint::LintRuleDecl)>, LeftOut) {
    let Some(project) = project else {
        return (Vec::new(), None);
    };
    let (installed, _load_errs) = load_plugins_dir(&project.plugins_dir);
    let activate = |installed: &InstalledPlugins| {
        resolve_activation(
            &project.graph,
            project.graph.default_profile.as_str(),
            &Default::default(),
            installed,
        )
    };
    if let Ok(active) = activate(&installed) {
        let rules = namespace_active_lints(&active, &installed);
        let skipped: Vec<String> = active
            .into_iter()
            .map(|plugin| plugin.id)
            .filter(|id| id != "lute.core" && installed.get(id).is_none())
            .collect();
        return (rules, (!skipped.is_empty()).then_some((skipped, true)));
    }
    // The activation does not resolve, so no plugin rule runs. With nothing
    // installed the resolver answers just the ids the profiles name; their
    // dependencies are added from what is. It fails only where the profiles
    // themselves do not resolve (`extends` in a circle).
    let Ok(named) = activate(&InstalledPlugins::default()) else {
        return (Vec::new(), Some((Vec::new(), false)));
    };
    let mut ids: BTreeSet<String> = named.into_iter().map(|plugin| plugin.id).collect();
    let mut queue: Vec<String> = ids.iter().cloned().collect();
    while let Some(id) = queue.pop() {
        for dep in installed
            .get(&id)
            .into_iter()
            .flat_map(|p| &p.manifest().depends)
        {
            if ids.insert(dep.id.clone()) {
                queue.push(dep.id.clone());
            }
        }
    }
    // One that did load and has no rules loses nothing.
    ids.retain(|id| {
        id != "lute.core" && installed.get(id).is_none_or(|p| !p.loaded.lints.is_empty())
    });
    let skipped = (!ids.is_empty()).then(|| (ids.into_iter().collect(), false));
    (Vec::new(), skipped)
}

/// The one line saying which plugin lint rules did not run in the project at
/// `root`: those of `plugins`, or, when none can be told, the profile's.
fn skipped_rules_line(root: &Path, plugins: &[String], resolves: bool) -> String {
    let names: Vec<String> = plugins.iter().map(|id| format!("`{id}`")).collect();
    let rules = match names.as_slice() {
        [] => "the plugin lint rules".to_string(),
        [one] => format!("the lint rules of plugin {one}"),
        many => format!("the lint rules of plugins {}", many.join(", ")),
    };
    let since = match (resolves, plugins) {
        (false, _) => "the profile does not resolve",
        (true, [_]) => "it does not load",
        (true, _) => "they do not load",
    };
    format!(
        "lute lint: {rules} did not run, since {since} — see `lute check --project {}`",
        root.display()
    )
}

/// Project-root-relative display path (forward-slashed): what the engine
/// keys ignore globs on and what the printed diagnostics show.
fn relative_display(file: &Path, root: &Path) -> PathBuf {
    match file.strip_prefix(root) {
        Ok(rel) => {
            if rel.as_os_str().is_empty() {
                PathBuf::from(
                    file.file_name()
                        .map_or_default(|n| n.to_string_lossy().into_owned()),
                )
            } else {
                // Normalize to forward slashes so `ignore:` globs written
                // as `drafts/**` match on Windows too.
                let s = rel.to_string_lossy().replace('\\', "/");
                PathBuf::from(s)
            }
        }
        Err(_) => file.to_path_buf(),
    }
}

/// What `W-DISPLAY-NAME-DUP` ([`display_name_dups`]) reads of one document
/// besides its [`LintDocInput`]: the shared base and vocabulary its
/// assembly resolved (`Arc`s, never copies), its typed frontmatter and its
/// `::use` speaker lines. Nothing else of the assembly is kept (spec 0.53.0
/// §3.2 item 5); the document text lives once, in the [`LintDocInput`].
struct NameInputs {
    base: Arc<lute_check::ProjectBase>,
    vocab: Arc<lute_check::ProjectVocab>,
    meta: lute_check::TypedMeta,
    use_lines: BTreeMap<usize, Vec<lute_syntax::ast::Line>>,
}

/// Read `file` into a [`LintDocInput`] with its `path` set to the
/// root-relative display form. `Err` is the file's own read error, left to
/// the caller to report: documents are built in parallel, and the run fails
/// once.
///
/// Under a manifest (`with_project` true) the document is assembled on the
/// run's `cache`, the input layer whole-project `check` reads — a scene a
/// `chapters:` chain lists carries the `on:` the chain derives, so lint
/// classifies it as the beat every other surface reads — and returned with
/// the [`NameInputs`] of the root's `W-DISPLAY-NAME-DUP` pass.
fn build_lint_input(
    cache: &InputCache,
    file: &Path,
    root: &Path,
    with_project: bool,
    providers: Option<&Path>,
) -> Result<(LintDocInput, Option<NameInputs>), lute_load::ReadError> {
    let text = read_document(file)?;
    let path = relative_display(file, root);
    if !with_project {
        let doc = lute_syntax::parse(&text).0;
        return Ok((LintDocInput { path, doc, text }, None));
    }
    // The one parse: `assemble_input_with_mode` returns it with
    // `defaults.questTier` applied.
    let (built, (mut doc, _)) =
        assemble_input_with_mode(cache, file, text, providers, Some(root), None, Mode::Ci);
    lute_check::chapters::apply_chapters(
        &mut doc,
        built.input.defaults(),
        &built.input.snapshot().occasions,
    );
    let BuiltInput { input, meta, .. } = built;
    let CheckInput {
        text,
        base,
        vocab,
        components,
        ..
    } = input;
    let use_lines = lute_check::check::use_speaker_lines(&doc, &components);
    let names = NameInputs {
        base,
        vocab,
        meta,
        use_lines,
    };
    Ok((LintDocInput { path, doc, text }, Some(names)))
}

/// The manifest of `root` from the run's cache (spec 0.53.0 §3.2 item 2):
/// absent without a `lute.project.yaml`; one that does not load is
/// `lute: cannot load project manifest {path}` (exit 2).
fn project_for_root(root: &Path, cache: &InputCache) -> Result<SharedManifest, ExitCode> {
    let path = root.join("lute.project.yaml");
    if !path.is_file() {
        return Ok(SharedManifest::default());
    }
    let manifest = SharedManifest::of(cache, root);
    if manifest.config().is_none() {
        return Err(envelope::fail(CliError::input(
            &path,
            format!("lute: cannot load project manifest {}", path.display()),
        )));
    }
    Ok(manifest)
}

/// One diagnostic `lute lint` reports.
struct Finding {
    /// The path it prints: relative to its document's project root (the
    /// paths `lute.lint.yaml` `ignore:` globs match), or a config file's.
    shown: PathBuf,
    /// The file itself, spelled from the working directory (or absolute):
    /// what the invoked project's `diagnostics:` `paths` globs match, whatever
    /// nested root `shown` is relative to.
    file: PathBuf,
    diagnostic: Diagnostic,
}

/// Every diagnostic of one `lute lint` run, in report order.
#[derive(Default)]
struct Findings {
    diagnostics: Vec<Finding>,
    config_diagnostics: Vec<Finding>,
    /// One [`skipped_rules_line`] per root that lost plugin rules.
    skipped: Vec<String>,
}

/// Lint `path` (a `.lute` file or a directory tree), every document
/// assembled on `cache`; the engine runs once per root. Returns `Err(exit
/// 2)` on any I/O / malformed-YAML failure.
fn lint_target(
    path: &Path,
    floor: Option<&Path>,
    providers_dir: Option<&Path>,
    explicit_config: Option<&Path>,
    cache: &InputCache,
) -> Result<Findings, ExitCode> {
    let mut aggregated = Findings::default();

    // Two shapes: a single .lute file or a directory tree.
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            let kind = e.kind();
            let e = lute_manifest::io_reason(&e);
            return Err(envelope::fail(CliError::io(
                path,
                kind,
                format!("lute: cannot read {}: {e}", path.display()),
            )));
        }
    };

    let by_root: BTreeMap<PathBuf, Vec<PathBuf>> = if meta.is_file() {
        if path.extension().and_then(|e| e.to_str()) != Some("lute") {
            return Err(envelope::fail(CliError::input(
                path,
                format!("lute: {} is not a .lute file", path.display()),
            )));
        }
        let fallback = path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let root = match floor {
            Some(floor) => project_root_for(path, floor),
            None => nearest_manifest_dir(path).unwrap_or(fallback),
        };
        let mut m = BTreeMap::new();
        m.insert(root, vec![path.to_path_buf()]);
        m
    } else {
        let files = find_lute_files(path).map_err(|e| {
            let kind = e.kind();
            let e = lute_manifest::io_reason(&e);
            envelope::fail(CliError::io(
                path,
                kind,
                format!("lute: cannot walk {}: {e}", path.display()),
            ))
        })?;
        // dsl 0.49.0 §7.4 (#188): the directory is linted inside its project
        // — `--project`, else the nearest manifest at or above it — with
        // every file spelled from that root, so grouping finds the root's
        // `lute.lint.yaml` and findings print relative to it.
        let walk_root = match floor {
            Some(floor) => Some(floor.to_path_buf()),
            None => nearest_manifest_dir(path).map(|dir| cwd_relative(&dir)),
        };
        let (walk_root, files) = match walk_root {
            Some(root) => {
                let files = respell_under(path, &root, files)?;
                (root, files)
            }
            None => (path.to_path_buf(), files),
        };
        let mut m: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        for f in files {
            let root = project_root_for(&f, &walk_root);
            m.entry(root).or_default().push(f);
        }
        m
    };

    for (root, files) in by_root {
        // Load config for this root (or the shared --config override).
        let (cfg_path, cfg, cfg_diags, cfg_span) = match read_root_config(&root, explicit_config)? {
            Some(v) => (Some(v.0), v.1, v.2, v.3),
            None => (
                None,
                LintConfig::default(),
                Vec::new(),
                Span {
                    byte_start: 0,
                    byte_end: 0,
                    line: 0,
                    column: 0,
                    utf16_range: (0, 0),
                },
            ),
        };

        // The manifest from the run's cache. Absent manifest ⇒
        // defaults-only, no plugin rules.
        let manifest = project_for_root(&root, cache)?;
        let project = manifest.config();
        let providers = cache.providers(providers_dir, Some(&root), project);
        let (plugin_rules, skipped) = plugin_rules_for_root(project);
        if let Some((plugins, resolves)) = skipped {
            let line = skipped_rules_line(&root, &plugins, resolves);
            aggregated.skipped.push(line);
        }

        // Build parsed inputs — under a manifest, desugared as whole-project `check`
        // reads them ([`build_lint_input`]); index-aligned with `files`.
        let (inputs, names): (Vec<LintDocInput>, Vec<_>) = {
            use rayon::prelude::*;
            let built: Vec<_> = files
                .par_iter()
                .map(|f| build_lint_input(cache, f, &root, project.is_some(), providers_dir))
                .collect();
            // The first unreadable file in file order, whichever thread met
            // one first.
            built
                .into_iter()
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| envelope::fail(e.into()))?
                .into_iter()
                .unzip()
        };

        let mut outcome = lint(
            &inputs,
            &cfg,
            &plugin_rules,
            &providers,
            cfg_path.as_deref(),
            cfg_span,
            LintScope::Full,
        );

        // Config-file `E-LINT-CONFIG` diagnostics from `parse_config`
        // (semantic YAML defects — unknown level, bad shape) are surfaced
        // through the same channel the engine uses.
        let anchor = cfg_path
            .clone()
            .unwrap_or_else(|| root.join("lute.lint.yaml"));
        for d in cfg_diags {
            outcome.config_diagnostics.push((anchor.clone(), d));
        }

        // Each document's printed (root-relative) path -> its file. The
        // engine anchors a finding at a document or at the config file it
        // was handed (already a file path).
        let file_of: BTreeMap<&Path, &Path> = inputs
            .iter()
            .map(|input| input.path.as_path())
            .zip(files.iter().map(PathBuf::as_path))
            .collect();
        let finding = |(shown, diagnostic): (PathBuf, Diagnostic), file: PathBuf| Finding {
            shown,
            file,
            diagnostic,
        };
        let resolved = |(shown, d): (PathBuf, Diagnostic)| {
            let file = file_of
                .get(shown.as_path())
                .map_or_else(|| shown.clone(), |f| f.to_path_buf());
            finding((shown, d), file)
        };
        aggregated
            .diagnostics
            .extend(outcome.diagnostics.into_iter().map(resolved));
        aggregated
            .config_diagnostics
            .extend(outcome.config_diagnostics.into_iter().map(resolved));

        // dsl 0.26.0 §2.8: `W-DISPLAY-NAME-DUP` over the root's documents,
        // each against the cast its own profile and imports declare. A cast
        // home's printed path is `root`-relative ([`display_name_dups`]).
        if let Some(project) = project {
            let names: Vec<&NameInputs> = names.iter().flatten().collect();
            let dups = display_name_dups(&root, &project.plugins_dir, &names, &inputs);
            aggregated
                .diagnostics
                .extend(dups.into_iter().map(|(shown, d)| {
                    let file = file_of
                        .get(shown.as_path())
                        .map_or_else(|| root.join(&shown), |f| f.to_path_buf());
                    finding((shown, d), file)
                }));
        }
    }

    // Deterministic order across roots.
    let order = |a: &Finding, b: &Finding| {
        a.shown
            .cmp(&b.shown)
            .then_with(|| {
                a.diagnostic
                    .span
                    .byte_start
                    .cmp(&b.diagnostic.span.byte_start)
            })
            .then_with(|| a.diagnostic.code.cmp(&b.diagnostic.code))
    };
    aggregated.diagnostics.sort_by(order);
    aggregated.config_diagnostics.sort_by(order);
    Ok(aggregated)
}

/// `dir` (a canonical directory) spelled from the working directory when it
/// lies under it (`.` for the working directory itself), else as given.
fn cwd_relative(dir: &Path) -> PathBuf {
    let cwd = std::env::current_dir().and_then(std::fs::canonicalize);
    match cwd.as_deref().map(|cwd| dir.strip_prefix(cwd)) {
        Ok(Ok(rel)) if rel.as_os_str().is_empty() => PathBuf::from("."),
        Ok(Ok(rel)) => rel.to_path_buf(),
        _ => dir.to_path_buf(),
    }
}

/// `files` (found under the directory operand `dir`) spelled from `root`,
/// the project `dir` is linted in. A `dir` outside `root` is refused (dsl
/// 0.49.0 §7.4).
fn respell_under(dir: &Path, root: &Path, files: Vec<PathBuf>) -> Result<Vec<PathBuf>, ExitCode> {
    let canonical = |p: &Path| {
        std::fs::canonicalize(p).map_err(|e| {
            let kind = e.kind();
            let e = lute_manifest::io_reason(&e);
            envelope::fail(CliError::io(
                p,
                kind,
                format!("lute: cannot read {}: {e}", p.display()),
            ))
        })
    };
    let (canonical_dir, canonical_root) = (canonical(dir)?, canonical(root)?);
    let Ok(inside) = canonical_dir.strip_prefix(&canonical_root) else {
        let given = dir.display().to_string();
        let project = root.display().to_string();
        // No `x-lute.path`: it would repeat the refused value.
        return Err(envelope::fail(
            CliError::usage(format!(
                "lute lint: {} is not inside the project {}",
                envelope::shown(&given, "<PATH>"),
                envelope::shown(&project, "<DIR>")
            ))
            .with_argument("PATH"),
        ));
    };
    let base = if inside.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(inside)
    };
    Ok(files
        .into_iter()
        .map(|file| match file.strip_prefix(dir) {
            Ok(rel) => base.join(rel),
            Err(_) => file,
        })
        .collect())
}

/// `W-DISPLAY-NAME-DUP` (dsl 0.26.0 §2.8) for one project root — the same
/// pass whole-project `check` runs, each document's cast resolved the way `check`
/// resolves it. `names` is index-aligned with `inputs`; paths are the
/// root-relative display paths the other lint diagnostics carry.
fn display_name_dups(
    root: &Path,
    plugins_dir: &Path,
    names: &[&NameInputs],
    inputs: &[LintDocInput],
) -> Vec<(PathBuf, Diagnostic)> {
    let declared: Vec<_> = names
        .iter()
        .map(|n| lute_check::declared_cast(&n.base.snapshot, &n.vocab.imports, &[]))
        .collect();
    let docs: Vec<lute_check::ProjectDoc<'_>> = names
        .iter()
        .zip(inputs)
        .map(|(n, input)| {
            lute_check::ProjectDoc::new(input.path.as_path(), &input.doc, &n.meta, &n.base.snapshot)
        })
        .collect();
    let casts: Vec<_> = declared.iter().collect();
    let use_lines: Vec<_> = names.iter().map(|n| &n.use_lines).collect();
    let origins: Vec<_> = names
        .iter()
        .map(|n| &n.vocab.imports.rel.origins.cast)
        .collect();
    let home = |id: &str| {
        let (path, span) = cast_home(root, Some(plugins_dir), &origins, id)?;
        // Root-relative, like every other lint path.
        let shown = path
            .strip_prefix(root)
            .map_or(path.clone(), Path::to_path_buf);
        Some((shown, span))
    };
    lute_check::display_names::check_display_names(&docs, &casts, &use_lines, &home)
}

/// dsl 0.26.0 §2.8: where cast entry `id` is written — an installed
/// plugin's `cast` export under `plugins_dir` (a plugin entry wins a same-id
/// clash, as in [`lute_check::declared_cast`]), else the schema `cast:` an
/// import resolves (`origins`, canonical paths). The path is `root`-joined;
/// the span is positioned. `None` when neither line scan finds it.
pub(crate) fn cast_home(
    root: &Path,
    plugins_dir: Option<&Path>,
    origins: &[&BTreeMap<String, lute_check::rel_schema::DeclOrigin>],
    id: &str,
) -> Option<(PathBuf, Span)> {
    if let Some(found) = plugins_dir.and_then(|d| plugin_cast_home(d, id)) {
        return Some(found);
    }
    let o = origins.iter().find_map(|o| o.get(id))?;
    let canon_root = std::fs::canonicalize(root).ok();
    let shown = canon_root
        .as_deref()
        .and_then(|c| o.file.strip_prefix(c).ok())
        .map_or_else(|| o.file.clone(), |rel| root.join(rel));
    Some((shown, o.span))
}

/// [`cast_home`] over every plugin package under `plugins_dir` (sorted, as
/// the loader scans them): the first `cast` export file declaring `id`.
fn plugin_cast_home(plugins_dir: &Path, id: &str) -> Option<(PathBuf, Span)> {
    crate::plugin_origins::export_files(plugins_dir, "cast")
        .into_iter()
        .find_map(|file| {
            let t = std::fs::read_to_string(&file).ok()?;
            let o = lute_check::rel_schema::cast_entry_offset(&t, id)?;
            Some((file, Span::from_bytes(&TextIndex::new(&t), o, o + id.len())))
        })
}

fn severity_str(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
        Severity::Hint => "hint",
    }
}

/// One diagnostic's JSON under the policy: `path`, then the reported
/// severity and marker (`--deny`: `denied`; `lute.project.yaml`:
/// `configured`).
fn diag_to_json(path: &Path, d: &Diagnostic, reported: Reported) -> serde_json::Value {
    let mut v = serde_json::to_value(d).unwrap_or_else(|_| serde_json::json!({}));
    if let serde_json::Value::Object(map) = &mut v {
        map.insert("path".into(), path.display().to_string().into());
    }
    crate::output::apply_reported_json(d, reported, &mut v);
    v
}

fn print_human_line(path: &Path, d: &Diagnostic, reported: Reported) {
    let marker = crate::output::marker_str(reported.marker);
    let severity = severity_str(reported.severity);
    if d.span.line == 0 && d.span.column == 0 {
        // A config-file diagnostic anchored at the file head via a zero
        // span still prints with a real 1:1 position (config-file parse
        // errors always have a span computed against the file text); a
        // truly zeroed span is a rare edge — render without a position.
        println!(
            "{}: {severity} [{}]{marker} {}",
            path.display(),
            d.code,
            d.text()
        );
    } else {
        println!(
            "{}:{}:{}: {severity} [{}]{marker} {}",
            path.display(),
            d.span.line,
            d.span.column,
            d.code,
            d.text(),
        );
    }
}

/// What one `lute lint` run was asked (see [`crate::Command::Lint`]).
pub struct LintOptions<'a> {
    pub path: Option<&'a Path>,
    pub project: Option<&'a Path>,
    pub providers: Option<&'a Path>,
    pub json: bool,
    pub deny: &'a [String],
    pub deny_warnings: bool,
    pub config: Option<&'a Path>,
}

/// Entry point: `lute lint [<PATH>] [--project DIR] [--providers DIR]
/// [--json] [--deny CODE] [--deny-warnings] [--config PATH]`. With
/// `--project`, `<PATH>` defaults to it and it bounds the grouping of
/// documents by their nearest manifest from below (0.48.0 §3.5).
pub fn run_lint(opts: &LintOptions<'_>) -> ExitCode {
    let LintOptions {
        path,
        project,
        providers,
        json,
        deny,
        deny_warnings,
        config,
    } = *opts;
    let path = path.or(project).unwrap_or_else(|| Path::new("."));
    // `--deny`/`--deny-warnings` plus the project's `diagnostics:` levels
    // (0.50.0 §6): lint reports the checker's `W-DISPLAY-NAME-DUP`, which a
    // project may re-level; `L-*` findings keep the lint config's levels.
    let root = project
        .map(Path::to_path_buf)
        .or_else(|| nearest_manifest_dir(path));
    let policy = SeverityPolicy::new(deny, deny_warnings).for_project(root.as_deref());
    let cache = InputCache::default();
    let outcome = match lint_target(path, project, providers, config, &cache) {
        Ok(v) => v,
        Err(code) => return code,
    };

    // Verdict: an Error diagnostic (native or promoted) — in either bucket
    // — fails the run. Config diagnostics (`E-LINT-CONFIG`) are already
    // Error severity, so they gate exit 1 naturally. So do plugin rules that
    // did not run: nothing says their documents pass them.
    let any_error = |findings: &[Finding]| -> bool {
        findings.iter().any(|f| {
            f.diagnostic.severity == Severity::Error || policy.promoted(&f.diagnostic, &f.file)
        })
    };
    let ok = !any_error(&outcome.diagnostics)
        && !any_error(&outcome.config_diagnostics)
        && outcome.skipped.is_empty();
    let all = || {
        outcome
            .diagnostics
            .iter()
            .chain(outcome.config_diagnostics.iter())
    };
    let at_file = || all().map(|f| (f.file.as_path(), &f.diagnostic));
    let suppressed = policy.suppressed(at_file());

    if json {
        let reported = |findings: &[Finding]| -> Vec<serde_json::Value> {
            findings
                .iter()
                .filter_map(|f| {
                    policy
                        .report(&f.diagnostic, &f.file)
                        .map(|r| diag_to_json(&f.shown, &f.diagnostic, r))
                })
                .collect()
        };
        let mut payload = serde_json::json!({
            "diagnostics": reported(&outcome.diagnostics),
            "configDiagnostics": reported(&outcome.config_diagnostics),
        });
        crate::output::insert_suppressed(&mut payload, &suppressed);
        let failure = (!outcome.skipped.is_empty())
            .then(|| CliError::new(ErrorCode::LintFailed, outcome.skipped.join("; ")));
        return envelope::emit_report_failing(
            &outputs::LINT,
            Outcome::passed(ok),
            failure,
            &payload,
        );
    } else {
        for f in all() {
            if let Some(reported) = policy.report(&f.diagnostic, &f.file) {
                print_human_line(&f.shown, &f.diagnostic, reported);
            }
        }
        for line in &outcome.skipped {
            println!("{line}");
        }
        let errors = count_reported(at_file(), Severity::Error, &policy);
        let warnings = count_reported(at_file(), Severity::Warning, &policy);
        let suppressed = suppressed_tail(&suppressed);
        if ok {
            println!(
                "ok: {} ({errors} error(s), {warnings} warning(s){suppressed})",
                path.display()
            );
        } else {
            println!(
                "failed: {} ({errors} error(s), {warnings} warning(s){suppressed})",
                path.display(),
            );
        }
    }

    Outcome::passed(ok).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deniable_matches_expected_shapes() {
        assert!(is_lint_deniable("L-DIALOGUE-LENGTH"));
        assert!(is_lint_deniable("L-MY-PLUGIN-RULE"));
        assert!(is_lint_deniable("E-LINT-CONFIG"));
        assert!(is_lint_deniable("E-LINT-EXPR"));
        assert!(is_lint_deniable("E-LINT-RULE"));

        assert!(!is_lint_deniable("L-"));
        assert!(!is_lint_deniable("L-lowercase"));
        assert!(!is_lint_deniable("E-USES-PARSE"));
        assert!(!is_lint_deniable("W-LUTE-VERSION-STALE"));
        assert!(!is_lint_deniable(""));
    }

    const MANIFEST: &str =
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n  other:\n    plugins: {}\n";

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A scene of `root` named `name`, selecting `profile` when given.
    fn scene(root: &Path, name: &str, profile: Option<&str>) {
        let profile = profile.map_or_else(String::new, |p| format!("profile: {p}\n"));
        write(
            &root.join(format!("scenes/{name}.lute")),
            &format!(
                "---\nkind: scene\nid: scene.{name}\n{profile}---\n## Shot 1.\n::bg{{location=\"a\"}}\n@alice: hi\n"
            ),
        );
    }

    fn project(root: &Path) {
        write(&root.join("lute.project.yaml"), MANIFEST);
    }

    /// The run's cache after linting `path`.
    fn lint_stats(path: &Path) -> lute_load::InputCacheStats {
        let cache = InputCache::default();
        lint_target(path, None, None, None, &cache).expect("lint runs");
        cache.stats()
    }

    fn stats(bases: usize, vocabs: usize, assemblies: usize) -> lute_load::InputCacheStats {
        lute_load::InputCacheStats {
            bases,
            vocabs,
            assemblies,
        }
    }

    /// Spec 0.53.0 §3.8: one base and one vocabulary per cache key for the
    /// run, never one per document. 0.52 assembled each document on a fresh
    /// cache.
    #[test]
    fn two_documents_build_one_base() {
        let dir = lute_scratch::ScratchDir::named("lint-one-base");
        project(&dir);
        scene(&dir, "a", None);
        scene(&dir, "b", None);
        assert_eq!(lint_stats(&dir), stats(1, 1, 2));
    }

    #[test]
    fn two_roots_build_one_base_each() {
        let dir = lute_scratch::ScratchDir::named("lint-two-roots");
        for root in ["one", "two"] {
            let root = dir.join(root);
            project(&root);
            scene(&root, "a", None);
            scene(&root, "b", None);
        }
        assert_eq!(lint_stats(&dir), stats(2, 2, 4));
    }

    /// "Once" is per key: documents of one root that select another profile
    /// keep their own base (and so their own vocabulary).
    #[test]
    fn two_profiles_in_one_root_build_two_bases() {
        let dir = lute_scratch::ScratchDir::named("lint-two-profiles");
        project(&dir);
        scene(&dir, "a", None);
        scene(&dir, "b", None);
        scene(&dir, "c", Some("other"));
        assert_eq!(lint_stats(&dir), stats(2, 2, 3));
    }
}
