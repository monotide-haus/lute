//! Conditions of a screen document (`when="…"`, `<match subject="…">`) and the
//! expansion of `@def`s.
//!
//! A condition is decided when the document is compiled, from the data values
//! the host passes. So it reads `data.*` alone: no row (`item`), no story
//! state and no question to the story engine.

use std::collections::BTreeSet;

use cel_parser::ast::Expr;
use lute_cel::{parse_slot, CelArena, Flow, Node};
use lute_core_span::{Severity, Span};
use lute_syntax::ast::{CelKind, CelSlot};

use super::{Resolver, E_ATTR_TYPE, E_SCREEN_CONTENT, E_UNDECLARED};
use crate::cel_expand::expand_cel;
use crate::cel_paths::collect_path_uses;
use crate::ctx::ExpectedType;
use crate::def_inline::E_ATTR_DEF_DYNAMIC;
use crate::{check_cel_slot, Ctx};

/// The CEL calls that ask the story engine, which a screen has none of.
const STORY_CALLS: &[&str] = &[
    "holds",
    "count",
    "countDistinct",
    "validAt",
    "now",
    "visited",
];

impl Resolver<'_> {
    /// A `when="…"` guard, checked and with its `@def`s expanded.
    pub(crate) fn guard(&mut self, when: &CelSlot) -> Option<CelSlot> {
        if when.raw.trim().is_empty() {
            self.report(
                E_ATTR_TYPE,
                "`when` is empty — write the condition to show this component under, \
                 `when=\"data.<path>\"`, or remove it"
                    .to_string(),
                when.span,
            );
            return None;
        }
        self.condition(when, Some(&ExpectedType::Bool))
    }

    /// The condition `slot`, checked and with its `@def`s expanded. `None`
    /// when it is at fault.
    pub(crate) fn condition(
        &mut self,
        slot: &CelSlot,
        expected: Option<&ExpectedType>,
    ) -> Option<CelSlot> {
        let mut arena = CelArena::default();
        let Ok(ast) = parse_slot(&mut arena, &slot.raw, slot.span.byte_start) else {
            // `check` reports `E-CEL-PARSE` for every slot of the document.
            self.incomplete = true;
            return None;
        };
        let expanded = expand_cel(&slot.raw, &self.defs(), None, &mut Vec::new());
        if let Ok(raw) = &expanded {
            if !self.reads_data_only(raw, slot.span) {
                return None;
            }
        }
        let parsed = CelSlot {
            ast: Some(ast),
            ..slot.clone()
        };
        let ctx = self.ctx();
        if self.take(check_cel_slot(&parsed, &arena, &ctx, expected)) {
            return None;
        }
        let Ok(raw) = expanded else {
            // An expansion cycle: reported where the def is declared.
            self.incomplete = true;
            return None;
        };
        let authored = if raw == slot.raw {
            parsed.authored
        } else {
            parsed.authored.or(Some(parsed.raw))
        };
        Some(CelSlot {
            raw,
            ast: None,
            authored,
            ..*slot
        })
    }

    /// Report what the expanded condition `raw` reads that a screen does not
    /// have; whether it reads nothing of the kind.
    fn reads_data_only(&mut self, raw: &str, span: Span) -> bool {
        let mut arena = CelArena::default();
        let Some(root) = parse_slot(&mut arena, raw, 0)
            .ok()
            .and_then(|h| arena.get(h))
        else {
            // The body of a def: `check` reports it at its declaration.
            self.incomplete = true;
            return false;
        };
        let mut reads_item = false;
        let mut story_calls = BTreeSet::new();
        lute_cel::walk(&root.expr, &mut |node| {
            match node {
                Node::Expr(Expr::Ident(name)) if name == "item" => reads_item = true,
                Node::Expr(Expr::Call(call)) => {
                    if let Some(name) = STORY_CALLS.iter().find(|n| **n == call.func_name) {
                        story_calls.insert(*name);
                    }
                }
                _ => {}
            }
            Flow::Continue
        });
        let paths: BTreeSet<String> = collect_path_uses(&root.expr)
            .into_iter()
            .map(|u| u.path)
            .collect();
        let mut clean = true;
        if reads_item {
            clean = false;
            self.report(
                E_UNDECLARED,
                "`item` has no value in a condition: conditions are decided before the rows of \
                 an `each` exist — test a `data.<path>`, or bind an attribute of the component \
                 to `{{item.<field>}}`"
                    .to_string(),
                span,
            );
        }
        for name in story_calls {
            clean = false;
            self.report(
                E_SCREEN_CONTENT,
                format!(
                    "`{name}()` asks the story engine, and a screen has none — declare the \
                     answer as `data.<path>` and test that"
                ),
                span,
            );
        }
        for path in paths {
            let root = path.split('.').next().unwrap_or_default();
            if root != "data" {
                clean = false;
                self.report(
                    E_UNDECLARED,
                    format!(
                        "`{path}` is story state, which a screen does not read — declare the \
                         value as `data.<path>` and test that"
                    ),
                    span,
                );
                continue;
            }
            // `check_cel_slot` takes any path under a declared one; here the
            // field has to exist.
            let state = &self.folded.env.state;
            if state.covers(&path)
                && crate::set_op::resolve_type(&path, state).is_none()
                && !state.is_faulty(&path)
            {
                clean = false;
                self.report_undeclared_data(&path, span);
            }
        }
        clean
    }

    /// `raw`, an attribute value or a `{{…}}` interior, with its `@def`s
    /// expanded; `None` when one cannot be.
    pub(crate) fn expand(&mut self, raw: &str, span: Span) -> Option<String> {
        if lute_cel::scan_refs(raw).is_empty() {
            return Some(raw.to_string());
        }
        // Without an AST the slot check judges the `@def` uses alone.
        let slot = CelSlot::raw(CelKind::AttrValue, raw.to_string(), span);
        let ctx: Ctx<'_> = self.ctx();
        let mut found = check_cel_slot(&slot, &CelArena::default(), &ctx, None);
        for d in &mut found {
            d.span = span;
        }
        let judged = found.iter().any(|d| d.severity == Severity::Error);
        self.take(found);
        match expand_cel(raw, &self.defs(), None, &mut Vec::new()) {
            Ok(expanded) => (!judged).then_some(expanded),
            Err(error) => {
                if !judged {
                    self.report(
                        E_ATTR_DEF_DYNAMIC,
                        format!(
                            "`{raw}` cannot be expanded: {error} — write the value or a \
                             `data.<path>` here"
                        ),
                        span,
                    );
                }
                None
            }
        }
    }
}
