//! The sentinel directives and reserved attributes normalization synthesizes.

use lute_syntax::ast::{AttrValue, Directive};

pub const COMPONENT_BEGIN: &str = "__component-begin";
pub const COMPONENT_END: &str = "__component-end";

/// The begin sentinel's identity segment: `{component}#{instance}` for an
/// authored key, or `{component}#{n}` for the warning-bearing transition
/// fallback. The latter is never exposed as stable identity metadata.
pub(crate) const COMPONENT_SCOPE_ATTR: &str = "scope";
pub(crate) const COMPONENT_STABLE_ATTR: &str = "__stable";

/// The identity segment a begin sentinel carries ([`COMPONENT_SCOPE_ATTR`]).
pub fn component_scope(d: &Directive) -> &str {
    d.attrs
        .iter()
        .find_map(|a| match (&*a.key, &a.value) {
            (COMPONENT_SCOPE_ATTR, AttrValue::Str(s)) => Some(s.as_str()),
            _ => None,
        })
        .unwrap_or("")
}

/// Whether a component scope is authored. Missing/invalid uses use the
/// transition ordinal only as a warning-bearing fallback.
pub fn component_stable(d: &Directive) -> bool {
    d.attrs
        .iter()
        .find_map(|a| {
            (a.key == COMPONENT_STABLE_ATTR).then(|| match &a.value {
                AttrValue::Str(s) => s == "true",
                _ => false,
            })
        })
        .unwrap_or(false)
}

/// dsl 0.27.0 §6: carried by the two sentinels a template's `::body` split
/// adds around a `<beat use>`'s own body (the end before it, the begin after
/// it). They pause and resume ONE expansion — its scope stack pops and pushes
/// as for any end/begin — rather than close it and open another.
pub(crate) const BODY_SPLIT_ATTR: &str = "__body";

/// Is `d` one of the [`BODY_SPLIT_ATTR`] sentinels?
pub fn is_body_split(d: &Directive) -> bool {
    d.attrs.iter().any(|a| a.key == BODY_SPLIT_ATTR)
}

/// dsl 0.26.0 §4: the `::use` as authored (`::use{component="eff" n="5"}`),
/// carried by a guarded use's begin sentinel onto the one-arm match that
/// wraps its expansion (`expand`), whose record reports it as authored
/// ([`crate::ir::Command::authored`]) — `lute play` names a skipped guarded
/// `::use` by it.
pub(crate) const AUTHORED_ATTR: &str = "__authored";

/// Marks the `<match subject="occasion.target">` [`expand_target_uses`](super::target_use::expand_target_uses)
/// synthesizes to play a `::use{… who=occasion.target}` for the bound
/// member: its record is compiler-injected, never an authored decision.
pub(crate) const TARGET_USE_ATTR: &str = "__targetUse";

/// The internal attr carrying a component line's — or `text` directive
/// call's (0.51.0 §5.3) — SOURCE-ORDER back-filled `code` (ashen N7).
/// [`expand_use`](super::use_expand::expand_use) stamps it on every untagged line and call of the cloned
/// body BEFORE binding and folding; the lowering reads it when no authored
/// `code` exists. It is deliberately not `code`: the line is still untagged
/// (`lute loc` keeps reporting it so), it only no longer depends on which
/// arms a call site's arguments fold away.
pub const COMPONENT_CODE_ATTR: &str = "__code";
