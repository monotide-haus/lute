//! `lute catalog refresh`.

use lute_load::manifest_context;
use lute_manifest::core::load_core_snapshot;
use lute_manifest::provider::ProviderSnapshot;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::envelope::{self, CliError, Outcome, outputs};

/// Re-stamp every provider snapshot in `dir` to the current `capabilitySnapshot`
/// and clear `stale`, rewriting each file in place (plugin §10). A missing dir is
/// created empty. Exit `0` on success, `2` when the directory or a snapshot
/// cannot be read (no snapshot is rewritten then), `1` when the directory
/// cannot be created or a snapshot cannot be written; the other snapshots are
/// still written.
///
/// With `--project`, the stamp is the RESOLVED multi-plugin `capabilitySnapshot`
/// (no scene ⇒ default profile, via `resolve_document_snapshot`), matching what a
/// project build validates against (plugin §13). Without it, the core-only
/// (`lute.core`) version is used — behavior identical to before.
///
/// Refresh iterates the directory itself (rather than `ProviderSet::load`, which
/// discards filenames) so each snapshot rewrites to the file it came from.
pub(crate) fn run_refresh(
    project: Option<&Path>,
    providers: Option<&Path>,
    json: bool,
) -> ExitCode {
    // The project is `--project` or the nearest `lute.project.yaml` (0.48.0
    // §2.1); `--providers` names the directory, defaulting to the project's
    // `catalogDir`. With neither there is nothing to refresh. The manifest is
    // read once, on its own: no document is read (spec 0.53.0 §3.4), so the
    // `catalogDir` holds whenever the manifest loads.
    if let Some(error) = project.and_then(crate::unreadable_dir) {
        return envelope::fail(error);
    }
    let project = project
        .map(Path::to_path_buf)
        .or_else(crate::project::discover_project_from_cwd);
    let project = project.as_deref();
    let context = project.map(|root| (root, manifest_context(root)));
    let dir: PathBuf = match (providers, &context) {
        (Some(dir), _) => dir.to_path_buf(),
        (None, Some((root, context))) => context
            .as_ref()
            .ok()
            .and_then(|context| context.project.as_ref())
            .map_or_else(|| root.join("catalog"), |config| config.catalog_dir.clone()),
        (None, None) => {
            return envelope::fail(CliError::missing(
                "--providers",
                "lute catalog refresh: no snapshot directory — pass --providers <DIR>, \
                 or run inside a project (or pass --project <DIR>) to refresh its catalogDir",
            ));
        }
    };
    let dir = dir.as_path();
    if let Err(e) = std::fs::create_dir_all(dir) {
        let kind = e.kind();
        let e = lute_manifest::io_reason(&e);
        let message = format!("lute: cannot create {}: {e}", dir.display());
        // A file where the directory should be is the argument's fault;
        // anything else is a write that failed.
        return envelope::fail(if kind == std::io::ErrorKind::AlreadyExists {
            CliError::io(dir, kind, message)
        } else {
            CliError::output(dir, message)
        });
    }

    // Under a project, stamp the resolved snapshot's version (plugin §13). A
    // malformed project must not silently mis-stamp: surface it and fall back to
    // the core-only version rather than pretending it loaded.
    let version = match context {
        Some((_, Ok(context))) => context.snapshot.version,
        Some((_, Err(e))) => {
            eprintln!("lute: {e}");
            load_core_snapshot().version
        }
        None => load_core_snapshot().version,
    };

    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            let kind = e.kind();
            let e = lute_manifest::io_reason(&e);
            return envelope::fail(CliError::io(
                dir,
                kind,
                format!("lute: cannot read {}: {e}", dir.display()),
            ));
        }
    };

    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file() && matches!(p.extension().and_then(|x| x.to_str()), Some("yaml" | "yml"))
        })
        .collect();
    paths.sort();

    // Every snapshot is read and re-stamped before any is written.
    let mut stamped: Vec<(&Path, String)> = Vec::new();
    let mut skipped: Vec<serde_json::Value> = Vec::new();
    for path in &paths {
        let raw = match std::fs::read_to_string(path) {
            Ok(r) => r,
            Err(e) => {
                let kind = e.kind();
                let e = lute_manifest::io_reason(&e);
                return envelope::fail(CliError::io(
                    path,
                    kind,
                    format!("lute: cannot read {}: {e}", path.display()),
                ));
            }
        };
        let mut snap: ProviderSnapshot = match yaml_serde::from_str(&raw) {
            Ok(s) => s,
            Err(e) => {
                // The report's `skipped` rows carry this.
                if !json {
                    eprintln!(
                        "lute: skipping {} (not a provider snapshot): {e}",
                        path.display()
                    );
                }
                skipped.push(serde_json::json!({
                    "path": path.display().to_string(),
                    "reason": format!("not a provider snapshot: {e}"),
                }));
                continue;
            }
        };
        snap.manifest_version = version.clone();
        snap.stale = false;
        match yaml_serde::to_string(&snap) {
            Ok(out) => stamped.push((path.as_path(), out)),
            Err(e) => {
                return envelope::fail(CliError::internal(format!(
                    "lute: cannot serialize {}: {e}",
                    path.display()
                )));
            }
        }
    }
    let mut failure = None;
    let mut refreshed: Vec<&Path> = Vec::with_capacity(stamped.len());
    for (path, out) in &stamped {
        match std::fs::write(path, out) {
            Ok(()) => refreshed.push(path),
            Err(e) => {
                let e = lute_manifest::io_reason(&e);
                envelope::write_failed(
                    &mut failure,
                    CliError::output(path, format!("lute: cannot write {}: {e}", path.display())),
                );
            }
        }
    }
    let outcome = Outcome::passed(refreshed.len() == stamped.len());

    if !json {
        println!(
            "refreshed {} snapshot(s) in {} (capabilitySnapshot {version})",
            refreshed.len(),
            dir.display()
        );
        return outcome.into();
    }
    envelope::emit_report_failing(
        &outputs::CATALOG_REFRESH,
        outcome,
        failure,
        &serde_json::json!({
            "providers": dir.display().to_string(),
            "capabilitySnapshot": version,
            "refreshed": refreshed
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>(),
            "skipped": skipped,
        }),
    )
}
