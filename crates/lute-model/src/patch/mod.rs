//! Strict, staged source patches.
//!
//! Patch application deliberately builds a complete second model before touching
//! the caller's tree.  The staging directory is an implementation detail and is
//! removed on every return path; the source tree is only changed after all
//! checks, diffing, and preserve assertions have passed.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use serde_json::Value;

mod apply;
mod decode;
mod preserve;
pub mod request;
mod stage;

use apply::{
    AttrRefusal, TextEdit, attr_edit, format_guard_holds, format_touched, span_valid,
    written_regions,
};
use decode::{parse_node_key, safe_relative};
use stage::{all_files, changed_files, make_stage, rel};

fn digest_equal(expected: &str, actual: &str) -> bool {
    expected.strip_prefix("sha256:").unwrap_or(expected)
        == actual.strip_prefix("sha256:").unwrap_or(actual)
}

use crate::{ChangeKind, ModelOptions, ProjectModel, ProjectRevision, SemanticChange, diff_models};
use lute_semantic::{NodeKey, NodeKind};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchBase {
    pub project: String,
    #[serde(default, deserialize_with = "base_files")]
    pub files: BTreeMap<PathBuf, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchEdit {
    ReplaceNode {
        node: NodeKey,
        text: String,
    },
    InsertBefore {
        node: NodeKey,
        text: String,
    },
    InsertAfter {
        node: NodeKey,
        text: String,
    },
    ReplaceAttr {
        node: NodeKey,
        attr: String,
        value: String,
    },
    RemoveNode {
        node: NodeKey,
    },
    CreateFile {
        path: PathBuf,
        text: String,
    },
    MoveFile {
        from: PathBuf,
        to: PathBuf,
    },
    ReplaceText {
        file: PathBuf,
        rev: String,
        span: Span,
        text: String,
    },
}

impl Serialize for PatchEdit {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serde_json::Map::new();
        let (op, fields) = match self {
            Self::ReplaceNode { node, text } => (
                "replaceNode",
                serde_json::json!({"node": node, "text": text}),
            ),
            Self::InsertBefore { node, text } => (
                "insertBefore",
                serde_json::json!({"node": node, "text": text}),
            ),
            Self::InsertAfter { node, text } => (
                "insertAfter",
                serde_json::json!({"node": node, "text": text}),
            ),
            Self::ReplaceAttr { node, attr, value } => (
                "replaceAttr",
                serde_json::json!({"node": node, "attr": attr, "value": value}),
            ),
            Self::RemoveNode { node } => ("removeNode", serde_json::json!({"node": node})),
            Self::CreateFile { path, text } => (
                "createFile",
                serde_json::json!({"path": path, "text": text}),
            ),
            Self::MoveFile { from, to } => {
                ("moveFile", serde_json::json!({"from": from, "to": to}))
            }
            Self::ReplaceText {
                file,
                rev,
                span,
                text,
            } => (
                "replaceText",
                serde_json::json!({"file": file, "rev": rev, "span": span, "text": text}),
            ),
        };
        map.insert("op".into(), Value::String(op.into()));
        if let Value::Object(fields) = fields {
            map.extend(fields);
        }
        Value::Object(map).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PatchEdit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let object = value
            .as_object()
            .ok_or_else(|| de::Error::custom("edit must be an object"))?;
        let op = object
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| de::Error::custom("edit requires string `op`"))?;
        let spec = request::edit_op(op)
            .ok_or_else(|| de::Error::custom(format!("unknown patch operation `{op}`")))?;
        if object
            .keys()
            .any(|k| k != "op" && !spec.fields.iter().any(|field| field.name == k))
        {
            return Err(de::Error::custom(format!("unknown field in {op}")));
        }
        let node = || parse_node(object.get("node"), "node");
        let text = || required_string(object.get("text"), "text");
        match op {
            "replaceNode" => Ok(Self::ReplaceNode {
                node: node()?,
                text: text()?,
            }),
            "insertBefore" => Ok(Self::InsertBefore {
                node: node()?,
                text: text()?,
            }),
            "insertAfter" => Ok(Self::InsertAfter {
                node: node()?,
                text: text()?,
            }),
            "replaceAttr" => Ok(Self::ReplaceAttr {
                node: node()?,
                attr: required_string(object.get("attr"), "attr")?,
                value: required_string(object.get("value"), "value")?,
            }),
            "removeNode" => Ok(Self::RemoveNode { node: node()? }),
            "createFile" => Ok(Self::CreateFile {
                path: required_path(object.get("path"), "path")?,
                text: text()?,
            }),
            "moveFile" => Ok(Self::MoveFile {
                from: required_path(object.get("from"), "from")?,
                to: required_path(object.get("to"), "to")?,
            }),
            "replaceText" => {
                let span = object
                    .get("span")
                    .cloned()
                    .ok_or_else(|| de::Error::missing_field("span"))?;
                Ok(Self::ReplaceText {
                    file: required_path(object.get("file"), "file")?,
                    rev: required_string(object.get("rev"), "rev")?,
                    span: serde_json::from_value(span).map_err(de::Error::custom)?,
                    text: text()?,
                })
            }
            _ => Err(de::Error::custom(format!("unknown patch operation `{op}`"))),
        }
    }
}

fn required_string<E: de::Error>(value: Option<&Value>, name: &str) -> Result<String, E> {
    value
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| de::Error::custom(format!("missing field `{name}`")))
}
fn required_path<E: de::Error>(value: Option<&Value>, name: &str) -> Result<PathBuf, E> {
    let text = required_string(value, name)?;
    let path = PathBuf::from(text);
    safe_relative(&path).map_err(de::Error::custom)
}
/// `base.files`, whose paths stay inside the project as every other path of a
/// request does.
fn base_files<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<PathBuf, String>, D::Error> {
    BTreeMap::<PathBuf, String>::deserialize(deserializer)?
        .into_iter()
        .map(|(path, sha)| {
            let path = safe_relative(&path).map_err(<D::Error as de::Error>::custom)?;
            Ok((path, sha))
        })
        .collect()
}
fn parse_node<E: de::Error>(value: Option<&Value>, name: &str) -> Result<NodeKey, E> {
    let text = required_string(value, name)?;
    parse_node_key(&text).map_err(de::Error::custom)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preserve {
    Ids(Vec<NodeKey>),
    LineIds,
    VoiceKeys,
    ChoiceEffects(Vec<NodeKey>),
    Rewards(Vec<NodeKey>),
    HostContracts,
    Conditions(Vec<NodeKey>),
    Reachability(Vec<NodeKey>),
    Constraints,
}
impl<'de> Deserialize<'de> for Preserve {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let object = value
            .as_object()
            .ok_or_else(|| de::Error::custom("preserve item must be an object"))?;
        if object.len() != 1 {
            return Err(de::Error::custom(
                "preserve item must have exactly one field",
            ));
        }
        let (key, value) = object
            .iter()
            .next()
            .expect("the object has exactly one field (checked above)");
        let spec = request::preserve_key(key)
            .ok_or_else(|| de::Error::custom(format!("unknown preserve kind `{key}`")))?;
        let mut nodes = Vec::new();
        match spec.ty {
            "nodeKey[]" => {
                nodes = serde_json::from_value::<Vec<NodeKey>>(value.clone())
                    .map_err(de::Error::custom)?;
            }
            "string[]" => {
                serde_json::from_value::<Vec<String>>(value.clone()).map_err(de::Error::custom)?;
            }
            _ => {
                if value != &Value::Bool(true) {
                    return Err(de::Error::custom(format!("{key} must be true")));
                }
            }
        }
        match spec.key {
            "ids" => Ok(Self::Ids(nodes)),
            "lineIds" => Ok(Self::LineIds),
            "voiceKeys" => Ok(Self::VoiceKeys),
            "choiceEffects" => Ok(Self::ChoiceEffects(nodes)),
            "rewards" => Ok(Self::Rewards(nodes)),
            "hostContracts" => Ok(Self::HostContracts),
            "conditions" => Ok(Self::Conditions(nodes)),
            "reachability" => Ok(Self::Reachability(nodes)),
            "constraints" => Ok(Self::Constraints),
            _ => Err(de::Error::custom(format!("unknown preserve kind `{key}`"))),
        }
    }
}
impl Serialize for Preserve {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Ids(v) => serde_json::json!({"ids":v}).serialize(serializer),
            Self::LineIds => serde_json::json!({"lineIds":[]}).serialize(serializer),
            Self::VoiceKeys => serde_json::json!({"voiceKeys":[]}).serialize(serializer),
            Self::ChoiceEffects(v) => serde_json::json!({"choiceEffects":v}).serialize(serializer),
            Self::Rewards(v) => serde_json::json!({"rewards":v}).serialize(serializer),
            Self::HostContracts => serde_json::json!({"hostContracts":true}).serialize(serializer),
            Self::Conditions(v) => serde_json::json!({"conditions":v}).serialize(serializer),
            Self::Reachability(v) => serde_json::json!({"reachability":v}).serialize(serializer),
            Self::Constraints => serde_json::json!({"constraints":true}).serialize(serializer),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchRequest {
    pub base: PatchBase,
    #[serde(default)]
    pub targets: Vec<NodeKey>,
    #[serde(default)]
    pub edits: Vec<PatchEdit>,
    #[serde(default)]
    pub preserve: Vec<Preserve>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PatchRefusal {
    Stale {
        expected: String,
        actual: String,
    },
    Target {
        node: NodeKey,
        reason: String,
    },
    Edit {
        index: usize,
        reason: String,
    },
    Check(Vec<Diagnostic>),
    Preserve(Vec<(String, SemanticChange)>),
    /// The manifest of the project before or after the edits does not load,
    /// so its diff would compare a project built without its configuration.
    Manifest {
        side: &'static str,
        diagnostic: Box<Diagnostic>,
    },
    /// A region-formatted `.lute` file would break the format guarantee.
    Format {
        path: PathBuf,
    },
    /// The project cannot be read, staged or built.
    Io {
        path: PathBuf,
        /// The failure's own kind, which says why.
        kind: std::io::ErrorKind,
        message: String,
    },
    /// A file the patch writes, its staging directory or its result, could
    /// not be written.
    Commit {
        path: PathBuf,
        message: String,
    },
}
impl PatchRefusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Stale { .. } => "E-PATCH-STALE",
            Self::Target { .. } => "E-PATCH-TARGET",
            Self::Edit { .. } => "E-PATCH-EDIT",
            Self::Check(_) => "E-PATCH-CHECK",
            Self::Preserve(_) => "E-PATCH-PRESERVE",
            Self::Manifest { .. } => "E-DIFF-INPUT",
            Self::Format { .. } => "E-PATCH-FORMAT",
            Self::Io { .. } | Self::Commit { .. } => "",
        }
    }
    pub fn message(&self) -> String {
        match self {
            Self::Stale { expected, actual } => {
                format!("base revision differs (expected {expected}, actual {actual})")
            }
            Self::Target { node, reason } => format!("{}: {reason}", node.canonical()),
            Self::Edit { index, reason } => format!("edit {index}: {reason}"),
            Self::Check(ds) => format!("staged model has {} check error(s)", ds.len()),
            Self::Preserve(changes) => format!("{} preserve violation(s)", changes.len()),
            Self::Manifest { side, diagnostic } => format!(
                "the {side} side's manifest does not load\nlute.project.yaml:{}:{}: error [{}] {}",
                diagnostic.span.line,
                diagnostic.span.column,
                diagnostic.code,
                diagnostic.text()
            ),
            Self::Format { path } => format!(
                "{}: formatting the patched regions would leave the file non-canonical",
                path.display()
            ),
            Self::Io { path, message, .. } | Self::Commit { path, message } => {
                format!("{}: {message}", path.display())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchReport {
    pub before: ProjectRevision,
    pub after: ProjectRevision,
    pub diff: crate::SemanticDiff,
    pub writes: Vec<PathBuf>,
}

/// Refuse `model` when its manifest does not load.
fn manifest_loads(model: &ProjectModel, side: &'static str) -> Result<(), PatchRefusal> {
    match model.manifest_error() {
        Some(error) => Err(PatchRefusal::Manifest {
            side,
            diagnostic: Box::new(error.diagnostic.clone()),
        }),
        None => Ok(()),
    }
}

fn errors(model: &ProjectModel) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for document in model.documents() {
        out.extend(
            document
                .check
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .cloned(),
        );
    }
    out.extend(
        model
            .project_diagnostics()
            .iter()
            .filter(|(_, d)| d.severity == Severity::Error)
            .map(|(_, d)| d.clone()),
    );
    out
}

fn duplicate_authored_target(model: &ProjectModel, node: &NodeKey) -> bool {
    let count = match node.kind {
        NodeKind::Document | NodeKind::Scene => model
            .documents()
            .iter()
            .filter(|d| d.folded.typed.id.as_deref() == Some(node.key.as_str()))
            .count(),
        NodeKind::Quest => model
            .documents()
            .iter()
            .flat_map(|d| &d.doc.quests)
            .filter(|q| q.id == node.key)
            .count(),
        NodeKind::Entry => model
            .documents()
            .iter()
            .flat_map(|d| &d.doc.entries)
            .filter(|e| e.id == node.key)
            .count(),
        _ => 0,
    };
    count > 1
}
/// Apply `patch` to the project at `root`, building its models with `opts`
/// (providers and the permission-profile ceiling reach the before and after
/// builds, so a patch is judged under the same host ceiling `check` applies).
pub fn apply_patch(
    root: &Path,
    patch: PatchRequest,
    dry_run: bool,
    opts: &ModelOptions,
) -> Result<PatchReport, PatchRefusal> {
    let before_model =
        ProjectModel::build_single_root(root, opts).map_err(|e| unbuilt(root, &e))?;
    apply_patch_to(&before_model, patch, dry_run, opts)
}

/// The refusal of a project under `path` that does not build.
fn unbuilt(path: &Path, error: &crate::project::ModelError) -> PatchRefusal {
    PatchRefusal::Io {
        path: path.to_path_buf(),
        kind: error.io_kind(),
        message: error.to_string(),
    }
}

/// Apply a patch against an already-built model.
///
/// The model is the authoritative snapshot used for base validation, target
/// lookup, and the before side of the semantic diff. The source tree is still
/// staged and rebuilt once for the after side.
pub fn apply_patch_to(
    before_model: &ProjectModel,
    patch: PatchRequest,
    dry_run: bool,
    opts: &ModelOptions,
) -> Result<PatchReport, PatchRefusal> {
    manifest_loads(before_model, "before")?;
    let root = before_model.root();
    let before = before_model.revisions().clone();
    if !digest_equal(&patch.base.project, &before.sha256) {
        return Err(PatchRefusal::Stale {
            expected: patch.base.project,
            actual: format!("sha256:{}", before.sha256),
        });
    }
    for (path, expected) in &patch.base.files {
        let path = safe_relative(path).map_err(|error| PatchRefusal::Io {
            path: path.clone(),
            kind: std::io::ErrorKind::InvalidInput,
            message: error.to_string(),
        })?;
        let actual = before.files.get(&path).map_or("", |f| f.sha256.as_str());
        if !digest_equal(expected, actual) {
            return Err(PatchRefusal::Stale {
                expected: expected.clone(),
                actual: format!("sha256:{actual}"),
            });
        }
    }

    let graph = before_model.graph();
    let mut targets = Vec::new();
    for node in &patch.targets {
        let Some(item) = graph.nodes.get(node) else {
            return Err(PatchRefusal::Target {
                node: node.clone(),
                reason: "unknown target".into(),
            });
        };
        if graph.ambiguous.contains(node) || duplicate_authored_target(before_model, node) {
            return Err(PatchRefusal::Target {
                node: node.clone(),
                reason: "ambiguous target".into(),
            });
        }
        if !request::patch_targetable(node.kind) || item.file.is_none() || item.span.is_none() {
            return Err(PatchRefusal::Target {
                node: node.clone(),
                reason: "target has no editable source anchor".into(),
            });
        }
        targets.push((
            node.clone(),
            item.file
                .clone()
                .expect("a target without a file is refused above"),
            item.span.expect("a target without a span is refused above"),
        ));
    }

    let stage = make_stage(root)?;
    let mut edits = Vec::new();
    let mut moves = Vec::new();
    for (index, operation) in patch.edits.iter().enumerate() {
        let node_span = |node: &NodeKey| -> Result<(PathBuf, Span), PatchRefusal> {
            let Some(item) = graph.nodes.get(node) else {
                return Err(PatchRefusal::Target {
                    node: node.clone(),
                    reason: "unknown target".into(),
                });
            };
            let (Some(file), Some(span)) = (item.file.clone(), item.span) else {
                return Err(PatchRefusal::Target {
                    node: node.clone(),
                    reason: "target has no editable source anchor".into(),
                });
            };
            if graph.ambiguous.contains(node) || duplicate_authored_target(before_model, node) {
                return Err(PatchRefusal::Target {
                    node: node.clone(),
                    reason: "ambiguous target".into(),
                });
            }
            Ok((file, span))
        };
        let scope = |file: &Path, span: Span| -> bool {
            targets.iter().any(|(_, f, s)| {
                f == file && s.byte_start <= span.byte_start && s.byte_end >= span.byte_end
            })
        };
        match operation {
            PatchEdit::ReplaceNode { node, .. }
            | PatchEdit::InsertBefore { node, .. }
            | PatchEdit::InsertAfter { node, .. }
            | PatchEdit::RemoveNode { node } => {
                let (file, span) = node_span(node)?;
                let path = rel(root, &file);
                let source = std::fs::read_to_string(stage.root.join(&path)).map_err(|e| {
                    PatchRefusal::Io {
                        path: path.clone(),
                        kind: e.kind(),
                        message: e.to_string(),
                    }
                })?;
                if !span_valid(span, source.len()) || !scope(&file, span) {
                    return Err(PatchRefusal::Edit {
                        index,
                        reason: "edit is outside declared target".into(),
                    });
                }
                let (start, end, replacement) = match operation {
                    PatchEdit::ReplaceNode { text, .. } => {
                        (span.byte_start, span.byte_end, text.clone())
                    }
                    PatchEdit::InsertBefore { text, .. } => {
                        (span.byte_start, span.byte_start, text.clone())
                    }
                    PatchEdit::InsertAfter { text, .. } => {
                        (span.byte_end, span.byte_end, text.clone())
                    }
                    PatchEdit::RemoveNode { .. } => (span.byte_start, span.byte_end, String::new()),
                    _ => unreachable!(),
                };
                edits.push(TextEdit {
                    file: path,
                    start,
                    end,
                    text: replacement,
                    index,
                    region: span,
                });
            }
            PatchEdit::ReplaceAttr { node, attr, value } => {
                let (file, span) = node_span(node)?;
                let path = rel(root, &file);
                let source = std::fs::read_to_string(stage.root.join(&path)).map_err(|e| {
                    PatchRefusal::Io {
                        path: path.clone(),
                        kind: e.kind(),
                        message: e.to_string(),
                    }
                })?;
                if !scope(&file, span) {
                    return Err(PatchRefusal::Edit {
                        index,
                        reason: "edit is outside declared target".into(),
                    });
                }
                let (start, end, replacement) = attr_edit(&source, node.kind, span, attr, value)
                    .map_err(|refusal| match refusal {
                        AttrRefusal::NotOneElement => PatchRefusal::Target {
                            node: node.clone(),
                            reason: "replaceAttr edits the attributes of one element, and \
                                         this target is not one"
                                .into(),
                        },
                        AttrRefusal::Count(count) => PatchRefusal::Edit {
                            index,
                            reason: if count == 0 {
                                format!("attribute `{attr}` not found")
                            } else {
                                format!("attribute `{attr}` is written {count} times")
                            },
                        },
                    })?;
                edits.push(TextEdit {
                    file: path,
                    start,
                    end,
                    text: replacement,
                    index,
                    region: span,
                });
            }
            PatchEdit::ReplaceText {
                file,
                rev,
                span,
                text,
            } => {
                let path = safe_relative(file).map_err(|error| PatchRefusal::Edit {
                    index,
                    reason: error.to_string(),
                })?;
                let abs = root.join(&path);
                let actual = before.files.get(&path).map_or("", |f| f.sha256.as_str());
                if !digest_equal(rev, actual) {
                    return Err(PatchRefusal::Edit {
                        index,
                        reason: "file revision does not match".into(),
                    });
                }
                let source = std::fs::read_to_string(stage.root.join(&path)).map_err(|e| {
                    PatchRefusal::Io {
                        path: path.clone(),
                        kind: e.kind(),
                        message: e.to_string(),
                    }
                })?;
                if !span_valid(*span, source.len())
                    || !source.is_char_boundary(span.byte_start)
                    || !source.is_char_boundary(span.byte_end)
                    || !scope(&abs, *span)
                {
                    return Err(PatchRefusal::Edit {
                        index,
                        reason: "replaceText span is outside declared target".into(),
                    });
                }
                edits.push(TextEdit {
                    file: path.clone(),
                    start: span.byte_start,
                    end: span.byte_end,
                    text: text.clone(),
                    index,
                    region: *span,
                });
            }
            PatchEdit::CreateFile { path, text } => {
                let path = safe_relative(path).map_err(|error| PatchRefusal::Edit {
                    index,
                    reason: error.to_string(),
                })?;
                if stage.root.join(&path).exists() {
                    return Err(PatchRefusal::Edit {
                        index,
                        reason: "file already exists".into(),
                    });
                }
                if let Some(parent) = stage.root.join(&path).parent() {
                    std::fs::create_dir_all(parent).map_err(|e| PatchRefusal::Edit {
                        index,
                        reason: format!("cannot create {}: {e}", path.display()),
                    })?;
                }
                let formatted = if path.extension().is_some_and(|x| x == "lute") {
                    lute_syntax::format_source(text, &lute_syntax::FormatOptions::default())
                        .map_err(|e| PatchRefusal::Edit {
                            index,
                            reason: format!("{e:?}"),
                        })?
                        .text
                } else {
                    lute_syntax::format_yaml_source(text).text
                };
                std::fs::write(stage.root.join(&path), formatted).map_err(|e| {
                    PatchRefusal::Edit {
                        index,
                        reason: format!("cannot create {}: {e}", path.display()),
                    }
                })?;
            }
            PatchEdit::MoveFile { from, to } => {
                let from = safe_relative(from).map_err(|error| PatchRefusal::Edit {
                    index,
                    reason: error.to_string(),
                })?;
                let to = safe_relative(to).map_err(|error| PatchRefusal::Edit {
                    index,
                    reason: error.to_string(),
                })?;
                if !stage.root.join(&from).is_file() || stage.root.join(&to).exists() {
                    return Err(PatchRefusal::Edit {
                        index,
                        reason: "invalid move source or destination".into(),
                    });
                }
                moves.push((index, from, to));
            }
        }
    }
    let mut by_file: BTreeMap<PathBuf, Vec<TextEdit>> = BTreeMap::new();
    for edit in edits {
        by_file.entry(edit.file.clone()).or_default().push(edit);
    }
    for (file, list) in &mut by_file {
        list.sort_by_key(|e| (e.start, e.end, e.index));
        for pair in list.windows(2) {
            if pair[0].end > pair[1].start
                || (pair[0].start == pair[1].start && pair[0].end == pair[1].end)
            {
                return Err(PatchRefusal::Edit {
                    index: pair[1].index,
                    reason: format!("overlapping edits in {}", file.display()),
                });
            }
        }
        let original =
            std::fs::read_to_string(stage.root.join(file)).map_err(|e| PatchRefusal::Io {
                path: file.clone(),
                kind: e.kind(),
                message: e.to_string(),
            })?;
        let mut source = original.clone();
        for edit in list.iter().rev() {
            if !span_valid(
                Span {
                    byte_start: edit.start,
                    byte_end: edit.end,
                    ..edit.region
                },
                source.len(),
            ) || !source.is_char_boundary(edit.start)
                || !source.is_char_boundary(edit.end)
            {
                return Err(PatchRefusal::Edit {
                    index: edit.index,
                    reason: "invalid byte span".into(),
                });
            }
            source.replace_range(edit.start..edit.end, &edit.text);
        }
        // Node spans come from the pre-edit model: every region is mapped
        // through all replacements of the file (dsl 0.47.0 §5.1).
        let regions = written_regions(list);
        let lute = file.extension().is_some_and(|x| x == "lute");
        let formatted =
            format_touched(&source, &regions, !lute).map_err(|e| PatchRefusal::Edit {
                index: list[0].index,
                reason: e,
            })?;
        if lute && !format_guard_holds(&original, &formatted) {
            return Err(PatchRefusal::Format { path: file.clone() });
        }
        std::fs::write(stage.root.join(file), formatted.text).map_err(|e| PatchRefusal::Io {
            path: file.clone(),
            kind: e.kind(),
            message: e.to_string(),
        })?;
    }
    for (index, from, to) in &moves {
        if let Some(path) =
            stale_move_reference(&stage.root, from).map_err(|e| PatchRefusal::Io {
                path: from.clone(),
                kind: e.kind(),
                message: e.to_string(),
            })?
        {
            return Err(PatchRefusal::Check(vec![patch_diagnostic(format!(
                "moved file `{}` is still referenced from `{}`",
                from.display(),
                path.display()
            ))]));
        }
        if let Some(parent) = stage.root.join(to).parent() {
            std::fs::create_dir_all(parent).map_err(|e| PatchRefusal::Edit {
                index: *index,
                reason: format!("cannot create {}: {e}", to.display()),
            })?;
        }
        std::fs::rename(stage.root.join(from), stage.root.join(to)).map_err(|e| {
            PatchRefusal::Edit {
                index: *index,
                reason: format!("cannot create {}: {e}", to.display()),
            }
        })?;
    }

    let after_model =
        ProjectModel::build_single_root(&stage.root, opts).map_err(|e| unbuilt(&stage.root, &e))?;
    manifest_loads(&after_model, "after")?;
    let before_errors = errors(before_model);
    let after_errors = errors(&after_model);
    let new_errors: Vec<_> = after_errors
        .into_iter()
        .filter(|d| {
            !before_errors
                .iter()
                .any(|old| old.code == d.code && old.message == d.message)
        })
        .collect();
    if !new_errors.is_empty() {
        return Err(PatchRefusal::Check(new_errors));
    }
    let diff = diff_models(before_model, &after_model).map_err(|e| PatchRefusal::Io {
        path: root.to_path_buf(),
        kind: std::io::ErrorKind::InvalidData,
        message: e.to_string(),
    })?;
    let violations = patch
        .preserve
        .iter()
        .flat_map(|item| {
            let name = preserve::name(item).to_owned();
            preserve_violations(
                std::slice::from_ref(item),
                &diff,
                before_model,
                &after_model,
            )
            .into_iter()
            .map(move |change| (name.clone(), change))
        })
        .collect::<Vec<_>>();
    if !violations.is_empty() {
        return Err(PatchRefusal::Preserve(violations));
    }
    let mut writes = changed_files(root, &stage.root).map_err(|e| PatchRefusal::Io {
        path: root.to_path_buf(),
        kind: e.kind(),
        message: e.to_string(),
    })?;
    writes.sort();
    let report = PatchReport {
        before,
        after: after_model.revisions().clone(),
        diff,
        writes: writes.clone(),
    };
    if !dry_run {
        atomic_commit(root, &stage.root, &writes)
            .map_err(|(path, message)| PatchRefusal::Commit { path, message })?;
    }
    Ok(report)
}

fn patch_diagnostic(message: String) -> Diagnostic {
    Diagnostic {
        code: "E-PATCH-CHECK".into(),
        severity: Severity::Error,
        message,
        span: Span {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        },
        layer: Layer::Staging,
        evidence: None,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}
fn stale_move_reference(root: &Path, from: &Path) -> std::io::Result<Option<PathBuf>> {
    let from = safe_relative(from).map_err(|error| std::io::Error::other(error.to_string()))?;
    let from_text = from
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let from_name = from.file_name().and_then(|x| x.to_str()).unwrap_or("");
    for path in all_files(root)? {
        let full = root.join(&path);
        if path.extension().is_some_and(|extension| extension == "md") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&full) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let referenced = if path.file_name().and_then(|x| x.to_str()) == Some("lute.project.yaml") {
            text.lines()
                .any(|line| line.contains(&from_text) || line.contains(from_name))
        } else if path
            .extension()
            .is_some_and(|extension| extension == "yaml" || extension == "yml")
        {
            text.lines().any(|line| line.contains(&from_text))
        } else {
            text.lines().any(|line| line.contains(&from_text))
        };
        if referenced {
            return Ok(Some(path));
        }
    }
    Ok(None)
}
/// The temporary files of one commit, each beside its target: removed however
/// the commit ends. One renamed into place is no longer there.
struct Temporaries(Vec<(PathBuf, PathBuf)>);

impl Drop for Temporaries {
    fn drop(&mut self) {
        for (_, temporary) in &self.0 {
            let _ = std::fs::remove_file(temporary);
        }
    }
}

fn atomic_commit(root: &Path, stage: &Path, writes: &[PathBuf]) -> Result<(), (PathBuf, String)> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| (root.to_path_buf(), e.to_string()))?
        .as_nanos();
    let originals: BTreeMap<PathBuf, Option<Vec<u8>>> = writes
        .iter()
        .map(|path| (path.clone(), std::fs::read(root.join(path)).ok()))
        .collect();
    let mut temp = Temporaries(Vec::new());
    for (i, path) in writes.iter().enumerate() {
        let src = stage.join(path);
        if src.is_file() {
            let dst = root.join(path);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(|e| (path.clone(), e.to_string()))?;
            }
            let t = dst.with_extension(format!("lute-patch-{stamp}-{i}.tmp"));
            // Listed first: a copy that fails may leave part of the file.
            temp.0.push((path.clone(), t.clone()));
            std::fs::copy(&src, &t).map_err(|e| (path.clone(), e.to_string()))?;
        }
    }
    for (path, t) in &temp.0 {
        if let Err(e) = std::fs::rename(t, root.join(path)) {
            for (restore, bytes) in &originals {
                let target = root.join(restore);
                match bytes {
                    Some(bytes) => {
                        let _ = std::fs::write(target, bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(target);
                    }
                }
            }
            return Err((path.clone(), e.to_string()));
        }
    }
    for path in writes {
        if !stage.join(path).exists() {
            if let Err(error) = std::fs::remove_file(root.join(path)) {
                for (restore, bytes) in &originals {
                    let target = root.join(restore);
                    match bytes {
                        Some(bytes) => {
                            let _ = std::fs::write(target, bytes);
                        }
                        None => {
                            let _ = std::fs::remove_file(target);
                        }
                    }
                }
                return Err((path.clone(), error.to_string()));
            }
        }
    }
    Ok(())
}

fn constraint_values(model: &ProjectModel) -> BTreeMap<String, Value> {
    let Some(project) = model.manifest() else {
        return BTreeMap::new();
    };
    let docs: Vec<_> = model
        .documents()
        .iter()
        .map(|d| (d.path.clone(), d.doc.clone()))
        .collect();
    let foldeds: Vec<_> = model.documents().iter().map(|d| &d.folded).collect();
    let project_docs: Vec<_> = model
        .documents()
        .iter()
        .map(|d| lute_check::ProjectDoc::new(&d.path, &d.doc, &d.folded.typed, &d.folded.snapshot))
        .collect();
    let slots =
        lute_check::clock_positions::project_objective_slot_results(&project_docs, &foldeds);
    let Some(scenario) = model.reconciled().scenarios.get(model.root()) else {
        return BTreeMap::new();
    };
    crate::constraints::evaluate_constraints_with_foldeds(
        model.root(),
        project,
        &docs,
        &foldeds,
        scenario,
        &slots,
    )
    .into_iter()
    .map(|r| {
        let id = r.id.clone();
        let value = serde_json::to_value(r).expect(
            "a ConstraintResult serializes: derived Serialize over strings, spans, diagnostics",
        );
        (id, value)
    })
    .collect()
}
fn reachability_value(model: &ProjectModel, node: &NodeKey) -> Option<Value> {
    let scenario = model.reconciled().scenarios.get(model.root())?;
    let id = match node.kind {
        NodeKind::Scene => lute_check::connectivity::NodeId::Scene(node.key.clone()),
        NodeKind::Quest => lute_check::connectivity::NodeId::Quest(node.key.clone()),
        NodeKind::Beat => lute_check::connectivity::NodeId::Beat(node.key.clone()),
        _ => return None,
    };
    scenario
        .reach
        .get(&id)
        .map(|verdict| serde_json::json!(format!("{verdict:?}")))
}
fn preserve_node_matches(
    claim: &NodeKey,
    changed: &NodeKey,
    before: &ProjectModel,
    after: &ProjectModel,
) -> bool {
    if claim == changed
        || (claim.kind == changed.kind
            && (changed.key.strip_prefix("quest:") == Some(claim.key.as_str())
                || claim.key.strip_prefix("quest:") == Some(changed.key.as_str())))
    {
        return true;
    }
    after.identity_renames().iter().any(|rename| {
        (rename.from == claim.canonical() && rename.to == changed.canonical())
            || (rename.to == claim.canonical() && rename.from == changed.canonical())
    }) && (before.graph().nodes.contains_key(claim) || after.graph().nodes.contains_key(claim))
        && (before.graph().nodes.contains_key(changed) || after.graph().nodes.contains_key(changed))
}
fn component_fingerprints(model: &ProjectModel) -> BTreeMap<NodeKey, String> {
    let mut out = BTreeMap::new();
    for document in model.documents() {
        let Some(artifact) = document.artifact.as_ref() else {
            continue;
        };
        for command in &artifact.commands {
            let lute_compile::Command::Line(line) = command else {
                continue;
            };
            let Some(source) = line.stamp.source.as_ref() else {
                continue;
            };
            let key = NodeKey::new(NodeKind::Line, line.line_id.clone());
            let instance = source
                .scope
                .rsplit('/')
                .next()
                .and_then(|segment| segment.rsplit_once('#').map(|(_, key)| key))
                .unwrap_or_default();
            let fingerprint = serde_json::json!({
                "component": source.component,
                "key": instance,
                "scope": source.scope,
                "sourceOrigin": format!("{}:{}", source.component, line.line_id),
            })
            .to_string();
            out.insert(key, fingerprint);
        }
    }
    out
}

fn command_field_changed(change: &SemanticChange, field: &str) -> bool {
    let before = change
        .before
        .as_ref()
        .and_then(|value| value.get("command"));
    let after = change.after.as_ref().and_then(|value| value.get("command"));
    before.and_then(|value| value.get(field)).is_some()
        && before.and_then(|value| value.get(field)) != after.and_then(|value| value.get(field))
}

fn field_name_contains(change: &SemanticChange, terms: &[&str]) -> bool {
    matches!(&change.kind, ChangeKind::Field(field) if terms.iter().any(|term| field.contains(term)))
}

fn affected_nodes<'a>(
    diff: &'a crate::SemanticDiff,
    nodes: &'a [NodeKey],
    before: &'a ProjectModel,
    after: &'a ProjectModel,
) -> impl Iterator<Item = SemanticChange> + 'a {
    diff.changes
        .iter()
        .filter(move |change| {
            nodes
                .iter()
                .any(|node| preserve_node_matches(node, &change.node, before, after))
        })
        .cloned()
}

fn condition_change(change: &SemanticChange) -> bool {
    matches!(change.kind, ChangeKind::ConditionUnparsable)
        || field_name_contains(change, &["condition", "when", "guard", "scheduling"])
}

fn host_contract_change(change: &SemanticChange) -> bool {
    let ChangeKind::Field(field) = &change.kind else {
        return false;
    };
    let field = field.to_ascii_lowercase();
    field.contains("host")
        || field.contains("contract")
        || field.contains("required")
        || field.contains("environment")
        || field == "enginepath"
        || (field == "vocabulary"
            && matches!(
                change.node.kind,
                NodeKind::Project | NodeKind::Engine | NodeKind::Relation | NodeKind::State
            ))
}

fn preserve_violations(
    items: &[Preserve],
    diff: &crate::SemanticDiff,
    before: &ProjectModel,
    after: &ProjectModel,
) -> Vec<SemanticChange> {
    let mut out = Vec::new();
    let mapped = |claim: &NodeKey| -> Option<NodeKey> {
        after.identity_renames().iter().find_map(|rename| {
            let raw = if rename.from == claim.canonical() {
                &rename.to
            } else if rename.to == claim.canonical() {
                &rename.from
            } else {
                return None;
            };
            let (kind, key) = raw.split_once(':')?;
            let kind = match kind {
                "quest" => NodeKind::Quest,
                "scene" => NodeKind::Scene,
                "document" => NodeKind::Document,
                "entry" => NodeKind::Entry,
                "beat" => NodeKind::Beat,
                "line" => NodeKind::Line,
                "objective" => NodeKind::Objective,
                "choice" => NodeKind::Choice,
                "reward" => NodeKind::Reward,
                _ => return None,
            };
            Some(NodeKey::new(kind, key))
        })
    };
    for item in items {
        match item {
            Preserve::Ids(nodes) => {
                let mut fingerprints = None;
                for node in nodes {
                    let target = if after.graph().nodes.contains_key(node) {
                        Some(node.clone())
                    } else {
                        mapped(node).filter(|mapped| after.graph().nodes.contains_key(mapped))
                    };
                    let Some(target) = target else {
                        out.extend(
                            diff.changes
                                .iter()
                                .filter(|c| preserve_node_matches(node, &c.node, before, after))
                                .cloned(),
                        );
                        continue;
                    };
                    let (before_prints, after_prints) = fingerprints.get_or_insert_with(|| {
                        (
                            component_fingerprints(before),
                            component_fingerprints(after),
                        )
                    });
                    if let Some(fingerprint) = before_prints.get(node) {
                        if after_prints
                            .values()
                            .filter(|candidate| *candidate == fingerprint)
                            .count()
                            > 1
                        {
                            out.push(SemanticChange {
                                kind: ChangeKind::Field("componentAmbiguous".into()),
                                node: target,
                                before: Some(serde_json::json!({"fingerprint": fingerprint})),
                                after: Some(serde_json::json!({"ambiguous": true, "fingerprint": fingerprint})),
                                locations: vec![],
                                unmapped_identity: false,
                            });
                        }
                    }
                }
            }
            Preserve::LineIds => out.extend(
                diff.changes
                    .iter()
                    .filter(|change| command_field_changed(change, "lineId"))
                    .cloned(),
            ),
            Preserve::VoiceKeys => out.extend(
                diff.changes
                    .iter()
                    .filter(|change| command_field_changed(change, "voiceKey"))
                    .cloned(),
            ),
            Preserve::ChoiceEffects(nodes) => {
                out.extend(affected_nodes(diff, nodes, before, after).filter(|change| {
                    field_name_contains(
                        change,
                        &["effects", "writes", "asserts", "grants", "choiceEffects"],
                    )
                }));
            }
            Preserve::Rewards(nodes) => {
                out.extend(affected_nodes(diff, nodes, before, after).filter(|change| {
                    change.node.kind == NodeKind::Reward || field_name_contains(change, &["reward"])
                }));
            }
            Preserve::HostContracts => {
                out.extend(
                    diff.changes
                        .iter()
                        .filter(|change| host_contract_change(change))
                        .cloned(),
                );
            }
            Preserve::Conditions(nodes) => {
                out.extend(affected_nodes(diff, nodes, before, after).filter(condition_change));
            }
            Preserve::Reachability(nodes) => {
                for node in nodes {
                    let old = reachability_value(before, node);
                    let mapped_node = mapped(node).unwrap_or_else(|| node.clone());
                    let new = reachability_value(after, &mapped_node);
                    if old != new {
                        out.push(SemanticChange {
                            kind: ChangeKind::Field("reachability".into()),
                            node: mapped_node,
                            before: old,
                            after: new,
                            locations: vec![],
                            unmapped_identity: false,
                        });
                    }
                }
            }
            Preserve::Constraints => {
                let old = constraint_values(before);
                let new = constraint_values(after);
                for (id, value) in &old {
                    let after_value = new.get(id);
                    let held_before = value.get("verdict") == Some(&Value::String("holds".into()));
                    let held_after = after_value.and_then(|value| value.get("verdict"))
                        == Some(&Value::String("holds".into()));
                    if held_before && !held_after {
                        out.push(SemanticChange {
                            kind: ChangeKind::Field("constraints".into()),
                            node: NodeKey::new(NodeKind::Project, id),
                            before: Some(value.clone()),
                            after: after_value.cloned(),
                            locations: vec![],
                            unmapped_identity: false,
                        });
                    }
                }
            }
        }
    }
    out.sort_by_key(|c| (c.node.clone(), format!("{:?}", c.kind)));
    out.dedup_by(|a, b| a.node == b.node && a.kind == b.kind);
    out
}

impl fmt::Display for PatchRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { .. } | Self::Commit { .. } => write!(f, "error: {}", self.message()),
            _ => write!(f, "{}: {}", self.code(), self.message()),
        }
    }
}
impl std::error::Error for PatchRefusal {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn node_keys_are_strict() {
        parse_node_key("scene:x").unwrap();
        parse_node_key("bogus:x").unwrap_err();
        parse_node_key("scene:").unwrap_err();
    }

    #[test]
    fn create_file_refuses_existing_destination() {
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("lute-patch-create-existing");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("scene.lute"),
            "---\nkind: scene\nid: hall\n---\n\n## Opening\n\n@narrator: Hello\n",
        )
        .unwrap();
        std::fs::write(root.join("existing.lute"), "original\n").unwrap();
        let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
        let request = PatchRequest {
            base: PatchBase {
                project: model.revisions().sha256.clone(),
                files: BTreeMap::new(),
            },
            targets: Vec::new(),
            edits: vec![PatchEdit::CreateFile {
                path: PathBuf::from("existing.lute"),
                text: "---\nkind: scene\nid: replacement\n---\n".into(),
            }],
            preserve: Vec::new(),
        };
        let refusal = apply_patch_to(&model, request, true, &ModelOptions::default()).unwrap_err();
        assert_eq!(refusal.code(), "E-PATCH-EDIT");
        assert_eq!(refusal.message(), "edit 0: file already exists");
        assert_eq!(
            std::fs::read_to_string(root.join("existing.lute")).unwrap(),
            "original\n"
        );
    }
    #[test]
    fn preserve_kinds_report_their_semantic_fields() {
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("lute-patch-preserve");
        let _ = std::fs::create_dir_all(&root);
        std::fs::write(
            root.join("scene.lute"),
            "---\nkind: scene\nid: hall\n---\n\n## Opening\n\n@narrator: Hello\n",
        )
        .unwrap();
        let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
        let line = NodeKey::new(NodeKind::Line, "line");
        let change =
            |node: NodeKey, kind: ChangeKind, before: Value, after: Value| SemanticChange {
                node,
                kind,
                before: Some(before),
                after: Some(after),
                locations: vec![],
                unmapped_identity: false,
            };
        let revision = model.revisions().clone();
        let make_diff = |change| crate::SemanticDiff {
            before: revision.clone(),
            after: revision.clone(),
            changes: vec![change],
        };
        let cases = vec![
            (
                Preserve::Ids(vec![NodeKey::new(NodeKind::Line, "missing")]),
                change(
                    NodeKey::new(NodeKind::Line, "missing"),
                    ChangeKind::Removed,
                    serde_json::json!({}),
                    Value::Null,
                ),
            ),
            (
                Preserve::LineIds,
                change(
                    line.clone(),
                    ChangeKind::Field("lineId".into()),
                    serde_json::json!({"command":{"lineId":"a"}}),
                    serde_json::json!({"command":{"lineId":"b"}}),
                ),
            ),
            (
                Preserve::VoiceKeys,
                change(
                    line.clone(),
                    ChangeKind::Field("voiceKey".into()),
                    serde_json::json!({"command":{"voiceKey":"a"}}),
                    serde_json::json!({"command":{"voiceKey":"b"}}),
                ),
            ),
            (
                Preserve::ChoiceEffects(vec![NodeKey::new(NodeKind::Choice, "c")]),
                change(
                    NodeKey::new(NodeKind::Choice, "c"),
                    ChangeKind::Field("choiceEffects".into()),
                    serde_json::json!({}),
                    serde_json::json!({}),
                ),
            ),
            (
                Preserve::Rewards(vec![NodeKey::new(NodeKind::Reward, "r")]),
                change(
                    NodeKey::new(NodeKind::Reward, "r"),
                    ChangeKind::Field("reward".into()),
                    serde_json::json!({}),
                    serde_json::json!({}),
                ),
            ),
            (
                Preserve::HostContracts,
                change(
                    NodeKey::new(NodeKind::Project, "root"),
                    ChangeKind::Field("requiredSemantics".into()),
                    serde_json::json!({}),
                    serde_json::json!({}),
                ),
            ),
            (
                Preserve::Conditions(vec![line.clone()]),
                change(
                    line.clone(),
                    ChangeKind::Field("guard".into()),
                    serde_json::json!({}),
                    serde_json::json!({}),
                ),
            ),
        ];
        for (item, change) in cases {
            assert!(!preserve_violations(&[item], &make_diff(change), &model, &model).is_empty());
        }
    }
    #[test]
    fn preserve_host_contracts_catches_required_semantics_and_engine_path() {
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("lute-patch-host");
        let _ = std::fs::create_dir_all(&root);
        std::fs::write(
            root.join("scene.lute"),
            "---\nkind: scene\nid: hall\n---\n\n## Opening\n@narrator: Hello\n",
        )
        .unwrap();
        let model = ProjectModel::build_single_root(&root, &ModelOptions::default()).unwrap();
        let revision = model.revisions().clone();
        let make = |node: NodeKey, field: &str| crate::SemanticDiff {
            before: revision.clone(),
            after: revision.clone(),
            changes: vec![SemanticChange {
                node,
                kind: ChangeKind::Field(field.into()),
                before: Some(serde_json::json!({})),
                after: Some(serde_json::json!({})),
                locations: vec![],
                unmapped_identity: false,
            }],
        };
        for (name, diff) in [
            (
                "requiredSemantics",
                make(NodeKey::new(NodeKind::Project, "root"), "requiredSemantics"),
            ),
            (
                "owner:engine path",
                make(NodeKey::new(NodeKind::Engine, "clock.day"), "enginePath"),
            ),
        ] {
            assert!(
                !preserve_violations(&[Preserve::HostContracts], &diff, &model, &model).is_empty(),
                "{name}"
            );
        }
    }

    #[test]
    fn preserve_reachability_reports_a_node_that_becomes_unreachable() {
        let before_root_scratch = lute_scratch::ScratchDir::new();
        let before_root = before_root_scratch.join("lute-patch-reach-before");
        let after_root_scratch = lute_scratch::ScratchDir::new();
        let after_root = after_root_scratch.join("lute-patch-reach-after");
        let _ = std::fs::create_dir_all(&before_root);
        let _ = std::fs::create_dir_all(&after_root);
        let before_text =
            "---\nkind: scene\nid: hall\nwhen: \"true\"\n---\n\n## Opening\n@narrator: Hi\n";
        std::fs::write(before_root.join("scene.lute"), before_text).unwrap();
        let _ = std::fs::remove_file(after_root.join("scene.lute"));
        let before =
            ProjectModel::build_single_root(&before_root, &ModelOptions::default()).unwrap();
        let after = ProjectModel::build_single_root(&after_root, &ModelOptions::default()).unwrap();
        let node = NodeKey::new(NodeKind::Scene, "hall");
        let diff = crate::SemanticDiff {
            before: before.revisions().clone(),
            after: after.revisions().clone(),
            changes: vec![],
        };
        assert_ne!(
            reachability_value(&before, &node),
            reachability_value(&after, &node),
            "before={:?} after={:?} keys={:?}",
            reachability_value(&before, &node),
            reachability_value(&after, &node),
            before
                .reconciled()
                .scenarios
                .values()
                .map(|scenario| scenario.reach.keys().collect::<Vec<_>>())
                .collect::<Vec<_>>()
        );
        assert!(
            !preserve_violations(
                &[Preserve::Reachability(vec![node])],
                &diff,
                &before,
                &after
            )
            .is_empty()
        );
    }
    #[test]
    fn preserve_constraints_reports_a_verdict_that_gets_worse() {
        let before_root_scratch = lute_scratch::ScratchDir::new();
        let before_root = before_root_scratch.join("lute-patch-constraints-before");
        let after_root_scratch = lute_scratch::ScratchDir::new();
        let after_root = after_root_scratch.join("lute-patch-constraints-after");
        let _ = std::fs::create_dir_all(&before_root);
        let _ = std::fs::create_dir_all(&after_root);
        std::fs::write(
            before_root.join("lute.project.yaml"),
            "defaultProfile: default\nprofiles:\n  default: {}\nconstraints:\n  - id: hall-reachable\n"
                .to_owned()
                + "    kind: reachable\n    node: scene:hall\n",
        )
        .unwrap();
        std::fs::write(
            before_root.join("scene.lute"),
            "---\nkind: scene\nid: hall\n---\n\n## Opening\n@narrator: Hi\n",
        )
        .unwrap();
        let before =
            ProjectModel::build_single_root(&before_root, &ModelOptions::default()).unwrap();
        let after = ProjectModel::build_single_root(&after_root, &ModelOptions::default()).unwrap();
        let old = constraint_values(&before);
        assert!(before.manifest().is_some(), "manifest missing");
        assert_eq!(
            old.get("hall-reachable")
                .and_then(|value| value.get("verdict")),
            Some(&Value::String("holds".into()))
        );
        let diff = crate::SemanticDiff {
            before: before.revisions().clone(),
            after: after.revisions().clone(),
            changes: vec![],
        };
        assert!(!preserve_violations(&[Preserve::Constraints], &diff, &before, &after).is_empty());
    }
    #[test]
    fn markdown_path_mentions_do_not_block_moves() {
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("lute-patch-move-ref");
        let _ = std::fs::create_dir_all(&root);
        std::fs::write(
            root.join("lute.project.yaml"),
            "defaultProfile: default\nprofiles:\n  default: {}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("scene.lute"),
            "---\nkind: scene\nid: hall\n---\n\n## Hall\n@narrator: Hi\n",
        )
        .unwrap();
        std::fs::write(
            root.join("README.md"),
            "The old path is scene.lute, for prose only.\n",
        )
        .unwrap();
        assert_eq!(
            stale_move_reference(&root, Path::new("scene.lute")).unwrap(),
            None
        );
        std::fs::write(
            root.join("lute.project.yaml"),
            "defaults:\n  uses: [scene.lute]\n",
        )
        .unwrap();
        assert_eq!(
            stale_move_reference(&root, Path::new("scene.lute")).unwrap(),
            Some(PathBuf::from("lute.project.yaml"))
        );
    }
}
