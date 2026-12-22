//! Directive/attr/enum/providerRef validation against the CapabilitySnapshot
//! (dsl §7.2, plugin §8).
//!
//! `check_directive` resolves a directive's tag against the snapshot, then
//! validates each supplied attribute against its declared `AttrDecl` and reports
//! missing required attributes. Diagnostics carry accurate spans
//! (`directive.span` for the tag, `attr.span` for the attr key, `attr.value_span`
//! for the value) and sit at `Layer::Staging`.
//!
//! ## Snapshot-API degradation
//! - **Inactive-plugin fix-it (plugin §11.2):** when the resolved
//!   [`CapabilitySnapshot`] exposes an installed-but-inactive tag index
//!   (`snapshot.inactive`, tag → owning plugin id), an unknown tag present
//!   there yields `E-UNKNOWN-DIRECTIVE` carrying an "activate plugin" fix-it
//!   naming the plugin. A truly-unknown tag still emits the plain error with
//!   no fix-it.
//! - **`EnumFromOption` owner (plugin §7):** a [`DirectiveDecl`] does not record
//!   which plugin declared it, so we cannot scope the option lookup to the
//!   owning plugin. We best-effort resolve the option's effective value — the
//!   profile's, else the manifest's declared default (0.41.1 §3.4) — across
//!   all resolved plugins; if none resolves that option to a string list we
//!   skip the membership check rather than emit a false `E-BAD-ENUM`.

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::asset::{self, AssetIssue, DecomposeError};
use lute_manifest::provider::{IdStatus, ProviderSet};
use lute_manifest::schema::AttrDecl;
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_manifest::stamps::{StampAttrDecl, StampSurface};
use lute_manifest::types::{type_accepts, Literal, Type};
use lute_syntax::ast::{Attr, AttrValue, Directive};

use crate::ctx::Ctx;

/// `E-AT-CONTEXT`: the timeline-position key `at` on a directive OUTSIDE a
/// `<track>` clip (dsl §7.5). `at` is reserved to staging directives inside a
/// `<track>`; the parser strips it from track clips, so any `at` still present
/// on a directive reaching [`check_directive`] is a non-track use — a dedicated
/// diagnostic, never an `E-UNKNOWN-ATTR` fallthrough.
pub const E_AT_CONTEXT: &str = "E-AT-CONTEXT";

/// `Some(E-AT-CONTEXT)` when `dir` carries the reserved timeline-position key
/// `at` (dsl §7.5). `at` is valid only on a staging directive INSIDE a `<track>`;
/// the parser strips it from track clips, so any `at` still present on a
/// directive-form node — a plain `::directive` OR a reserved `::use` — is a
/// non-track use. Callers ([`check_directive`] and `check_use`) push this so
/// `at` never falls through to `E-UNKNOWN-ATTR` / `E-COMPONENT-ARG`.
pub fn at_context(dir: &Directive) -> Option<Diagnostic> {
    dir.attrs.iter().any(|a| a.key == "at").then(|| {
        diag(
            E_AT_CONTEXT,
            Severity::Error,
            format!(
                "`at` is valid only on a <track> clip; `::{}` here is not a timeline clip (dsl §7.5)",
                dir.tag
            ),
            dir.span,
        )
    })
}

/// `E-UNKNOWN-DIRECTIVE` for `::greet{…}` where `greet` is an imported
/// component (round-6 T3-7): a component is played with `::use`, never
/// called by its own name, so the message names that form. The caller
/// recognizes the case (a tag no snapshot declares that the `components:`
/// table holds) before the ordinary unknown-directive check.
pub fn component_as_directive(dir: &Directive) -> Diagnostic {
    let args = if dir.attrs.is_empty() { "" } else { " …" };
    diag(
        "E-UNKNOWN-DIRECTIVE",
        Severity::Error,
        format!(
            "unknown directive `::{tag}` — `{tag}` is a component: play it with \
             `::use{{component=\"{tag}\"{args}}}`, passing its params as the other attributes",
            tag = dir.tag
        ),
        dir.span,
    )
}

/// Validate a single directive against the resolved capability snapshot
/// (dsl §7.2, plugin §8). Returns every diagnostic the directive produces; an
/// empty vec means the directive and all its attributes are well-formed.
///
/// `domains` is the FULL merged domain vocabulary (data-catalog foundation
/// A4) — `snapshot.domains` (A2 baseline) UNION project-authored domains from
/// schema imports (A3's `schema_import::merge_domains`) — computed ONCE by
/// the caller and threaded by reference so `Type::Domain(name)` attrs resolve
/// without recomputing the union per attribute.
///
/// `ctx` carries the document's relational vocabulary: a directive's declared
/// fact effects (dsl 0.27.0 §4) are judged against it at each call.
pub fn check_directive(
    dir: &Directive,
    snapshot: &CapabilitySnapshot,
    providers: &ProviderSet,
    domains: &BTreeMap<String, Domain>,
    ctx: &Ctx<'_>,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();

    let Some(decl) = snapshot.directive(&dir.tag) else {
        // dsl 0.37.0 §4: an old core tag names its new spelling, even where a
        // nearest-name suggestion would also be available.
        if let Some(d) = crate::renames::renamed_directive_diag(dir, snapshot) {
            diags.push(d);
            return diags;
        }
        // 0.41.0 §3.2: a tag whose declaration is invalid — or, with an
        // active plugin that failed to load, any tag no plugin declares — is
        // attributed to that declaration, not reported unknown.
        let cause = crate::depends::invalid(snapshot, "directive", &dir.tag).or_else(|| {
            (!snapshot.inactive.contains_key(&dir.tag))
                .then(|| crate::depends::directive_cause(snapshot, &dir.tag))
                .flatten()
        });
        if let Some(cause) = cause {
            diags.push(crate::depends::depends_diag(
                &format!("::{}", dir.tag),
                cause,
                dir.span,
                Layer::Staging,
            ));
            return diags;
        }
        // plugin §11.2: an installed-but-inactive tag is a diagnostic WITH a
        // fix-it (naming the plugin to activate), never silently accepted; a
        // truly-unknown tag still yields the plain staging-layer error.
        let mut fixits = Vec::new();
        if let Some(plugin) = snapshot.inactive.get(&dir.tag) {
            fixits.push(lute_core_span::Fixit {
                title: format!(
                    "activate plugin `{plugin}` (add it to your profile or the scene `plugins:` block)"
                ),
                kind: "quickfix".to_string(),
                // Advisory: no auto-applicable text edit (activation is a manual
                // profile/scene change), so a mid confidence.
                edit: Vec::new(),
                confidence: 50,
            });
        }
        // Round-6 T3-60: a misspelled or foreign directive (`::goto`/
        // `::divert`, a sibling of `::jump`) names the directive it stands
        // for. An inactive plugin tag is named by its fix-it instead.
        let hint = if fixits.is_empty() {
            let known = snapshot
                .directives
                .keys()
                .map(String::as_str)
                .chain(["use", "accept", "set", "assert", "retract"]);
            match lute_manifest::suggest::nearest(&dir.tag, known, 2) {
                Some(lute_manifest::core::JUMP_DIRECTIVE) => {
                    " — did you mean `::jump{to=\"…\"}`? It jumps forward to a `::label{name=\"…\"}`"
                        .to_string()
                }
                Some(near) => format!(" — did you mean `::{near}`?"),
                None => String::new(),
            }
        } else {
            String::new()
        };
        diags.push(Diagnostic {
            code: "E-UNKNOWN-DIRECTIVE".to_string(),
            severity: Severity::Error,
            message: format!("unknown directive `::{}`{hint}", dir.tag),
            evidence: None,
            span: dir.span,
            layer: Layer::Staging,
            fixits,
            provenance: None,
            covered: Vec::new(),
            related: Vec::new(),
        });
        return diags;
    };

    // E-AT-CONTEXT (dsl §7.5): reserved `at` outside a <track> clip. Shared with
    // `check_use` so it fires for EVERY directive-form node (::directive AND
    // ::use); track clips have `at` stripped by the parser, so they never trip
    // it. Emitted here so it never falls through to E-UNKNOWN-ATTR below.
    if let Some(d) = at_context(dir) {
        diags.push(d);
    }

    // #33 / T1.4: the owning construct as the AUTHOR wrote it. The shared attr
    // checkers take an already-rendered owner precisely so a content line does
    // not inherit the directive sigil (`crate::content_line`).
    let owner = format!("::{}", dir.tag);
    // The directive as a stamp surface (0.50.0 §3.3); built only when a
    // plugin declares stamps, so a stamp-less project allocates nothing.
    let surface =
        (!snapshot.stamp_attrs.is_empty()).then(|| StampSurface::Directive(dir.tag.clone()));
    let stamp = |key: &str| {
        surface
            .as_ref()
            .and_then(|s| snapshot.stamp_attrs.get(s, key))
    };

    // Per-attribute validation.
    for attr in &dir.attrs {
        // `at` is handled above (E-AT-CONTEXT); never E-UNKNOWN-ATTR here.
        if attr.key == "at" {
            continue;
        }

        // dsl 0.10.0 §10.1: the two cross-cutting TIME attrs carry a resolution
        // limit that their `Type::Double` typing does not express. Checked here,
        // before the decl lookup, so a directive that DECLARES `duration`
        // (core camera/video) and one that relies on `universal_timing_decl`
        // are held to the same limit. Plugins are FORBIDDEN from declaring
        // these names (assembly-time E-PLUGIN-RESERVED-NAME, plugin §10), so
        // `duration` and `delay` are always time magnitudes here and never
        // a plugin's own unrelated attribute.
        //
        // Additive: `check_attr_value` still runs below and still reports
        // `E-ATTR-TYPE` for a non-number, so a value that is neither loses
        // nothing.
        if matches!(attr.key.as_str(), "duration" | "delay")
            && !lute_manifest::core::UNSTAMPED_DIRECTIVES.contains(&dir.tag.as_str())
        {
            if let AttrValue::Str(raw) = &attr.value {
                if crate::time::parse_time_ms(raw) == crate::time::TimeParse::TooFine {
                    diags.push(crate::timeline::time_resolution_diag(
                        &format!("`{}` of `::{}`", attr.key, dir.tag),
                        raw,
                        attr.value_span,
                    ));
                }
            }
        }
        let Some(adecl) = decl.attrs.iter().find(|a| a.name == attr.key) else {
            // 0.51.0 §5.2: a directive with a `text` attribute takes the
            // identity attribute `code`, as a content line does — a quoted
            // string, matched before any stamp of that name.
            if attr.key == lute_manifest::schema::DIRECTIVE_TEXT_CODE_ATTR && decl.has_text_attr() {
                if matches!(attr.value, AttrValue::Str(_)) {
                    diags.extend(crate::content_line::reserved_code(attr, Layer::Staging));
                } else {
                    diags.push(diag(
                        "E-ATTR-TYPE",
                        Severity::Error,
                        format!(
                            "`code` of `{owner}` is the localization identity of its `text` \
                             attributes, written as a quoted string (`code=\"0010\"`)"
                        ),
                        attr.value_span,
                    ));
                }
                continue;
            }
            // 0.49.0 §4.1: a directive with no stamp carrier
            // (`UNSTAMPED_DIRECTIVES`) would drop a core timing key or a
            // plugin stamp, so both are refused before the two fallbacks
            // below admit them on every other directive.
            if let Some(message) = unstamped_attr_message(&dir.tag, &attr.key, snapshot) {
                diags.push(diag("E-UNKNOWN-ATTR", Severity::Error, message, attr.span));
                continue;
            }
            // dsl §7.5: `duration`/`delay`/`wait` are cross-cutting reserved
            // timing keys valid on any other directive (core or plugin) even
            // when its own schema does not declare them -- plugins are in fact
            // FORBIDDEN from declaring them (assembly-time
            // E-PLUGIN-RESERVED-NAME, plugin §10). Type-check the undeclared
            // use exactly like a directive that DID declare it would, via a
            // synthetic decl, so it never falls through to E-UNKNOWN-ATTR. A
            // directive that DOES declare one of these (core camera/video)
            // never reaches this branch -- the `find` above already matched.
            if let Some(universal) = universal_timing_decl(&attr.key) {
                check_attr_value(
                    &owner, &universal, attr, snapshot, providers, domains, &mut diags,
                );
                continue;
            }
            // plugin §14.1: a plugin stamp admissible on this directive — a
            // cross-cutting one on every directive, a scoped one on the
            // directives its `on:` names (0.50.0 §3.4). Resolution order is
            // strict: the directive's OWN `AttrDecl`s win (the `find` above),
            // then this, then `E-UNKNOWN-ATTR`. Value typing runs through the
            // exact same `check_attr_value` path a declared directive attr
            // uses, so `E-ATTR-TYPE`/`E-BAD-ENUM` behave identically on both
            // surfaces.
            if let Some(sdecl) = stamp(&attr.key) {
                check_attr_value(
                    &owner, sdecl, attr, snapshot, providers, domains, &mut diags,
                );
                continue;
            }
            // dsl 0.37.0 §4: a renamed or removed core attribute names its
            // replacement instead of a spelling neighbour.
            if let Some(d) = crate::renames::attr_diag(&dir.tag, attr, snapshot) {
                diags.push(d);
                continue;
            }
            let elsewhere = surface
                .as_ref()
                .map(|s| snapshot.stamp_attrs.scoped_elsewhere(s, &attr.key))
                .unwrap_or_default();
            diags.push(diag(
                "E-UNKNOWN-ATTR",
                Severity::Error,
                if dir.tag == lute_manifest::core::CLEAR_DIRECTIVE {
                    clear_attr_message(&attr.key)
                } else if !elsewhere.is_empty() {
                    scoped_elsewhere_message(&format!("`::{}`", dir.tag), &attr.key, &elsewhere)
                } else {
                    let near = lute_manifest::suggest::did_you_mean(
                        &attr.key,
                        decl.attrs.iter().map(|a| a.name.as_str()),
                    );
                    // No near name: list the directive's own attributes, as
                    // `E-UNKNOWN-ATTR` on an element does.
                    let listed = if !near.is_empty() {
                        String::new()
                    } else if decl.attrs.is_empty() {
                        "; it takes no attributes".to_string()
                    } else {
                        let names: Vec<String> =
                            decl.attrs.iter().map(|a| format!("`{}`", a.name)).collect();
                        format!("; its attributes are {}", names.join(", "))
                    };
                    // 0.51.0 §5.2: `code` is admitted only beside `text`.
                    let why = if attr.key == lute_manifest::schema::DIRECTIVE_TEXT_CODE_ATTR {
                        format!(
                            "; `code` is the localization identity of a directive with a \
                             `text` attribute, and `::{}` declares none",
                            dir.tag
                        )
                    } else {
                        String::new()
                    };
                    format!(
                        "`::{}` has no attribute `{}`{near}{listed}{why}",
                        dir.tag, attr.key
                    )
                },
                attr.span,
            ));
            continue;
        };
        // dsl 0.28.0 §3: `attr=occasion.target` on a member-typed attribute
        // passes the member the enclosing kind or `for=` beat runs for —
        // judged as that literal for each member.
        if crate::target_writes::is_target_value(&attr.value)
            && matches!(
                adecl.ty,
                Type::Entity(_) | Type::Domain(_) | Type::Enum(_) | Type::EnumFromOption(_)
            )
        {
            diags.extend(crate::target_writes::per_member(
                ctx,
                attr.value_span,
                |m| {
                    let mut ds = Vec::new();
                    let member = Attr {
                        value: AttrValue::Str(m.to_string()),
                        ..attr.clone()
                    };
                    check_attr_value(
                        &owner, adecl, &member, snapshot, providers, domains, &mut ds,
                    );
                    ds
                },
            ));
            continue;
        }
        check_attr_value(
            &owner, adecl, attr, snapshot, providers, domains, &mut diags,
        );
    }

    // dsl 0.41.0 §5.5: an omitted attribute with a declared `default` is
    // shipped as that value, so the default is judged here exactly like an
    // authored value, in this document's resolved vocabulary — membership of
    // an `enumFromOption` / `providerRef` / `domain` / `entity` / `assetKind`
    // default depends on the project, so assembly could only check its shape.
    for adecl in &decl.attrs {
        let Some(default) = adecl.default.as_ref() else {
            continue;
        };
        // A key the snapshot admits on this directive (a stamp of that
        // name) is not the attribute's old spelling (spec 0.53.0 §4.1).
        let present = dir.attrs.iter().any(|a| {
            a.key == adecl.name
                || crate::renames::renamed_attr(&dir.tag, &a.key, snapshot)
                    == Some(adecl.name.as_str())
        });
        let Some(value) = default_attr_value(default).filter(|_| !present) else {
            continue;
        };
        let filled = Attr {
            key: adecl.name.clone(),
            value,
            value_span: dir.span,
            span: dir.span,
        };
        let mut ds = Vec::new();
        check_attr_value(
            &owner, adecl, &filled, snapshot, providers, domains, &mut ds,
        );
        diags.extend(ds.into_iter().map(|mut d| {
            d.message.push_str(&format!(
                " — this is the declared `default:` of `{}`, used because the call omits it",
                adecl.name
            ));
            d
        }));
    }

    // Missing required attributes (dsl §7.2). A required key written under
    // its renamed old spelling already drew `E-RENAMED-ATTR`.
    for adecl in decl.attrs.iter().filter(|a| a.required) {
        let renamed_present = dir.attrs.iter().any(|a| {
            crate::renames::renamed_attr(&dir.tag, &a.key, snapshot) == Some(adecl.name.as_str())
        });
        if !renamed_present && !dir.attrs.iter().any(|a| a.key == adecl.name) {
            diags.push(diag(
                "E-MISSING-ATTR",
                Severity::Error,
                format!("`::{}` requires attribute `{}`", dir.tag, adecl.name),
                dir.span,
            ));
        }
    }
    // 0.50.0 §3.4: a stamp declared `required` on this directive (only a
    // scoped one can be, §3.2) must be authored. A stamp is never injected,
    // so a declared `default:` does not count.
    if let Some(surface) = &surface {
        for sdecl in snapshot
            .stamp_attrs
            .for_surface(surface)
            .filter(|s| s.decl.required)
        {
            if !dir.attrs.iter().any(|a| a.key == sdecl.decl.name) {
                diags.push(diag(
                    "E-MISSING-ATTR",
                    Severity::Error,
                    format!(
                        "`::{}` requires attribute `{}` (a stamp of `{}`)",
                        dir.tag, sdecl.decl.name, sdecl.plugin
                    ),
                    dir.span,
                ));
            }
        }
    }
    // dsl 0.37.0 §3.3: a camera move needs something to do.
    diags.extend(crate::renames::camera_empty(dir));
    // dsl 0.27.0 §4: the facts the call's declared `effects.asserts` /
    // `retracts` write, judged like an `::assert` / `::retract` of them.
    if decl
        .effects
        .as_ref()
        .is_some_and(lute_manifest::schema::DirectiveEffects::has_facts)
    {
        diags.extend(crate::directive_facts::check_call(dir, decl, domains, ctx));
    }
    // dsl 0.28.0 (T1-18): the state its declared `effects.writes` write,
    // judged like a `::set` target.
    diags.extend(crate::directive_facts::check_call_writes(dir, decl, ctx));

    diags
}

/// dsl §7.5: the cross-cutting timing keys every directive with a stamp
/// carrier takes without declaring them (all but
/// [`lute_manifest::core::UNSTAMPED_DIRECTIVES`], 0.49.0 §4.1) —
/// `duration`/`delay` are `double`, `wait` is `bool` (dsl §11.3). Plugins
/// may not declare them. A content line takes `wait` only (0.49.0 §4.2).
pub const UNIVERSAL_TIMING_ATTRS: &[(&str, Type)] = &[
    ("duration", Type::Double),
    ("delay", Type::Double),
    ("wait", Type::Bool),
];

/// 0.49.0 §4.1: the `E-UNKNOWN-ATTR` message for a core timing key
/// ([`UNIVERSAL_TIMING_ATTRS`]) or a plugin `stampAttrs` attribute on a
/// directive with no stamp carrier
/// ([`lute_manifest::core::UNSTAMPED_DIRECTIVES`]). `None` for any other
/// directive or key.
fn unstamped_attr_message(tag: &str, key: &str, snapshot: &CapabilitySnapshot) -> Option<String> {
    use lute_manifest::core::{CLEAR_DIRECTIVE, JUMP_DIRECTIVE, LABEL_DIRECTIVE};
    let carried = UNIVERSAL_TIMING_ATTRS.iter().any(|(name, _)| *name == key)
        || snapshot.stamp_attrs.contains(key);
    if !carried || !lute_manifest::core::UNSTAMPED_DIRECTIVES.contains(&tag) {
        return None;
    }
    Some(match tag {
        JUMP_DIRECTIVE => format!(
            "`::jump` does not carry `{key}`: it compiles to a `jump` record that has no stamp — \
             put the attribute on the line or directive before it"
        ),
        LABEL_DIRECTIVE => format!(
            "`::label` does not carry `{key}`: it compiles to no record — put the attribute on \
             the line or directive after it"
        ),
        CLEAR_DIRECTIVE => clear_attr_message(key),
        _ => format!("`::{tag}` does not carry `{key}`: it compiles to no stamped record"),
    })
}

/// `E-UNKNOWN-ATTR` on `::clear` (dsl 0.24.0 §4), for every attribute,
/// timing keys and plugin stamps included (0.49.0 §4.1): it emits no record of
/// its own, and its exits exist only for characters on stage.
fn clear_attr_message(key: &str) -> String {
    format!(
        "`::clear` has no attribute `{key}` — it takes no attributes; every character on stage \
         exits with its own exit (dsl 0.24.0 §4)"
    )
}

/// 0.50.0 §3.4: the `E-UNKNOWN-ATTR` message for a stamp `key` written on a
/// surface its `on:` does not name — `elsewhere`, the scoped declarations of
/// `key` ([`lute_manifest::stamps::StampAttrs::scoped_elsewhere`]) — naming
/// where it applies instead of listing the surface's attributes. `owner` is
/// the surface as the sentence's subject (`` `::bg` ``, `a content line`).
pub(crate) fn scoped_elsewhere_message(
    owner: &str,
    key: &str,
    elsewhere: &[&StampAttrDecl],
) -> String {
    let mut by_plugin: BTreeMap<&str, Vec<&StampSurface>> = BTreeMap::new();
    for sdecl in elsewhere {
        by_plugin
            .entry(sdecl.plugin.as_str())
            .or_default()
            .extend(sdecl.on.iter().flatten());
    }
    let parts: Vec<String> = by_plugin
        .into_iter()
        .map(|(plugin, mut surfaces)| {
            surfaces.sort();
            let surfaces: Vec<String> = surfaces.into_iter().map(StampSurface::quoted).collect();
            format!("`{plugin}` for {}", and_list(&surfaces))
        })
        .collect();
    format!(
        "{owner} has no attribute `{key}`: it is a stamp of {} only",
        parts.join(", and of ")
    )
}

/// 0.51.0 §5.2: the authored values of `dir`'s `text` attributes (quoted
/// strings in the choice-label grammar), with their attributes. A `@ref` or
/// bare value is `E-ATTR-TYPE` and has no text.
pub fn text_values<'a>(
    dir: &'a Directive,
    snapshot: &'a CapabilitySnapshot,
) -> impl Iterator<Item = (&'a Attr, &'a str)> {
    let decl = snapshot.directive(&dir.tag).filter(|d| d.has_text_attr());
    dir.attrs.iter().filter_map(move |a| {
        let text = match &a.value {
            AttrValue::Str(s) => s.as_str(),
            _ => return None,
        };
        decl?
            .text_attrs()
            .any(|t| t.name == a.key)
            .then_some((a, text))
    })
}

/// `a`, `a and b`, `a, b and c`.
pub(crate) fn and_list(items: &[String]) -> String {
    match items.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// Synthetic [`AttrDecl`] for an undeclared reserved timing key
/// ([`UNIVERSAL_TIMING_ATTRS`]), so [`check_attr_value`] type-checks an
/// undeclared `duration`/`delay`/`wait` exactly like a directive that DID
/// declare it would. Returns `None` for any other key -- callers fall
/// through to `E-UNKNOWN-ATTR` in that case. Never `required` (a directive
/// that omits it simply gets no timing behavior; the compiler already treats
/// an absent `wait` as non-blocking and an absent `duration`/`delay` as zero
/// -- dsl §11.3, §11.4).
pub(crate) fn universal_timing_decl(key: &str) -> Option<AttrDecl> {
    let (name, ty) = UNIVERSAL_TIMING_ATTRS.iter().find(|(k, _)| *k == key)?;
    Some(AttrDecl {
        name: (*name).to_string(),
        required: false,
        ty: ty.clone(),
        default: None,
        description: None,
    })
}

/// The type an undeclared timing key (`wait`/`duration`/`delay`) on `::tag`
/// holds a `@ref` value to, as a literal is held by
/// [`universal_timing_decl`] (#193): `None` for any other key, and on a
/// directive with no stamp carrier, where the key is refused outright
/// (0.49.0 §4.1). Callers consult it after the directive's own declaration.
pub(crate) fn timing_ref_decl(tag: &str, key: &str) -> Option<AttrDecl> {
    if lute_manifest::core::UNSTAMPED_DIRECTIVES.contains(&tag) {
        return None;
    }
    universal_timing_decl(key)
}

/// Where an attribute with a `@ref` value is written, for the type that
/// value is checked against (`E-REF-TYPE`, dsl §8; 0.50.0 §3.4).
#[derive(Clone, Debug)]
pub(crate) enum AttrSite<'a> {
    /// No declaration types it: a `::use` argument, `<objective>`, `<on>`.
    Untyped,
    /// A content line: its typed line attribute (`wait`, 0.49.0 §4.2).
    Line,
    /// A known directive, by tag: its own declaration, else an undeclared
    /// timing key's universal type ([`timing_ref_decl`], #193).
    Directive(&'a str),
    /// `<branch>`, `<hub>` or `<choice>`: the plugin stamp its `on:` admits
    /// there (0.50.0 §3.4).
    Element(StampSurface),
}

/// The type a `@ref` value of attribute `key` written at `site` is checked
/// against; `None` leaves the slot untyped.
pub(crate) fn attr_ref_type(
    snapshot: &CapabilitySnapshot,
    site: &AttrSite<'_>,
    key: &str,
) -> Option<Type> {
    match site {
        AttrSite::Untyped => None,
        AttrSite::Line => crate::content_line::typed_line_attr(key).map(|a| a.ty),
        AttrSite::Directive(tag) => {
            let decl = snapshot.directive(tag)?;
            decl.attrs
                .iter()
                .find(|a| a.name == key)
                .map(|a| a.ty.clone())
                // 0.51.0 §5.2: a `@ref` on `text` is `E-ATTR-TYPE` already.
                .filter(|ty| *ty != Type::Text)
                .or_else(|| timing_ref_decl(tag, key).map(|a| a.ty))
        }
        AttrSite::Element(surface) => snapshot.stamp_attrs.get(surface, key).map(|a| a.ty.clone()),
    }
}

/// A declared attr `default` as the authored attribute value it stands in
/// for. `None` for a list or map default, which no attribute spelling writes.
fn default_attr_value(default: &Literal) -> Option<AttrValue> {
    Some(AttrValue::Str(match default {
        Literal::Bool(b) => b.to_string(),
        Literal::Int(n) => n.to_string(),
        Literal::Double(n) => n.to_string(),
        Literal::Str(s) => s.clone(),
        Literal::List(_) | Literal::Map(_) => return None,
    }))
}

/// One directive of the language itself (see [`LANGUAGE_DIRECTIVES`]).
/// `syntax` is `None` for a `lute.core` directive: its attributes come from
/// its declaration in the capability snapshot.
#[derive(Clone, Copy, Debug)]
pub struct LanguageDirective {
    pub name: &'static str,
    pub syntax: Option<&'static str>,
    pub meaning: &'static str,
}

/// The built-in directives: the ones the walker recognizes by tag before any
/// capability lookup (`::set`/`::assert`/`::retract` parse to their own
/// nodes; `::use`, `::accept`, `::body` are dispatched in the walker), and
/// the `lute.core` control-flow directives every project has (`::jump`,
/// `::label`, `::end`, `::clear`, checked against their core declarations).
/// `lute context` lists exactly these.
pub const LANGUAGE_DIRECTIVES: &[LanguageDirective] = &[
    LanguageDirective {
        name: "set",
        syntax: Some("::set{ <path> = <expr> [when=\"<condition>\"] }  (also += / -=)"),
        meaning: "write a declared state path; engine-owned paths are the engine's \
                  (E-ENGINE-OWNED-WRITE)",
    },
    LanguageDirective {
        name: "assert",
        syntax: Some("::assert{ <relation>(<arg>, …) [when=\"<condition>\"] }"),
        meaning: "assert a ground fact of a declared, non-derived, non-reserved relation",
    },
    LanguageDirective {
        name: "retract",
        syntax: Some("::retract{ <relation>(<arg | _>, …) [when=\"<condition>\"] }"),
        meaning: "retract the matching facts of a declared, non-derived, non-reserved relation",
    },
    LanguageDirective {
        name: lute_syntax::ast::ACCEPT_DIRECTIVE,
        syntax: Some("::accept{quest=\"<questId>\" [at=\"nextRun\"] [when=\"<condition>\"]}"),
        meaning: "accept a quest that has no `start` condition; `at=\"nextRun\"` queues it until \
                  after the next new run",
    },
    LanguageDirective {
        name: "use",
        syntax: Some("::use{component=\"<name>\" <param>=<value> … [when=\"<condition>\"]}"),
        meaning: "expand an imported component with named arguments; a param with a default \
                  may be omitted",
    },
    LanguageDirective {
        name: crate::templates::BODY_DIRECTIVE,
        syntax: Some("::body"),
        meaning: "in a component with a `beat:` header, at the top level of its body: where a \
                  `<beat use=…>`'s own body goes",
    },
    LanguageDirective {
        name: lute_manifest::core::JUMP_DIRECTIVE,
        syntax: None,
        meaning: "jump to the `::label` named by `to` — forward, or back to an earlier label at \
                  most `max` times (only while `when` holds)",
    },
    LanguageDirective {
        name: lute_manifest::core::LABEL_DIRECTIVE,
        syntax: None,
        meaning: "name the position a `::jump{to=…}` jumps to",
    },
    LanguageDirective {
        name: lute_manifest::core::END_DIRECTIVE,
        syntax: None,
        meaning: "end this presentation here",
    },
    LanguageDirective {
        name: lute_manifest::core::CLEAR_DIRECTIVE,
        syntax: None,
        meaning: "take every character on stage off it; takes no attributes",
    },
];

/// How a checked value is named in its diagnostics (0.53.0 §6.1).
#[derive(Clone, Copy, Debug)]
pub(crate) enum ValueName<'a> {
    /// An attribute (of a directive, a content line or a frontmatter key),
    /// by its key: ``attribute `k` ``.
    Attr(&'a str),
    /// A position inside a structured plugin frontmatter value, as
    /// [`crate::meta::FrontmatterPath::position`] renders it:
    /// ``field `partner` of `talk` ``.
    Position(&'a str),
}

impl ValueName<'_> {
    /// ``attribute `k` ``, or the position.
    fn subject(self) -> String {
        match self {
            ValueName::Attr(key) => format!("attribute `{key}`"),
            ValueName::Position(position) => position.to_string(),
        }
    }

    /// `` `k` ``, or the position.
    fn bare(self) -> String {
        match self {
            ValueName::Attr(key) => format!("`{key}`"),
            ValueName::Position(position) => position.to_string(),
        }
    }
}

/// Validate one supplied attribute's value against its declared type.
///
/// A `Ref` (CEL `@expr`) value is left untyped here — CEL type/scope resolution
/// is Task 4.3's job — so only literal `Str`/`BoolTrue` values are checked.
pub(crate) fn check_attr_value(
    owner: &str,
    adecl: &AttrDecl,
    attr: &Attr,
    snapshot: &CapabilitySnapshot,
    providers: &ProviderSet,
    domains: &BTreeMap<String, Domain>,
    diags: &mut Vec<Diagnostic>,
) {
    check_value(
        owner,
        ValueName::Attr(&attr.key),
        adecl,
        attr,
        snapshot,
        providers,
        domains,
        diags,
    );
}

/// [`check_attr_value`], the value named by `name` in every message.
#[expect(
    clippy::too_many_arguments,
    reason = "check_attr_value's inputs plus how its messages name the value"
)]
pub(crate) fn check_value(
    owner: &str,
    name: ValueName<'_>,
    adecl: &AttrDecl,
    attr: &Attr,
    snapshot: &CapabilitySnapshot,
    providers: &ProviderSet,
    domains: &BTreeMap<String, Domain>,
    diags: &mut Vec<Diagnostic>,
) {
    // CEL-valued attributes are resolved in T4.3, not here — except on a
    // `text` attribute, which takes no `@ref` at all (0.51.0 §5.2).
    if matches!(attr.value, AttrValue::Ref(_)) {
        if adecl.ty == Type::Text {
            diags.push(diag(
                "E-ATTR-TYPE",
                Severity::Error,
                format!(
                    "{} of `{owner}` is localizable `text`, written as a quoted string; a \
                     `@def` value has no translation of its own",
                    name.bare()
                ),
                attr.value_span,
            ));
        }
        return;
    }

    match &adecl.ty {
        Type::Enum(members) => {
            check_enum_member(owner, name, members, attr, diags);
        }
        Type::EnumFromOption(opt) => {
            // Owning plugin/option unresolvable from the snapshot API: skip
            // rather than emit a false E-BAD-ENUM (see module docs).
            if let Some(members) = resolve_option_domain(snapshot, opt) {
                check_enum_member(owner, name, &members, attr, diags);
            }
        }
        Type::ProviderRef(provider) => {
            check_provider_ref(name, provider, attr, providers, diags);
        }
        Type::Domain(domain) => {
            check_domain_member(
                owner, name, domain, attr, domains, snapshot, providers, diags,
            );
        }
        Type::Entity(kind) => check_entity_member(owner, name, kind, attr, domains, diags),
        Type::AssetKind(kind) => check_asset_id(name, kind, attr, snapshot, providers, diags),
        ty => {
            if !literal_of(ty, &attr.value).is_some_and(|lit| type_accepts(ty, &lit)) {
                diags.push(diag(
                    "E-ATTR-TYPE",
                    Severity::Error,
                    format!("{} of `{owner}` expects {}", name.subject(), describe(ty)),
                    attr.value_span,
                ));
            }
        }
    }
}

/// Enum-membership check shared by `Type::Enum` and resolved `EnumFromOption`.
/// `owner` is the ALREADY-RENDERED owning construct — `"::actor"` for a
/// directive, `"@narrator"` for a content line. The sigil belongs to the
/// caller, never to this function: hardcoding `::` here is what made every
/// content-line enum error name a directive that does not exist (#33, T1.4).
fn check_enum_member(
    owner: &str,
    name: ValueName<'_>,
    members: &[String],
    attr: &Attr,
    diags: &mut Vec<Diagnostic>,
) {
    let ok = match &attr.value {
        AttrValue::Str(s) => members.iter().any(|m| m == s),
        // A bare-ident (`true`) is never a valid enum member.
        AttrValue::BoolTrue => false,
        AttrValue::Ref(_) => return,
    };
    if !ok {
        let got = match &attr.value {
            AttrValue::Str(s) => s.clone(),
            AttrValue::BoolTrue => "true".to_string(),
            AttrValue::Ref(_) => unreachable!(),
        };
        let hint = lute_manifest::suggest::did_you_mean(&got, members.iter().map(String::as_str));
        diags.push(diag(
            "E-BAD-ENUM",
            Severity::Error,
            format!(
                "`{got}` is not a valid value for {} of `{owner}` (expected one of: {}){hint}",
                name.bare(),
                members.join(", ")
            ),
            attr.value_span,
        ));
    }
}

/// Resolve a `providerRef` id against the pinned provider set (plugin §10):
/// `Fresh` → ok, `Stale` → `W-CATALOG-STALE` warning, `Absent` → `E-UNKNOWN-ID`.
fn check_provider_ref(
    name: ValueName<'_>,
    provider: &str,
    attr: &Attr,
    providers: &ProviderSet,
    diags: &mut Vec<Diagnostic>,
) {
    let id = match &attr.value {
        AttrValue::Str(s) => s.as_str(),
        // A bare-ident value cannot name a provider id.
        AttrValue::BoolTrue => {
            diags.push(diag(
                "E-ATTR-TYPE",
                Severity::Error,
                format!("{} expects a `{provider}` id string", name.subject()),
                attr.value_span,
            ));
            return;
        }
        AttrValue::Ref(_) => return,
    };
    match providers.contains(provider, id) {
        IdStatus::Fresh => {}
        IdStatus::Stale => diags.push(diag(
            "W-CATALOG-STALE",
            Severity::Warning,
            format!("`{id}` not found in `{provider}` catalog (snapshot is stale/offline)"),
            attr.value_span,
        )),
        IdStatus::Absent => diags.push(diag(
            "E-UNKNOWN-ID",
            Severity::Error,
            format!("`{id}` is not a known `{provider}` id"),
            attr.value_span,
        )),
    }
}

/// Resolve a `{domain: name}`-typed attr value against the FULL merged
/// domain vocabulary (data-catalog foundation A4): `domains` is
/// `snapshot.domains` (A2 — core baseline + active-plugin `enums`) UNION
/// project-authored domains lifted from schema imports (A3's
/// `schema_import::merge_domains`), computed once by the caller.
///
/// Resolution order (structurally a string per `types::type_accepts` — a
/// bare-ident `true` is a hard `E-ATTR-TYPE` before any of this runs):
/// 1. `name` resolves to a CLOSED domain (`Domain.open == false`) — that
///    domain's own membership is AUTHORITATIVE, even over a same-named
///    declared provider: reuse [`check_enum_member`] verbatim (the SAME
///    membership check `Type::Enum` uses); a non-member is `E-BAD-ENUM`.
/// 2. `name` is a declared provider (`snapshot.providers`) — provider-backed:
///    reuse [`check_provider_ref`] (id membership, not static members). This
///    covers OPEN/registry-backed entity names (A3: ids minted by the engine
///    at runtime) AND any name absent from `domains` entirely that doubles
///    as a provider reference.
/// 3. `name` resolves to an OPEN domain (`Domain{open:true}`) that is NOT a
///    provider — accept any string; NEVER closed-checked.
/// 4. else — `name` is not a known domain at all: `E-DOMAIN-UNKNOWN`.
///
/// `pub(crate)`: content-line `emotion`/`action` (data-catalog foundation A5,
/// `crate::content_line::check_content_line_attrs`) call this DIRECTLY so
/// their domain-typed values resolve through the exact SAME resolver a
/// `{domain: X}`-typed directive attr uses, rather than a bespoke second
/// membership check. `value` names the checked value in the messages.
#[expect(
    clippy::too_many_arguments,
    reason = "the domain, the value and how it is named, the merged vocabulary and catalog, and the sink"
)]
pub(crate) fn check_domain_member(
    owner: &str,
    value: ValueName<'_>,
    name: &str,
    attr: &Attr,
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
    providers: &ProviderSet,
    diags: &mut Vec<Diagnostic>,
) {
    // Structural: a domain-typed value is always a string (types.rs
    // `type_accepts`); a bare-ident `true` cannot name a domain member/id.
    if matches!(attr.value, AttrValue::BoolTrue) {
        diags.push(diag(
            "E-ATTR-TYPE",
            Severity::Error,
            format!("{} expects a `{name}` domain id string", value.subject()),
            attr.value_span,
        ));
        return;
    }
    let dom = domains.get(name);
    if let Some(dom) = dom.filter(|d| !d.open) {
        // Step 1: a CLOSED domain's own membership wins — even over a
        // same-named provider (foundation A4 order; A5 reuses this resolver
        // for content-line `emotion`/`action`).
        check_enum_member(owner, value, &dom.members, attr, diags);
    } else if snapshot.providers.contains_key(name) {
        // Step 2: provider-backed (OPEN/registry-backed entity names, or a
        // name outside `domains` entirely that is a provider reference).
        check_provider_ref(value, name, attr, providers, diags);
    } else if dom.is_some() {
        // Step 3: OPEN, non-provider domain — registry-style ids minted by
        // the engine at runtime (A3); always-accept, never closed-checked.
    } else {
        // Step 4: not a known domain at all.
        diags.push(diag(
            "E-DOMAIN-UNKNOWN",
            Severity::Error,
            format!(
                "`{name}` is not a declared domain — declare its members in an `enums:` block \
                 in this document's own frontmatter, in a project schema reached through \
                 `uses:`, or in a plugin's `enums` export before using {} (dsl 0.9.0 D-C)",
                value.bare()
            ) + &crate::renames::renamed_domain_hint(name, domains),
            attr.value_span,
        ));
    }
}

/// dsl 0.26.0 §2.5: a `{ entity: <kind> }`-typed attr value names a member of
/// the project entity kind `kind` — resolved against the same merged
/// vocabulary a `{ domain: … }` attr uses (entity kinds project into it,
/// sub-kind members included, §2.3). A non-member is `E-BAD-ENUM` with a
/// did-you-mean; an `open:` kind accepts any id (the engine mints them); a
/// kind nobody declares is `E-DOMAIN-UNKNOWN`.
fn check_entity_member(
    owner: &str,
    name: ValueName<'_>,
    kind: &str,
    attr: &Attr,
    domains: &BTreeMap<String, Domain>,
    diags: &mut Vec<Diagnostic>,
) {
    let id = match &attr.value {
        AttrValue::Str(s) => s.as_str(),
        AttrValue::BoolTrue => {
            diags.push(diag(
                "E-ATTR-TYPE",
                Severity::Error,
                format!(
                    "{} of `{owner}` expects a member of entity kind `{kind}`",
                    name.subject()
                ),
                attr.value_span,
            ));
            return;
        }
        AttrValue::Ref(_) => return,
    };
    match domains.get(kind) {
        Some(dom) if dom.open => {}
        Some(dom) if dom.members.iter().any(|m| m == id) => {}
        Some(dom) => diags.push(diag(
            "E-BAD-ENUM",
            Severity::Error,
            format!(
                "`{id}` is not a member of entity kind `{kind}` ({} of `{owner}`){}",
                name.subject(),
                crate::rel_schema::member_hint(id, &dom.members)
            ),
            attr.value_span,
        )),
        None => {
            let names: Vec<String> = domains.keys().cloned().collect();
            diags.push(diag(
                "E-DOMAIN-UNKNOWN",
                Severity::Error,
                format!(
                    "{} of `{owner}` is typed `{{ entity: {kind} }}`, but `{kind}` is \
                     not a declared entity kind — declare it under `entities:` in a project \
                     schema this document reaches through `uses:` (dsl 0.26.0 §2.5){}{}",
                    name.subject(),
                    crate::rel_schema::member_hint(kind, &names),
                    crate::renames::renamed_domain_hint(kind, domains)
                ),
                attr.value_span,
            ));
        }
    }
}

/// Validate an authored `assetId` against its declared `assetKind` (plugin §6.9,
/// precedence step-1 checker half): a `PLACEHOLDER_*` sentinel warns; a segment-
/// less query kind checks provider-existence only; a segment-bearing kind
/// decomposes + validates each segment. The engine (compose/query-from-attrs,
/// fallback resolution) is out of scope — this only validates an AUTHORED id.
fn check_asset_id(
    name: ValueName<'_>,
    kind_name: &str,
    attr: &Attr,
    snapshot: &CapabilitySnapshot,
    providers: &ProviderSet,
    diags: &mut Vec<Diagnostic>,
) {
    let id = match &attr.value {
        AttrValue::Str(s) => s.as_str(),
        AttrValue::BoolTrue => {
            diags.push(diag(
                "E-ATTR-TYPE",
                Severity::Error,
                format!("{} expects an asset id string", name.subject()),
                attr.value_span,
            ));
            return;
        }
        AttrValue::Ref(_) => return,
    };
    // §6.9: a PLACEHOLDER_* sentinel resolves to itself; surfaced as a warning.
    if asset::is_placeholder(id) {
        diags.push(diag(
            "W-ASSET-PLACEHOLDER",
            Severity::Warning,
            format!("`{id}` is a placeholder asset id (resolve before release)"),
            attr.value_span,
        ));
        return;
    }
    // Defensive: assembly should have provided the kind; if not, skip silently.
    let Some(kind) = snapshot.asset_kinds.get(kind_name) else {
        return;
    };

    if kind.segments.is_empty() {
        // pure-query kind: provider-existence only (decompose would give one
        // opaque value).
        if let Some(provider) = &kind.provider {
            match providers.contains(provider, id) {
                IdStatus::Fresh => {}
                IdStatus::Stale => diags.push(diag(
                    "W-CATALOG-STALE",
                    Severity::Warning,
                    format!("`{id}` not found in `{provider}` catalog (snapshot stale/offline)"),
                    attr.value_span,
                )),
                IdStatus::Absent => diags.push(diag(
                    "E-ASSET-UNKNOWN-ID",
                    Severity::Error,
                    format!("`{id}` is not a known `{provider}` asset"),
                    attr.value_span,
                )),
            }
        }
        return;
    }
    // segment-bearing kind: decompose then per-segment validate.
    match asset::decompose(kind, id) {
        Err(DecomposeError::Arity { expected, found }) => diags.push(diag(
            "E-ASSET-DECOMPOSE",
            Severity::Error,
            format!(
                "asset id `{id}` has {found} segment(s), expected {expected} for kind `{kind_name}`"
            ),
            attr.value_span,
        )),
        Err(DecomposeError::ConstMismatch {
            name,
            expected,
            found,
        }) => diags.push(diag(
            "E-ASSET-DECOMPOSE",
            Severity::Error,
            format!("asset id `{id}` segment `{name}` must be `{expected}`, found `{found}`"),
            attr.value_span,
        )),
        Ok(segs) => {
            for issue in asset::validate_segments(kind, &segs, providers) {
                match issue {
                    AssetIssue::StaleProviderId {
                        segment,
                        provider,
                        value,
                    } => diags.push(diag(
                        "W-CATALOG-STALE",
                        Severity::Warning,
                        format!(
                            "`{value}` not found in `{provider}` catalog (snapshot stale/offline; segment `{segment}`)"
                        ),
                        attr.value_span,
                    )),
                    AssetIssue::BadConst {
                        segment,
                        expected,
                        found,
                    } => diags.push(diag(
                        "E-ASSET-SEGMENT",
                        Severity::Error,
                        format!("segment `{segment}` must be `{expected}`, found `{found}`"),
                        attr.value_span,
                    )),
                    AssetIssue::NotEnumMember {
                        segment,
                        value,
                        members,
                    } => diags.push(diag(
                        "E-ASSET-SEGMENT",
                        Severity::Error,
                        format!(
                            "`{value}` is not a valid `{segment}` (expected one of: {})",
                            members.join(", ")
                        ),
                        attr.value_span,
                    )),
                    AssetIssue::NotNumber { segment, value } => diags.push(diag(
                        "E-ASSET-SEGMENT",
                        Severity::Error,
                        format!("segment `{segment}` expects a number, found `{value}`"),
                        attr.value_span,
                    )),
                    AssetIssue::UnknownProviderId {
                        segment,
                        provider,
                        value,
                    } => diags.push(diag(
                        "E-ASSET-SEGMENT",
                        Severity::Error,
                        format!("`{value}` is not a known `{provider}` id (segment `{segment}`)"),
                        attr.value_span,
                    )),
                }
            }
        }
    }
}

/// Best-effort resolve an `EnumFromOption` domain: the option's effective
/// value on a resolved plugin, as a string list (0.41.1 §3.4) — a profile
/// value first (the first plugin whose profile sets the option to a list),
/// otherwise, when no profile sets the option at all, the first plugin
/// manifest's `options[].default` for it. Returns `None` when neither
/// resolves the option to a string list (see module docs on the missing
/// owning-plugin API), so the membership check is skipped.
fn resolve_option_domain(snapshot: &CapabilitySnapshot, opt: &str) -> Option<Vec<String>> {
    let list = |lit: &Literal| match lit {
        Literal::List(items) => Some(items.clone()),
        _ => None,
    };
    let plugins = || snapshot.plugins.values();
    let items = if plugins().any(|p| p.options.contains_key(opt)) {
        plugins().find_map(|p| p.options.get(opt).and_then(list))
    } else {
        plugins().find_map(|p| p.option_defaults.get(opt).and_then(list))
    }?;
    let mut members = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Literal::Str(s) => members.push(s),
            // A non-string member means this isn't an enum-of-strings
            // domain; bail rather than half-resolve.
            _ => return None,
        }
    }
    Some(members)
}

/// Map a literal `AttrValue` to a `Literal` in the declared type's domain so
/// `type_accepts` can judge it. Numeric attrs arrive as strings from the parser,
/// so an `int` or `double` target parses the string; a `Bool` target accepts
/// the bare `true` ident or the strings `true`/`false`. Returns `None` when the
/// value cannot be coerced into the target's shape (a hard type error).
fn literal_of(ty: &Type, value: &AttrValue) -> Option<Literal> {
    match (ty, value) {
        (Type::Int, AttrValue::Str(s)) => s.parse::<i64>().ok().map(Literal::Int),
        (Type::Double, AttrValue::Str(s)) => s.parse::<f64>().ok().map(Literal::Double),
        (Type::Bool, AttrValue::BoolTrue) => Some(Literal::Bool(true)),
        (Type::Bool, AttrValue::Str(s)) => match s.as_str() {
            "true" => Some(Literal::Bool(true)),
            "false" => Some(Literal::Bool(false)),
            _ => None,
        },
        (_, AttrValue::Str(s)) => Some(Literal::Str(s.clone())),
        // A bare-ident `true` against a non-bool scalar is a type error.
        (_, AttrValue::BoolTrue) => None,
        (_, AttrValue::Ref(_)) => None,
    }
}

/// Human-readable name for a scalar type, for `E-ATTR-TYPE` messages.
fn describe(ty: &Type) -> &'static str {
    match ty {
        Type::Bool => "a boolean",
        Type::Int => "an integer",
        Type::Double => "a double",
        Type::Str => "a string",
        Type::Text => "localizable text, written as a quoted string",
        Type::List(_) => "a list",
        Type::Record(_) => "a record",
        Type::Map { .. } => "a map",
        Type::SlotId { .. } => "a slot id",
        Type::Enum(_) | Type::EnumFromOption(_) => "an enum value",
        Type::ProviderRef(_) => "a provider id",
        Type::Domain(_) => "a domain id",
        Type::Entity(_) => "an entity id",
        Type::AssetKind(_) => "an asset id",
        Type::NarrativeTime => "a narrative-time value",
        Type::Action => "an action",
        Type::Component => "a component",
        Type::Scalar => "text, a number or a boolean",
    }
}

/// Build a staging-layer diagnostic at `span`.
fn diag(code: &str, severity: Severity, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity,
        message,
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::Env;
    use lute_manifest::core::load_core_snapshot;
    use lute_manifest::schema::{DirectiveDecl, Lowering};
    use lute_syntax::ast::{CelKind, CelSlot};
    use std::sync::LazyLock;

    fn span() -> Span {
        Span {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        }
    }

    /// 0.41.1 §3.4: a profile that sets the option at all — even to a value
    /// that is no list — wins over every manifest default; with no profile
    /// value the first declared default is the domain; neither is a skip.
    #[test]
    fn option_domain_prefers_any_profile_value_over_defaults() {
        use lute_manifest::snapshot::ResolvedPlugin;
        let list =
            |xs: &[&str]| Literal::List(xs.iter().map(|x| Literal::Str(x.to_string())).collect());
        let plugin =
            |options: Vec<(&str, Literal)>, defaults: Vec<(&str, Literal)>| ResolvedPlugin {
                version: "0.1.0".into(),
                options: options.into_iter().map(|(k, v)| (k.into(), v)).collect(),
                option_defaults: defaults.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            };
        let mut snap = CapabilitySnapshot::default();
        snap.plugins.insert(
            "a.levels".into(),
            plugin(vec![], vec![("levels", list(&["easy", "hard"]))]),
        );
        assert_eq!(
            resolve_option_domain(&snap, "levels"),
            Some(vec!["easy".to_string(), "hard".to_string()])
        );
        assert_eq!(resolve_option_domain(&snap, "tiers"), None);

        snap.plugins.insert(
            "b.levels".into(),
            plugin(vec![("levels", list(&["hard"]))], vec![]),
        );
        assert_eq!(
            resolve_option_domain(&snap, "levels"),
            Some(vec!["hard".to_string()])
        );

        snap.plugins.insert(
            "b.levels".into(),
            plugin(vec![("levels", Literal::Bool(true))], vec![]),
        );
        assert_eq!(resolve_option_domain(&snap, "levels"), None);
    }

    fn directive(tag: &str, attrs: &[(&str, &str)]) -> Directive {
        Directive {
            tag: tag.to_string(),
            attrs: attrs
                .iter()
                .map(|(k, v)| Attr {
                    key: k.to_string(),
                    value: AttrValue::Str(v.to_string()),
                    value_span: span(),
                    span: span(),
                })
                .collect(),
            when: None,
            span: span(),
        }
    }

    /// A directive with one attr set to an arbitrary [`AttrValue`] (Str/Ref/
    /// BoolTrue), for cases the Str-only `directive()` helper cannot build.
    fn directive_with_value(tag: &str, key: &str, value: AttrValue) -> Directive {
        Directive {
            tag: tag.to_string(),
            attrs: vec![Attr {
                key: key.to_string(),
                value,
                value_span: span(),
                span: span(),
            }],
            when: None,
            span: span(),
        }
    }

    /// Core snapshot plus one plugin-shaped directive (`p`) that declares NO
    /// timing attrs at all -- standing in for a real plugin directive, which
    /// (0.2.1 §7.5 assembly enforcement, commit 791304b) is FORBIDDEN from
    /// declaring `duration`/`delay`/`wait` itself.
    fn plugin_snapshot() -> CapabilitySnapshot {
        let mut snap = load_core_snapshot();
        snap.directives.insert(
            "p".to_string(),
            DirectiveDecl {
                name: "p".to_string(),
                layer: None,
                attrs: vec![AttrDecl {
                    name: "label".to_string(),
                    required: false,
                    ty: Type::Str,
                    default: None,
                    description: None,
                }],
                semantics: Vec::new(),
                state: None,
                effects: None,
                bridge: None,
                lower: Lowering::Builtin {
                    kind: "builtin".to_string(),
                    name: "noop".to_string(),
                },
                description: None,
                example: None,
                component: None,
            },
        );
        snap
    }

    fn empty_providers() -> ProviderSet {
        ProviderSet::default()
    }

    fn empty_domains() -> BTreeMap<String, Domain> {
        BTreeMap::new()
    }

    /// The baseline `domains` view (no project schema imports) — for tests that
    /// exercise a `{domain: X}`-typed staging attr (`music.action`/`volume`,
    /// `auto.anchor`, `vfx.type` — A5 dedupe). Sourced from the shared test
    /// vocabulary (`lute_test_vocab`, a dev-dependency, so this `#[cfg(test)]`
    /// module may use it) rather than from `load_core_snapshot().domains`: from
    /// 0.9.0 the vocabulary is the PROJECT's to declare, and these tests own
    /// their vocabulary the way a real project does. `empty_domains()` above
    /// stays correct for every OTHER test here, none of which touch a
    /// domain-typed attr.
    fn vocab_domains() -> BTreeMap<String, Domain> {
        lute_test_vocab::vocab_snapshot().domains
    }

    fn ctx() -> Ctx<'static> {
        static ENV: LazyLock<Env> = LazyLock::new(Env::default);
        Ctx {
            env: &ENV,
            in_match: false,
            match_subject: None,
        }
    }

    #[test]
    fn unknown_directive_errors_with_layer_staging() {
        let d = directive("teleport", &[]);
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        assert!(errs
            .iter()
            .any(|e| e.code == "E-UNKNOWN-DIRECTIVE" && e.layer == lute_core_span::Layer::Staging));
    }

    #[test]
    fn bad_enum_value_errors() {
        let d = directive("music", &[("playback", "explode")]); // not in musicPlayback enum
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &vocab_domains(),
            &ctx(),
        );
        assert!(errs.iter().any(|e| e.code == "E-BAD-ENUM"));
    }

    #[test]
    fn known_directive_valid_attrs_pass() {
        let d = directive("music", &[("playback", "start"), ("mood", "peaceful")]);
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &vocab_domains(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn camera_removed_attrs_error() {
        // dsl 0.37.0 §3.3: the numeric/legacy camera attrs are gone; each is
        // `E-CAMERA-REMOVED` (hand migration to project vocabulary).
        let removed = ["zoom", "moveX", "moveY", "shake", "reset", "easing"];
        for key in removed {
            let d = directive("camera", &[(key, "1")]);
            let errs = check_directive(
                &d,
                &load_core_snapshot(),
                &empty_providers(),
                &empty_domains(),
                &ctx(),
            );
            assert!(
                errs.iter().any(|e| e.code == "E-CAMERA-REMOVED"),
                "expected E-CAMERA-REMOVED for `{key}`, got {errs:?}"
            );
        }
    }

    /// Camera domains for the 0.37 slots, declared the way a project does.
    fn camera_domains() -> BTreeMap<String, Domain> {
        let closed = |members: &[&str]| Domain {
            members: members
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
            open: false,
            default: None,
            exits: Vec::new(),
            stops: Vec::new(),
            labels: BTreeMap::new(),
        };
        BTreeMap::from([
            ("framing".to_string(), closed(&["wide", "close"])),
            ("cameraMove".to_string(), closed(&["shake", "pan"])),
            ("transition".to_string(), closed(&["fade"])),
        ])
    }

    #[test]
    fn camera_member_outside_its_domain_errors() {
        let d = directive("camera", &[("move", "spin")]);
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &camera_domains(),
            &ctx(),
        );
        assert!(
            errs.iter().any(|e| e.code == "E-BAD-ENUM"),
            "expected E-BAD-ENUM for an undeclared `cameraMove` member, got {errs:?}"
        );
    }

    #[test]
    fn camera_domain_attrs_pass() {
        let d = directive(
            "camera",
            &[
                ("framing", "close"),
                ("move", "shake"),
                ("transition", "fade"),
            ],
        );
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &camera_domains(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    /// The kebab `move-x` / `move-y` spellings are unknown attributes; the
    /// nearest camera attribute is `move`.
    #[test]
    fn camera_kebab_move_attrs_name_the_move_attr() {
        let d = directive("camera", &[("move-x", "0.2"), ("move-y", "0.3")]);
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        let msgs: Vec<&str> = errs
            .iter()
            .filter(|e| e.code == "E-UNKNOWN-ATTR")
            .map(|e| e.message.as_str())
            .collect();
        assert_eq!(
            msgs,
            [
                "`::camera` has no attribute `move-x` — did you mean `move`?",
                "`::camera` has no attribute `move-y` — did you mean `move`?",
            ],
            "{errs:?}"
        );
    }

    /// An unknown attribute with no near name lists the directive's own
    /// attributes, as an element's `E-UNKNOWN-ATTR` does.
    #[test]
    fn unknown_attr_with_no_near_name_lists_the_attributes() {
        let d = directive("sfx", &[("id", "wind")]);
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        let m = &errs
            .iter()
            .find(|e| e.code == "E-UNKNOWN-ATTR")
            .expect("E-UNKNOWN-ATTR")
            .message;
        assert!(
            m.starts_with("`::sfx` has no attribute `id`; its attributes are ")
                && m.contains("`sound`"),
            "{m}"
        );
    }

    // -- 0.2.1 §7.5: undeclared duration/delay/wait as universal timing attrs --

    #[test]
    fn undeclared_duration_and_wait_on_plugin_directive_no_unknown_attr() {
        // `::p{duration="0.5" wait="true"}` -- plugin directive `p` declares
        // neither key (and, per 791304b, is FORBIDDEN from declaring them);
        // the fallback must accept both instead of E-UNKNOWN-ATTR.
        let d = Directive {
            tag: "p".to_string(),
            attrs: vec![
                Attr {
                    key: "duration".to_string(),
                    value: AttrValue::Str("0.5".to_string()),
                    value_span: span(),
                    span: span(),
                },
                Attr {
                    key: "wait".to_string(),
                    value: AttrValue::Str("true".to_string()),
                    value_span: span(),
                    span: span(),
                },
            ],
            when: None,
            span: span(),
        };
        let errs = check_directive(
            &d,
            &plugin_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn undeclared_delay_on_core_directive_without_timing_decl_no_unknown_attr() {
        // `music` (core) declares no timing attrs at all -- the fallback must
        // apply to core directives just as much as plugin ones.
        let d = directive("music", &[("playback", "start"), ("delay", "1.0")]);
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &vocab_domains(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn undeclared_duration_wrong_type_errors() {
        // `::p{duration="soon"}` -- the fallback type-checks; it is not a
        // blanket accept.
        let d = directive("p", &[("duration", "soon")]);
        let errs = check_directive(
            &d,
            &plugin_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        assert!(
            errs.iter().any(|e| e.code == "E-ATTR-TYPE"),
            "expected E-ATTR-TYPE for non-numeric duration, got {errs:?}"
        );
        assert!(
            !errs.iter().any(|e| e.code == "E-UNKNOWN-ATTR"),
            "duration must never be E-UNKNOWN-ATTR, got {errs:?}"
        );
    }

    #[test]
    fn undeclared_wait_wrong_type_errors() {
        // `::p{wait="maybe"}` -- not `true`/`false`, so the bool type
        // diagnostic fires just like a declared `wait` attr would.
        let d = directive("p", &[("wait", "maybe")]);
        let errs = check_directive(
            &d,
            &plugin_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        assert!(
            errs.iter().any(|e| e.code == "E-ATTR-TYPE"),
            "expected E-ATTR-TYPE for non-bool wait, got {errs:?}"
        );
        assert!(
            !errs.iter().any(|e| e.code == "E-UNKNOWN-ATTR"),
            "wait must never be E-UNKNOWN-ATTR, got {errs:?}"
        );
    }

    #[test]
    fn undeclared_duration_cel_ref_is_left_for_later_resolution() {
        // `::p{duration=@someNumberRef}` -- a CEL ref is skipped here (T4.3's
        // job), same as a declared numeric attr would be; it must not be
        // rejected as a literal type mismatch.
        let d = directive_with_value(
            "p",
            "duration",
            AttrValue::Ref(CelSlot::raw(
                CelKind::AttrValue,
                "someNumberRef".to_string(),
                span(),
            )),
        );
        let errs = check_directive(
            &d,
            &plugin_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn at_on_non_track_directive_still_at_context() {
        // Regression guard: `at` stays context-gated, never folded into the
        // universal-timing fallback.
        let d = directive("music", &[("at", "1.0")]);
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        assert!(
            errs.iter().any(|e| e.code == "E-AT-CONTEXT"),
            "expected E-AT-CONTEXT, got {errs:?}"
        );
        assert!(
            !errs.iter().any(|e| e.code == "E-UNKNOWN-ATTR"),
            "at must never fall through to E-UNKNOWN-ATTR, got {errs:?}"
        );
    }

    #[test]
    fn genuinely_unknown_attr_still_errors() {
        // Regression guard: the fallback is scoped to exactly
        // duration/delay/wait -- any other undeclared key is still
        // E-UNKNOWN-ATTR.
        let d = directive("p", &[("bogus", "1")]);
        let errs = check_directive(
            &d,
            &plugin_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        assert!(
            errs.iter().any(|e| e.code == "E-UNKNOWN-ATTR"),
            "expected E-UNKNOWN-ATTR for `bogus`, got {errs:?}"
        );
    }

    #[test]
    fn camera_declared_timing_attrs_still_pass() {
        // Regression guard: core `camera` DECLARES duration/delay/wait
        // (staging.yaml) -- the declared path must keep taking precedence
        // over the fallback and stay clean.
        let d = directive(
            "camera",
            &[("focus", "hero"), ("duration", "0.5"), ("wait", "false")],
        );
        let errs = check_directive(
            &d,
            &load_core_snapshot(),
            &empty_providers(),
            &empty_domains(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }
}
