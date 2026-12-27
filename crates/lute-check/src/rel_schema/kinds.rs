//! `add:` extensions and `subsetOf:` sub-kinds of entity kinds.

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Span};
use lute_manifest::deps::DependencySink;
use lute_manifest::relations::{EntityKindDecl, KindShape};

use super::codes::diag;
use crate::rel_schema::{
    DeclOrigin, DeclOrigins, E_ENTITY_KIND_SHAPE, at_origin, member_origin_key, origin_display,
};

/// dsl 0.26.0 §2.3: one `entities: { <kind>: { add: [<id>…] } }` extension.
#[derive(Clone, Debug)]
pub struct KindAdd {
    pub kind: String,
    pub members: Vec<String>,
    /// Prerelease N4: where each of `members` is written, index-aligned —
    /// positioned in the `origin` file for an imported `add:`, in the checked
    /// document for its own; `None` where the line scan did not find it.
    pub member_spans: Vec<Option<Span>>,
    /// The imported schema writing it (a problem is reported there, once,
    /// via [`at_origin`]); `None` when this document writes it.
    pub origin: Option<DeclOrigin>,
    /// The problem anchor in the checked document.
    pub span: Span,
    /// dsl 0.27.0 §7: the `labels:` beside the `add:` — display text for the
    /// members it adds, merged into the kind's labels with them.
    pub labels: BTreeMap<String, lute_manifest::relations::KindLabel>,
}

/// Where the one declaration of a kind lives (prerelease N4): its schema as
/// a message names it ([`origin_display`]) and the line of each member its
/// `members:` lists there.
pub(crate) struct KindHome {
    pub shown: String,
    pub member_lines: BTreeMap<String, u32>,
}

/// dsl 0.26.0 §2.3: merge each `add:` into the one declaration of its kind,
/// in `adds` order. An `add:` whose kind no declaration names, or names an
/// `open:` kind, is `E-ENTITY-KIND-SHAPE`; so is a member the kind already
/// has — from its declaration or an earlier `add:` (§2.2), naming both
/// places with their lines and anchored at the second member's own line
/// (prerelease N4). `base_home` locates the declaration of a kind, when
/// known; `sink` records the probes naming a schema ([`origin_display`]).
pub(crate) fn apply_kind_adds(
    kinds: &mut BTreeMap<String, EntityKindDecl>,
    adds: &[KindAdd],
    base_home: &dyn Fn(&str) -> Option<KindHome>,
    sink: &DependencySink,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    // (kind, member) -> where it was first listed.
    let mut listed: BTreeMap<(&str, String), String> = BTreeMap::new();
    let here = |add: &KindAdd| {
        add.origin.as_ref().map_or_else(
            || "this document".to_string(),
            |o| format!("`{}`", origin_display(&o.file, sink)),
        )
    };
    let at_line = |line: Option<u32>| {
        line.filter(|l| *l > 0)
            .map_or(String::new(), |l| format!(" (line {l})"))
    };
    for add in adds {
        let report = |message: String, at: Option<Span>| match (&add.origin, at) {
            (Some(origin), Some(span)) => at_origin(
                diag(E_ENTITY_KIND_SHAPE, message, add.span),
                Some(&DeclOrigin {
                    file: origin.file.clone(),
                    span,
                }),
            ),
            (Some(origin), None) => {
                at_origin(diag(E_ENTITY_KIND_SHAPE, message, add.span), Some(origin))
            }
            (None, at) => diag(E_ENTITY_KIND_SHAPE, message, at.unwrap_or(add.span)),
        };
        let kind = add.kind.as_str();
        let Some(decl) = kinds.get_mut(kind) else {
            let hint = lute_manifest::suggest::nearest(kind, kinds.keys().map(String::as_str), 2)
                .map_or_default(|s| format!(" — did you mean `{s}`?"));
            out.push(report(format!(
                "entity kind `{kind}` has an `add:` list, but no schema import declares `{kind}`{hint}; exactly one schema declares a kind with `members:`, and others `add:` to it (dsl 0.26.0 §2.3)"
            ), None));
            continue;
        };
        let members = match &mut decl.shape {
            KindShape::Open => {
                out.push(report(format!(
                    "entity kind `{kind}` is `open:` (the engine registers its members); `add:` extends a kind that lists its `members:` (dsl 0.26.0 §2.3)"
                ), None));
                continue;
            }
            KindShape::Invalid => continue,
            KindShape::Members(ms) => ms,
        };
        let home = base_home(kind);
        for m in members.iter() {
            listed
                .entry((kind, m.clone()))
                .or_insert_with(|| match &home {
                    Some(h) => format!(
                        "`{kind}`'s declaration in `{}`{}",
                        h.shown,
                        at_line(h.member_lines.get(m).copied())
                    ),
                    None => format!("`{kind}`'s declaration"),
                });
        }
        for (i, m) in add.members.iter().enumerate() {
            let span = add.member_spans.get(i).copied().flatten();
            let this = format!(
                "the `add:` of {}{}",
                here(add),
                at_line(span.map(|s| s.line))
            );
            match listed.get(&(kind, m.clone())) {
                Some(first) => out.push(report(
                    format!(
                        "entity kind `{kind}` lists `{m}` twice — in {first} and in {this}; list each member once (dsl 0.26.0 §2.2)"
                    ),
                    span,
                )),
                None => {
                    listed.insert((kind, m.clone()), this);
                    members.push(m.clone());
                }
            }
        }
        for (m, label) in &add.labels {
            decl.labels
                .entry(m.clone())
                .or_insert_with(|| label.clone());
        }
    }
    out
}

/// dsl 0.24.0 §3: every `subsetOf:` names a declared, closed parent kind, is
/// not a loop, and belongs to a kind that lists its own `members:` — else
/// `E-ENTITY-KIND-SHAPE`. A sub-kind's members are its parent's (dsl 0.26.0
/// §2.3, [`lute_manifest::relations::imply_sub_kind_members`]), so none is
/// ever missing from the parent.
pub(crate) fn check_sub_kinds(
    kinds: &BTreeMap<String, EntityKindDecl>,
    span_of: &dyn Fn(&str) -> Span,
    origins: &DeclOrigins,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (name, decl) in kinds {
        let Some(parent) = decl.subset_of.as_deref() else {
            continue;
        };
        let message = match (&decl.shape, kinds.get(parent).map(|p| &p.shape)) {
            (KindShape::Invalid, _) | (_, Some(KindShape::Invalid)) => continue,
            (_, None) => format!(
                "entity kind `{name}` is `subsetOf: {parent}`, but `{parent}` is not a declared entity kind (dsl 0.24.0 §3)"
            ),
            (KindShape::Open, _) => format!(
                "entity kind `{name}` is `subsetOf: {parent}` and `open:`; a sub-kind lists its `members:`, each a member of `{parent}` (dsl 0.24.0 §3)"
            ),
            (_, Some(KindShape::Open)) => format!(
                "entity kind `{name}` is `subsetOf: {parent}`, but `{parent}` is `open:`; a sub-kind's parent lists its `members:` (dsl 0.24.0 §3)"
            ),
            (KindShape::Members(_), Some(KindShape::Members(_))) => {
                if !lute_manifest::relations::kind_within(kinds, parent, name) {
                    continue;
                }
                format!(
                    "entity kind `{name}` is `subsetOf: {parent}`, which is `{name}` itself or one of its own sub-kinds; `subsetOf:` chains must not loop (dsl 0.24.0 §3)"
                )
            }
        };
        // dsl 0.26 §2.7: an imported sub-kind is reported once, at its schema
        // line, and the importers' copies fold into one report.
        out.push(at_origin(
            diag(E_ENTITY_KIND_SHAPE, message, span_of(name)),
            origins.kinds.get(name),
        ));
    }
    out
}

/// Where imported kind `kind` is declared, with its members' lines
/// (prerelease N4), from the resolved imports' `origins`; `sink` records the
/// probes naming its schema ([`origin_display`]).
pub(crate) fn kind_home(
    origins: &DeclOrigins,
    kind: &str,
    sink: &DependencySink,
) -> Option<KindHome> {
    let origin = origins.kinds.get(kind)?;
    let prefix = member_origin_key(kind, "");
    Some(KindHome {
        shown: origin_display(&origin.file, sink),
        member_lines: origins
            .members
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .filter(|(_, o)| o.file == origin.file)
            .map(|(k, o)| (k[prefix.len()..].to_string(), o.span.line))
            .collect(),
    })
}
