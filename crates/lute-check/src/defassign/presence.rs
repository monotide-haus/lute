//! Whether a state path is declared, defaulted or provably set.

use super::Assigned;
use crate::cel_paths::{
    PathRole, collect_path_uses_in, is_reserved_quest_activated_at, is_reserved_quest_state,
};
use lute_manifest::semantics::cel_paths::{
    is_reserved_entry_read, is_reserved_quest_objective_done, is_reserved_quest_path,
};

/// Whether `path` is provably present given the `assigned` set: an entry is
/// the path or an ancestor of it, or `path` is a `prev.run.*` mirror the
/// atomic run-end snapshot covers (see the module doc).
pub(crate) fn is_present(path: &str, assigned: &Assigned, schema: &crate::StateView) -> bool {
    proven(path, assigned, &[], schema)
}

/// A path is proven when some assigned entry — or some path its own
/// short-circuit proves (`local`) — is it or an ancestor of it (`run.x` proves
/// `run.x` and `run.x.hp`; a write to `run.x.a` does NOT prove the parent
/// `run.x`). dsl 0.24.0: `prev.run.*` is one snapshot, copied at run end from
/// every `run.*` value, and a `run.*` path with a `default` always holds a
/// value then — so once ANY `prev.run.*` path is proven present, a run has
/// ended and every `prev.run.<q>` whose `run.<q>` is defaulted is present.
pub(crate) fn proven(
    path: &str,
    assigned: &Assigned,
    local: &[String],
    schema: &crate::StateView,
) -> bool {
    let covers = |a: &String| {
        path.strip_prefix(a.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    if assigned.iter().any(covers) || local.iter().any(covers) {
        return true;
    }
    let Some(run_path) = path.strip_prefix("prev.") else {
        return false;
    };
    let snapshot_taken = assigned
        .iter()
        .chain(local)
        .any(|a| a.starts_with("prev.run."));
    snapshot_taken && run_path.starts_with("run.") && has_default(run_path, schema)
}

/// Whether evaluating `expr` from entry state may read an unset path: a
/// declared, undefaulted read its own short-circuits do not prove (a
/// `<match subject="@def">` domain's `unset` case, dsl 0.24.0).
pub(crate) fn may_read_unset(expr: &cel_parser::ast::Expr, schema: &crate::StateView) -> bool {
    collect_path_uses_in(expr, &|p| schema.is_family(p))
        .iter()
        .any(|u| {
            u.role == PathRole::Read
                && !is_choicelog(&u.path)
                && is_declared(&u.path, schema)
                && !has_default(&u.path, schema)
                && !proven(&u.path, &Assigned::new(), &u.local, schema)
        })
}

/// A path is declared when it exactly matches a `state:` key or is a
/// descendant field of one (`run.player` declared => `run.player.hp` reads are
/// ok), OR is a RESERVED `quest.<id>.*` path (dsl 0.2.0 §5.2): those are
/// implicitly declared UNCONDITIONALLY, independent of whether THIS
/// document's own `<quest>` fold populated the schema (a foreign-quest read
/// is always legal, never `E-UNDECLARED`) — see `cel_resolve::is_declared`,
/// which applies the identical rule for T4.3's read-site check.
pub(crate) fn is_declared(path: &str, schema: &crate::StateView) -> bool {
    is_reserved_quest_path(path) || is_reserved_entry_read(path) || schema.covers(path)
}

/// True when the schema decl that `path` resolves to (exact or nearest ancestor)
/// carries a `default` — the engine seeds it at scene entry (dsl §9.3) — OR
/// `path` is one of the two reserved quest shapes whose read is DEFINITE by
/// construction even when this document never locally folds a `<quest>` for
/// that id (a foreign-quest read must mirror the same synthetic decl the
/// owning document's own fold would produce):
///
/// * `quest.<id>.objectives.<oid>.done` (dsl 0.2.0 §5.2/§6.4) — `check_quest`
///   always seeds it with `default: false` (`match_check::check_quest`).
/// * `quest.<id>.activatedAt` (dsl 0.8.0 §5) — `Type::NarrativeTime` is
///   OPAQUE: no literal inhabits it, so it can carry no `default:`, AND the
///   only guard forms `check_read` accepts (`isSet(p)`/`has(p)`) are
///   themselves `E-TEMPORAL-ARG` on a narrative-time operand
///   ([`crate::temporal`], dsl 0.3.0 §6). A maybe-unset verdict here would
///   therefore be UNDISCHARGEABLE — every read of the anchor would error with
///   no author remedy — so the engine-populated anchor is treated as definite
///   and the `unset` case is left to the runtime, exactly as `validAt`'s own
///   semantics require. This is the one place `activatedAt` deliberately
///   diverges from `quest.<id>.state`.
/// * `quest.<id>.state` (0.21.1 T1-1) — an ALWAYS-ASSIGNED lifecycle enum,
///   `unset | active | complete | failed`: the engine writes `unset` for every
///   quest before activation, so a read is definite and `'unset'` is a value
///   (`crate::cel_paths::is_reserved_quest_state`). This used to be
///   `E-MAYBE-UNSET` on every read, with a message about `::set`.
/// * `quest.<id>.failedBy` / `quest.<id>.objectives.<oid>.failed` (dsl
///   0.24.0 §2) — engine-derived and always assigned: `failedBy` holds
///   `unset` until the quest fails, `failed` is `false` until the objective
///   fails.
///
/// `entry.<id>.read` (dsl 0.19.0 §5) always defaults to
/// `false` — the decl `crate::lore::entry_read_decl` folds for a local entry
/// — so a foreign entry's flag is definite too.
pub(crate) fn has_default(path: &str, schema: &crate::StateView) -> bool {
    is_reserved_quest_objective_done(path)
        || is_reserved_quest_activated_at(path)
        || is_reserved_quest_state(path)
        || crate::cel_paths::is_reserved_quest_failed_by(path)
        || crate::cel_paths::is_reserved_quest_objective_failed(path)
        || is_reserved_entry_read(path)
        // dsl 0.26.0 §5: bound whenever a kind beat runs.
        || path == lute_manifest::semantics::beats::OCCASION_TARGET
        // dsl 0.27.0 §3: bound by the raise its beat answers.
        || path.starts_with(&format!("{}.", lute_manifest::semantics::occasion_bind::OCCASION_PAYLOAD))
        || schema
            .lineage(path)
            .iter()
            .any(|(_, decl)| decl.default.is_some())
}

pub(crate) fn is_choicelog(path: &str) -> bool {
    path == "run.choiceLog" || path.starts_with("run.choiceLog.")
}
