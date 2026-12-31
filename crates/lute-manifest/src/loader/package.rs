//! Reading one plugin package: each export merged, invalid declarations dropped.

use std::collections::BTreeMap;
use std::path::Path;

use crate::schema::{
    AssetKindDecl, AssetKindsFile, BridgeCapability, BridgeFile, CastFile, CastMember, DefDecl,
    DefsFile, DirectiveDecl, DirectivesFile, EnumsFile, EventDecl, EventsFile, FrontmatterFile,
    HostTokensFile, LintsFile, OccasionDecl, OccasionsFile, ProviderDecl, ProvidersFile,
    RewardKindDecl, RewardKindsFile, StampAttrsFile, StateFile, StateShape, StateTemplate,
};

use super::export_checks::{
    check_asset_segment_types, check_gate_types, check_id_shapes, check_name,
    check_occasion_members, host_token_fault, word_offset,
};
use super::export_file::{read_docs, read_kind};
use super::locate::{effect_error_line, field_value_at, key_at, key_offset, reward_effect_line};
use super::manifest::read_manifest;
use super::merge::{MergeContext, merge_keyed, merge_named, merge_stamp_attrs};
use super::{EXPORT_KINDS, LoadError, LoadedPlugin, Source};

/// The result of reading one plugin package: the loaded package beside any
/// non-fatal errors, or the manifest id (when parsed) beside the errors that
/// stopped the load.
pub(crate) type PackageLoadResult =
    Result<(LoadedPlugin, Vec<LoadError>), (Option<String>, Vec<LoadError>)>;

/// [`load_plugin_dir`](super::load_plugin_dir), but a package whose only faults are duplicate names
/// still loads — the first declaration of each is kept — with the
/// [`LoadError::DuplicateId`]s beside it; and a failure also carries the
/// manifest id when the manifest named one (so assembly says the plugin
/// failed to load rather than that it is not installed).
pub(crate) fn load_package(dir: &Path, sink: &crate::deps::DependencySink) -> PackageLoadResult {
    let mut errs = Vec::new();
    let manifest_path = dir.join("plugin.yaml");
    let (manifest, manifest_text) = read_manifest(&manifest_path, sink)?;
    // 0.51.0 §5.1: an option is set in YAML, never localized.
    for (i, o) in manifest.options.iter().enumerate() {
        if !o.ty.contains_text() {
            continue;
        }
        use crate::yaml_text::YamlStep;
        let steps = [
            YamlStep::Key("options"),
            YamlStep::Item(i),
            YamlStep::Key("type"),
            YamlStep::Value,
        ];
        errs.push(LoadError::Parse {
            file: manifest_path.display().to_string(),
            at: crate::yaml_text::yaml_span(&manifest_text, &steps)
                .map(|s| crate::yaml_text::line_col(&manifest_text, s.byte_start)),
            msg: format!(
                "option `{}` declares the type `text`, which is admitted only as the type of a \
                 directive attribute (an `attrs:` entry of a directive that compiles to a \
                 `plugin` record) — declare it `string`",
                o.name
            ),
        });
    }

    let mut out = LoadedPlugin {
        manifest: manifest.clone(),
        directives: Vec::new(),
        enums: BTreeMap::new(),
        state_shapes: Vec::new(),
        state_templates: Vec::new(),
        providers: Vec::new(),
        bridge: Vec::new(),
        defs: Vec::new(),
        frontmatter: BTreeMap::new(),
        asset_kinds: Vec::new(),
        events: Vec::new(),
        stamp_attrs: Vec::new(),
        reward_kinds: Vec::new(),
        occasions: Vec::new(),
        lints: Vec::new(),
        cast: Vec::new(),
        host_tokens: BTreeMap::new(),
        sites: BTreeMap::new(),
        invalid: Vec::new(),
        docs: BTreeMap::new(),
    };

    // Read each declared export. A relative export path resolves under `dir`.
    for (export, rel) in &manifest.exports {
        if !EXPORT_KINDS.contains(&export.as_str()) {
            errs.push(LoadError::UnknownExport {
                file: manifest_path.display().to_string(),
                at: key_at(&manifest_text, &["exports", export]),
                export: export.clone(),
            });
            continue;
        }
        let path = crate::join_authored(dir, rel);
        if !sink.exists(&path) {
            errs.push(LoadError::MissingExportDir {
                export: export.clone(),
                path: path.display().to_string(),
            });
            continue;
        }
        // Where the `n`th entry declaring `id` sits in a file: by its
        // `name:` (or other id field) value in a list, by its key in a map.
        let field = |field: &'static str| {
            move |src: &Source, id: &str, n: usize| field_value_at(src.text, field, id, n)
        };
        let keyed = |section: &'static str| {
            move |src: &Source, id: &str, _: usize| key_offset(src.text, &[section, id])
        };
        let sites = &mut out.sites;
        match export.as_str() {
            "directives" => {
                read_kind::<DirectivesFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                    let (file, text) = (src.file, src.text);
                    for (i, d) in f.directives.iter().enumerate() {
                        // dsl 0.26.0 §4: `when=` is the core directive condition on
                        // every plugin passthrough directive; an attribute of that
                        // name could never be written.
                        if d.attrs.iter().any(|a| a.name == "when") {
                            e.push(LoadError::Parse {
                                file: file.display().to_string(),
                                at: field_value_at(text, "name", &d.name, 0)
                                    .map(|o| crate::yaml_text::line_col(text, o)),
                                msg: format!(
                                "directive `{}` declares an attribute `when`, which is reserved: \
                                 `when=\"<condition>\"` is the core condition every directive \
                                 takes — rename the attribute",
                                d.name
                            ),
                            });
                        }
                        // dsl 0.27.0 §4: a declared effect that reads an attr the
                        // directive lacks is this file's fault, at its line.
                        for me in crate::validate::validate_effects(d) {
                            e.push(LoadError::Parse {
                                file: file.display().to_string(),
                                at: effect_error_line(text, &d.name, &me.message()),
                                msg: me.message(),
                            });
                        }
                        // 0.51.0 §5.1: a `text` attribute no localized text can
                        // ride, at the attribute (a declared `code` at its own).
                        for me in crate::validate::text_attr_faults(d) {
                            let attr = match &me {
                                crate::validate::ManifestError::TextAttr {
                                    fault: crate::validate::TextFault::CodeAttr,
                                    ..
                                } => crate::schema::DIRECTIVE_TEXT_CODE_ATTR,
                                crate::validate::ManifestError::TextAttr { attr, .. } => {
                                    attr.as_str()
                                }
                                _ => continue,
                            };
                            let at = d.attrs.iter().position(|a| a.name == attr).and_then(|j| {
                                use crate::yaml_text::YamlStep;
                                let steps = [
                                    YamlStep::Key("directives"),
                                    YamlStep::Item(i),
                                    YamlStep::Key("attrs"),
                                    YamlStep::Item(j),
                                ];
                                crate::yaml_text::yaml_span(text, &steps)
                                    .map(|s| crate::yaml_text::line_col(text, s.byte_start))
                            });
                            e.push(LoadError::Parse {
                                file: file.display().to_string(),
                                at,
                                msg: me.message(),
                            });
                        }
                        if let Some(msg) = crate::validate::bridge_without_result_write(d) {
                            // At this declaration's own `name:` when a name repeats.
                            let nth = f.directives[..i]
                                .iter()
                                .filter(|o| o.name == d.name)
                                .count();
                            e.push(LoadError::BridgeNoResultWrite {
                                file: file.display().to_string(),
                                at: field_value_at(text, "name", &d.name, nth)
                                    .map(|o| crate::yaml_text::line_col(text, o)),
                                msg,
                            });
                        }
                    }
                    let (dst, key) = (&mut out.directives, |d: &DirectiveDecl| d.name.clone());
                    let mut ctx = MergeContext {
                        sites,
                        src,
                        errs: e,
                    };
                    merge_named(&mut ctx, dst, f.directives, "directive", key, field("name"));
                });
            }
            "state" => read_kind::<StateFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                if f.state_shapes.is_none() && f.state_templates.is_none() {
                    e.push(LoadError::Parse {
                        file: src.file.display().to_string(),
                        at: None,
                        msg: "not a state file: declare `stateShapes:` and/or `stateTemplates:`"
                            .into(),
                    });
                }
                let mut ctx = MergeContext {
                    sites,
                    src,
                    errs: e,
                };
                let shapes = f.state_shapes.unwrap_or_default();
                let key = |s: &StateShape| s.name.clone();
                merge_named(
                    &mut ctx,
                    &mut out.state_shapes,
                    shapes,
                    "shape",
                    key,
                    field("name"),
                );
                let templates = f.state_templates.unwrap_or_default();
                let key = |t: &StateTemplate| t.name.clone();
                let dst = &mut out.state_templates;
                merge_named(&mut ctx, dst, templates, "template", key, field("name"));
            }),
            "providers" => {
                read_kind::<ProvidersFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                    check_id_shapes(&f.providers, src, e);
                    let key = |p: &ProviderDecl| p.name.clone();
                    let mut ctx = MergeContext {
                        sites,
                        src,
                        errs: e,
                    };
                    merge_named(
                        &mut ctx,
                        &mut out.providers,
                        f.providers,
                        "provider",
                        key,
                        field("name"),
                    );
                });
            }
            // One operation of one service; located by its `operation:`.
            "bridge" => read_kind::<BridgeFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                let key = |b: &BridgeCapability| format!("{}.{}", b.service, b.operation);
                let at = |src: &Source, id: &str, n: usize| {
                    let op = id.rsplit_once('.').map_or(id, |(_, op)| op);
                    field_value_at(src.text, "operation", op, n)
                };
                let mut ctx = MergeContext {
                    sites,
                    src,
                    errs: e,
                };
                merge_named(&mut ctx, &mut out.bridge, f.bridge, "bridge", key, at);
            }),
            "defs" => read_kind::<DefsFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                for d in &f.defs {
                    let at = field_value_at(src.text, "name", &d.name, 0);
                    check_name(crate::ident::ident_fault("def", &d.name, "@"), at, src, e);
                    for param in &d.params {
                        let what = format!("def `{}` param", d.name);
                        let at = field_value_at(src.text, "name", &param.name, 0);
                        check_name(
                            crate::ident::ident_fault(&what, &param.name, ""),
                            at,
                            src,
                            e,
                        );
                    }
                }
                let key = |d: &DefDecl| d.name.clone();
                let mut ctx = MergeContext {
                    sites,
                    src,
                    errs: e,
                };
                merge_named(&mut ctx, &mut out.defs, f.defs, "def", key, field("name"));
            }),
            "enums" => read_kind::<EnumsFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                let mut reported = std::collections::BTreeSet::new();
                for (name, decl) in &f.enums {
                    let at = key_offset(src.text, &["enums", name]);
                    check_name(crate::ident::name_fault("enum", name), at, src, e);
                    for member in decl.members() {
                        if !crate::ident::is_name(member) && reported.insert(member.as_str()) {
                            let at = at.and_then(|from| word_offset(src.text, from, member));
                            check_name(crate::ident::name_fault("enum member", member), at, src, e);
                        }
                    }
                }
                let items = f.enums.into_iter().map(|(k, v)| (k, v.into_domain()));
                let mut ctx = MergeContext {
                    sites,
                    src,
                    errs: e,
                };
                merge_keyed(&mut ctx, &mut out.enums, items, "enum", keyed("enums"));
            }),
            "frontmatter" => {
                read_kind::<FrontmatterFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                    let items = f.frontmatter.into_iter().map(|d| (d.key, d.schema));
                    let mut ctx = MergeContext {
                        sites,
                        src,
                        errs: e,
                    };
                    merge_keyed(
                        &mut ctx,
                        &mut out.frontmatter,
                        items,
                        "frontmatter",
                        field("key"),
                    );
                });
            }
            "docs" => read_docs(&path, sink, &mut out.docs),
            // Anchored at the INDIVIDUAL declaration file `read_kind` just
            // parsed `f` from, not the export dir `path` names — the same
            // anchor `LoadError::Parse` already uses for a sibling failure in
            // the same file (plugin §7 fix, defect 2).
            "assetKinds" => {
                read_kind::<AssetKindsFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                    check_asset_segment_types(&f.asset_kinds, &src.file.display().to_string(), e);
                    let key = |k: &AssetKindDecl| k.kind.clone();
                    let dst = &mut out.asset_kinds;
                    let mut ctx = MergeContext {
                        sites,
                        src,
                        errs: e,
                    };
                    merge_named(
                        &mut ctx,
                        dst,
                        f.asset_kinds,
                        "assetKind",
                        key,
                        field("kind"),
                    );
                });
            }
            "events" => read_kind::<EventsFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                for ev in &f.events {
                    let at = field_value_at(src.text, "name", &ev.name, 0);
                    check_name(crate::ident::name_fault("event", &ev.name), at, src, e);
                }
                let key = |ev: &EventDecl| ev.name.clone();
                let mut ctx = MergeContext {
                    sites,
                    src,
                    errs: e,
                };
                merge_named(
                    &mut ctx,
                    &mut out.events,
                    f.events,
                    "event",
                    key,
                    field("name"),
                );
            }),
            "stampAttrs" => {
                read_kind::<StampAttrsFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                    merge_stamp_attrs(&mut out.stamp_attrs, f.stamp_attrs, src, e);
                });
            }
            "rewardKinds" => {
                read_kind::<RewardKindsFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                    let decls: Vec<RewardKindDecl> = f
                        .reward_kinds
                        .into_iter()
                        .map(|(name, body)| RewardKindDecl {
                            name,
                            target: body.target,
                            attrs: body.attrs,
                            credits: body.credits,
                            effects: body.effects,
                        })
                        .collect();
                    // 0.52.0 §7.1: a kind attribute no `<reward>` could author
                    // is this file's fault, at its `attrs:` entry; 0.50.0 §5.1,
                    // 0.52.0 §7.3: so is an effect a `<reward>` cannot bind, at
                    // the effect's line.
                    for rk in &decls {
                        for (j, me) in crate::validate::validate_reward_attrs(rk) {
                            use crate::yaml_text::YamlStep;
                            let steps = [
                                YamlStep::Key("rewardKinds"),
                                YamlStep::Key(rk.name.as_str()),
                                YamlStep::Key("attrs"),
                                YamlStep::Item(j),
                            ];
                            let at = crate::yaml_text::yaml_span(src.text, &steps)
                                .map(|s| s.byte_start)
                                .or_else(|| {
                                    key_offset(src.text, &["rewardKinds", rk.name.as_str()])
                                })
                                .map(|o| crate::yaml_text::line_col(src.text, o));
                            e.push(LoadError::Parse {
                                file: src.file.display().to_string(),
                                at,
                                msg: me.message(),
                            });
                        }
                        for me in crate::validate::validate_reward_effects(rk) {
                            e.push(LoadError::Parse {
                                file: src.file.display().to_string(),
                                at: reward_effect_line(src.text, &rk.name, &me.message()),
                                msg: me.message(),
                            });
                        }
                    }
                    let key = |r: &RewardKindDecl| r.name.clone();
                    let at = keyed("rewardKinds");
                    let mut ctx = MergeContext {
                        sites,
                        src,
                        errs: e,
                    };
                    merge_named(
                        &mut ctx,
                        &mut out.reward_kinds,
                        decls,
                        "rewardKind",
                        key,
                        at,
                    );
                });
            }
            "occasions" => {
                read_kind::<OccasionsFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                    for name in f.occasions.keys() {
                        let at = key_offset(src.text, &["occasions", name]);
                        check_name(crate::ident::name_fault("occasion", name), at, src, e);
                    }
                    check_occasion_members(&f.occasions, src.file, src.text, e);
                    check_gate_types(src.text, src.file, e);
                    let decls: Vec<OccasionDecl> = f
                        .occasions
                        .into_iter()
                        .map(|(name, body)| OccasionDecl {
                            name,
                            select: body.select,
                            target: body.target,
                            description: body.description,
                            judge: body.judge,
                            raised_when: body.raised_when,
                            payload: body.payload,
                            outside_run: body.outside_run,
                            raised_by: body.raised_by,
                        })
                        .collect();
                    let key = |o: &OccasionDecl| o.name.clone();
                    let at = keyed("occasions");
                    let mut ctx = MergeContext {
                        sites,
                        src,
                        errs: e,
                    };
                    merge_named(&mut ctx, &mut out.occasions, decls, "occasion", key, at);
                });
            }
            "lints" => read_kind::<LintsFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                let key = |r: &crate::lint::LintRuleDecl| r.id.clone();
                let mut ctx = MergeContext {
                    sites,
                    src,
                    errs: e,
                };
                merge_named(&mut ctx, &mut out.lints, f.lints, "lint", key, field("id"));
            }),
            "cast" => read_kind::<CastFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                let decls: Vec<CastMember> = f
                    .cast
                    .into_iter()
                    .map(|(id, body)| body.into_member(id))
                    .collect();
                let key = |c: &CastMember| c.id.clone();
                let mut ctx = MergeContext {
                    sites,
                    src,
                    errs: e,
                };
                merge_named(&mut ctx, &mut out.cast, decls, "cast", key, keyed("cast"));
            }),
            "hostTokens" => {
                read_kind::<HostTokensFile, _>(dir, &path, sink, &mut errs, |f, src, e| {
                    for name in f.host_tokens.keys() {
                        // The empty key is written quoted; its quoted spelling
                        // is looked up as the key itself.
                        let at = if name.is_empty() {
                            key_offset(src.text, &["hostTokens", "\"\""])
                                .or_else(|| key_offset(src.text, &["hostTokens", "''"]))
                        } else {
                            key_offset(src.text, &["hostTokens", name])
                        };
                        check_name(host_token_fault(name), at, src, e);
                    }
                    let items = f
                        .host_tokens
                        .into_iter()
                        .filter(|(name, _)| crate::ident::is_ident(name))
                        .map(|(name, body)| (name, body.ty));
                    let mut ctx = MergeContext {
                        sites,
                        src,
                        errs: e,
                    };
                    merge_keyed(
                        &mut ctx,
                        &mut out.host_tokens,
                        items,
                        "hostToken",
                        keyed("hostTokens"),
                    );
                });
            }
            _ => unreachable!("every EXPORT_KINDS entry has an arm"),
        }
    }

    drop_invalid(dir, &mut out, &errs);
    if errs.iter().all(|e| {
        matches!(
            e,
            LoadError::DuplicateId { .. }
                | LoadError::TypeNumber { .. }
                | LoadError::BridgeNoResultWrite { .. }
        )
    }) {
        Ok((out, errs))
    } else {
        Err((Some(out.manifest.id), errs))
    }
}

/// 0.41.0 §3.2: move each export entry a `type: number` sits in — and each
/// entry of this package that references one (a directive calling an
/// invalid bridge or declaring an invalid shape, a template of an invalid
/// shape) — out of the loaded lists into [`LoadedPlugin::invalid`], so the
/// package's valid entries still assemble.
fn drop_invalid(dir: &Path, out: &mut LoadedPlugin, errs: &[LoadError]) {
    use crate::snapshot::InvalidDecl;
    let base = dir.parent().unwrap_or(dir);
    for e in errs {
        let LoadError::TypeNumber {
            entry: Some((kind, name)),
            ..
        } = e
        else {
            continue;
        };
        if out.invalid.iter().any(|((k, n), _)| k == kind && n == name) {
            continue;
        }
        out.invalid.push((
            (kind, name.clone()),
            InvalidDecl {
                cause: name.clone(),
                code: crate::types::E_TYPE_NUMBER.to_string(),
                site: e.site_in(base),
                seen: Vec::new(),
            },
        ));
    }
    if out.invalid.is_empty() {
        return;
    }
    let find = |invalid: &[((&'static str, String), InvalidDecl)], kind: &str, name: &str| {
        invalid
            .iter()
            .find(|((k, n), _)| *k == kind && n == name)
            .map(|(_, d)| d.clone())
    };
    let mut dependants = Vec::new();
    for d in &out.directives {
        if find(&out.invalid, "directive", &d.name).is_some() {
            continue;
        }
        let bridge = d.bridge.as_ref().and_then(|b| {
            find(
                &out.invalid,
                "bridge",
                &format!("{}.{}", b.service, b.operation),
            )
        });
        let shape = || {
            d.state
                .iter()
                .flat_map(|s| &s.declares)
                .find_map(|slot| find(&out.invalid, "shape", &slot.shape))
        };
        if let Some(cause) = bridge.or_else(shape) {
            dependants.push((("directive", d.name.clone()), cause));
        }
    }
    for t in &out.state_templates {
        if let Some(cause) = find(&out.invalid, "shape", &t.shape) {
            dependants.push((("template", t.name.clone()), cause));
        }
    }
    out.invalid.extend(dependants);
    let invalid = &out.invalid;
    let gone = |kind: &str, name: &str| invalid.iter().any(|((k, n), _)| *k == kind && n == name);
    out.directives.retain(|d| !gone("directive", &d.name));
    out.state_shapes.retain(|s| !gone("shape", &s.name));
    out.state_templates.retain(|t| !gone("template", &t.name));
    out.bridge
        .retain(|b| !gone("bridge", &format!("{}.{}", b.service, b.operation)));
    out.defs.retain(|d| !gone("def", &d.name));
    out.occasions.retain(|o| !gone("occasion", &o.name));
    // One name may have several (disjoint) stamp entries: each is dropped by
    // its own identity, so a sibling entry of the name still loads.
    out.stamp_attrs
        .retain(|a| !gone("stampAttr", &a.identity()));
    out.reward_kinds.retain(|r| !gone("rewardKind", &r.name));
    out.asset_kinds.retain(|a| !gone("assetKind", &a.kind));
    out.frontmatter.retain(|key, _| !gone("frontmatter", key));
}
