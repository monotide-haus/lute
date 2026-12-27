//! What `::set`, choice records, timelines and bridge calls write.

use super::presence::{has_default, is_declared};
use super::reads::{check_read, check_reads};
use super::{Flow, Scope, Use, apply_condition, check_label_reads, check_use_arg_reads, diag};
use crate::cel_paths::is_state_path;
use lute_core_span::{Diagnostic, Span};
use lute_syntax::ast::{AttrValue, Choice, ClipNode, Set, Timeline};

/// What the plugin call `d`'s bridge result writes do to `flow`.
pub(crate) fn apply_bridge_writes(
    d: &lute_syntax::ast::Directive,
    cx: &Scope<'_>,
    guarded: bool,
    flow: &mut Flow,
) {
    match bridge_result_writes(d, cx) {
        // 0.49.0 §5.2: an unguarded blocking bridge call's result writes are
        // applied before the next command, so they are definite assignments
        // after the call. Under `when=` they would enter only the discarded
        // fork: nothing to record.
        Some((true, paths)) if !guarded => {
            for path in paths {
                flow.stale.remove(&path);
                flow.available.insert(path.clone());
                flow.writes.insert(path);
            }
        }
        // plugin §9: a fire-and-continue call's writes do not dominate what
        // follows — guarded or not, it may have run. A path with no default
        // and no earlier write stays `E-MAYBE-UNSET` instead.
        Some((false, paths)) => {
            for path in paths {
                if has_default(&path, cx.schema) || flow.available.contains(&path) {
                    flow.stale.insert(path);
                }
            }
        }
        _ => {}
    }
}

/// The result paths a bridge call `d` writes, and whether it blocks on them
/// (0.49.0 §5.2): its declaration has ≥1 `effects.writes` entry valued
/// `fromBridgeResult`, and a blocking call — effective core `wait` not
/// `false` — has the answer applied before the next command. Each such
/// write's path is resolved with the call's attrs
/// (`permissions::resolve_path`); a path whose `fromAttr` the call leaves out
/// is skipped. `None` when it writes no result, for a `wait` that cannot be
/// decided statically, and without a snapshot. A plugin's own `sync`
/// attribute is not read: a fire-and-continue call is `wait="false"`.
fn bridge_result_writes(
    d: &lute_syntax::ast::Directive,
    cx: &Scope<'_>,
) -> Option<(bool, Vec<String>)> {
    use lute_manifest::schema::WriteValue;
    let decl = cx.snapshot?.directive(&d.tag)?;
    let effects = decl.effects.as_ref()?;
    let results = || {
        effects
            .writes
            .iter()
            .filter(|w| matches!(w.value, WriteValue::FromBridgeResult { .. }))
    };
    results().next()?;
    let blocking = effective_wait(d, decl, cx)?;
    let paths = results()
        .filter_map(|w| crate::permissions::resolve_path(&w.scope, &w.path, &d.attrs))
        .collect();
    Some((blocking, paths))
}

/// A plugin call's effective core `wait`: the authored value (a flag, or an
/// `@def` whose body is a bool literal) → the declaration's `wait` default →
/// `true` (a plugin record has no builtin `wait`, and the runtime blocks on a
/// result write). `None` when the authored value cannot be decided here.
fn effective_wait(
    d: &lute_syntax::ast::Directive,
    decl: &lute_manifest::schema::DirectiveDecl,
    cx: &Scope<'_>,
) -> Option<bool> {
    if let Some(attr) = d.attrs.iter().find(|a| a.key == "wait") {
        return match &attr.value {
            AttrValue::Ref(slot) => {
                let name = slot.raw.trim().strip_prefix('@')?;
                match cx.defs.bodies.get(name)?.trim() {
                    "true" => Some(true),
                    "false" => Some(false),
                    _ => None,
                }
            }
            value => value.flag(),
        };
    }
    match decl
        .attrs
        .iter()
        .find(|a| a.name == "wait")
        .and_then(|a| a.default.as_ref())
    {
        Some(lute_manifest::types::Literal::Bool(b)) => Some(*b),
        _ => Some(true),
    }
}

/// A `::set{path op expr}` (dsl §7.3.4). The RHS reads are checked; a compound
/// op additionally reads the OLD target value; then the target is assigned —
/// into BOTH `flow.available` (read-satisfaction) and `flow.writes` (the
/// envelope guaranteed-write must-set): a `::set` is unconditionally a WRITE.
///
/// dsl 0.24.0 §1: a GUARDED `::set{… when="g"}` is a one-arm, NON-DOMINATING
/// write — the same treatment a gated line gets in [`walk_nodes`]: `g`'s
/// reads are checked and its `has(p)`/`isSet(p)` proofs narrow THIS set's
/// own RHS/compound reads on a discarded fork, and the target is assigned in
/// NEITHER lattice (the write may not happen, so a later read stays
/// maybe-unset and the path never enters the guaranteed-write set).
pub(crate) fn walk_set(
    set: &Set,
    cx: &Scope<'_>,
    flow: &mut Flow,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    let guarded = set.when.as_ref().map(|when| {
        let mut fork = flow.available.clone();
        apply_condition(when, cx, &mut fork, &flow.stale, diags, reads);
        fork
    });
    let available = guarded.as_ref().unwrap_or(&flow.available);
    // RHS value reads (guards here don't gate the arm; only their unset-safety).
    check_reads(&set.expr, cx, available, &flow.stale, diags, reads);

    let target = &set.path;
    // dsl 0.24.0 §3/§4: `run.approval[@who]` in a component body names no
    // member until a `::use` binds it; each `::use` checks the bound member.
    // dsl 0.28.0 §3: `run.approval[occasion.target]` names the member the
    // beat runs for; the walker judges the write once per member.
    if crate::component_effects::set_path_index(target).is_some()
        || lute_manifest::semantics::target_writes::indexed_family(target).is_some()
    {
        return;
    }
    if is_state_path(target) {
        // Compound assignment reads the old value first (dsl §9.4).
        if set.op != "=" {
            check_read(
                &Use::plain(target.clone(), set.span),
                cx,
                available,
                &flow.stale,
                diags,
                reads,
            );
        }
        // The write target itself must be declared (T4.3 covers read sites; the
        // `::set` LHS path is this pass's responsibility). A path the engine
        // records (`entry.*`, `scene.choices.*`, `occasion.*`, …) is not
        // "undeclared" but unwritable — `set_op`'s reserved-write rejection is
        // its one report.
        if !is_declared(target, cx.schema)
            && crate::set_op::classify_write(target, cx.schema)
                == crate::set_op::WriteOwner::Content
            && !cx.schema.is_faulty(target)
        {
            let mut msg = format!("state path `{target}` is not declared in `state:` (dsl §9.4)");
            if let Some(sugg) = crate::cel_paths::nearest_declared_path(target, cx.schema, 2) {
                msg.push_str(&format!(" — did you mean `{sugg}`?"));
            }
            diags.push(diag("E-UNDECLARED", msg, set.path_span));
        }
        // Assign regardless of declaredness so later reads don't cascade —
        // but only an unguarded write is definite.
        if guarded.is_none() {
            flow.stale.remove(target);
            flow.available.insert(target.clone());
            flow.writes.insert(target.clone());
        }
    }
}

/// `<choice into="run.<path>">` (dsl 0.6.0 §2) is EXACTLY a `::set{into =
/// value}` appended to the arm WHEN the choice is selected
/// (`envelope::scan_choice_record` mirrors this same sugar for `P`).
/// Well-formedness (declared `run.*` `into`, value policy, …) is
/// `check_choice_record`'s job (check.rs) — this only recovers the target path
/// when `into=` is a plain string. `into=` ALONE drives the record now (the
/// `persist=` attr was removed in 0.6.0). 0.49.0 §5.1: the record is the
/// arm's FIRST node (`normalize::synth_into`), so every caller applies it
/// BEFORE walking the arm body: a read of the same path inside the arm is
/// assigned. It enters both `available` and `writes` exactly like a `::set`.
fn choice_record_target(choice: &Choice) -> Option<&str> {
    choice
        .attrs
        .iter()
        .find(|a| a.key == "into")
        .and_then(|into| match &into.value {
            AttrValue::Str(path) => Some(path.as_str()),
            _ => None,
        })
}

/// Apply a choice's record-sugar write (if any) to `flow`, BEFORE the caller
/// walks its body — see [`choice_record_target`].
pub(crate) fn apply_choice_record(choice: &Choice, flow: &mut Flow) {
    if let Some(target) = choice_record_target(choice) {
        flow.stale.remove(target);
        flow.available.insert(target.to_string());
        flow.writes.insert(target.to_string());
    }
}

/// A `<timeline>`: tracks nominally run in parallel; treat clip `::set`s and
/// plugin calls' bridge results as writes and duration/set reads as reads,
/// folded in stream order (conservative for "was it ever set").
pub(crate) fn walk_timeline(
    tl: &Timeline,
    cx: &Scope<'_>,
    flow: &mut Flow,
    diags: &mut Vec<Diagnostic>,
    reads: &mut Vec<(String, Span)>,
) {
    if let Some(dur) = &tl.duration {
        check_reads(dur, cx, &flow.available, &flow.stale, diags, reads);
    }
    for track in &tl.tracks {
        for clip in &track.clips {
            match &clip.node {
                ClipNode::Set(set) => walk_set(set, cx, flow, diags, reads),
                ClipNode::Directive(d) if d.tag == "use" => {
                    check_use_arg_reads(d, cx, &flow.available, &flow.stale, diags, reads);
                }
                ClipNode::Directive(d) => {
                    // 0.51.0 §5.2: a clip's `text` attribute reads as a call's.
                    for (attr, text) in cx
                        .snapshot
                        .into_iter()
                        .flat_map(|s| crate::directives::text_values(d, s))
                    {
                        check_label_reads(
                            text,
                            cx,
                            &flow.available,
                            &flow.stale,
                            attr.value_span,
                            diags,
                            reads,
                        );
                    }
                    apply_bridge_writes(d, cx, d.when.is_some(), flow);
                }
            }
        }
    }
}
