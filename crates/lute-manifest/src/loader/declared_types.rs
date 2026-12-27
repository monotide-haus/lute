//! The type positions of each export file, and the types refused at them.

use std::collections::BTreeSet;
use std::path::Path;

use crate::schema::{
    AssetKindsFile, BridgeFile, CastFile, DefsFile, DirectivesFile, EnumsFile, EventsFile,
    FrontmatterFile, HostTokensFile, LintsFile, OccasionsFile, ProvidersFile, RewardKindsFile,
    StampAttrsFile, StateFile,
};
use crate::types::Type;

use super::LoadError;

/// 0.41.0 §3.2: report every `type: number` of the export file `text` as
/// [`LoadError::TypeNumber`] and return the text with each one read as
/// `double` (same length, so every other error keeps its position), so the
/// file's other entries still load.
pub(crate) fn patch_numbers(file: &Path, text: String, errs: &mut Vec<LoadError>) -> String {
    let Ok(value) = yaml_serde::from_str::<yaml_serde::Value>(&text) else {
        return text;
    };
    let sites = crate::types::number_type_sites(&value);
    if sites.is_empty() {
        return text;
    }
    let mut patched = text.clone();
    for site in &sites {
        let range = site.range_in(&text);
        if let Some(r) = &range {
            patched.replace_range(r.clone(), "double");
        }
        errs.push(LoadError::TypeNumber {
            file: file.display().to_string(),
            at: range.map(|r| crate::yaml_text::line_col(&text, r.start)),
            msg: crate::types::number_type_message(site.default.as_slice()),
            entry: export_entry(&value, &site.path),
        });
    }
    patched
}

/// One type an export file declares, with where it is written.
pub(crate) struct TypeSite<'a> {
    /// From the file's root to the type's value.
    path: Vec<crate::types::YamlKey>,
    ty: &'a Type,
    /// The type of a directive's own attribute: `text` itself is admitted
    /// there, never nested in another type (0.51.0 §5.1).
    attr_of_directive: bool,
}

/// 0.51.0 §5.1: every type position of a decoded export file. A file kind
/// whose types another decoder or assembly judges declares none here: an
/// occasion `payload:` and a host token's `type` are closed sets their own
/// decoders word; a `stampAttrs` entry is refused at assembly, beside a
/// structured stamp. `raw` is the file as YAML, for the spelling a type
/// position was written in.
pub(crate) trait DeclaredTypes {
    fn declared_types<'a>(&'a self, raw: &yaml_serde::Value) -> Vec<TypeSite<'a>>;
}

fn key(k: &str) -> crate::types::YamlKey {
    crate::types::YamlKey::Key(k.to_string())
}

fn item(i: usize) -> crate::types::YamlKey {
    crate::types::YamlKey::Item(i)
}

/// The `type:` of each entry of an attribute or field list under `at`.
fn typed_entries<'a>(
    at: &[crate::types::YamlKey],
    tys: impl Iterator<Item = &'a Type>,
    attr_of_directive: bool,
) -> impl Iterator<Item = TypeSite<'a>> {
    let at = at.to_vec();
    tys.enumerate().map(move |(j, ty)| {
        let mut path = at.clone();
        path.extend([item(j), key("type")]);
        TypeSite {
            path,
            ty,
            attr_of_directive,
        }
    })
}

impl DeclaredTypes for DirectivesFile {
    fn declared_types<'a>(&'a self, _: &yaml_serde::Value) -> Vec<TypeSite<'a>> {
        self.directives
            .iter()
            .enumerate()
            .flat_map(|(i, d)| {
                let at = [key("directives"), item(i), key("attrs")];
                typed_entries(&at, d.attrs.iter().map(|a| &a.ty), true).collect::<Vec<_>>()
            })
            .collect()
    }
}

impl DeclaredTypes for StateFile {
    fn declared_types<'a>(&'a self, _: &yaml_serde::Value) -> Vec<TypeSite<'a>> {
        self.state_shapes
            .iter()
            .flatten()
            .enumerate()
            .flat_map(|(i, s)| {
                let at = [key("stateShapes"), item(i), key("fields")];
                typed_entries(&at, s.fields.iter().map(|f| &f.ty), false).collect::<Vec<_>>()
            })
            .collect()
    }
}

impl DeclaredTypes for BridgeFile {
    fn declared_types<'a>(&'a self, _: &yaml_serde::Value) -> Vec<TypeSite<'a>> {
        self.bridge
            .iter()
            .enumerate()
            .flat_map(|(i, b)| {
                let at = [key("bridgeCapabilities"), item(i), key("result")];
                typed_entries(&at, b.result.iter().map(|f| &f.ty), false).collect::<Vec<_>>()
            })
            .collect()
    }
}

impl DeclaredTypes for DefsFile {
    fn declared_types<'a>(&'a self, raw: &yaml_serde::Value) -> Vec<TypeSite<'a>> {
        let mut out = Vec::new();
        for (i, d) in self.defs.iter().enumerate() {
            out.push(TypeSite {
                path: vec![key("defs"), item(i), key("type")],
                ty: &d.ty,
                attr_of_directive: false,
            });
            // `params:` maps each name to its type, or lists `{ name, type }`.
            let params = vec![key("defs"), item(i), key("params")];
            let written = site_value(raw, &params);
            for p in &d.params {
                let mut path = params.clone();
                match written {
                    Some(yaml_serde::Value::Sequence(items)) => {
                        let Some(j) = items
                            .iter()
                            .position(|e| e.get("name").and_then(|n| n.as_str()) == Some(&p.name))
                        else {
                            continue;
                        };
                        path.extend([item(j), key("type")]);
                    }
                    _ => path.push(key(&p.name)),
                }
                out.push(TypeSite {
                    path,
                    ty: &p.ty,
                    attr_of_directive: false,
                });
            }
        }
        out
    }
}

impl DeclaredTypes for FrontmatterFile {
    fn declared_types<'a>(&'a self, _: &yaml_serde::Value) -> Vec<TypeSite<'a>> {
        self.frontmatter
            .iter()
            .enumerate()
            .map(|(i, d)| TypeSite {
                path: vec![key("frontmatter"), item(i), key("schema")],
                ty: &d.schema,
                attr_of_directive: false,
            })
            .collect()
    }
}

impl DeclaredTypes for AssetKindsFile {
    fn declared_types<'a>(&'a self, _: &yaml_serde::Value) -> Vec<TypeSite<'a>> {
        let mut out = Vec::new();
        for (i, k) in self.asset_kinds.iter().enumerate() {
            for (j, s) in k.segments.iter().enumerate() {
                if let Some(ty) = &s.ty {
                    out.push(TypeSite {
                        path: vec![
                            key("assetKinds"),
                            item(i),
                            key("segments"),
                            item(j),
                            key("type"),
                        ],
                        ty,
                        attr_of_directive: false,
                    });
                }
            }
        }
        out
    }
}

impl DeclaredTypes for RewardKindsFile {
    fn declared_types<'a>(&'a self, _: &yaml_serde::Value) -> Vec<TypeSite<'a>> {
        self.reward_kinds
            .iter()
            .flat_map(|(name, k)| {
                let at = [key("rewardKinds"), key(name), key("attrs")];
                typed_entries(&at, k.attrs.iter().map(|a| &a.ty), false).collect::<Vec<_>>()
            })
            .collect()
    }
}

/// Export file kinds that declare no type this check judges (see
/// [`DeclaredTypes`]).
macro_rules! no_declared_types {
    ($($file:ty),* $(,)?) => {$(
        impl DeclaredTypes for $file {
            fn declared_types<'a>(&'a self, _: &yaml_serde::Value) -> Vec<TypeSite<'a>> {
                Vec::new()
            }
        }
    )*};
}

no_declared_types!(
    ProvidersFile,
    EnumsFile,
    EventsFile,
    StampAttrsFile,
    OccasionsFile,
    LintsFile,
    CastFile,
    HostTokensFile,
);

/// 0.51.0 §5.1: report every declared type of the export file `f` (YAML
/// source `text`) holding `text` outside the one place it is admitted — the
/// type of a directive's own attribute, bare — as [`LoadError::Parse`] at
/// the type. Only type positions are judged: a literal `default:` is data.
pub(crate) fn refuse_text_types<F: DeclaredTypes>(
    file: &Path,
    text: &str,
    f: &F,
    errs: &mut Vec<LoadError>,
) {
    let Ok(raw) = yaml_serde::from_str::<yaml_serde::Value>(text) else {
        return;
    };
    for site in f.declared_types(&raw) {
        let admitted = site.attr_of_directive && *site.ty == Type::Text;
        if admitted || !site.ty.contains_text() {
            continue;
        }
        let mut steps: Vec<_> = site.path.iter().map(crate::types::YamlKey::step).collect();
        steps.push(crate::yaml_text::YamlStep::Value);
        let at = crate::yaml_text::yaml_span(text, &steps)
            .map(|s| crate::yaml_text::line_col(text, s.byte_start));
        let place: Vec<String> = site
            .path
            .iter()
            .map(|k| match k {
                crate::types::YamlKey::Key(k) => k.clone(),
                crate::types::YamlKey::Item(i) => format!("[{i}]"),
            })
            .collect();
        errs.push(LoadError::Parse {
            file: file.display().to_string(),
            at,
            msg: format!(
                "`{}` declares the type `text`, which is admitted only as the type of a \
                 directive attribute (an `attrs:` entry of a directive that compiles to a \
                 `plugin` record) — declare it `string`",
                place.join(".").replace(".[", "[")
            ),
        });
    }
}

/// The node `path` names in `value`.
fn site_value<'a>(
    value: &'a yaml_serde::Value,
    path: &[crate::types::YamlKey],
) -> Option<&'a yaml_serde::Value> {
    path.iter().try_fold(value, |v, k| match k {
        crate::types::YamlKey::Key(k) => v.get(k.as_str()),
        crate::types::YamlKey::Item(i) => v.get(*i),
    })
}

/// The export entry `path` lies in, as the `(kind, name)` the package's
/// [`Sites`](super::Sites) use: `directives[0]` → `("directive", <its name>)`,
/// `occasions.dive` → `("occasion", "dive")`.
fn export_entry(
    value: &yaml_serde::Value,
    path: &[crate::types::YamlKey],
) -> Option<(&'static str, String)> {
    use crate::types::YamlKey;
    let [YamlKey::Key(section), entry, ..] = path else {
        return None;
    };
    let kind = match section.as_str() {
        "directives" => "directive",
        "stateShapes" => "shape",
        "stateTemplates" => "template",
        "bridgeCapabilities" => "bridge",
        "defs" => "def",
        "occasions" => "occasion",
        "stampAttrs" => "stampAttr",
        "rewardKinds" => "rewardKind",
        "assetKinds" => "assetKind",
        "frontmatter" => "frontmatter",
        _ => return None,
    };
    let name = match entry {
        YamlKey::Key(name) => name.clone(),
        YamlKey::Item(i) => {
            let e = value.get(section.as_str())?.get(*i)?;
            let field = |f: &str| e.get(f).and_then(yaml_serde::Value::as_str);
            match kind {
                "bridge" => format!("{}.{}", field("service")?, field("operation")?),
                "assetKind" => field("kind")?.to_string(),
                "frontmatter" => field("key")?.to_string(),
                // A stamp entry by name and `on:` names, as
                // `DeclaredStampAttr::identity` spells it.
                "stampAttr" => {
                    let on = e
                        .get("on")
                        .and_then(yaml_serde::Value::as_sequence)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(yaml_serde::Value::as_str)
                                .map(str::to_string)
                                .collect::<BTreeSet<String>>()
                        });
                    crate::stamps::entry_identity(field("name")?, on.as_ref())
                }
                _ => field("name")?.to_string(),
            }
        }
    };
    Some((kind, name))
}
