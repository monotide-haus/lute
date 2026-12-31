//! Built-in content-line (`@speaker{…}:`) attribute schema (dsl 0.1.0 §7.1, §12.1).
//! Content lines are NOT capability-schema-driven; their attribute set is a fixed
//! part of the scene-kind vocabulary, validated here. `emotion` and `action` are
//! the two DOMAIN SLOTS in that set: they are domain-typed (data-catalog
//! foundation A5, dsl 0.9.0 D-C) and resolve through the SAME merged-vocabulary
//! resolver (`crate::directives::check_domain_member`) a `{domain: X}`-typed
//! directive attr uses, not a bespoke local list. Neither is optional — a slot
//! whose domain nothing declares is `E-DOMAIN-UNKNOWN`.

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::core::{LINE_ATTRS, LINE_GUARD_ATTR};
use lute_manifest::provider::ProviderSet;
use lute_manifest::schema::AttrDecl;
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_manifest::stamps::StampSurface;
use lute_manifest::types::Type;
use lute_syntax::ast::{Attr, AttrValue, Line};

use crate::directives::{
    ValueName, ValueVocab, check_attr_value, check_domain_member, scoped_elsewhere_message,
    universal_timing_decl,
};

/// The declared type of a content-line attribute whose value is typed by
/// [`check_attr_value`] — `wait` (bool, 0.49.0 §4.2) and `variant` (int, the
/// line record's field). A `@ref` value is checked against it in the walker
/// (`E-REF-TYPE`) and, once folded, as the literal the record ships
/// (`crate::def_inline`).
pub(crate) fn typed_line_attr(key: &str) -> Option<AttrDecl> {
    match key {
        "wait" => universal_timing_decl(key),
        "variant" => Some(AttrDecl {
            name: key.to_string(),
            required: false,
            ty: Type::Int,
            default: None,
        }),
        _ => None,
    }
}

/// `E-RENAMED-ATTR` (dsl 0.37.0 §4): an old attribute key whose message names
/// the new spelling. Shared by directives and content lines.
pub const E_RENAMED_ATTR: &str = "E-RENAMED-ATTR";

/// The two DOMAIN-typed content-line attributes (dsl 0.9.0 D-C). They are not
/// directive `AttrDecl`s — a content line is not a directive — so §11.1's
/// reading set has to name them explicitly. Single-sourced here, beside the
/// arms that consume them (the `"emotion"` and `"action"` arms of
/// `check_content_line_attrs` below), so the reading set and the enforcement
/// cannot drift apart.
pub const CONTENT_LINE_DOMAIN_SLOTS: &[&str] = &["emotion", "action"];

/// The mutually-exclusive delivery bare flags (dsl 0.2.2 §D7): at most one
/// may be set per content line.
const DELIVERY_FLAGS: &[&str] = &["mono", "os", "vo"];

pub const E_UNKNOWN_ATTR: &str = "E-UNKNOWN-ATTR";
pub const E_DELIVERY_CONFLICT: &str = "E-DELIVERY-CONFLICT";
pub const E_DELIVERY_NARRATOR: &str = "E-DELIVERY-NARRATOR";
pub const E_DELIVERY_FLAG_VALUE: &str = "E-DELIVERY-FLAG-VALUE";

fn err(code: &str, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Content,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// 0.51.0 §5.3: a code (on a content line or a directive with a `text`
/// attribute) keys a `lineId`, and `~` is the separator of a directive text
/// identity, so a code may not contain it.
pub const E_LINE_CODE_RESERVED: &str = "E-LINE-CODE-RESERVED";

/// [`E_LINE_CODE_RESERVED`] for the `code` attribute `attr`, at its value,
/// in `layer` (the content line's or the directive's).
pub(crate) fn reserved_code(attr: &Attr, layer: Layer) -> Option<Diagnostic> {
    let AttrValue::Str(code) = &attr.value else {
        return None;
    };
    code.contains('~').then(|| {
        let mut d = err(
            E_LINE_CODE_RESERVED,
            format!(
                "`code=\"{code}\"` contains `~`, which is reserved for directive text identities"
            ),
            attr.value_span,
        );
        d.layer = layer;
        d
    })
}

/// Validate a content line's attributes: unknown keys, the delivery bare-flag
/// exclusivity + narrator-forbids-delivery rules (dsl 0.2.2 §D7, carried
/// forward from 0.1.0 §12.1), and the `emotion`/`action` domain-typed values
/// (data-catalog foundation A5).
///
/// `snapshot`/`providers`/`domains` are the SAME merged capability surface
/// `check()` threads through the `Walker` (`domains` computed once in
/// `check()` — see `check.rs`'s `merge_domains` call — and passed here
/// unchanged) so `emotion`/`action` resolve through the exact same
/// vocabulary a `{domain: X}`-typed directive attr would.
pub fn check_content_line_attrs(
    line: &Line,
    snapshot: &CapabilitySnapshot,
    providers: &ProviderSet,
    domains: &BTreeMap<String, Domain>,
    diags: &mut Vec<Diagnostic>,
) {
    // #33 / T1.4: a content line's owning construct is `@speaker`. The shared
    // attr checkers take an already-rendered owner precisely so this surface
    // does not inherit the `::` DIRECTIVE sigil — rendering `::narrator` named
    // a construct that exists in no document, no grammar, and no `lute
    // context` listing.
    let owner = format!("@{}", line.speaker);
    let mut delivery_flags: Vec<&Attr> = Vec::new();
    for attr in &line.attrs {
        if attr.key == "id" {
            let label = match &attr.value {
                AttrValue::Str(s) => s.clone(),
                _ => "…".to_string(),
            };
            diags.push(err(
                E_RENAMED_ATTR,
                format!(
                    "a content line no longer takes `id=` (dsl 0.37.0 §3.5): write \
                     `::label{{name=\"{label}\"}}` on the line before it — `lute fix` rewrites it"
                ),
                attr.span,
            ));
            continue;
        }
        if !LINE_ATTRS.contains(&attr.key.as_str()) {
            // plugin §14.1: a plugin stamp admissible on a content line — a
            // cross-cutting one, or one whose `on:` names `line` (0.50.0
            // §3.4). The driving case is an engine that carries the same
            // metadata on EVERY record, dialogue included. Resolution order
            // mirrors the directive surface: the built-in content-line set
            // ([`LINE_ATTRS`]) wins, then the stamps, then `E-UNKNOWN-ATTR`.
            // Typing runs through the SAME `check_attr_value` a directive
            // attr uses; like `emotion`/`action` below, its `Layer::Staging`
            // output is re-layered to `Layer::Content` (dsl 0.1.0 §7.1).
            if let Some(sdecl) = snapshot.stamp_attrs.get(&StampSurface::Line, &attr.key) {
                let mut scratch = Vec::new();
                check_attr_value(
                    &owner,
                    sdecl,
                    attr,
                    snapshot,
                    providers,
                    domains,
                    &mut scratch,
                );
                for mut d in scratch {
                    d.layer = Layer::Content;
                    diags.push(d);
                }
                continue;
            }
            let elsewhere = snapshot
                .stamp_attrs
                .scoped_elsewhere(&StampSurface::Line, &attr.key);
            if !elsewhere.is_empty() {
                diags.push(err(
                    E_UNKNOWN_ATTR,
                    scoped_elsewhere_message("a content line", &attr.key, &elsewhere),
                    attr.span,
                ));
                continue;
            }
            // `when=` is the line's guard: the parser takes it off the
            // attribute list, so it is named here with the keys a line owns.
            // `test=` is the `<when>` arm's guard, the one a line most often
            // borrows.
            let known = LINE_ATTRS.iter().copied().chain([LINE_GUARD_ATTR]).chain(
                snapshot
                    .stamp_attrs
                    .for_surface(&StampSurface::Line)
                    .map(|s| s.decl.name.as_str()),
            );
            let hint = if attr.key == "test" {
                " — a line is guarded with `when=` (`test=` guards a `<when>` arm)".to_string()
            } else {
                lute_manifest::suggest::did_you_mean(&attr.key, known)
            };
            diags.push(err(
                E_UNKNOWN_ATTR,
                format!(
                    "unknown content-line attribute `{}`{hint}; a line takes `when`, {}",
                    attr.key,
                    LINE_ATTRS
                        .iter()
                        .map(|a| format!("`{a}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                attr.span,
            ));
            continue;
        }
        match attr.key.as_str() {
            // `mono`/`os`/`vo`: bare boolean delivery flags (dsl 0.2.2 §D7,
            // AttrValue::BoolTrue by grammar convention, `{ident}⇒true`). At
            // most one per line (checked once below, after the loop, so the
            // conflict diagnostic can point at every flag involved); any
            // flag on `narrator` is always an error regardless of conflict.
            "mono" | "os" | "vo" => {
                if line.speaker == "narrator" {
                    diags.push(err(
                        E_DELIVERY_NARRATOR,
                        format!(
                            "`{}` is not allowed on `narrator` — narration takes no delivery \
                             (dsl 0.1.0 §12.1)",
                            attr.key
                        ),
                        attr.span,
                    ));
                }
                // dsl 0.2.2 §D7: delivery flags are BARE (`{ident}⇒true`,
                // `AttrValue::BoolTrue`) — a valued form (`mono="yes"`) is
                // malformed, NOT a second delivery flag, so it is reported
                // on its own and excluded from the conflict tally below.
                if !matches!(attr.value, AttrValue::BoolTrue) {
                    diags.push(err(
                        E_DELIVERY_FLAG_VALUE,
                        format!(
                            "delivery flag `{}` is bare and takes no value (dsl 0.2.2 §D7)",
                            attr.key
                        ),
                        attr.span,
                    ));
                    continue;
                }
                delivery_flags.push(attr);
            }
            // `emotion`: a CLOSED lute.core baseline enum-style domain (seeded in
            // A2) — always present in the merged `domains` view, so this always
            // resolves through the closed-membership step of the shared resolver
            // (`E-BAD-ENUM` on a non-member). No bespoke local emotion list.
            //
            // `check_domain_member` is shared with `{domain: X}`-typed directive
            // attrs and stamps `Layer::Staging` on everything it emits; content
            // lines are `Layer::Content` diagnostics (dsl 0.1.0 §7.1), so we
            // collect into a scratch vec and re-layer before folding into `diags`.
            "emotion" => {
                let mut scratch = Vec::new();
                check_domain_member(
                    &owner,
                    ValueName::Attr(&attr.key),
                    "emotion",
                    attr,
                    &ValueVocab {
                        snapshot,
                        providers,
                        domains,
                    },
                    &mut scratch,
                );
                for mut d in scratch {
                    d.layer = Layer::Content;
                    diags.push(d);
                }
            }
            // `action`: domain-typed like `emotion` (dsl 0.9.0 D-C). Before
            // 0.9.0 this arm was guarded on the domain already existing, so an
            // undeclared `action` silently skipped validation entirely — the
            // guard is gone, and an undeclared domain is now `E-DOMAIN-UNKNOWN`
            // from the shared resolver's step 4.
            "action" => {
                let mut scratch = Vec::new();
                check_domain_member(
                    &owner,
                    ValueName::Attr(&attr.key),
                    "action",
                    attr,
                    &ValueVocab {
                        snapshot,
                        providers,
                        domains,
                    },
                    &mut scratch,
                );
                for mut d in scratch {
                    d.layer = Layer::Content;
                    diags.push(d);
                }
            }
            // 0.49.0 §4.2: `wait` (bool) says whether the staging cues after
            // the line, up to the next line, wait for it, typed through the
            // same synthetic decl an undeclared directive `wait` gets.
            // `variant` is the record's integer field.
            "wait" | "variant" => {
                if let Some(decl) = typed_line_attr(&attr.key) {
                    let mut scratch = Vec::new();
                    check_attr_value(
                        &owner,
                        &decl,
                        attr,
                        snapshot,
                        providers,
                        domains,
                        &mut scratch,
                    );
                    // A quoted `{{@n}}` is literal text here, not the value of `@n`.
                    let quoted_ref = match &attr.value {
                        AttrValue::Str(s) => s
                            .strip_prefix("{{")
                            .and_then(|s| s.strip_suffix("}}"))
                            .map(str::trim)
                            .filter(|r| r.starts_with('@') && !r.contains("}}")),
                        _ => None,
                    };
                    for mut d in scratch {
                        if let Some(r) = quoted_ref.filter(|_| d.code == "E-ATTR-TYPE") {
                            d.message = format!(
                                "{}; write `{}={r}`, without quotes or braces",
                                d.message, attr.key
                            );
                        }
                        d.layer = Layer::Content;
                        diags.push(d);
                    }
                }
            }
            // 0.51.0 §5.3: `~` separates a directive text identity.
            "code" => diags.extend(reserved_code(attr, Layer::Content)),
            _ => {}
        }
    }
    // `mono`/`os`/`vo` are mutually exclusive (dsl 0.2.2 §D7) — two or more
    // set on the same line is `E-DELIVERY-CONFLICT`, stamped at EVERY
    // conflicting flag's span so an editor squiggles all of them.
    if delivery_flags.len() > 1 {
        for attr in &delivery_flags {
            diags.push(err(
                E_DELIVERY_CONFLICT,
                format!(
                    "content line carries {} delivery flags ({}); at most one of \
                     `mono`/`os`/`vo` is allowed (dsl 0.2.2 §D7)",
                    delivery_flags.len(),
                    DELIVERY_FLAGS
                        .iter()
                        .filter(|f| delivery_flags.iter().any(|a| &a.key == *f))
                        .copied()
                        .collect::<Vec<_>>()
                        .join("/"),
                ),
                attr.span,
            ));
        }
    }
    check_inline_modifiers(&line.inline, domains, diags);
    check_required_stamps(line, snapshot, diags);
}

/// 0.50.0 §3.4: every stamp declared `required` on content lines (only a
/// scoped one can be, §3.2) that `line` does not author is `E-MISSING-ATTR`
/// at the line. A stamp is never injected, so a declared `default:` does not
/// count.
fn check_required_stamps(line: &Line, snapshot: &CapabilitySnapshot, diags: &mut Vec<Diagnostic>) {
    for sdecl in snapshot
        .stamp_attrs
        .for_surface(&StampSurface::Line)
        .filter(|s| s.decl.required)
    {
        if !line.attrs.iter().any(|a| a.key == sdecl.decl.name) {
            diags.push(err(
                "E-MISSING-ATTR",
                format!(
                    "this content line requires attribute `{}` (a stamp of `{}` for content \
                     lines)",
                    sdecl.decl.name, sdecl.plugin
                ),
                line.span,
            ));
        }
    }
}

/// The project domain whose members name the inline text-style spans (dsl
/// 0.37.0 §3.2, §3.6, D11).
pub const TEXT_STYLE_DOMAIN: &str = "textStyle";

/// `E-TEXT-MODIFIER`: an inline modifier that is malformed or illegal (dsl
/// 0.37.0 §3.6, §4). The parser owns the unterminated forms; the checker
/// owns names and attributes.
pub const E_TEXT_MODIFIER: &str = "E-TEXT-MODIFIER";

/// The core inline modifiers (dsl 0.37.0 §3.6): `pause` a leaf, `speed` a span.
const CORE_MODIFIERS: [&str; 2] = ["pause", "speed"];

/// Check every inline modifier of a content line's text, nested ones too
/// (dsl 0.37.0 §3.6): core `:pause{s=<seconds>}` is a leaf whose required
/// `s` is a non-negative number; core `:speed[text]{rate=<rate>}` is a span
/// whose required `rate` is a positive number; any other name must be a
/// member of the merged `textStyle` domain (`E-DOMAIN-UNKNOWN` when none is
/// declared) and is a span with no attributes.
pub fn check_inline_modifiers(
    nodes: &[lute_syntax::ast::InlineNode],
    domains: &BTreeMap<String, Domain>,
    diags: &mut Vec<Diagnostic>,
) {
    for node in nodes {
        let lute_syntax::ast::InlineNode::Modifier(m) = node else {
            continue;
        };
        let is_span = m.content_span.is_some() || !m.children.is_empty();
        let name = m.name.as_str();
        match name {
            "pause" => {
                if is_span {
                    diags.push(err(
                        E_TEXT_MODIFIER,
                        "`:pause` is a leaf and wraps no text: write `:pause{s=0.5}` (dsl 0.37.0 \
                         §3.6)"
                            .to_string(),
                        m.span,
                    ));
                }
                check_core_number(
                    m,
                    "s",
                    "seconds",
                    |v| v >= 0.0,
                    "a non-negative number",
                    diags,
                );
            }
            "speed" => {
                if !is_span {
                    diags.push(err(
                        E_TEXT_MODIFIER,
                        "`:speed` is a span: write `:speed[text]{rate=1.25}` around the text it \
                         paces (dsl 0.37.0 §3.6)"
                            .to_string(),
                        m.span,
                    ));
                }
                check_core_number(m, "rate", "rate", |v| v > 0.0, "a positive number", diags);
            }
            _ => match domains.get(TEXT_STYLE_DOMAIN) {
                None => diags.push(err(
                    "E-DOMAIN-UNKNOWN",
                    format!(
                        "`:{name}` is not a core modifier (`pause`, `speed`), and no \
                         `{TEXT_STYLE_DOMAIN}` domain is declared to name it — declare it in \
                         `enums:` (`{TEXT_STYLE_DOMAIN}: [{name}]`) to make `:{name}[…]` a text \
                         style (dsl 0.37.0 §3.6)"
                    ) + &crate::renames::renamed_domain_hint(TEXT_STYLE_DOMAIN, domains),
                    m.span,
                )),
                Some(domain) if !domain.open && !domain.members.iter().any(|s| s == name) => {
                    let hint = lute_manifest::suggest::did_you_mean(
                        name,
                        domain
                            .members
                            .iter()
                            .map(String::as_str)
                            .chain(CORE_MODIFIERS),
                    );
                    diags.push(err(
                        E_TEXT_MODIFIER,
                        format!(
                            "`:{name}` is neither a core modifier (`pause`, `speed`) nor a member \
                             of `{TEXT_STYLE_DOMAIN}`{hint} (it has {}) (dsl 0.37.0 §3.6)",
                            domain
                                .members
                                .iter()
                                .map(|s| format!("`{s}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        m.span,
                    ));
                }
                Some(_) => {
                    if let Some(a) = m.attrs.first() {
                        diags.push(err(
                            E_TEXT_MODIFIER,
                            format!(
                                "text style `:{name}` takes no attributes, got `{}` — only the core \
                                 `pause`/`speed` carry attributes (dsl 0.37.0 §3.6)",
                                a.key
                            ),
                            a.span,
                        ));
                    }
                    if !is_span {
                        diags.push(err(
                            E_TEXT_MODIFIER,
                            format!(
                                "text style `:{name}` is a span: write `:{name}[text]` (dsl 0.37.0 \
                                 §3.6)"
                            ),
                            m.span,
                        ));
                    }
                }
            },
        }
        check_inline_modifiers(&m.children, domains, diags);
    }
}

/// A core modifier's one required numeric attribute `key`: present, a
/// finite number `ok` accepts, and the only attribute written.
fn check_core_number(
    m: &lute_syntax::ast::InlineModifier,
    key: &str,
    unit: &str,
    ok: impl Fn(f64) -> bool,
    expected: &str,
    diags: &mut Vec<Diagnostic>,
) {
    let name = &m.name;
    for a in m.attrs.iter().filter(|a| a.key != key) {
        diags.push(err(
            E_TEXT_MODIFIER,
            format!(
                "`:{name}` takes only `{key}=<{unit}>`, got `{}` — a value is written \
                 `{key}=…`, never positionally (dsl 0.37.0 §3.6)",
                a.key
            ),
            a.span,
        ));
    }
    match m.attrs.iter().find(|a| a.key == key) {
        None => diags.push(err(
            E_TEXT_MODIFIER,
            format!("`:{name}` requires `{key}=<{unit}>` (dsl 0.37.0 §3.6)"),
            m.span,
        )),
        Some(a) => {
            if !a.value.parse::<f64>().is_ok_and(|v| v.is_finite() && ok(v)) {
                diags.push(err(
                    E_TEXT_MODIFIER,
                    format!(
                        "`:{name}{{{key}=…}}` must be {expected}, got `{}` (dsl 0.37.0 §3.6)",
                        a.value
                    ),
                    a.value_span,
                ));
            }
        }
    }
}
