//! Merging declarations into a package: the first declaration of a name is kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::schema::AttrDecl;

use super::locate::field_value_at;
use super::{LoadError, Sites, Source};

impl Source<'_> {
    /// The `kind` declaration `name` at byte `at` of this file: when `new`,
    /// record its site (when its place is known) and return `true`; else it
    /// is a [`LoadError::DuplicateId`] naming the first declaration as
    /// `file:line` relative to the package, and `false`.
    fn admit(
        &self,
        sites: &mut Sites,
        kind: &'static str,
        name: String,
        at: Option<usize>,
        new: bool,
        errs: &mut Vec<LoadError>,
    ) -> bool {
        if new {
            self.record(sites, kind, name, at);
            return true;
        }
        errs.push(self.duplicate(sites, kind, name, at));
        false
    }

    /// Record the site of the `kind` declaration `name` at byte `at`.
    fn record(&self, sites: &mut Sites, kind: &'static str, name: String, at: Option<usize>) {
        if let Some(site) = self.site_at(at) {
            sites.entry(kind).or_default().insert(name, site);
        }
    }

    /// `path:line:column` of byte `at` of this file.
    fn site_at(&self, at: Option<usize>) -> Option<String> {
        let (line, col) = crate::yaml_text::line_col(self.text, at?);
        Some(format!("{}:{line}:{col}", self.file.display()))
    }

    /// [`LoadError::DuplicateId`] for the `kind` declaration `name` at byte
    /// `at`, naming the first declaration of `name` as `file:line` relative
    /// to the package.
    fn duplicate(
        &self,
        sites: &Sites,
        kind: &'static str,
        name: String,
        at: Option<usize>,
    ) -> LoadError {
        let first = sites.get(kind).and_then(|m| m.get(&name)).cloned();
        self.duplicate_of(kind, name, at, first.as_deref(), Vec::new())
    }

    /// [`LoadError::DuplicateId`] for the `kind` declaration `name` at byte
    /// `at`, naming the declaration it repeats (at `first`, a
    /// `path:line:column`) as `file:line` relative to the package. `shared`
    /// names the surfaces two stamp entries share.
    fn duplicate_of(
        &self,
        kind: &'static str,
        name: String,
        at: Option<usize>,
        first: Option<&str>,
        shared: Vec<String>,
    ) -> LoadError {
        let at = at.map(|o| crate::yaml_text::line_col(self.text, o));
        let first = first.map(|site| {
            let site = site.rsplit_once(':').map_or(site, |(s, _)| s);
            let (path, line) = site.rsplit_once(':').unwrap_or((site, ""));
            let rel = Path::new(path).strip_prefix(self.pkg).map_or_else(
                |_| path.to_string(),
                |rel| {
                    rel.components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/")
                },
            );
            format!("{rel}:{line}")
        });
        LoadError::DuplicateId {
            kind: kind.into(),
            id: name,
            file: self.file.display().to_string(),
            at,
            first,
            shared,
        }
    }
}

/// Merge a `stampAttrs` file's entries into its package (0.50.0 §3.2): each
/// entry's `on:` shape is checked (`E-PLUGIN-PARSE` at the entry), then it
/// is admitted unless it overlaps an entry of its name already declared in
/// the package (`E-PLUGIN-DUP-ID` naming the shared surfaces and the entry
/// it overlaps). Two entries may share a name only when both have `on:` and
/// their surfaces are disjoint. Each admitted entry keeps its own site,
/// where assembly reports a fault of that entry.
pub(crate) fn merge_stamp_attrs(
    dst: &mut Vec<crate::stamps::DeclaredStampAttr>,
    items: Vec<crate::schema::StampAttrEntry>,
    src: &Source,
    errs: &mut Vec<LoadError>,
) {
    const KIND: &str = "stampAttr";
    let mut nth: BTreeMap<String, usize> = BTreeMap::new();
    for item in items {
        let (decl, on) = item.into_parts();
        let n = nth.entry(decl.name.clone()).or_default();
        let offset = field_value_at(src.text, "name", &decl.name, *n);
        *n += 1;
        let on = match stamp_surface_names(&decl, on) {
            Ok(on) => on,
            Err(msg) => {
                errs.push(LoadError::Parse {
                    file: src.file.display().to_string(),
                    at: offset.map(|o| crate::yaml_text::line_col(src.text, o)),
                    msg,
                });
                continue;
            }
        };
        if let Some((held, shared)) = dst
            .iter()
            .filter(|d| d.decl.name == decl.name)
            .find_map(|d| Some((d, crate::stamps::overlap(d.on.as_ref(), on.as_ref())?)))
        {
            let first = held.site.as_deref();
            errs.push(src.duplicate_of(KIND, decl.name, offset, first, shared));
            continue;
        }
        dst.push(crate::stamps::DeclaredStampAttr {
            decl,
            on,
            site: src.site_at(offset),
        });
    }
}

/// The surface names of a `stampAttrs` entry's `on:` (`None` without one),
/// or the message of its shape fault (0.50.0 §3.2).
fn stamp_surface_names(
    decl: &AttrDecl,
    on: Option<yaml_serde::Value>,
) -> Result<Option<BTreeSet<String>>, String> {
    use yaml_serde::Value;
    let name = &decl.name;
    let Some(on) = on else {
        if decl.required {
            return Err(format!(
                "stamp attribute `{name}` is `required: true` but has no `on:`; a stamp required \
                 on every record is not a column — name its surfaces with `on: […]`"
            ));
        }
        return Ok(None);
    };
    let items = match on {
        Value::Sequence(items) if !items.is_empty() => items,
        Value::Sequence(_) | Value::Null => {
            return Err(format!(
                "stamp attribute `{name}` has an empty `on:` — list the surfaces it applies to, \
                 or omit `on:` for every directive and content line"
            ));
        }
        Value::String(one) => {
            return Err(format!(
                "stamp attribute `{name}` has `on: {one}`, which is not a list — write \
                 `on: [{one}]`"
            ));
        }
        _ => return Err(not_surface_names(name)),
    };
    let mut names = BTreeSet::new();
    for item in items {
        let Value::String(surface) = item else {
            return Err(not_surface_names(name));
        };
        if names.contains(&surface) {
            return Err(format!(
                "stamp attribute `{name}` lists `{surface}` twice in `on:`"
            ));
        }
        names.insert(surface);
    }
    Ok(Some(names))
}

/// The fault of an `on:` that is neither a list nor a list of names.
fn not_surface_names(name: &str) -> String {
    format!(
        "stamp attribute `{name}` has an `on:` that is not a list of surface names — write \
         `on: [line, bg]`, naming `line`, `branch`, `hub`, `choice` or a directive"
    )
}

/// Merge `items` — `kind` declarations from `src`, named by `key` — into
/// `dst`, first declaration kept. `at(src, id, n)` is the byte offset of the
/// `n`th declaration of `id` in `src`, for [`Source::admit`].
#[expect(
    clippy::too_many_arguments,
    reason = "one generic merge for every declaration kind: `kind`, `key` and `at` are the per-kind parameters, the rest is the merge state and the source"
)]
pub(crate) fn merge_named<T>(
    dst: &mut Vec<T>,
    sites: &mut Sites,
    items: Vec<T>,
    kind: &'static str,
    key: impl Fn(&T) -> String,
    at: impl Fn(&Source, &str, usize) -> Option<usize>,
    src: &Source,
    errs: &mut Vec<LoadError>,
) {
    let mut seen: BTreeSet<String> = dst.iter().map(&key).collect();
    let mut nth: BTreeMap<String, usize> = BTreeMap::new();
    for it in items {
        let id = key(&it);
        let n = nth.entry(id.clone()).or_default();
        let offset = at(src, &id, *n);
        *n += 1;
        let new = seen.insert(id.clone());
        if src.admit(sites, kind, id, offset, new, errs) {
            dst.push(it);
        }
    }
}

/// [`merge_named`] into a keyed map.
pub(crate) fn merge_keyed<V>(
    dst: &mut BTreeMap<String, V>,
    sites: &mut Sites,
    items: impl Iterator<Item = (String, V)>,
    kind: &'static str,
    at: impl Fn(&Source, &str, usize) -> Option<usize>,
    src: &Source,
    errs: &mut Vec<LoadError>,
) {
    let mut nth: BTreeMap<String, usize> = BTreeMap::new();
    for (id, v) in items {
        let n = nth.entry(id.clone()).or_default();
        let offset = at(src, &id, *n);
        *n += 1;
        let new = !dst.contains_key(&id);
        if new {
            dst.insert(id.clone(), v);
        }
        src.admit(sites, kind, id, offset, new, errs);
    }
}
