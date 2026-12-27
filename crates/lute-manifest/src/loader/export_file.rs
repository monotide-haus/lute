//! Listing and reading the files an export names.

use std::collections::BTreeMap;
use std::path::Path;

use super::data_error::export_error;
use super::declared_types::{DeclaredTypes, patch_numbers, refuse_text_types};
use super::{LoadError, Source};

/// Read a single YAML file OR every `*.yaml`/`*.yml` in a dir (sorted byte-wise),
/// deserialize each to `F`, refuse its misplaced `text` types
/// ([`refuse_text_types`]), and hand it — with its [`Source`] in package
/// `pkg` — to `merge`.
pub(crate) fn read_kind<F, M>(
    pkg: &Path,
    path: &Path,
    sink: &crate::deps::DependencySink,
    errs: &mut Vec<LoadError>,
    mut merge: M,
) where
    F: serde::de::DeserializeOwned + DeclaredTypes,
    M: FnMut(F, &Source, &mut Vec<LoadError>),
{
    for file in yaml_files(path, sink, errs) {
        let s = match sink.read_to_string(&file) {
            Ok(s) => s,
            Err(e) => {
                errs.push(LoadError::Io {
                    path: file.display().to_string(),
                    msg: e.to_string(),
                });
                continue;
            }
        };
        let s = patch_numbers(&file, s, errs);
        match yaml_serde::from_str::<F>(&s) {
            Ok(f) => {
                refuse_text_types(&file, &s, &f, errs);
                let src = Source {
                    pkg,
                    file: &file,
                    text: &s,
                };
                merge(f, &src, errs);
            }
            Err(e) => errs.push(export_error(&file.display().to_string(), &s, &e)),
        }
    }
}

/// Every `*.yaml`/`*.yml` under `path` (a dir), sorted byte-wise; or `[path]`
/// itself if `path` is a file (plugin §4 sort determinism). A `read_dir` failure
/// or any per-entry error is surfaced as `LoadError::Io` rather than silently
/// dropped, so a listed-but-unreadable export dir never loads as empty.
///
/// NOTE: the dir-enumeration failure paths (`read_dir` Err, per-entry Err) are
/// not portably testable — they require an inaccessible/racing directory — so
/// they are hardened by construction with no dedicated test.
fn yaml_files(
    path: &Path,
    sink: &crate::deps::DependencySink,
    errs: &mut Vec<LoadError>,
) -> Vec<std::path::PathBuf> {
    if sink.is_file(path) {
        return vec![path.to_path_buf()];
    }
    let listing = match sink.list(path, crate::deps::ListFilter::Yaml) {
        Ok(listing) => listing,
        Err(e) => {
            errs.push(LoadError::Io {
                path: path.display().to_string(),
                msg: e.to_string(),
            });
            return Vec::new();
        }
    };
    for e in listing.entry_errors {
        errs.push(LoadError::Io {
            path: path.display().to_string(),
            msg: e.to_string(),
        });
    }
    listing.entries.into_iter().map(|e| e.path).collect()
}

/// The `docs` export (plugin §6.7): each `*.md` under `path` (or `path`
/// itself), by file stem. Documentation is non-normative, so a file or
/// directory that cannot be read — or is not UTF-8 — is left out rather
/// than failing the package; a `docs:` path that does not exist is still
/// `E-PLUGIN-MISSING-EXPORT`, like any export.
pub(crate) fn read_docs(
    path: &Path,
    sink: &crate::deps::DependencySink,
    docs: &mut BTreeMap<String, String>,
) {
    let files = if sink.is_file(path) {
        vec![path.to_path_buf()]
    } else {
        sink.list(path, crate::deps::ListFilter::Markdown)
            .map_or_default(|listing| listing.entries.into_iter().map(|e| e.path).collect())
    };
    for file in files {
        let Some(name) = file.file_stem().and_then(std::ffi::OsStr::to_str) else {
            continue;
        };
        let Ok(text) = sink.read_to_string(&file) else {
            continue;
        };
        let text = text.trim();
        if !text.is_empty() {
            docs.insert(name.to_string(), text.to_string());
        }
    }
}
