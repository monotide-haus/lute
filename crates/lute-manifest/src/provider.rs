//! Provider snapshot loader (plugin §10).
//!
//! Compiler/checker correctness MUST NOT depend on a live catalog: a provider
//! resolves against a pinned snapshot artifact. When offline the LSP keeps the
//! stale snapshot and surfaces `IdStatus::Stale` rather than false unknown-id
//! errors (§10).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::schema::ProviderDecl;

/// A pinned provider snapshot (plugin §10). `stale` records whether the LSP is
/// serving a snapshot it could not refresh, so absent ids downgrade to
/// `catalog-stale` instead of a hard unknown-id error.
///
/// ## On-disk format (Task 5.1)
/// Plugin spec Appendix B — "start flat; canonicalize later". Each snapshot is
/// one flat YAML file (`<dir>/<name>.yaml`) whose fields mirror spec §10 in
/// camelCase; a directory of such files is one [`ProviderSet`]. `generatedAt` /
/// `sourceRefs` from §10 are informative and omitted from the baseline artifact.
///
/// ```yaml
/// manifestVersion: "<capabilitySnapshot>"   # the snapshot was built for
/// providerVersion: "1"                      # the snapshot's own id
/// stale: false                              # served without a fresh refresh?
/// entries:                                  # provider name -> resolved ids
///   character: [marina, ren]
/// ```
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSnapshot {
    /// The `capabilitySnapshot` this snapshot was built for.
    pub manifest_version: String,
    /// The snapshot's own version/id.
    pub provider_version: String,
    /// Resolved ids, keyed by provider name.
    #[serde(default)]
    pub entries: BTreeMap<String, Vec<String>>,
    /// True when this snapshot is being served without a successful refresh.
    #[serde(default)]
    pub stale: bool,
}

/// The set of provider snapshots a checker/LSP session resolves ids against.
#[derive(Clone, Debug, Default)]
pub struct ProviderSet {
    snaps: Vec<ProviderSnapshot>,
}

/// The resolution status of a provider id against the pinned snapshot set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdStatus {
    /// The id is present in the provider's entries.
    Fresh,
    /// The id is absent but the owning snapshot is stale (offline) — a
    /// `catalog-stale` diagnostic, not a hard unknown-id error.
    Stale,
    /// The id is absent from a fresh snapshot, or the provider is unknown.
    Absent,
}

impl ProviderSet {
    /// Build a set from a single snapshot.
    pub fn from_one(s: ProviderSnapshot) -> Self {
        Self { snaps: vec![s] }
    }

    /// Load a set from a directory of flat per-snapshot YAML files (Task 5.1).
    ///
    /// Reads every `*.yaml`/`*.yml` entry in `dir`, in byte-wise filename order
    /// (deterministic — plugin §3.2 forbids file-iteration-order dependence),
    /// and deserializes each into a [`ProviderSnapshot`]. A missing or empty
    /// directory yields an empty set. Unparseable files are skipped rather than
    /// panicking: `check` MUST NOT abort on a corrupt catalog artifact — an id it
    /// cannot find simply resolves to [`IdStatus::Absent`]. Never panics.
    pub fn load(dir: impl AsRef<Path>) -> Self {
        Self::load_in(dir.as_ref(), crate::deps::DependencySink::none())
    }

    /// [`Self::load`], recording the directory listing and every file read
    /// in `sink` (spec 0.53.0 §3.5).
    pub fn load_in(dir: &Path, sink: &crate::deps::DependencySink) -> Self {
        let Ok(listing) = sink.list(dir, crate::deps::ListFilter::Yaml) else {
            return Self::default();
        };
        let snaps = listing
            .entries
            .iter()
            .filter_map(|e| sink.read_to_string(&e.path).ok())
            .filter_map(|s| yaml_serde::from_str::<ProviderSnapshot>(&s).ok())
            .collect();
        Self { snaps }
    }

    /// The pinned snapshots this set resolves against, in load order. Consumers
    /// (`catalog refresh`) re-stamp and rewrite these.
    pub fn snapshots(&self) -> &[ProviderSnapshot] {
        &self.snaps
    }

    /// Resolve `id` against `provider` across the pinned snapshots. The first
    /// snapshot that declares the provider decides the outcome: present → Fresh;
    /// absent → Stale (if that snapshot is stale) or Absent.
    pub fn contains(&self, provider: &str, id: &str) -> IdStatus {
        for s in &self.snaps {
            if let Some(ids) = s.entries.get(provider) {
                if ids.iter().any(|x| x == id) {
                    return IdStatus::Fresh;
                }
                return if s.stale {
                    IdStatus::Stale
                } else {
                    IdStatus::Absent
                };
            }
        }
        IdStatus::Absent
    }

    /// The catalog ids outside their provider's declared `idShape` (plugin
    /// §6.4), as `(provider, id)`: judged on the snapshot [`Self::contains`]
    /// reads for each of `providers`.
    pub fn ids_outside_shape<'a>(
        &'a self,
        providers: &'a BTreeMap<String, ProviderDecl>,
    ) -> Vec<(&'a str, &'a str)> {
        let mut out = Vec::new();
        for (name, decl) in providers {
            let Some(ids) = self.snaps.iter().find_map(|s| s.entries.get(name)) else {
                continue;
            };
            out.extend(
                ids.iter()
                    .filter(|id| !decl.admits(id))
                    .map(|id| (name.as_str(), id.as_str())),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_id_in_fresh_snapshot_is_absent() {
        let ps = ProviderSnapshot {
            manifest_version: "v1".into(),
            provider_version: "1".into(),
            entries: [("character".to_string(), vec!["marina".to_string()])].into(),
            stale: false,
        };
        let set = ProviderSet::from_one(ps);
        assert_eq!(set.contains("character", "marina"), IdStatus::Fresh);
        assert_eq!(set.contains("character", "ghost"), IdStatus::Absent);
    }

    #[test]
    fn absent_id_in_stale_snapshot_is_stale() {
        let ps = ProviderSnapshot {
            manifest_version: "v1".into(),
            provider_version: "1".into(),
            entries: [("character".to_string(), vec!["marina".to_string()])].into(),
            stale: true,
        };
        let set = ProviderSet::from_one(ps);
        assert_eq!(set.contains("character", "ghost"), IdStatus::Stale);
    }

    #[test]
    fn load_missing_dir_is_empty_not_panic() {
        let set = ProviderSet::load("/no/such/lute/catalog/dir");
        assert!(set.snapshots().is_empty());
        assert_eq!(set.contains("character", "marina"), IdStatus::Absent);
    }

    #[test]
    fn load_empty_dir_is_empty() {
        let dir = lute_scratch::ScratchDir::named("empty");
        let set = ProviderSet::load(&dir);
        assert!(set.snapshots().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_then_load_round_trips_status() {
        let dir = lute_scratch::ScratchDir::named("roundtrip");
        let snap = ProviderSnapshot {
            manifest_version: "cap-v1".into(),
            provider_version: "7".into(),
            entries: [(
                "character".to_string(),
                vec!["marina".to_string(), "ren".to_string()],
            )]
            .into(),
            stale: false,
        };
        let yaml = yaml_serde::to_string(&snap).unwrap();
        // camelCase wire form per spec §10.
        assert!(
            yaml.contains("manifestVersion:"),
            "wire form is camelCase: {yaml}"
        );
        std::fs::write(dir.join("core.yaml"), yaml).unwrap();

        let set = ProviderSet::load(&dir);
        assert_eq!(set.snapshots().len(), 1);
        assert_eq!(set.contains("character", "marina"), IdStatus::Fresh);
        assert_eq!(set.contains("character", "ren"), IdStatus::Fresh);
        assert_eq!(set.contains("character", "ghost"), IdStatus::Absent);
        assert_eq!(set.snapshots()[0].manifest_version, "cap-v1");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_preserves_stale_semantics() {
        let dir = lute_scratch::ScratchDir::named("stale");
        let snap = ProviderSnapshot {
            manifest_version: "cap-v1".into(),
            provider_version: "1".into(),
            entries: [("character".to_string(), vec!["marina".to_string()])].into(),
            stale: true,
        };
        std::fs::write(dir.join("core.yaml"), yaml_serde::to_string(&snap).unwrap()).unwrap();
        let set = ProviderSet::load(&dir);
        assert_eq!(set.contains("character", "ghost"), IdStatus::Stale);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_skips_unparseable_files() {
        let dir = lute_scratch::ScratchDir::named("corrupt");
        std::fs::write(dir.join("junk.yaml"), "this: [is: not: valid").unwrap();
        std::fs::write(dir.join("note.txt"), "ignored non-yaml").unwrap();
        let set = ProviderSet::load(&dir);
        assert!(
            set.snapshots().is_empty(),
            "corrupt yaml skipped, txt ignored"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
