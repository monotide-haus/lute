//! The project a `lute new` document lands in and what its manifest defaults.

use std::path::{Path, PathBuf};

use lute_load::manifest_context;
use lute_manifest::project::MetaDefaults;

use crate::envelope;

/// `path` made absolute against the current directory, with `.`/`..`
/// resolved lexically (the directory need not exist yet).
fn absolute(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Where a `lute new` document lands: the project root `--project` names, and
/// the `defaults:` its manifest supplies — a defaulted key is omitted from
/// the new document's frontmatter (dsl 0.22.0 §13). Outside any project, the
/// requested directory with no defaults. A directory INSIDE a project that is
/// not its root is [`Destination::find`]'s `Err`: `--project` names the project,
/// and the document would otherwise land somewhere the author did not point.
pub(crate) struct Destination {
    pub(crate) root: PathBuf,
    pub(crate) defaults: MetaDefaults,
    pub(crate) in_project: bool,
}

impl Destination {
    /// `Err` carries the (absolute) root of the project enclosing `dir` when
    /// `dir` itself is not that root.
    pub(crate) fn find(dir: &Path) -> Result<Self, PathBuf> {
        if dir.join("lute.project.yaml").is_file() {
            let defaults = match manifest_context(dir) {
                Ok(context) => context.project.map_or_default(|project| project.defaults),
                Err(e) => {
                    eprintln!("lute new: warning: {e} — writing without its `defaults:`");
                    MetaDefaults::default()
                }
            };
            return Ok(Destination {
                root: dir.to_path_buf(),
                defaults,
                in_project: true,
            });
        }
        let abs = absolute(dir);
        if let Some(root) = abs
            .ancestors()
            .skip(1)
            .find(|d| d.join("lute.project.yaml").is_file())
        {
            return Err(root.to_path_buf());
        }
        Ok(Destination {
            root: dir.to_path_buf(),
            defaults: MetaDefaults::default(),
            in_project: false,
        })
    }

    /// The frontmatter every new document opens with: `kind:`, `id:`, the
    /// language version unless the manifest defaults it, and `title:`.
    pub(crate) fn head(&self, kind: &str, id: &str, title: &str) -> String {
        let mut s = format!("---\nkind: {kind}\nid: {id}\n");
        if self.defaults.get("luteVersion").is_none() {
            s.push_str(&format!(
                "luteVersion: \"{}\"\n",
                lute_check::LUTE_LANG_VERSION
            ));
        }
        s.push_str(&format!("title: {title}\n"));
        s
    }

    /// A scene's `uses:` — nothing when the manifest defaults `uses:`;
    /// otherwise each project schema that EXISTS at the root —
    /// `world.schema.yaml` for state, `vocabulary.schema.yaml` for the dsl
    /// 0.9.0 vocabulary slots — relative to a file `depth` directories below
    /// the root.
    pub(crate) fn uses(&self, depth: usize) -> String {
        if self.defaults.get("uses").is_some() {
            return String::new();
        }
        let up = "../".repeat(depth);
        let schemas: Vec<&str> = ["world.schema.yaml", "vocabulary.schema.yaml"]
            .into_iter()
            .filter(|rel| self.root.join(rel).exists())
            .collect();
        match schemas.as_slice() {
            [] => String::new(),
            [one] => format!("uses: {up}{one}\n"),
            many => {
                let mut s = String::from("uses:\n");
                for rel in many {
                    s.push_str(&format!("  - {up}{rel}\n"));
                }
                s
            }
        }
    }
}

/// Where `--project` should have pointed for a directory inside a project that is
/// not its root, spelled as the command to run instead: the subdirectory
/// relative to the root (minus the kind's own folder) moves into `<name>`,
/// and `--project <root>` is added unless the root is the current directory.
/// Only an explicit `--project` can name such a directory: discovery always
/// yields a project root.
pub(crate) fn nested_hint(kind: &str, name: &str, dir: &Path, root: &Path) -> String {
    let rel = absolute(dir);
    let rel = rel.strip_prefix(root).unwrap_or(&rel);
    let folder = match kind {
        "scene" => "scenes",
        "quest" => "quests",
        "lore" => "lore",
        _ => "",
    };
    let sub = if folder.is_empty() {
        Path::new("")
    } else {
        rel.strip_prefix(folder).unwrap_or(rel)
    };
    let mut target = String::new();
    for seg in sub.components() {
        target.push_str(&seg.as_os_str().to_string_lossy());
        target.push('/');
    }
    target.push_str(name);
    let mut suggestion = format!("lute new {kind} {}", envelope::shown(&target, "<NAME>"));
    let root_text = root.display().to_string();
    let root_text = envelope::shown(&root_text, "<ROOT>");
    if std::env::current_dir()
        .map(|cwd| absolute(&cwd))
        .ok()
        .as_deref()
        != Some(root)
    {
        suggestion.push_str(&format!(" --project {root_text}"));
    }
    let resolved = absolute(dir).display().to_string();
    let dir = dir.display().to_string();
    let what = format!(
        "`--project {}` resolves to `{}`",
        envelope::shown(&dir, "<DIR>"),
        envelope::shown(&resolved, "<DIR>")
    );
    let fix = "`--project` names the project, not the destination folder";
    format!(
        "lute new: {what}, which is inside the project at `{root_text}` (its lute.project.yaml) \
         but not its root; {fix} — did you mean `{suggestion}`? (nothing was written)"
    )
}
