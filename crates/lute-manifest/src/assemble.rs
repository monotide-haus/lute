//! Multi-plugin capability-snapshot assembly (plugin §13). Merges every active
//! plugin's loaded package onto the embedded `lute.core` base into one
//! deterministic snapshot, rejecting cross-plugin duplicate ids and reserved
//! names, and stamping `capabilitySnapshot`.

use std::collections::{BTreeMap, BTreeSet};

use crate::core::load_core_snapshot;
use crate::resolve::{ActivePlugin, InstalledPlugins};
use crate::schema::StateShape;
use crate::snapshot::{capability_version, CapabilitySnapshot, ResolvedPlugin};
use crate::stamps::{DeclaredStampAttr, StampAttrDecl, StampSurface, SurfaceError};
use crate::types::Type;

#[derive(Clone, Debug, PartialEq)]
pub enum AssembleError {
    /// Two active plugins declare one name; the first plugin's declaration
    /// is kept. `site` is the later declaration's `path:line:column`,
    /// `first_site` the earlier one's `path:line`, when known. `shared` names
    /// the surfaces two `stampAttrs` declarations share (0.50.0 §3.2); it is
    /// empty when the whole name collides.
    DuplicateAcrossPlugins {
        kind: String,
        id: String,
        first: String,
        second: String,
        site: Option<String>,
        first_site: Option<String>,
        shared: Vec<StampSurface>,
    },
    /// A plugin declares a name the core language owns (a core statement,
    /// block tag or `lute.core` directive; a lifecycle event; …). `why` is
    /// the whole sentence; `site` is the declaration's `path:line:column`.
    ReservedName {
        id: String,
        plugin: String,
        why: String,
        site: Option<String>,
    },
    /// An active plugin absent from the installed set. `failed_with` is
    /// empty when no package declares the id, else the codes of the load
    /// errors its package failed with (already reported): the plugin IS
    /// installed, it just did not load.
    MissingActivePlugin {
        id: String,
        failed_with: Vec<&'static str>,
    },
    /// A directive declaration rejected by [`crate::validate::validate_directive`],
    /// or a `stampAttrs` entry rejected by [`crate::validate::structured_attr`]
    /// (`directive` then names the stamp attribute). `code` is the WRAPPED
    /// [`crate::validate::ManifestError`]'s own code — the family spans the
    /// generic `E-PLUGIN-INVALID-DIRECTIVE` and the declarative-lowering
    /// `E-LOWER-RECORD-*` pair, and a consumer keys on the specific one.
    InvalidDirective {
        plugin: String,
        directive: String,
        code: &'static str,
        msg: String,
    },
    CyclicStateShape {
        shape: String,
    },
    UnknownAssetKind {
        directive: String,
        attr: String,
        kind: String,
    },
    /// plugin §14 / Appendix C4: a plugin declared an attribute — on its
    /// `stampAttrs` export or on one of its directives — whose name collides
    /// with a key the CORE stamp owns. Both surfaces share the one code —
    /// the message names the offending attr, which identifies it either way.
    /// `shadows` (0.50.0 §3.2): a scoped stamp named like an attribute its
    /// surface already owns, so it could never be read there.
    ReservedStampAttr {
        plugin: String,
        name: String,
        shadows: Option<StampSurface>,
    },
    /// 0.50.0 §3.2: a `stampAttrs` entry's `on:` names a surface that is no
    /// core surface and no directive with a stamp carrier of the resolved
    /// snapshot. The entry is dropped. `site` is its `path:line:column`.
    StampSurface {
        plugin: String,
        name: String,
        surface: String,
        error: SurfaceError,
        site: Option<String>,
    },
    /// dsl 0.9.0 D-D: a plugin-declared domain's member semantics are invalid.
    DomainSemantics {
        plugin: String,
        issue: crate::validate::DomainIssue,
    },
    /// dsl 0.16.0 §4: a `rewardKinds:` entry pinned `target: { provider:
    /// <name> }` against a provider no active plugin declares. The kind is
    /// NOT merged (the checker would silently accept any target for it),
    /// mirroring [`AssembleError::UnknownAssetKind`]'s owner-guarantees
    /// stance for `assetKind(name)` attrs (see `validate_asset_kind_refs`).
    UnknownRewardKindTarget {
        plugin: String,
        kind: String,
        provider: String,
    },
    /// 0.51.0 §4.2 (#170): a directive's or reward kind's `effects.raises`
    /// entry names an occasion no active plugin declares, or a target of the
    /// wrong shape or type. The entry is dropped; its siblings land.
    Raises(crate::raises::RaiseError),
    /// plugin §6.3: a `stateTemplates` entry names a `shape` no active
    /// plugin declares, so it opens no slot. `site` is its
    /// `path:line:column`.
    UnknownTemplateShape {
        plugin: String,
        template: String,
        shape: String,
        site: Option<String>,
    },
    /// plugin §8: a directive's bridge binding names no declared capability,
    /// reads a field the capability does not list, or lands one on a slot of
    /// another type. `fault` is the clause after the directive's name; `site`
    /// is the declaration's `path:line:column`.
    BridgeBinding {
        plugin: String,
        directive: String,
        fault: String,
        site: Option<String>,
    },
}

impl AssembleError {
    /// Stable, machine-readable code per variant (plugin §11); mirrors the
    /// checker's `E-*` diagnostic-code family so consumers can key on it.
    pub fn code(&self) -> &'static str {
        match self {
            // Reuses the generic cross-plugin dup machinery (`merge_map`) with
            // `kind == "domain"`, but reports the foundation A2 code instead
            // of the generic one — same drop-and-report path, distinct code.
            AssembleError::DuplicateAcrossPlugins { kind, .. } if kind == "domain" => {
                "E-DOMAIN-DUP"
            }
            AssembleError::DuplicateAcrossPlugins { .. } => "E-PLUGIN-DUP-ACROSS",
            AssembleError::ReservedName { .. } => "E-PLUGIN-RESERVED-NAME",
            AssembleError::MissingActivePlugin { .. } => "E-PLUGIN-MISSING-ACTIVE",
            AssembleError::InvalidDirective { code, .. } => code,
            AssembleError::CyclicStateShape { .. } => "E-STATE-SHAPE-CYCLE",
            AssembleError::UnknownAssetKind { .. } => "E-PLUGIN-UNKNOWN-ASSETKIND",
            AssembleError::ReservedStampAttr { .. } => "E-PLUGIN-RESERVED-STAMP-ATTR",
            AssembleError::StampSurface { .. } => "E-PLUGIN-STAMP-SURFACE",
            AssembleError::DomainSemantics { issue, .. } => issue.code(),
            AssembleError::UnknownRewardKindTarget { .. } => "E-PLUGIN-UNKNOWN-REWARD-TARGET",
            AssembleError::Raises(_) => "E-PLUGIN-RAISES",
            AssembleError::UnknownTemplateShape { .. } => "E-PLUGIN-UNKNOWN-SHAPE",
            AssembleError::BridgeBinding { .. } => "E-PLUGIN-BRIDGE-BINDING",
        }
    }
}

impl std::fmt::Display for AssembleError {
    /// Human-readable rendering, surfaced by `project.rs` as the
    /// [`crate::project::ResolveDiag`] message. Every variant renders prose:
    /// since 0.8.0 an `E-`-severity resolution diagnostic gates the CLI exit
    /// code, so this text is the whole of what a failing author sees — a
    /// `Debug` form leaking Rust struct syntax is not an acceptable answer.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AssembleError::ReservedStampAttr {
                plugin,
                name,
                shadows: None,
            } => write!(
                f,
                "plugin `{plugin}` declares reserved stamp attribute `{name}`; \
                 `at`/`duration`/`delay`/`wait`/`timeline`/`timing`/`provenance`/`source` \
                 are owned by the core stamp (plugin §14)"
            ),
            AssembleError::ReservedStampAttr {
                plugin,
                name,
                shadows: Some(surface),
            } => {
                let owner = match surface {
                    StampSurface::Line => "a content line".to_string(),
                    _ => surface.quoted(),
                };
                write!(
                    f,
                    "stamp attribute `{name}` (`{plugin}`) is scoped to `{}`, but `{name}` is an \
                     attribute of {owner} itself, so the stamp could never be read",
                    surface.name()
                )
            }
            AssembleError::StampSurface {
                plugin,
                name,
                surface,
                error,
                site,
            } => {
                if let Some(site) = site {
                    write!(f, "{site}: ")?;
                }
                write!(
                    f,
                    "stamp attribute `{name}` (`{plugin}`) names `{surface}` in `on:`"
                )?;
                match error {
                    SurfaceError::Unstamped => write!(
                        f,
                        ", but `::{surface}` emits no stamped record (0.49.0 §4.1)"
                    ),
                    SurfaceError::Unknown {
                        inactive_owner: Some(owner),
                        ..
                    } => write!(
                        f,
                        ", which is a directive of `{owner}`, installed but not active in this \
                         profile — declare `{owner}` in the `depends:` of `{plugin}`, so that the \
                         directive is in every profile that activates `{plugin}`"
                    ),
                    SurfaceError::Unknown {
                        near,
                        inactive_owner: None,
                    } => {
                        write!(
                            f,
                            ", which is not `line`, `branch`, `hub`, `choice` or a directive of \
                             the resolved profile"
                        )?;
                        match near {
                            Some(near) => write!(f, " — did you mean `{near}`?"),
                            None => Ok(()),
                        }
                    }
                }
            }
            // `InvalidDirective.msg` is already prose (the per-directive
            // validator's own message text); wrapping it would mangle it.
            AssembleError::InvalidDirective { msg, .. } => write!(f, "{msg}"),
            AssembleError::DuplicateAcrossPlugins {
                kind,
                id,
                first,
                second,
                site,
                first_site,
                shared,
            } => {
                if let Some(site) = site {
                    write!(f, "{site}: ")?;
                }
                write!(f, "{kind} `{id}` is declared by both `{first}`")?;
                if let Some(at) = first_site {
                    write!(f, " (at {at})")?;
                }
                if shared.is_empty() {
                    write!(
                        f,
                        " and `{second}`; two active plugins cannot own the same name — \
                         `{first}`'s is used"
                    )
                } else {
                    let surfaces: Vec<String> = shared.iter().map(StampSurface::quoted).collect();
                    let surfaces = match surfaces.split_last() {
                        Some((last, rest)) if !rest.is_empty() => {
                            format!("{} and {last}", rest.join(", "))
                        }
                        _ => surfaces.concat(),
                    };
                    write!(
                        f,
                        " and `{second}` on {surfaces}; two active plugins cannot own one stamp on \
                         the same surface — `{first}`'s is used"
                    )
                }
            }
            AssembleError::ReservedName {
                plugin, why, site, ..
            } => {
                if let Some(site) = site {
                    write!(f, "{site}: ")?;
                }
                write!(f, "plugin `{plugin}`: {why}")
            }
            AssembleError::MissingActivePlugin { id, failed_with } if failed_with.is_empty() => {
                write!(
                    f,
                    "plugin `{id}` is activated by the project manifest but is not \
                     installed; add it under the plugins directory or drop it from \
                     the profile"
                )
            }
            AssembleError::MissingActivePlugin { id, failed_with } => write!(
                f,
                "plugin `{id}` is activated by the project manifest but failed to load \
                 (see {} above); fix its package",
                failed_with.join(", ")
            ),
            AssembleError::CyclicStateShape { shape } => write!(
                f,
                "state shape `{shape}` is cyclic; a shape cannot contain itself, \
                 directly or through another shape"
            ),
            AssembleError::UnknownAssetKind {
                directive,
                attr,
                kind,
            } => write!(
                f,
                "directive `{directive}` binds attribute `{attr}` to asset kind \
                 `{kind}`, which no active plugin declares"
            ),
            AssembleError::DomainSemantics { plugin, issue } => {
                write!(f, "plugin `{plugin}`: {}", issue.message())
            }
            AssembleError::UnknownRewardKindTarget {
                plugin,
                kind,
                provider,
            } => write!(
                f,
                "plugin `{plugin}` reward kind `{kind}` pins `target: {{ provider: \
                 {provider} }}`, which no active plugin declares"
            ),
            AssembleError::Raises(e) => write!(f, "{e}"),
            AssembleError::UnknownTemplateShape {
                plugin,
                template,
                shape,
                site,
            } => {
                if let Some(site) = site {
                    write!(f, "{site}: ")?;
                }
                write!(
                    f,
                    "plugin `{plugin}` state template `{template}` names shape `{shape}`, which no \
                     active plugin declares"
                )
            }
            AssembleError::BridgeBinding {
                plugin,
                directive,
                fault,
                site,
            } => {
                if let Some(site) = site {
                    write!(f, "{site}: ")?;
                }
                write!(f, "plugin `{plugin}` directive `::{directive}` {fault}")
            }
        }
    }
}

impl std::error::Error for AssembleError {}

/// The sentence refusing a plugin declaration `name` that the core owns, for
/// the reserved-names table's `slot` (core statements, block tags,
/// lifecycle events, …) and — for a directive — every `lute.core`
/// directive (`end`, `mark`, `bg`, …), which content always reads as core's.
fn reserved_why(
    slot: crate::reserved::Slot,
    what: &str,
    name: &str,
    core_owned: bool,
) -> Option<String> {
    if let Some(r) = crate::reserved::refusal(slot, name) {
        return Some(r.message(what));
    }
    core_owned.then(|| {
        format!(
            "`{name}` cannot name {what} because it is a core directive, which content always reads \
             as the core `::{name}` — rename it (e.g. `{}`)",
            crate::reserved::instead(name, slot)
        )
    })
}

/// The keys the CORE stamp owns (compile-IR §4.3 `Stamp`): the dsl §7.5/§10
/// timing keys `at`/`duration`/`delay`/`wait` — "cross-cutting reserved
/// across all directives and profiles" (§7.5), a plugin manifest "MUST NOT
/// declare any of these as one of its attribute names — doing so is an
/// assembly-time error" — PLUS the remaining stamp keys `timeline`,
/// `provenance`, `source`, and (dsl 0.37.0 §5.2) the nested `timing` object
/// key. Enforced on BOTH plugin surfaces — per-directive `attrs` and the
/// `stampAttrs` export — as `E-PLUGIN-RESERVED-STAMP-ATTR`.
///
/// Since 0.49.0 §3.1 plugin stamps serialize nested under `stamps`, so none of
/// these names can collide with a record key in JSON any more. The
/// reservation stays for the author: `at`/`duration`/`delay`/`wait`/
/// `timeline` are authoring keys of the core stamp that compile into
/// `timing`, and `timing`/`provenance`/`source` are flattened record keys, so
/// a plugin stamp of one of those names would read as the core stamp. There
/// is no wider, schema-derived reserved list.
///
/// `lute.core` legitimately OWNS the timing keys on its own staging directives
/// (`camera`'s `duration`/`delay`/`wait`, `video`'s `wait`), so — exactly like
/// the reserved directive names — this is enforced only against NON-core plugin
/// declarations, never core's own embedded ones, and never against
/// authored-document usage (that's the checker's concern, not assembly's).
const RESERVED_STAMP_ATTR_NAMES: &[&str] = &[
    "at",
    "duration",
    "delay",
    "wait",
    "timeline",
    "timing",
    "provenance",
    "source",
];

/// Merge every ACTIVE plugin's loaded package onto the embedded `lute.core`
/// base into a single deterministic capability snapshot (plugin §13). Returns
/// the assembled snapshot plus any cross-plugin duplicate / reserved-name /
/// missing-plugin errors; an offending item is dropped, never merged. The
/// `inactive` index is populated from installed-minus-active, and the resolved
/// snapshot is finally stamped with its `capabilitySnapshot`.
pub fn assemble_snapshot(
    active: &[ActivePlugin],
    installed: &InstalledPlugins,
) -> (CapabilitySnapshot, Vec<AssembleError>) {
    let mut snap = load_core_snapshot();
    let mut errs = Vec::new();
    // Track which plugin owns each merged directive for precise dup errors.
    let mut dir_owner = snap.directive_owners.clone();
    // Track which plugin owns each merged event for precise dup errors (no
    // core-embedded events, so this starts empty).
    let mut ev_owner: BTreeMap<String, String> = BTreeMap::new();
    // Ditto for reward kinds — cross-plugin dup detection during the main
    // loop; provider-target validation is DEFERRED to a post-loop pass so a
    // kind pinning a provider declared by a later-iterated plugin still
    // resolves (parallels `validate_asset_kind_refs`'s post-loop stance).
    let mut rk_owner: BTreeMap<String, String> = BTreeMap::new();
    let mut rk_pending: Vec<(String, crate::schema::RewardKindDecl)> = Vec::new();
    // `stampAttrs` entries that passed the per-entry checks, resolved after
    // the loop (0.50.0 §3.2).
    let mut stamp_pending: Vec<(Merging, &DeclaredStampAttr)> = Vec::new();
    // Occasion owners (dsl 0.21.0 §2), for precise cross-plugin dup errors.
    let mut oc_owner: BTreeMap<String, String> = BTreeMap::new();
    // Cast owners (dsl 0.23.0 §7), same treatment.
    let mut cast_owner: BTreeMap<String, String> = BTreeMap::new();
    // Owners of every name `merge_map` and the bridge merge, per kind.
    let mut owners: Owners = BTreeMap::new();

    for ap in active {
        if ap.id == "lute.core" {
            // Already embedded; just record resolved options.
            let (version, option_defaults) = snap
                .plugins
                .get("lute.core")
                .map(|p| (p.version.clone(), p.option_defaults.clone()))
                .unwrap_or_default();
            snap.plugins.insert(
                ap.id.clone(),
                ResolvedPlugin {
                    version,
                    options: ap.options.clone(),
                    option_defaults,
                },
            );
            continue;
        }
        let Some(inst) = installed.get(&ap.id) else {
            if let Some(cause) = installed.failed_causes.get(&ap.id) {
                snap.failed.insert(ap.id.clone(), cause.clone());
            }
            errs.push(AssembleError::MissingActivePlugin {
                id: ap.id.clone(),
                failed_with: installed.failed.get(&ap.id).cloned().unwrap_or_default(),
            });
            continue;
        };
        let pkg = &inst.loaded;
        for ((kind, name), decl) in &pkg.invalid {
            snap.invalid
                .entry((kind.to_string(), name.clone()))
                .or_insert_with(|| decl.clone());
        }
        let merging = Merging {
            plugin: &ap.id,
            pkg,
            installed,
        };

        for d in &pkg.directives {
            let core_owned = dir_owner.get(&d.name).is_some_and(|o| o == "lute.core");
            if let Some(why) = reserved_why(
                crate::reserved::Slot::Directive,
                "a plugin directive",
                &d.name,
                core_owned,
            ) {
                errs.push(AssembleError::ReservedName {
                    id: d.name.clone(),
                    plugin: ap.id.clone(),
                    why,
                    site: pkg.site("directive", &d.name).map(str::to_string),
                });
                continue;
            }
            let reserved_attrs: Vec<&str> = d
                .attrs
                .iter()
                .map(|a| a.name.as_str())
                .filter(|n| RESERVED_STAMP_ATTR_NAMES.contains(n))
                .collect();
            if !reserved_attrs.is_empty() {
                for name in reserved_attrs {
                    errs.push(AssembleError::ReservedStampAttr {
                        plugin: ap.id.clone(),
                        name: name.to_string(),
                        shadows: None,
                    });
                }
                continue;
            }
            if let Some(first) = dir_owner.get(&d.name) {
                errs.push(merging.duplicate("directive", "directive", &d.name, first));
                continue;
            }
            for me in crate::validate::validate_directive(d) {
                errs.push(AssembleError::InvalidDirective {
                    plugin: ap.id.clone(),
                    directive: d.name.clone(),
                    code: me.code(),
                    msg: me.message(),
                });
            }
            dir_owner.insert(d.name.clone(), ap.id.clone());
            snap.directives.insert(d.name.clone(), d.clone());
        }
        merge_map(
            &mut snap.state_shapes,
            pkg.state_shapes.iter().map(|s| (s.name.clone(), s.clone())),
            ("shape", "shape"),
            &merging,
            &mut owners,
            &mut errs,
        );
        merge_map(
            &mut snap.state_templates,
            pkg.state_templates
                .iter()
                .map(|t| (t.name.clone(), t.clone())),
            ("template", "template"),
            &merging,
            &mut owners,
            &mut errs,
        );
        merge_map(
            &mut snap.providers,
            pkg.providers.iter().map(|p| (p.name.clone(), p.clone())),
            ("provider", "provider"),
            &merging,
            &mut owners,
            &mut errs,
        );
        merge_map(
            &mut snap.defs,
            pkg.defs.iter().map(|d| (d.name.clone(), d.clone())),
            ("def", "def"),
            &merging,
            &mut owners,
            &mut errs,
        );
        merge_map(
            &mut snap.frontmatter,
            pkg.frontmatter.iter().map(|(k, v)| (k.clone(), v.clone())),
            ("frontmatter", "frontmatter"),
            &merging,
            &mut owners,
            &mut errs,
        );
        merge_map(
            &mut snap.enums,
            pkg.enums
                .iter()
                .map(|(k, v)| (k.clone(), v.members.clone())),
            ("enum", "enum"),
            &merging,
            &mut owners,
            &mut errs,
        );
        // Fold the same plugin `enums` export into `domains` (plugin
        // foundation A2): `Type::Domain(name)` resolves against this map at
        // check-stage, distinct from the `enums`/`EnumFromOption` surface
        // above. Reuses `merge_map` — the SAME drop-and-report machinery —
        // so a name collision against an unrelated plugin peer is dropped
        // (first owner wins) and reported, here tagged `kind: "domain"` so
        // `AssembleError::code()` surfaces it as `E-DOMAIN-DUP`.
        merge_map(
            &mut snap.domains,
            pkg.enums.iter().map(|(k, v)| (k.clone(), v.clone())),
            ("domain", "enum"),
            &merging,
            &mut owners,
            &mut errs,
        );
        // dsl 0.9.0 D-D: the member semantics a plugin-declared domain carries
        // (`default:`/`exits:`) go through the SAME validator the project
        // schema path uses (`lute-check`'s `merge_domains`), so the rule set
        // lives in one place.
        for (name, dom) in &pkg.enums {
            for issue in crate::validate::validate_domain(name, dom) {
                errs.push(AssembleError::DomainSemantics {
                    plugin: ap.id.clone(),
                    issue,
                });
            }
        }
        merge_map(
            &mut snap.asset_kinds,
            pkg.asset_kinds.iter().map(|k| (k.kind.clone(), k.clone())),
            ("assetKind", "assetKind"),
            &merging,
            &mut owners,
            &mut errs,
        );
        // plugin §14.1 `stampAttrs`. A name the core stamp owns is rejected
        // here (never merged) — the same reservation the per-directive
        // `attrs` loop above enforces, so a plugin cannot reach a reserved key
        // through either door — and so is a `list`/`map`/`record` type no
        // authored value can satisfy (0.49.0 §3.2). Surviving entries wait
        // for the post-loop pass: their `on:` may name a directive of a
        // plugin merged later (a `depends:` is activated after its
        // dependant), so surfaces resolve against every active directive.
        for a in &pkg.stamp_attrs {
            if RESERVED_STAMP_ATTR_NAMES.contains(&a.decl.name.as_str()) {
                errs.push(AssembleError::ReservedStampAttr {
                    plugin: ap.id.clone(),
                    name: a.decl.name.clone(),
                    shadows: None,
                });
                continue;
            }
            let owner = crate::validate::AttrOwner::Stamp(ap.id.clone());
            // 0.51.0 §5.1: nor can a stamp be `text`.
            let refusal = crate::validate::structured_attr(owner, &a.decl)
                .or_else(|| crate::validate::text_stamp(&ap.id, &a.decl));
            if let Some(me) = refusal {
                errs.push(AssembleError::InvalidDirective {
                    plugin: ap.id.clone(),
                    directive: a.decl.name.clone(),
                    code: me.code(),
                    msg: me.message(),
                });
                continue;
            }
            stamp_pending.push((merging, a));
        }
        for e in &pkg.events {
            if let Some(why) = reserved_why(
                crate::reserved::Slot::Event,
                "a plugin event",
                &e.name,
                false,
            ) {
                errs.push(AssembleError::ReservedName {
                    id: e.name.clone(),
                    plugin: ap.id.clone(),
                    why,
                    site: pkg.site("event", &e.name).map(str::to_string),
                });
                continue;
            }
            if let Some(first) = ev_owner.get(&e.name) {
                errs.push(merging.duplicate("event", "event", &e.name, first));
                continue;
            }
            ev_owner.insert(e.name.clone(), ap.id.clone());
            snap.events.insert(e.name.clone(), e.clone());
        }
        for rk in &pkg.reward_kinds {
            if let Some(first) = rk_owner.get(&rk.name) {
                errs.push(merging.duplicate("rewardKind", "rewardKind", &rk.name, first));
                continue;
            }
            rk_owner.insert(rk.name.clone(), ap.id.clone());
            rk_pending.push((ap.id.clone(), rk.clone()));
        }
        for oc in &pkg.occasions {
            // Reported, still merged: dropping it would make every beat
            // answering it an unknown occasion besides.
            if let Some(why) = reserved_why(
                crate::reserved::Slot::Occasion,
                "a plugin occasion",
                &oc.name,
                false,
            ) {
                errs.push(AssembleError::ReservedName {
                    id: oc.name.clone(),
                    plugin: ap.id.clone(),
                    why,
                    site: pkg.site("occasion", &oc.name).map(str::to_string),
                });
            }
            if let Some(first) = oc_owner.get(&oc.name) {
                errs.push(merging.duplicate("occasion", "occasion", &oc.name, first));
                continue;
            }
            oc_owner.insert(oc.name.clone(), ap.id.clone());
            snap.occasions.insert(oc.name.clone(), oc.clone());
            snap.occasion_owners.insert(oc.name.clone(), ap.id.clone());
        }
        // dsl 0.23.0 §7: cast members merge like occasions — one owner per id.
        for c in &pkg.cast {
            if let Some(why) = reserved_why(
                crate::reserved::Slot::Cast,
                "a plugin cast id",
                &c.id,
                false,
            ) {
                errs.push(AssembleError::ReservedName {
                    id: c.id.clone(),
                    plugin: ap.id.clone(),
                    why,
                    site: pkg.site("cast", &c.id).map(str::to_string),
                });
            }
            if let Some(owner) = cast_owner.get(&c.id) {
                errs.push(merging.duplicate("cast", "cast", &c.id, owner));
                continue;
            }
            cast_owner.insert(c.id.clone(), ap.id.clone());
            snap.cast.insert(c.id.clone(), c.clone());
        }
        // 0.50.0 §4.1: host tokens — a reserved name is refused and dropped
        // (it would never classify as a token), and one name has one owner,
        // `lute.core` included (`userName`).
        for (name, ty) in &pkg.host_tokens {
            if let Some(why) = reserved_why(
                crate::reserved::Slot::HostToken,
                "a plugin host token",
                name,
                false,
            ) {
                errs.push(AssembleError::ReservedName {
                    id: name.clone(),
                    plugin: ap.id.clone(),
                    why,
                    site: pkg.site("hostToken", name).map(str::to_string),
                });
                continue;
            }
            if let Some(first) = snap.host_tokens.get(name) {
                let first = first.plugin.clone();
                errs.push(merging.duplicate("hostToken", "hostToken", name, &first));
                continue;
            }
            snap.host_tokens.insert(
                name.clone(),
                crate::schema::HostTokenDecl {
                    ty: ty.clone(),
                    plugin: ap.id.clone(),
                },
            );
        }
        for b in &pkg.bridge {
            let id = format!("{}.{}", b.service, b.operation);
            let k = (b.service.clone(), b.operation.clone());
            match snap.bridge_capabilities.entry(k) {
                std::collections::btree_map::Entry::Occupied(_) => {
                    let first = owners
                        .get(&("bridge", id.clone()))
                        .map_or("lute.core", String::as_str);
                    errs.push(merging.duplicate("bridge", "bridge", &id, first));
                }
                std::collections::btree_map::Entry::Vacant(e) => {
                    owners.insert(("bridge", id), ap.id.clone());
                    e.insert(b.clone());
                }
            }
        }
        snap.plugins.insert(
            ap.id.clone(),
            ResolvedPlugin {
                version: pkg.manifest.version.clone(),
                options: ap.options.clone(),
                option_defaults: option_defaults(&pkg.manifest),
            },
        );
    }

    // Inactive index (plugin §11.2 fix-it): every installed directive whose
    // plugin is not active, tag -> owning plugin id.
    let active_ids: BTreeSet<&str> = active.iter().map(|a| a.id.as_str()).collect();
    for (id, inst) in &installed.by_id {
        if active_ids.contains(id.as_str()) {
            continue;
        }
        for d in &inst.loaded.directives {
            snap.inactive
                .entry(d.name.clone())
                .or_insert_with(|| id.clone());
        }
    }

    // Reject cyclic state-shape references (a non-conforming package; the checker
    // also guards at expansion time for no-panic, but assembly diagnoses it up
    // front, like a depends-cycle). Runs over the fully merged shapes.
    detect_state_shape_cycles(&snap.state_shapes, &mut errs);

    // Enforce that every directive attr typed `assetKind(name)` names a kind
    // present in the assembled snapshot (plugin §6.9). The checker's per-segment
    // validation defensively skips an unknown kind ("assembly should have
    // provided it"); this is the owner that guarantees the assumption, so a
    // dangling ref is a hard assembly error rather than silently disabled
    // validation. Deterministic: BTreeMap iteration over directives + attrs.
    validate_asset_kind_refs(&snap, &mut errs);

    // dsl 0.16.0 §4: every reward-kind `target: { provider: <name> }` must
    // resolve to a provider some active plugin declares. Runs post-loop
    // against the fully-merged snapshot so a kind pinning a provider from a
    // later-iterated plugin still resolves (parallels
    // `validate_asset_kind_refs`). The kind is DROPPED — the checker's
    // `E-REWARD-KIND` closure would otherwise silently accept any target
    // for it, defeating the point of pinning one.
    for (plugin, rk) in rk_pending {
        if let Some(provider) = rk.target.as_ref().and_then(|t| t.provider.as_ref()) {
            if !snap.providers.contains_key(provider) {
                errs.push(AssembleError::UnknownRewardKindTarget {
                    plugin,
                    kind: rk.name.clone(),
                    provider: provider.clone(),
                });
                continue;
            }
        }
        snap.reward_kinds.insert(rk.name.clone(), rk);
    }
    // 0.50.0 §3.2 rules 2–4, against every active directive and the
    // inactive index: resolve each entry's `on:`, refuse a shadowed scoped
    // entry, then a cross-plugin overlap. Each refusal drops its entry only.
    for (merging, entry) in stamp_pending {
        merge_stamp_attr(&mut snap, &merging, entry, &mut errs);
    }
    // 0.51.0 §4.2: every declared raise against every active occasion (a
    // raise may name a later-merged plugin's occasion).
    let mut inactive_occasions: BTreeMap<String, String> = BTreeMap::new();
    for (id, inst) in &installed.by_id {
        if !active_ids.contains(id.as_str()) {
            for oc in &inst.loaded.occasions {
                inactive_occasions
                    .entry(oc.name.clone())
                    .or_insert_with(|| id.clone());
            }
        }
    }
    errs.extend(
        crate::raises::check_raises(&mut snap, &dir_owner, &rk_owner, &inactive_occasions)
            .into_iter()
            .map(AssembleError::Raises),
    );
    // plugin §6.3, §8: names that may resolve to a later-merged plugin's
    // declarations.
    validate_template_shapes(&snap, &owners, installed, &mut errs);
    validate_bridge_bindings(&snap, &dir_owner, installed, &mut errs);
    // plugin §6.7: each `docs/<name>.md` documents the declarations of that
    // name its own plugin owns. Outside the capability surface.
    for ap in active {
        let Some(inst) = installed.get(&ap.id) else {
            continue;
        };
        for (name, text) in &inst.loaded.docs {
            let merged = |kind: &'static str| owners.get(&(kind, name.clone()));
            for (kind, owner) in [
                ("directive", dir_owner.get(name)),
                ("def", merged("def")),
                ("event", ev_owner.get(name)),
                ("cast", cast_owner.get(name)),
                ("hostToken", snap.host_tokens.get(name).map(|t| &t.plugin)),
                ("assetKind", merged("assetKind")),
            ] {
                if owner == Some(&ap.id) {
                    snap.docs
                        .entry(kind)
                        .or_default()
                        .insert(name.clone(), text.clone());
                }
            }
        }
    }
    snap.directive_owners = dir_owner;

    snap.version = capability_version(&snap);
    (snap, errs)
}

/// A plugin manifest's declared `options[].default` values, by option name
/// ([`ResolvedPlugin::option_defaults`], 0.41.1 §3.4).
pub(crate) fn option_defaults(
    manifest: &crate::schema::PluginManifest,
) -> BTreeMap<String, crate::types::Literal> {
    manifest
        .options
        .iter()
        .filter_map(|o| Some((o.name.clone(), o.default.clone()?)))
        .collect()
}

/// Report every directive attr typed `assetKind(name)` whose kind is not present
/// in the assembled snapshot (plugin §6.9). A dangling ref would otherwise
/// silently disable per-segment id validation for that attr (the checker skips
/// an unknown kind by design), so assembly — the ref's owner — rejects it here.
/// The directive is NOT dropped; only reported. Deterministic (BTreeMap order).
fn validate_asset_kind_refs(snap: &CapabilitySnapshot, errs: &mut Vec<AssembleError>) {
    for decl in snap.directives.values() {
        for attr in &decl.attrs {
            if let Type::AssetKind(name) = &attr.ty {
                if !snap.asset_kinds.contains_key(name) {
                    errs.push(AssembleError::UnknownAssetKind {
                        directive: decl.name.clone(),
                        attr: attr.name.clone(),
                        kind: name.clone(),
                    });
                }
            }
        }
    }
}

/// plugin §6.3: every state template names a shape some active plugin
/// declares. A shape dropped as invalid has its own report.
fn validate_template_shapes(
    snap: &CapabilitySnapshot,
    owners: &Owners,
    installed: &InstalledPlugins,
    errs: &mut Vec<AssembleError>,
) {
    for template in snap.state_templates.values() {
        if snap.state_shapes.contains_key(&template.shape)
            || snap
                .invalid
                .contains_key(&("shape".to_string(), template.shape.clone()))
        {
            continue;
        }
        let Some(plugin) = owners.get(&("template", template.name.clone())) else {
            continue;
        };
        errs.push(AssembleError::UnknownTemplateShape {
            plugin: plugin.clone(),
            template: template.name.clone(),
            shape: template.shape.clone(),
            site: declaration_site(installed, plugin, "template", &template.name),
        });
    }
}

/// plugin §8: every plugin directive's bridge binding, reported at the
/// directive ([`crate::bridges::binding_faults`]).
fn validate_bridge_bindings(
    snap: &CapabilitySnapshot,
    dir_owner: &BTreeMap<String, String>,
    installed: &InstalledPlugins,
    errs: &mut Vec<AssembleError>,
) {
    for d in snap.directives.values() {
        let Some(plugin) = dir_owner.get(&d.name) else {
            continue;
        };
        for fault in crate::bridges::binding_faults(d, snap) {
            errs.push(AssembleError::BridgeBinding {
                plugin: plugin.clone(),
                directive: d.name.clone(),
                fault,
                site: declaration_site(installed, plugin, "directive", &d.name),
            });
        }
    }
}

/// Where `plugin`'s package declares the `kind` declaration `name`.
fn declaration_site(
    installed: &InstalledPlugins,
    plugin: &str,
    kind: &str,
    name: &str,
) -> Option<String> {
    installed
        .get(plugin)
        .and_then(|p| p.loaded.site(kind, name))
        .map(str::to_string)
}

/// Which plugin first declared each name, keyed by (kind, name). A name in
/// the snapshot with no owner here is `lute.core`'s.
type Owners = BTreeMap<(&'static str, String), String>;

/// The plugin being merged: its id and package, and every installed
/// package, to locate a duplicate in both.
#[derive(Clone, Copy)]
struct Merging<'a> {
    plugin: &'a str,
    pkg: &'a crate::loader::LoadedPlugin,
    installed: &'a InstalledPlugins,
}

impl Merging<'_> {
    /// [`AssembleError::DuplicateAcrossPlugins`] for this plugin's `kind`
    /// `id` — a `site_kind` declaration in its package — after plugin
    /// `first` declared it.
    fn duplicate(&self, kind: &str, site_kind: &str, id: &str, first: &str) -> AssembleError {
        let first_site = self
            .installed
            .get(first)
            .and_then(|p| p.loaded.site(site_kind, id))
            .map(|s| s.rsplit_once(':').map_or(s, |(at, _)| at).to_string());
        AssembleError::DuplicateAcrossPlugins {
            kind: kind.into(),
            id: id.into(),
            first: first.into(),
            second: self.plugin.into(),
            site: self.pkg.site(site_kind, id).map(str::to_string),
            first_site,
            shared: Vec::new(),
        }
    }
}

/// Merge one `stampAttrs` entry of `merging`'s plugin into `snap` (0.50.0
/// §3.2 rules 2–4): every `on:` name resolves to a stamp surface
/// (`E-PLUGIN-STAMP-SURFACE`), no scoped surface owns an attribute of the
/// entry's name (`E-PLUGIN-RESERVED-STAMP-ATTR`), and no other plugin's
/// declaration of the name shares a surface (`E-PLUGIN-DUP-ACROSS`). Any
/// refusal drops the entry; every fault of the entry is reported.
fn merge_stamp_attr(
    snap: &mut CapabilitySnapshot,
    merging: &Merging,
    entry: &DeclaredStampAttr,
    errs: &mut Vec<AssembleError>,
) {
    const KIND: &str = "stampAttr";
    let name = &entry.decl.name;
    let on = match &entry.on {
        None => None,
        Some(names) => {
            let mut surfaces = BTreeSet::new();
            let mut refused = false;
            for surface in names {
                match StampSurface::parse(surface, snap) {
                    Ok(s) => {
                        surfaces.insert(s);
                    }
                    Err(error) => {
                        refused = true;
                        errs.push(AssembleError::StampSurface {
                            plugin: merging.plugin.to_string(),
                            name: name.clone(),
                            surface: surface.clone(),
                            error,
                            site: entry.site.clone(),
                        });
                    }
                }
            }
            for surface in &surfaces {
                let own = surface.own_attrs(snap).unwrap_or_default();
                if own.contains(&name.as_str()) {
                    refused = true;
                    errs.push(AssembleError::ReservedStampAttr {
                        plugin: merging.plugin.to_string(),
                        name: name.clone(),
                        shadows: Some(surface.clone()),
                    });
                }
            }
            if refused {
                return;
            }
            Some(surfaces)
        }
    };
    let decl = StampAttrDecl {
        decl: entry.decl.clone(),
        on,
        plugin: merging.plugin.to_string(),
    };
    if let Err(overlap) = snap.stamp_attrs.insert(decl) {
        // The held entry of `first` that this one overlaps: the one whose
        // `on:` names a shared surface, or the cross-cutting one.
        let first_site = merging
            .installed
            .get(&overlap.first)
            .and_then(|p| {
                p.loaded.stamp_attrs.iter().find(|d| {
                    d.decl.name == *name
                        && d.on.as_ref().is_none_or(|on| {
                            overlap.shared.is_empty()
                                || overlap.shared.iter().any(|s| on.contains(s.name()))
                        })
                })
            })
            .and_then(|d| d.site.as_deref())
            .map(|s| s.rsplit_once(':').map_or(s, |(at, _)| at).to_string());
        errs.push(AssembleError::DuplicateAcrossPlugins {
            kind: KIND.into(),
            id: name.clone(),
            first: overlap.first,
            second: merging.plugin.into(),
            site: entry.site.clone(),
            first_site,
            shared: overlap.shared,
        });
    }
}

/// Merge `items` into `dst`, first owner kept; a name already held is a
/// duplicate. `kind` names it in the error, `site_kind` in the packages'
/// [`crate::loader::LoadedPlugin::site`]s.
fn merge_map<V: Clone>(
    dst: &mut BTreeMap<String, V>,
    items: impl Iterator<Item = (String, V)>,
    (kind, site_kind): (&'static str, &'static str),
    merging: &Merging,
    owners: &mut Owners,
    errs: &mut Vec<AssembleError>,
) {
    for (k, v) in items {
        match dst.entry(k) {
            std::collections::btree_map::Entry::Occupied(e) => {
                let first = owners
                    .get(&(kind, e.key().clone()))
                    .map_or("lute.core", String::as_str);
                errs.push(merging.duplicate(kind, site_kind, e.key(), first));
            }
            std::collections::btree_map::Entry::Vacant(e) => {
                owners.insert((kind, e.key().clone()), merging.plugin.to_string());
                e.insert(v);
            }
        }
    }
}

/// Detect a cycle in the merged state-shape graph (plugin §6.2: a conforming
/// package's shapes form a DAG). An edge is a field's `shape:` reference to
/// another shape that also exists in the snapshot; a field naming a MISSING
/// shape is a separate concern and is ignored here. Iterative DFS with
/// visiting/done marks — catches self-cycles (A -> A) and mutual cycles
/// (A -> B -> A) without false-positiving diamonds (A -> B, A -> C, B -> D,
/// C -> D). Deterministic: roots iterate in BTreeMap order, deps sorted+deduped.
/// On a back-edge, every shape on the current DFS stack from the target through
/// the top — the true cycle members — is reported, each named at most once.
fn detect_state_shape_cycles(shapes: &BTreeMap<String, StateShape>, errs: &mut Vec<AssembleError>) {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Visiting,
        Done,
    }
    fn deps(shapes: &BTreeMap<String, StateShape>, name: &str) -> Vec<String> {
        let mut d: Vec<String> = shapes
            .get(name)
            .map(|s| {
                s.fields
                    .iter()
                    .filter_map(|f| f.shape.clone())
                    .filter(|n| shapes.contains_key(n))
                    .collect()
            })
            .unwrap_or_default();
        d.sort();
        d.dedup();
        d
    }
    let mut state: BTreeMap<String, Mark> = BTreeMap::new();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    for root in shapes.keys() {
        if state.contains_key(root) {
            continue;
        }
        let mut stack: Vec<(String, Vec<String>, usize)> =
            vec![(root.clone(), deps(shapes, root), 0)];
        state.insert(root.clone(), Mark::Visiting);
        while let Some((name, ds, cursor)) = stack.last_mut() {
            if *cursor < ds.len() {
                let dep = ds[*cursor].clone();
                *cursor += 1;
                match state.get(&dep) {
                    Some(Mark::Visiting) => {
                        // Report the full cycle: every shape on the stack from `dep`
                        // (the back-edge target) through the current top. Guard each
                        // with `reported` so a shape shared by two cycles is named once.
                        if let Some(start) = stack.iter().position(|(n, _, _)| n == &dep) {
                            for (n, _, _) in &stack[start..] {
                                if reported.insert(n.clone()) {
                                    errs.push(AssembleError::CyclicStateShape { shape: n.clone() });
                                }
                            }
                        } else if reported.insert(dep.clone()) {
                            errs.push(AssembleError::CyclicStateShape { shape: dep });
                        }
                    }
                    Some(Mark::Done) => {}
                    None => {
                        state.insert(dep.clone(), Mark::Visiting);
                        let dd = deps(shapes, &dep);
                        stack.push((dep, dd, 0));
                    }
                }
            } else {
                let done = name.clone();
                stack.pop();
                state.insert(done, Mark::Done);
            }
        }
    }
}
