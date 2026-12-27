//! The project models and input cache one `lute fix` run reads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::read;
use super::volume::{frontmatter_volume, has_old_volume, is_old_volume, project_root};

/// The project data one `lute fix` run reads (spec 0.53.0 §4.2): each
/// root's model, built once by one memo, serves both the 0.42 volume
/// migration and its documents' capability snapshots; a `.lute` file under
/// no manifest is assembled on one input cache for the run.
#[derive(Default)]
pub(crate) struct FixInputs {
    models: lute_model::ModelMemo,
    /// Each root's model and document index; `None` when it failed to build.
    roots: BTreeMap<PathBuf, Option<RootModel>>,
    /// The input cache for a `.lute` file no model lists: one under no
    /// manifest, or one its root's model does not reach.
    loose: lute_load::InputCache,
}

struct RootModel {
    model: Arc<lute_model::ProjectModel>,
    /// Each document's index in the model, by canonical path.
    by_path: BTreeMap<PathBuf, usize>,
}

impl FixInputs {
    /// Whether each of `files` gets the 0.42 volume migration, decided
    /// before any file is rewritten: its project's folded `volume` domain is
    /// exactly [`OLD_VOLUME`] in every document that sees one, or — a `.lute`
    /// file outside any project — its own frontmatter declares exactly
    /// that. Builds every root's model, so the snapshots read later are the
    /// sources as they were before the run wrote anything.
    pub(crate) fn volume_eligibility(&mut self, files: &[PathBuf]) -> Vec<bool> {
        let mut projects: BTreeMap<PathBuf, bool> = BTreeMap::new();
        files
            .iter()
            .map(|file| match project_root(file) {
                Some(root) => {
                    if let Some(&old) = projects.get(&root) {
                        return old;
                    }
                    let old = self.root(&root).is_some_and(|r| has_old_volume(&r.model));
                    projects.insert(root, old);
                    old
                }
                None => {
                    file.extension().is_some_and(|ext| ext == "lute")
                        && read(file).ok().is_some_and(|text| {
                            frontmatter_volume(&text).is_some_and(is_old_volume)
                        })
                }
            })
            .collect()
    }

    /// The model of `root`, built once.
    fn root(&mut self, root: &Path) -> Option<&RootModel> {
        let models = &self.models;
        self.roots
            .entry(root.to_path_buf())
            .or_insert_with(|| {
                let options = lute_model::ModelOptions {
                    compile: false,
                    ..Default::default()
                };
                let model = models.single_root(root, &options).ok()?;
                let by_path = model
                    .documents()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, d)| Some((std::fs::canonicalize(&d.path).ok()?, i)))
                    .collect();
                Some(RootModel { model, by_path })
            })
            .as_ref()
    }

    /// Run [`lute_check::fix_document`] over the `.lute` file `file`
    /// (`text`) with its capability snapshot: its root's model document's;
    /// for a file under no manifest, or one the root's model does not list
    /// (selected through a directory symlink model discovery does not
    /// descend), its own assembly's on the run's input cache, under its
    /// root. `None` when that reports a resolution error, or the model
    /// failed to build.
    pub(crate) fn fix_lute(&self, file: &Path, text: &str) -> lute_check::FixResult {
        let assembled = |root: Option<&Path>| {
            let (built, _) =
                lute_load::assemble_input(&self.loose, file, text.to_string(), None, root, None);
            let snapshot = (!built.resolve_error).then(|| built.input.snapshot());
            lute_check::fix_document(text, snapshot)
        };
        let Some(root) = project_root(file) else {
            return assembled(None);
        };
        let Some(Some(model)) = self.roots.get(&root) else {
            return lute_check::fix_document(text, None);
        };
        let document = std::fs::canonicalize(file)
            .ok()
            .and_then(|path| model.by_path.get(&path))
            .and_then(|&index| model.model.documents().get(index));
        match document {
            Some(d) => {
                let snapshot = (!d.resolve_error).then(|| d.input.snapshot());
                lute_check::fix_document(text, snapshot)
            }
            None => assembled(Some(&root)),
        }
    }
}
