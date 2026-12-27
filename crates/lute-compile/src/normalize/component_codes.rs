//! Back-filling the source-order `code` of a component body's lines and calls.

use std::collections::BTreeMap;

use lute_manifest::snapshot::CapabilitySnapshot;
use lute_syntax::ast::{Attr, AttrValue, Directive, Node};

use super::COMPONENT_CODE_ATTR;
use super::visit::{visit_directives, visit_lines};

/// Give every untagged line of a component body the code `lute tag` would
/// write into the component file: one identity scope over the whole body in
/// source order, per speaker, max authored + 10 (lute-check `tag.rs`). Run on
/// the fresh clone, before any `<match>` folds, so a call site with a literal
/// argument and one with a `@def` argument mint the same code for the same
/// source line (decision 10: allocation never depends on the argument form).
pub(crate) fn backfill_component_codes(body: &mut [Node]) {
    let mut max: BTreeMap<String, u64> = BTreeMap::new();
    visit_lines(body, &mut |l| {
        let cur = max.entry(l.speaker.clone()).or_insert(0);
        for a in l.attrs.iter().filter(|a| a.key == "code") {
            if let AttrValue::Str(s) = &a.value
                && let Ok(n) = s.trim().parse::<u64>()
            {
                *cur = (*cur).max(n);
            }
        }
    });
    visit_lines(body, &mut |l| {
        if l.attrs.iter().any(|a| a.key == "code") {
            return;
        }
        let cur = max.entry(l.speaker.clone()).or_insert(0);
        // Overflow fails closed for this line only, as `tag.rs` does.
        let Some(next) = cur.checked_add(10) else {
            return;
        };
        *cur = next;
        l.attrs.push(Attr {
            key: COMPONENT_CODE_ATTR.to_string(),
            value: AttrValue::Str(format!("{next:04}")),
            value_span: l.span,
            span: l.span,
        });
    });
}

/// [`backfill_component_codes`] for the calls of `text` directives
/// (0.51.0 §5.3): the codes `lute tag` writes into the component file —
/// per tag, in source order, above the tag's highest authored code, `+10`
/// (lute-check `tag.rs` `tag_directive_scope`). A call with any `code`
/// attribute is tagged and keeps it.
pub(crate) fn backfill_component_directive_codes(body: &mut [Node], snapshot: &CapabilitySnapshot) {
    let is_text = |d: &Directive| {
        snapshot
            .directive(&d.tag)
            .is_some_and(lute_manifest::schema::DirectiveDecl::has_text_attr)
    };
    let code_of = |d: &Directive| {
        d.attrs
            .iter()
            .find(|a| a.key == lute_manifest::schema::DIRECTIVE_TEXT_CODE_ATTR)
            .map(|a| a.value.clone())
    };
    let mut calls: Vec<(usize, String, Option<AttrValue>)> = Vec::new();
    visit_directives(body, &mut |d| {
        if is_text(d) {
            calls.push((d.span.byte_start, d.tag.clone(), code_of(d)));
        }
    });
    calls.sort_by_key(|(at, ..)| *at);
    let mut max: BTreeMap<&str, u64> = BTreeMap::new();
    for (_, tag, code) in &calls {
        let cur = max.entry(tag.as_str()).or_insert(0);
        if let Some(AttrValue::Str(s)) = code
            && let Ok(n) = s.trim().parse::<u64>()
        {
            *cur = (*cur).max(n);
        }
    }
    let mut filled: BTreeMap<usize, String> = BTreeMap::new();
    for (at, tag, code) in &calls {
        if code.is_some() {
            continue;
        }
        let cur = max.entry(tag.as_str()).or_insert(0);
        // Overflow fails closed for this call only, as `tag.rs` does.
        let Some(next) = cur.checked_add(10) else {
            continue;
        };
        *cur = next;
        filled.insert(*at, format!("{next:04}"));
    }
    if filled.is_empty() {
        return;
    }
    visit_directives(body, &mut |d| {
        if !is_text(d) || code_of(d).is_some() {
            return;
        }
        if let Some(code) = filled.get(&d.span.byte_start) {
            d.attrs.push(Attr {
                key: COMPONENT_CODE_ATTR.to_string(),
                value: AttrValue::Str(code.clone()),
                value_span: d.span,
                span: d.span,
            });
        }
    });
}
