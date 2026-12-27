//! The project state every test and play of one run shares.

use super::play_test::{PlayScan, scan_play};
use crate::play::Stop;
use crate::testcmd::{
    BTreeMap, BTreeSet, ModelDocument, ModelError, ModelOptions, Path, PathBuf, ProjectModel,
    StderrLine, canonical_key, nearest_manifest_dir, parse_mock_surfaces, stderr_line,
};

/// The project state every test and play of one run shares (T2-1),
/// computed before they run so the parallel tests and plays only read it.
pub(crate) struct Shared {
    /// Retained project models, keyed by canonical project root. Every
    /// project test borrows its document input and analysis from one of these
    /// models for the entire run.
    models: BTreeMap<String, std::sync::Arc<ProjectModel>>,
    /// The project May producer set per project root (T1-14), for every
    /// root a test mocking `facts:` resolves against — read off the root's
    /// model and its scenario (no second assembly).
    producers: BTreeMap<PathBuf, Option<BTreeSet<String>>>,
    /// Every quest id of the project per model root (dsl 0.26.0 §7, T3-5),
    /// for every test that names a quest its document does not declare.
    quests: BTreeMap<PathBuf, BTreeSet<String>>,
    /// The compiled project per play project directory.
    pub(crate) plays: BTreeMap<PathBuf, crate::play::PlayProject>,
    /// The reconciled project analysis per project root a test resolves
    /// its document against (`None` when it failed): every test gates its
    /// document on its project's verdict, as `lute trace --project` and
    /// `lute play` do — one envelope (round-5 `test-project-envelope`).
    pub(crate) gates: BTreeMap<PathBuf, Option<crate::ReconciledProject>>,
    /// The input layer every standalone test (a document under no manifest)
    /// assembles through: one base and vocabulary per key for the run, not
    /// per test (spec 0.53.0 §3.3).
    pub(crate) standalone: lute_load::InputCache,
}

/// The root whose producer set judges `lute_path`'s mocked facts: the nearest
/// `lute.project.yaml` (nested subprojects keep their own roots).
fn producer_root(lute_path: &Path) -> Option<PathBuf> {
    nearest_manifest_dir(lute_path)
}

/// The project `file` belongs to: the nearest `lute.project.yaml` at or above
/// it (0.48.0 §3.14 — each script resolves against its own project).
pub(crate) fn project_dir_of(file: &Path) -> Option<PathBuf> {
    nearest_manifest_dir(file)
}

impl Shared {
    /// Collect, once per root, what `test_files` read of their projects,
    /// each model built through `memo`.
    pub(crate) fn for_tests(
        memo: &lute_model::ModelMemo,
        test_files: &[PathBuf],
        build: &crate::play::Build,
    ) -> Result<Self, Stop> {
        let providers = build.providers;
        let mut model_roots: BTreeSet<PathBuf> = BTreeSet::new();
        let mut producer_roots: BTreeSet<PathBuf> = BTreeSet::new();
        let mut gate_roots: BTreeSet<PathBuf> = BTreeSet::new();
        for test_file in test_files {
            let Ok(text) = std::fs::read_to_string(test_file) else {
                continue;
            };
            let (Ok(mocks), Ok(Some(rel))) =
                (parse_mock_surfaces(&text), lute_trace::mock_subject(&text))
            else {
                continue;
            };
            let lute_path = test_file
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(&rel);
            if let Some(root) = project_dir_of(&lute_path) {
                model_roots.insert(root);
            }
            if !mocks.facts.is_empty() {
                producer_roots.extend(producer_root(&lute_path));
            }
            gate_roots.extend(project_dir_of(&lute_path));
        }
        let opts = ModelOptions {
            providers: providers.map(Path::to_path_buf),
            permission_profile: build.permission_profile.map(str::to_owned),
            mode: lute_check::Mode::Ci,
            compile: false,
            wip: false,
        };
        let mut shared = Shared {
            models: BTreeMap::new(),
            producers: BTreeMap::new(),
            quests: BTreeMap::new(),
            plays: BTreeMap::new(),
            gates: BTreeMap::new(),
            standalone: lute_load::InputCache::default(),
        };
        for root in model_roots {
            let model = memo.single_root(&root, &opts).map_err(|error| {
                let message = format!("lute: cannot build project {}: {error}", root.display());
                match *error {
                    ModelError::Io { .. } | ModelError::Read(_) | ModelError::Input(_) => {
                        Stop::Refused(crate::project::model_cli_error_with_message(
                            &root,
                            &error,
                            lute_core_span::plain_message(&message).into_owned(),
                        ))
                    }
                    ModelError::Resolve(_) | ModelError::Compile { .. } | ModelError::Index(_) => {
                        eprintln!("{message}");
                        Stop::Failed
                    }
                }
            })?;
            if model.has_resolution_errors() {
                for document in model.documents() {
                    for diagnostic in &document.resolve_diags {
                        eprintln!(
                            "lute test: {} [{}] {}",
                            document.path.display(),
                            diagnostic.code,
                            diagnostic.message
                        );
                    }
                }
                eprintln!("lute test: project resolution failed; refusing to run the tests");
                return Err(Stop::Failed);
            }
            shared
                .quests
                .insert(root.clone(), crate::project::model_quest_ids(&model));
            shared.models.insert(canonical_key(&root), model);
        }
        for root in producer_roots {
            let set = shared
                .models
                .get(&canonical_key(&root))
                .and_then(|model| crate::project::model_assert_relations(model));
            shared.producers.insert(root, set);
        }
        for root in gate_roots {
            let rec = lute_model::reconciled_project_results_in(
                memo,
                &root,
                providers,
                build.permission_profile,
            )
            .ok();
            shared.gates.insert(root, rec);
        }
        Ok(shared)
    }

    /// Find a project-model document by canonical file identity.
    pub(crate) fn document(&self, path: &Path) -> Option<&ModelDocument> {
        let key = canonical_key(path);
        self.models
            .values()
            .flat_map(|model| model.documents())
            .find(|document| canonical_key(&document.path) == key)
    }

    /// Compile, once per project, what the expect-carrying `play_files`
    /// run over, from `memo`'s models.
    pub(crate) fn compile_plays(
        &mut self,
        memo: &lute_model::ModelMemo,
        play_files: &[PathBuf],
        build: &crate::play::Build,
    ) {
        for play_file in play_files {
            if !matches!(scan_play(play_file), PlayScan::Expect { .. }) {
                continue;
            }
            if let Some(dir) = project_dir_of(play_file) {
                self.plays
                    .entry(dir.clone())
                    .or_insert_with(|| crate::play::PlayProject::compile_in(memo, &dir, build));
            }
        }
    }

    /// The producer set of the project `lute_path` belongs to
    /// ([`producer_root`]). `None` when there is no project to consult or it
    /// could not be collected — the trace then judges the document alone
    /// and its note says so.
    pub(crate) fn for_document(&self, lute_path: &Path) -> Option<BTreeSet<String>> {
        let root = producer_root(lute_path)?;
        self.producers.get(&root).cloned().flatten()
    }

    /// Every quest id of the project at `root`.
    pub(crate) fn project_quests(&self, root: &Path) -> Option<BTreeSet<String>> {
        self.quests.get(root).cloned()
    }

    /// `lute_path`'s gate verdict in the project at `root` (the spec §5
    /// gate `lute trace --project` applies); `None` when the project could
    /// not be analysed or does not hold the document — the standalone
    /// check then decides, as `lute trace` without a project does.
    pub(crate) fn schema_faults(&self, root: &Path) -> Option<Vec<String>> {
        Some(self.gates.get(root)?.as_ref()?.schema_faults(root))
    }

    /// `lute_path`'s gate verdict in the project at `root` (the spec §5
    /// gate `lute trace --project` applies); `None` when the project could
    /// not be analysed or does not hold the document — the standalone
    /// check then decides, as `lute trace` without a project does.
    pub(crate) fn gate(&self, root: &Path, lute_path: &Path) -> Option<lute_check::CheckResult> {
        self.gates.get(root)?.as_ref()?.gate(lute_path)
    }
}
