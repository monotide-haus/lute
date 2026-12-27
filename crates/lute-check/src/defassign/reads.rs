//! Checking the state reads of slots, interpolations and `::use` arguments.

use super::presence::{has_default, is_choicelog, is_declared, proven};
use super::uses::{slot_uses, uses_of};
use super::{Assigned, Scope, Use, diag};
use crate::cel_paths::PathRole;
use lute_core_span::{Diagnostic, Severity, Span};
use lute_syntax::ast::{AttrValue, CelSlot, Interp, InterpKind};

/// The reads of a line's (or label's) `{{…}}` interpolations: a `{{path}}`
/// reads its path; a `{{@def}}` reads its expanded body, anchored at the
/// interpolation.
pub(crate) fn check_interp_reads(
    interps: &[Interp],
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    for interp in interps {
        match interp.kind {
            // `{{user.bond[occasion.target]}}` reads through its CEL, like a guard.
            InterpKind::Path
                if crate::cel_paths::occasion_indexed_family(&interp.raw).is_some() =>
            {
                for u in uses_of(&interp.raw, interp.span, cx) {
                    if u.role == PathRole::Read {
                        check_read(&u, cx, assigned, stale, diags, reads);
                    }
                }
            }
            InterpKind::Path => check_read(
                &Use::plain(interp.raw.clone(), interp.span),
                cx,
                assigned,
                stale,
                diags,
                reads,
            ),
            InterpKind::Ref => {
                for u in uses_of(&interp.raw, interp.span, cx) {
                    if u.role == PathRole::Read {
                        check_read(&u, cx, assigned, stale, diags, reads);
                    }
                }
            }
            InterpKind::Reserved => {}
        }
    }
}

/// The reads of a `::use`'s `@def` arguments (dsl 0.24.0) — and of the
/// `default: "@def"` of every param it omits, which is spliced in at the call
/// exactly like a written argument (dsl 0.27.0 §2, T1-10).
pub(crate) fn check_use_arg_reads(
    d: &lute_syntax::ast::Directive,
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    for attr in &d.attrs {
        if let AttrValue::Ref(slot) = &attr.value {
            check_reads(slot, cx, assigned, stale, diags, reads);
        }
    }
    let def = cx.components.and_then(|set| {
        d.attrs.iter().find_map(|a| match &a.value {
            AttrValue::Str(name) if a.key == "component" => set.table.get(name),
            _ => None,
        })
    });
    let Some(def) = def else { return };
    for (param, value) in &def.defaults {
        if d.attrs.iter().any(|a| &a.key == param) {
            continue;
        }
        if let AttrValue::Ref(slot) = value {
            let mut slot = slot.clone();
            slot.span = d.span;
            check_reads(&slot, cx, assigned, stale, diags, reads);
        }
    }
}

/// Definite-assignment for a `<choice label>`'s `{{…}}` interpolations (dsl
/// §7.6, §9.4). Choice labels are String attrs (not in the AST like content-line
/// interps), so they are recovered via the shared [`crate::check::scan_label_interps`]
/// scan and read exactly like a content line's ([`check_interp_reads`]).
/// Undeclared paths are the cel-layer resolver's job, so `check_read` no-ops
/// on them here.
pub(crate) fn check_label_reads(
    label: &str,
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    span: Span,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    let interps = crate::check::scan_label_interps(label, span);
    check_interp_reads(&interps, cx, assigned, stale, diags, reads);
}

/// Evaluate a condition/guard slot: value reads are checked, then guard paths
/// (`has(p)`) are added to the (arm-local) assigned set. Guard paths are added
/// AFTER checking reads so a guard never masks a value read of the same slot;
/// a guard only proves the path for the guarded body. A read its own
/// short-circuit protects ([`crate::cel_paths::PathUse::local`]) is proven
/// there.
pub(crate) fn apply_condition(
    slot: &CelSlot,
    cx: &Scope<'_>,
    assigned: &mut Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    for u in slot_uses(slot, cx) {
        match u.role {
            PathRole::Read => check_read(&u, cx, assigned, stale, diags, reads),
            PathRole::Guard => {
                // A guard on an undeclared path is a read-site concern (T4.3).
                if is_declared(&u.path, cx.schema) && !is_choicelog(&u.path) {
                    assigned.insert(u.path);
                }
            }
            // A non-dominating presence test (under `||`/`!`/`?:`) proves
            // nothing for the body; its short-circuit reads carry it locally.
            PathRole::WeakGuard => {}
        }
    }
}

/// Check every value read in `slot` (guards are ignored — they tolerate unset).
pub(crate) fn check_reads(
    slot: &CelSlot,
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    for u in slot_uses(slot, cx) {
        if u.role == PathRole::Read {
            check_read(&u, cx, assigned, stale, diags, reads);
        }
    }
}

/// Classify one value read; emit `E-MAYBE-UNSET` for an unproven read. ALSO
/// records the read into `reads` (path + span) in the SAME branch — i.e.
/// exactly when a read falls back to entry state, is undefaulted, and would
/// earn `E-MAYBE-UNSET`. This is the read set connectivity T11's
/// `crate::envelope::check_envelope` reclassifies against a node's
/// PROJECT-WIDE `Env` (dsl §4.3) instead of re-deriving its own walk: a
/// path locally proven (write/guard, the `proven` check below) is THIS
/// pass's own concern, never the envelope's (soundness invariant, dsl §7 —
/// a path locally `::set` before the read stays defassign's problem). A
/// schema-defaulted path (`has_default`) is excluded from `reads` for the
/// same reason it never earns `E-MAYBE-UNSET`: `D ⊆ Guaranteed(X)` at
/// EVERY node (dsl §4.3 spec lines 442-457), so a defaulted read would
/// classify clean regardless — omitting it here changes no downstream
/// diagnostic, only avoids a redundant lookup.
pub(crate) fn check_read(
    u: &Use,
    cx: &Scope<'_>,
    assigned: &Assigned,
    stale: &Assigned,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    let path = u.path.as_str();
    // `run.choiceLog.*` reads are T4.3's territory; an undeclared (non-reserved)
    // path is ALSO T4.3's territory (`E-UNDECLARED`) -- but a reserved
    // `quest.<id>.*` read is always declared (dsl 0.2.0 §5.2, mirrors
    // `is_declared` below), so it falls through to `has_default`, which
    // treats every reserved quest shape as definite.
    // T3-1: a path whose own declaration was reported is judged no further
    // (it may lack the default the reported row meant to give it).
    if is_choicelog(path) || cx.schema.is_faulty(path) {
        return;
    }
    if !is_declared(path, cx.schema) {
        undeclared_through_def(u, cx.schema, diags);
        return;
    }
    if has_default(path, cx.schema) || proven(path, assigned, &u.local, cx.schema) {
        if stale.contains(path) {
            stale_read(u, diags);
        }
        return;
    }
    // One report per path and place: a guarded `::use`'s guard rides every
    // write it splices into the host (dsl 0.26.0 §4), so the same read is
    // walked once per write.
    if reads.iter().any(|(p, s)| {
        p == path && s.byte_start == u.span.byte_start && s.byte_end == u.span.byte_end
    }) {
        return;
    }
    let through = u
        .via
        .as_deref()
        .map_or_default(|def| format!(", read through {def}"));
    reads.push((path.to_string(), u.span));
    diags.push(diag(
        "E-MAYBE-UNSET",
        format!(
            "state path `{path}` may be read before it is set{through} \
             (no default, no dominating `::set`, no guard) (dsl §9.4)"
        ),
        u.span,
    ));
}

/// plugin §9, result-read-before-produced: `u` reads a result path a
/// `wait="false"` bridge call has not produced, so what it sees is stale.
/// Warned once per place; never part of the `E-MAYBE-UNSET` read set.
fn stale_read(u: &Use, diags: &mut Vec<Diagnostic>) {
    const CODE: &str = "W-BRIDGE-STALE-READ";
    let through = u
        .via
        .as_deref()
        .map_or_default(|def| format!(", read through {def}"));
    let message = format!(
        "state path `{}` is read before its bridge result is produced{through}: the \
         `wait=\"false\"` call does not block, so this reads the default or the earlier value, \
         not the call's outcome — drop `wait=\"false\"` to branch on the result (plugin §9)",
        u.path
    );
    if diags
        .iter()
        .any(|d| d.code == CODE && d.span == u.span && d.message == message)
    {
        return;
    }
    diags.push(Diagnostic {
        severity: Severity::Warning,
        ..diag(CODE, message, u.span)
    });
}

/// dsl 0.28.0 §1 (T1-17): a def body is checked where it is expanded, like
/// the site's own text — a path it reads that no declaration covers is
/// `E-UNDECLARED` at the use, naming the def. The site's own reads are the
/// cel-layer resolver's; a family read by index (`user.bond[…]`) and
/// `occasion.*` (typed per beat) are judged there too. One report per def,
/// path and place.
fn undeclared_through_def(u: &Use, schema: &crate::StateView, diags: &mut Vec<Diagnostic>) {
    let Some(def) = u.via.as_deref() else {
        return;
    };
    let path = u.path.as_str();
    let family = format!("{path}.");
    if path.split('.').next() == Some("occasion") || schema.keys().any(|k| k.starts_with(&family)) {
        return;
    }
    let hint = crate::cel_paths::nearest_declared_path(path, schema, 2)
        .map_or_default(|s| format!(" — did you mean `{s}`?"));
    let message = format!(
        "{def} reads state path `{path}`, which is not declared in `state:`{hint} (dsl §9.4)"
    );
    if diags
        .iter()
        .any(|d| d.span == u.span && d.message == message)
    {
        return;
    }
    diags.push(diag("E-UNDECLARED", message, u.span));
}
