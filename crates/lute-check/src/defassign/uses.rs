//! The state-path uses of CEL text, `@def`s expanded and parses cached.

use super::{Scope, Use};
use crate::cel_expand::expand_cel;
use crate::cel_paths::{PathRole, collect_path_uses_in};
use lute_cel::CelArena;
use lute_core_span::Span;
use lute_syntax::ast::CelSlot;

/// A slot's path uses, `@def`s expanded ([`uses_of`]).
pub(crate) fn slot_uses(slot: &CelSlot, cx: &Scope<'_>) -> Vec<Use> {
    uses_of(&slot.raw, slot.span, cx)
}

/// The path uses of `raw` — a CEL slot's text or a `{{@def}}` referent —
/// with every `@def` expanded (dsl 0.24.0: a def is a macro, so its body's
/// reads are reads at the use site), all anchored at `span`. A read the
/// site's own text does not make is attributed to the first top-level `@def`
/// whose expansion makes it. A slot whose defs cannot be expanded (a cycle, a
/// bodiless component param) is read as written; that failure is another
/// pass's diagnostic.
///
/// Each distinct expanded fragment is parsed at most once per scope. The cache
/// is structure-only: source spans still come from the enclosing slot because
/// successful CEL ASTs do not retain source positions.
pub(crate) fn uses_of(raw: &str, span: Span, cx: &Scope<'_>) -> Vec<Use> {
    let refs: Vec<lute_cel::RefUse> = lute_cel::scan_refs(raw)
        .into_iter()
        .filter(|r| !r.is_dollar)
        .collect();
    let expanded = if refs.is_empty() {
        None
    } else {
        expand_cel(raw, &cx.defs, Some("$"), &mut Vec::new()).ok()
    };
    let Some(expanded) = expanded else {
        return parse_uses_cached(raw, cx)
            .into_iter()
            .map(|u| Use {
                path: u.path,
                role: u.role,
                local: u.local,
                span,
                via: None,
            })
            .collect();
    };
    let own: Vec<String> = parse_uses_cached(raw, cx)
        .into_iter()
        .map(|u| u.path)
        .collect();
    // Top-level refs only: a ref nested in another's `(args)` expands with it.
    let calls: Vec<(usize, usize)> = refs
        .iter()
        .filter_map(|r| r.call.as_ref())
        .map(|c| (c.span.byte_start, c.span.byte_end))
        .collect();
    let top: Vec<(&str, Vec<String>)> = refs
        .iter()
        .filter(|r| {
            !calls
                .iter()
                .any(|&(s, e)| s <= r.span.byte_start && r.span.byte_end <= e)
        })
        .map(|r| {
            let end = r.call.as_ref().map_or(r.span.byte_end, |c| c.span.byte_end);
            let paths = expand_cel(
                &raw[r.span.byte_start..end],
                &cx.defs,
                Some("$"),
                &mut Vec::new(),
            )
            .map_or_default(|text| {
                parse_uses_cached(&text, cx)
                    .into_iter()
                    .map(|u| u.path)
                    .collect()
            });
            (r.name.as_str(), paths)
        })
        .collect();
    parse_uses_cached(&expanded, cx)
        .into_iter()
        .map(|u| {
            let via = (u.role == PathRole::Read && !own.contains(&u.path))
                .then(|| {
                    top.iter()
                        .find(|(_, paths)| paths.contains(&u.path))
                        .map(|(name, _)| {
                            let reads = |body: &str| {
                                parse_uses_cached(body, cx)
                                    .iter()
                                    .any(|own| own.path == u.path)
                            };
                            let chain = crate::cel_expand::def_chain_where(name, &cx.defs, &reads)
                                .unwrap_or_else(|| vec![(*name).to_string()]);
                            crate::cel_expand::def_chain_label(&chain)
                        })
                })
                .flatten();
            Use {
                path: u.path,
                role: u.role,
                local: u.local,
                span,
                via,
            }
        })
        .collect()
}

/// The path uses of CEL text, or none when it does not parse (malformed CEL
/// is already reported in Phase 3).
fn parse_uses_cached(text: &str, cx: &Scope<'_>) -> Vec<crate::cel_paths::PathUse> {
    if let Some(cached) = cx.parse_cache.borrow().get(text) {
        return cached.clone();
    }
    let parsed = parse_uses_uncached(text, cx.schema);
    cx.parse_cache
        .borrow_mut()
        .insert(text.to_owned(), parsed.clone());
    parsed
}

fn parse_uses_uncached(text: &str, schema: &crate::StateView) -> Vec<crate::cel_paths::PathUse> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut arena = CelArena::default();
    match lute_cel::parse_slot(&mut arena, text, 0) {
        Ok(handle) => arena
            .get(handle)
            .map_or_default(|root| collect_path_uses_in(&root.expr, &|p| schema.is_family(p))),
        Err(_) => Vec::new(),
    }
}
