//! `LoadError`: what a plugin package can be refused for, and its rendering.

use std::path::Path;

use super::EXPORT_KINDS;

/// Export keys renamed in 0.28 (old → new); the old spelling is refused with
/// the new one.
const RENAMED_EXPORTS: &[(&str, &str)] = &[
    ("assetkinds", "assetKinds"),
    ("stampattrs", "stampAttrs"),
    ("rewardkinds", "rewardKinds"),
];

/// A (line, column) in a file, both 1-based, the column in characters.
pub type At = Option<(usize, usize)>;

#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    /// `plugin.yaml` is missing, unreadable, not YAML, or lacks a required
    /// key. `file` is its path; `at`, where in it.
    Manifest {
        file: String,
        at: At,
        msg: String,
    },
    /// An export file does not parse or declares something inconsistent.
    Parse {
        file: String,
        at: At,
        msg: String,
    },
    /// A key `plugin.yaml` or an export file does not take (unknown, or an
    /// old spelling), or a `kind:` other than `capability`.
    Key {
        file: String,
        at: At,
        msg: String,
    },
    /// A name declared twice within one package, or two packages with one
    /// id. The first declaration is kept and the later one ignored, so the
    /// package still loads. `file`/`at` locate the later declaration;
    /// `first` names the earlier one as `file:line`, relative to the package
    /// (for a package id, to the plugins directory). `shared` names the
    /// `on:` surfaces two `stampAttrs` entries of one name share (0.50.0
    /// §3.2); it is empty when the whole name is declared twice.
    DuplicateId {
        kind: String,
        id: String,
        file: String,
        at: At,
        first: Option<String>,
        shared: Vec<String>,
    },
    /// 0.41.0 §3.2: a declaration typed `number`. The package still loads;
    /// `entry` — the export entry the type sits in, as `(kind, name)` — is
    /// kept by name as invalid ([`LoadedPlugin::invalid`](super::LoadedPlugin::invalid)).
    TypeNumber {
        file: String,
        at: At,
        msg: String,
        entry: Option<(&'static str, String)>,
    },
    /// 0.41.1 §3.5: a `layer: bridge` + `bridgeCall` directive with no
    /// `effects.writes` reading a bridge result, at its `name:`. The
    /// package still loads — the declaration is otherwise sound, so its
    /// uses are checked — but the error fails the run, so nothing compiles.
    BridgeNoResultWrite {
        file: String,
        at: At,
        msg: String,
    },
    MissingExportDir {
        export: String,
        path: String,
    },
    /// An I/O or encoding failure reading a listed file/dir.
    Io {
        path: String,
        msg: String,
    },
    /// An export key outside [`EXPORT_KINDS`] (plugin §4), at its place in
    /// `plugin.yaml` (`file`).
    UnknownExport {
        file: String,
        at: At,
        export: String,
    },
    /// plugin §7: an asset-kind segment (`assetKinds` export, `AssetSegment.ty`)
    /// declared a `Type` outside the closed set a segment position admits.
    /// `AssetSegment.ty` is the SAME shared `Type` enum every other typed
    /// position uses (`crates/lute-manifest/src/schema.rs`), so every `Type`
    /// variant parses syntactically in a segment position; only four are
    /// semantically admitted there (`enum`, `int`, `string`,
    /// `providerRef` — the set `asset.rs::validate_segments` actually
    /// enforces, and the only ones the plugin-system closed `Type ::=`
    /// production (0.0.1 §7) leaves unrestricted AND representable as the
    /// single delimited string token a decomposed segment always is). Every
    /// other variant is rejected here, at load, before an inadmissible
    /// declaration can reach assembly or silently validate nothing against
    /// an authored id (see `check_asset_segment_types` for the full
    /// per-variant reasoning).
    AssetSegmentType {
        file: String,
        kind: String,
        segment: String,
        found: String,
    },
}

impl LoadError {
    /// Stable, machine-readable code per variant (plugin §11); the `E-*` family
    /// mirrors the checker's diagnostic codes so a consumer (CLI/LSP) can key on
    /// it instead of parsing the rendered [`std::fmt::Display`] text below.
    pub fn code(&self) -> &'static str {
        match self {
            LoadError::Manifest { .. } => "E-PLUGIN-MANIFEST",
            LoadError::Parse { .. } => "E-PLUGIN-PARSE",
            LoadError::Key { .. } => "E-PLUGIN-KEY",
            LoadError::DuplicateId { .. } => "E-PLUGIN-DUP-ID",
            LoadError::TypeNumber { .. } => crate::types::E_TYPE_NUMBER,
            LoadError::BridgeNoResultWrite { .. } => crate::validate::E_BRIDGE_NO_RESULT_WRITE,
            LoadError::MissingExportDir { .. } => "E-PLUGIN-MISSING-EXPORT",
            LoadError::Io { .. } => "E-PLUGIN-IO",
            LoadError::UnknownExport { .. } => "E-PLUGIN-UNKNOWN-EXPORT",
            LoadError::AssetSegmentType { .. } => "E-PLUGIN-ASSET-SEGMENT-TYPE",
        }
    }
}

/// `path:line:column: ` when the place is known, else `path: `.
fn place(f: &mut std::fmt::Formatter<'_>, file: &str, at: At) -> std::fmt::Result {
    match at {
        Some((line, col)) => write!(f, "{file}:{line}:{col}: "),
        None => write!(f, "{file}: "),
    }
}

impl std::fmt::Display for LoadError {
    /// Human-readable rendering, surfaced by `project` as the resolver's
    /// `ResolveDiag` message. Mirrors [`crate::assemble::AssembleError`]'s
    /// `Display` (`assemble.rs`), which made the identical argument when
    /// assembly errors stopped leaking `Debug` prose: since an `E-`-severity
    /// diagnostic here gates the CLI exit code, this text is the whole of
    /// what a failing plugin author sees — a Rust struct dump or serde's own
    /// wording is not an acceptable answer. A located error leads with
    /// `path:line:column:`, as a document diagnostic does.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Manifest { file, at, msg }
            | LoadError::Parse { file, at, msg }
            | LoadError::Key { file, at, msg }
            | LoadError::TypeNumber { file, at, msg, .. }
            | LoadError::BridgeNoResultWrite { file, at, msg } => {
                place(f, file, *at)?;
                f.write_str(msg)
            }
            LoadError::DuplicateId {
                kind,
                id,
                file,
                at,
                first,
                shared,
            } => {
                place(f, file, *at)?;
                if !shared.is_empty() {
                    let names: Vec<String> = shared.iter().map(|s| format!("`{s}`")).collect();
                    let (noun, names) = match names.split_last() {
                        Some((last, rest)) if !rest.is_empty() => {
                            ("surfaces", format!("{} and {last}", rest.join(", ")))
                        }
                        _ => ("surface", names.join("")),
                    };
                    write!(f, "{kind} `{id}` is declared twice on the {noun} {names}")?;
                    if let Some(first) = first {
                        write!(f, " (first at {first})")?;
                    }
                    return f.write_str(" — give each entry disjoint `on:` surfaces");
                }
                match first {
                    Some(first) => write!(f, "{kind} `{id}` is already declared at {first}")?,
                    None => write!(f, "{kind} `{id}` is declared more than once")?,
                }
                f.write_str("; this declaration is ignored — rename or remove one")
            }
            LoadError::MissingExportDir { export, path } => {
                write!(f, "export `{export}` names `{path}`, which does not exist")
            }
            LoadError::Io { path, msg } => write!(f, "`{path}` could not be read: {msg}"),
            LoadError::UnknownExport { file, at, export } => {
                place(f, file, *at)?;
                match RENAMED_EXPORTS.iter().find(|(old, _)| old == export) {
                    Some((_, new)) => write!(
                        f,
                        "export `{export}` is now spelled `{new}` — write `{new}:` in `exports:`"
                    ),
                    None => write!(
                        f,
                        "export `{export}` is not an export kind{} (kinds: {})",
                        crate::suggest::did_you_mean(export, EXPORT_KINDS.iter().copied()),
                        EXPORT_KINDS.join(", ")
                    ),
                }
            }
            LoadError::AssetSegmentType {
                file,
                kind,
                segment,
                found,
            } => write!(
                f,
                "`{file}`: assetKind `{kind}` segment `{segment}` declares type `{found}`, \
                 but a segment position admits only `enum`, `int`, `string`, or \
                 `providerRef`"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// `file:line` (or `file`) with `file` relative to `base`, `/`-separated.
pub(crate) fn rel_site(base: &Path, file: &Path, at: At) -> String {
    let rel = file.strip_prefix(base).map_or_else(
        |_| file.display().to_string(),
        |rel| {
            rel.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        },
    );
    match at {
        Some((line, _)) => format!("{rel}:{line}"),
        None => rel,
    }
}

impl LoadError {
    /// Where this error sits, as [`rel_site`] relative to `base`.
    pub fn site_in(&self, base: &Path) -> Option<String> {
        match self {
            LoadError::Manifest { file, at, .. }
            | LoadError::Parse { file, at, .. }
            | LoadError::Key { file, at, .. }
            | LoadError::TypeNumber { file, at, .. }
            | LoadError::BridgeNoResultWrite { file, at, .. }
            | LoadError::DuplicateId { file, at, .. }
            | LoadError::UnknownExport { file, at, .. } => {
                Some(rel_site(base, Path::new(file), *at))
            }
            LoadError::MissingExportDir { path, .. } | LoadError::Io { path, .. } => {
                Some(rel_site(base, Path::new(path), None))
            }
            LoadError::AssetSegmentType { file, .. } => Some(rel_site(base, Path::new(file), None)),
        }
    }
}
