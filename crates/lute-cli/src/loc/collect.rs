//! The project walk: every `.lute` file's units, expanded and sorted.

use std::path::Path;
use std::process::ExitCode;

use lute_core_span::Severity;
use lute_load::{InputCache, build_input_with, find_lute_files, project_root_for};
use lute_syntax::ast::Document;

use super::units::Unit;
use super::walk::document_units;

/// A component declaration file (`component: <name>` in its frontmatter). It
/// has no `{character}.{episodeId}` triad and therefore no identity prefix,
/// so it is not a document for export purposes — its lines are exported once
/// per `::use` expansion, under the caller's prefix (#3, T6.10).
fn is_component_document(doc: &Document) -> bool {
    yaml_serde::from_str::<yaml_serde::Value>(&doc.meta.raw_yaml)
        .ok()
        .and_then(|v| v.get("component").cloned())
        .is_some()
}

/// Parse every `.lute` under `dir` (skipping — with a stderr note — any file
/// whose parse produces an `Error`-severity diagnostic) and collect all
/// translatable units, sorted by (`file`, byte offset). `Err(2)` on a walk or
/// read I/O failure. `String` display paths are the byte-sorted walk paths, so
/// the whole result is deterministic.
///
/// Each file's `identity:` templates resolve against its OWN nearest-ancestor
/// project root ([`lute_load::project_root_for`], bounded below by `dir`) —
/// same nested-subproject rule whole-project `check` and `lute scenario` use, so a
/// walk spanning two subprojects exports each one's real ids. Every file
/// assembles through one [`InputCache`] for the walk (spec 0.53.0 §3.3): a
/// base and vocabulary per key, not per file.
pub(crate) fn collect_units(dir: &Path) -> Result<Vec<Unit>, ExitCode> {
    let files = find_lute_files(dir).map_err(|e| {
        let kind = e.kind();
        let e = lute_manifest::io_reason(&e);
        let message = format!("lute loc: cannot walk {}: {e}", dir.display());
        crate::envelope::fail(crate::envelope::CliError::io(dir, kind, message))
    })?;
    let cache = InputCache::default();
    let mut units = Vec::new();
    for path in &files {
        // #3 / T6.10 fix (i): expand `::use` before extracting, so a
        // component's lines are exported once PER CALL SITE under the
        // caller's identity prefix — the id `compile --locale-bundle` actually
        // merges on. This is `lute-trace`'s own pipeline (`trace.rs`'s
        // `trace_document`), in the same order, with the same three passes;
        // `expand_document` is deliberately NOT run, because `{{…}}`
        // interpolation is what a translator must see intact.
        let root = project_root_for(path, dir);
        let built = match build_input_with(&cache, path, None, Some(&root), None) {
            Ok(built) => built,
            Err(e) => {
                eprintln!("{e}");
                eprintln!(
                    "lute loc: skipping {} — cannot resolve inputs",
                    path.display()
                );
                continue;
            }
        };
        let lute_load::BuiltInput {
            input, manifest, ..
        } = built;
        let (mut doc, diags) = lute_syntax::parse(&input.text);
        let errors = diags
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count();
        if errors > 0 {
            eprintln!(
                "lute loc: skipping {} — parse failed ({errors} error(s))",
                path.display()
            );
            continue;
        }
        // A component file has no identity prefix of its own — that is the
        // whole defect — so it is not a document here. Its lines reach the
        // export through every caller that expands it.
        if is_component_document(&doc) {
            continue;
        }
        let mut arena = lute_cel::CelArena::default();
        let _ = lute_cel::fill_document(&mut arena, &mut doc);
        let (folded, _meta_diags, _cel_diags) = lute_check::fold_env(&doc, &input);
        let cast = lute_check::declared_cast(input.snapshot(), input.imports(), &folded.typed.cast);
        let _ = lute_compile::normalize::normalize_document(
            &mut doc,
            &input.components,
            &cast,
            &folded.env.domains,
            input.snapshot(),
            &folded.env.state,
            &folded.env.occasion_scopes,
        );
        document_units(
            &path.display().to_string(),
            &doc,
            manifest.identity(),
            &input.components,
            input.snapshot(),
            &mut units,
        );
    }
    // The primary key is the offset IN THE CALLER, so a whole expansion sorts
    // where its `::use` sits; the unit's own offset (an offset into the
    // component file, for an expanded unit) only orders it within that.
    units.sort_by(|a, b| {
        a.file()
            .cmp(b.file())
            .then(a.outer_byte().cmp(&b.outer_byte()))
            .then(a.byte().cmp(&b.byte()))
    });
    Ok(units)
}
