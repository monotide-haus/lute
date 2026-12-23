//! Shared CEL state-path extraction (dsl §9.1/§9.4).
//!
//! Both the CEL-slot resolver (T4.3, [`crate::cel_resolve`]) and the
//! definite-assignment analysis (T4.4, [`crate::defassign`]) need to reconstruct
//! the dotted state paths (`scene.*`/`run.*`/`user.*`/`app.*`) an expression
//! *reads*. This module is the single AST walk they share: it collects the
//! **maximal** dotted `Select`/`Ident` chains (never the intermediate prefixes,
//! so `scene.player.hp` yields exactly `scene.player.hp`, not also `scene` /
//! `scene.player`) and classifies each as an ordinary [`PathRole::Read`] or a
//! guard [`PathRole::Guard`].
//!
//! A **guard** is a presence test that *tolerates* an unset path:
//! - `has(p)` — the CEL macro expands to a test-only `Select` (`select.test`).
//! - `isSet(p)` was the 0.31 DSL global; it was removed in 0.32.
//!   Per the cel-parser 0.10.1 carry-forward (T3.1/T4.3), per-node byte offsets are
//!   unavailable on a successfully parsed AST, so the caller assigns spans from the
//!   enclosing slot; this walk yields only the reconstructed path strings + roles.

use cel_parser::ast::{CallExpr, EntryExpr, Expr, operators as op};
use lute_manifest::semantics::cel_paths::{
    EnginePath, EnginePathType, RESERVED_PATHS, reserved_entry_id, reserved_path,
};

/// State-tier roots that introduce a declared state-path read (dsl §9.1).
/// Tier-GENERAL: kept scalar-agnostic on purpose (0.3.0's relational tiers
/// reuse this same list, dsl 0.2.0 §5). `entry` (dsl 0.19.0 §5) is a
/// read-only root: its only declared shape is the reserved
/// [`is_reserved_entry_read`] path, so any other `entry.*` read is
/// `E-UNDECLARED` and every `entry.*` write is rejected. `prev` (dsl 0.23.0
/// §6) is read-only too: `prev.run.<path>` mirrors each declared `run.<path>`.
/// So is `clock` (dsl 0.24.0 §1): the declared clock's derived paths. And
/// `occasion` (dsl 0.26.0 §5): a kind beat's `occasion.target`.
/// `season` (dsl 0.27.0 §5): a declared season's tier `season.<name>.*`.
/// The list itself is the reserved-names table's ([`lute_manifest::reserved`]).
pub const STATE_ROOTS: &[&str] = lute_manifest::reserved::STATE_ROOTS;

/// dsl 0.27.0 §3: the family a `{{<path>[occasion.target]}}` interpolation
/// reads — `user.bond` for `user.bond[occasion.target]`, `run.visits.lab-b2`
/// for `run.visits["lab-b2"][occasion.target]` — canonical, or `None` for
/// any other text. The family is a static state path and the index is
/// exactly the kind beat's member: the one computed read `{{…}}` admits.
pub fn occasion_indexed_family(raw: &str) -> Option<String> {
    let family = raw
        .strip_suffix(']')?
        .strip_suffix(lute_manifest::semantics::beats::OCCASION_TARGET)?
        .strip_suffix('[')?;
    text_state_path(family)
}

/// The canonical path `text` spells when the whole of it is a static state
/// path — a state root, then `.name` / quoted-index segments, each a name
/// (`run.visits["lab-b2"]` → `run.visits.lab-b2`) — or `None`. Whether a
/// name is spelled so a condition can read it is [`glued_state_paths`]'s.
pub fn text_state_path(text: &str) -> Option<String> {
    let segs = lute_cel::path::parse_path_text(text)?;
    (segs.iter().all(|s| lute_manifest::ident::is_name(s))
        && STATE_ROOTS.contains(&segs[0].as_str()))
    .then(|| lute_manifest::text::render_path(&segs))
}

/// How a state path appears in an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathRole {
    /// An ordinary value read (subject to definite-assignment, dsl §9.4).
    Read,
    /// A presence test (`has(p)`) in a **dominating** position.
    Guard,
    /// A presence test in a non-dominating position.
    WeakGuard,
}

/// One reconstructed state path plus how it was used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathUse {
    pub path: String,
    pub role: PathRole,
    pub local: Vec<String>,
}

/// `true` when `path`'s leading segment is a state tier (`scene`/`run`/…).
pub(crate) fn is_state_path(path: &str) -> bool {
    path.split('.')
        .next()
        .is_some_and(|root| STATE_ROOTS.contains(&root))
}

/// The engine-owned paths each document's schema folds from the construct
/// that declares them (their type is that construct's): readable where the
/// construct is in scope, never declared in `state:` (`E-STATE-DECL`) and
/// never `::set`.
pub const FOLDED_ENGINE_PATHS: &[EnginePath] = &[
    EnginePath {
        shape: "scene.choices.<branch>",
        ty: EnginePathType::Folded,
        tier: "scene",
        meaning: "the choice a `<branch>` / `<hub>` took: one of its choice ids, `unset` before",
    },
    EnginePath {
        shape: "scene.visited.<hub>.<choice>",
        ty: EnginePathType::Folded,
        tier: "scene",
        meaning: "that `<hub>` choice was ever taken (bool)",
    },
    EnginePath {
        shape: "occasion.target",
        ty: EnginePathType::Folded,
        tier: "occasion",
        meaning: "in a beat of a targeted occasion: the member the answered raise is for",
    },
    EnginePath {
        shape: "occasion.payload.<field>",
        ty: EnginePathType::Folded,
        tier: "occasion",
        meaning: "in a beat of an occasion with a `payload:`: that field of the answered raise",
    },
    EnginePath {
        shape: "clock.<field>",
        ty: EnginePathType::Folded,
        tier: "run",
        meaning: "derived from the declared `clock:` (day, slot, weekday, index, ended …)",
    },
    EnginePath {
        shape: "prev.<path>",
        ty: EnginePathType::Folded,
        tier: "run",
        meaning: "the previous run's (or season window's) value of `<path>`",
    },
];

/// `true` when the engine owns `path`: a [`RESERVED_PATHS`] path, or one in
/// a namespace `state:` may not declare (`scene.choices.*`,
/// `scene.visited.*`, `occasion.*`, `clock.*`, `entry.*`, `prev.*` — the
/// shapes of [`FOLDED_ENGINE_PATHS`]).
pub fn is_engine_owned_path(path: &str) -> bool {
    reserved_path(path).is_some() || crate::meta::engine_namespace(path).is_some()
}

/// `true` for the user-tier `entry.<id>.everRead` flag (dsl 0.22.0 §7) — the
/// one reserved entry flag a new run does not reset.
pub fn is_entry_ever_read(path: &str) -> bool {
    reserved_entry_id(path).is_some() && path.ends_with(".everRead")
}

/// `true` for any path rooted at the read-only `entry` tier (dsl 0.19.0 §5:
/// "writing an `entry.*` path is rejected, as writing a `quest.*` path is").
pub(crate) fn is_entry_path(path: &str) -> bool {
    path.split('.').next() == Some("entry")
}

/// `true` specifically for the `quest.<id>.activatedAt` reserved shape (3
/// segments, segment 2 == `activatedAt`) — the sub-case of
/// [`is_reserved_quest_path`] that `check_quest` seeds with a
/// [`lute_manifest::types::Type::NarrativeTime`] decl (dsl 0.8.0 §5): the
/// quest-instance activation instant, engine-populated at the
/// `unset → active` transition.
///
/// Needed as its own predicate at three sites where the three reserved shapes
/// diverge: the narrative-time classification in [`crate::temporal`] (a
/// FOREIGN quest's anchor is readable but never folded into this document's
/// schema, so `resolve_type` alone cannot see it), the definite-assignment
/// exemption in [`crate::defassign`], and the `<match>` domain synthesis in
/// [`crate::match_check`] (narrative time is opaque — `Domain::Infinite`, not
/// the lifecycle enum `quest.<id>.state` carries).
pub(crate) fn is_reserved_quest_activated_at(path: &str) -> bool {
    matches!(
        path.split('.').collect::<Vec<&str>>().as_slice(),
        ["quest", _, "activatedAt"]
    )
}

/// `quest.<id>.state` (3 segments, segment 2 == `state`, non-empty id) — the
/// quest LIFECYCLE ENUM. 0.21.1 T1-1: it is always assigned
/// (`unset | active | complete | failed` — the engine writes `unset` for every
/// known quest before activation), so it is never maybe-unset, `'unset'` is a
/// member rather than a misspelled sentinel. Every checker site that reasons
/// about unset-ness asks this predicate.
pub(crate) fn is_reserved_quest_state(path: &str) -> bool {
    matches!(
        path.split('.').collect::<Vec<&str>>().as_slice(),
        ["quest", id, "state"] if !id.is_empty()
    )
}

/// `true` specifically for `quest.<id>.failedBy` (dsl 0.24.0 §2) — the
/// sub-case of [`is_reserved_quest_path`] that is the failure-reason enum
/// ([`QUEST_FAILED_BY`]). Like `quest.<id>.state` it is always assigned (the
/// engine stores `unset` until the quest fails) and never folded into a
/// document's schema: every quest's, local or foreign, is admitted by shape
/// and typed here.
pub(crate) fn is_reserved_quest_failed_by(path: &str) -> bool {
    matches!(
        path.split('.').collect::<Vec<&str>>().as_slice(),
        ["quest", id, "failedBy"] if !id.is_empty()
    )
}

/// `true` specifically for `quest.<id>.objectives.<oid>.failed` (dsl 0.24.0
/// §2) — the sub-case of [`is_reserved_quest_path`] that is an objective's
/// failure flag: a `bool` defaulting to `false`, always assigned, never
/// folded into a document's schema (admitted by shape, like a foreign
/// quest's `done`).
pub(crate) fn is_reserved_quest_objective_failed(path: &str) -> bool {
    matches!(
        path.split('.').collect::<Vec<&str>>().as_slice(),
        ["quest", _, "objectives", _, "failed"]
    )
}

/// `E-PATH-IDENT`: a name outside the name rule, or a name that is not an
/// identifier written after a `.` in a state path (`quest.zero-coke-001`),
/// which CEL reads as a subtraction — it is written as a quoted index,
/// `quest["zero-coke-001"]`.
pub const E_PATH_IDENT: &str = lute_syntax::parser::E_PATH_IDENT;

/// Every state path in the CEL text `raw` written with a name that is not
/// an identifier after a `.` ([`lute_cel::path::glued_paths`] over the state
/// roots).
pub(crate) fn glued_state_paths(raw: &str) -> Vec<lute_cel::path::GluedPath> {
    lute_cel::path::glued_paths(raw, |root| STATE_ROOTS.contains(&root))
}

/// The one name rule for a quest id and an objective id (`what` names
/// which): each is ONE segment of the reserved `quest.<id>.state` /
/// `quest.<id>.objectives.<oid>.done` paths. `None` when `id` is one; else
/// why not, as an `E-PATH-IDENT` message.
pub(crate) fn quest_id_fault(what: &str, id: &str) -> Option<String> {
    if id.is_empty() {
        return None;
    }
    lute_manifest::ident::name_fault(&format!("{what} id"), id)
}

/// Collect every maximal state-path use in `expr` (recursing into all
/// sub-expressions: call args, list/map/struct elements, comprehensions).
/// No path is known to be a `per:` family, so `'m' in p` reads `p`
/// ([`collect_path_uses_in`]).
pub fn collect_path_uses(expr: &Expr) -> Vec<PathUse> {
    collect_path_uses_in(expr, &|_| false)
}

/// [`collect_path_uses`], where `is_family` says which static paths are
/// `per:` families: `'<m>' in <family>` (a string literal member) is the
/// presence guard of `<family>.<m>`, exactly as `has()` of the dotted member
/// (0.49.0 §5.3), not a read of the family.
pub fn collect_path_uses_in(expr: &Expr, is_family: &dyn Fn(&str) -> bool) -> Vec<PathUse> {
    let mut walk = Walk {
        out: Vec::new(),
        local: Vec::new(),
        is_family,
    };
    walk.expr(expr, true);
    walk.out
}

/// How a hint writes the canonical dotted `path` in a condition: the root
/// bare, then each segment after a `.` when it is a CEL identifier, else as
/// a single-quoted index (`user.stepRank['look-around']`), so the spelling
/// also fits inside a double-quoted attribute.
pub(crate) fn cel_spelling(path: &str) -> String {
    let mut out = String::new();
    for (i, seg) in path.split('.').enumerate() {
        if i == 0 {
            out.push_str(seg);
        } else if lute_manifest::ident::is_ident(seg) {
            out.push('.');
            out.push_str(seg);
        } else {
            out.push_str("['");
            out.push_str(seg);
            out.push_str("']");
        }
    }
    out
}

/// The one presence-test spelling every message that names a guard uses
/// (0.49.0 §5.3), or `None` when no guard can be written for `path`:
/// - `has(<path>)` / `!has(<path>)` when every segment after the root is a
///   CEL identifier;
/// - `'<m>' in <family>` / `!('<m>' in <family>)` when the last segment is
///   a member of the `per:` family `is_family` names and is not an
///   identifier;
/// - `None` for any other path with a non-identifier segment: a message
///   then names only its `after:` / `default:` remedies.
pub(crate) fn presence_test(
    path: &str,
    negated: bool,
    is_family: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let not = if negated { "!" } else { "" };
    if path.split('.').skip(1).all(lute_manifest::ident::is_ident) {
        return Some(format!("{not}has({path})"));
    }
    let (family, member) = path.rsplit_once('.')?;
    if !is_family(family) {
        return None;
    }
    let test = format!("'{member}' in {}", cel_spelling(family));
    Some(if negated { format!("!({test})") } else { test })
}

/// `'<m>' in <family>` with `<family>` a static state path `is_family`
/// accepts and `<m>` a string literal: the member path `<family>.<m>`.
pub(crate) fn member_test(call: &CallExpr, is_family: &dyn Fn(&str) -> bool) -> Option<String> {
    if call.target.is_some() || call.func_name != op::IN {
        return None;
    }
    let [key, family] = call.args.as_slice() else {
        return None;
    };
    let Expr::Literal(cel_parser::reference::Val::String(member)) = &key.expr else {
        return None;
    };
    let family = select_path(&family.expr).filter(|p| is_state_path(p) && is_family(p))?;
    Some(format!("{family}.{member}"))
}

/// The path-use walk: `local` is the stack of paths the enclosing
/// short-circuits prove at the current position ([`PathUse::local`]);
/// `is_family` names the `per:` families ([`collect_path_uses_in`]).
struct Walk<'f> {
    out: Vec<PathUse>,
    local: Vec<String>,
    is_family: &'f dyn Fn(&str) -> bool,
}
impl Walk<'_> {
    fn push(&mut self, path: String, role: PathRole) {
        if is_state_path(&path) {
            let local = if role == PathRole::Read {
                self.local.clone()
            } else {
                Vec::new()
            };
            self.out.push(PathUse { path, role, local });
        }
    }

    /// Walk `expr` with `proved` in the local proof set for its duration only.
    fn under(&mut self, expr: &Expr, dominating: bool, proved: Vec<String>) {
        let depth = self.local.len();
        self.local.extend(proved);
        self.expr(expr, dominating);
        self.local.truncate(depth);
    }

    fn expr(&mut self, expr: &Expr, dominating: bool) {
        match expr {
            Expr::Ident(name) => self.push(name.clone(), PathRole::Read),
            Expr::Select(sel) => {
                let role = if sel.test {
                    if dominating {
                        PathRole::Guard
                    } else {
                        PathRole::WeakGuard
                    }
                } else {
                    PathRole::Read
                };
                if let Some(path) = select_path(expr) {
                    self.push(path, role);
                } else {
                    self.expr(&sel.operand.expr, false);
                }
            }
            Expr::Call(_) if is_path_index(expr) => {
                if let Some(path) = select_path(expr) {
                    self.push(path, PathRole::Read);
                }
            }
            Expr::Call(call) => {
                if let Some(path) = is_set_arg(call).or_else(|| member_test(call, self.is_family)) {
                    let role = if dominating {
                        PathRole::Guard
                    } else {
                        PathRole::WeakGuard
                    };
                    self.push(path, role);
                    return;
                }
                if call.target.is_none() {
                    match (call.func_name.as_str(), call.args.as_slice()) {
                        (op::LOGICAL_AND, [a, b]) => {
                            self.expr(&a.expr, dominating);
                            let proved = proved_if(&a.expr, true, self.is_family);
                            self.under(&b.expr, dominating, proved);
                            return;
                        }
                        (op::LOGICAL_OR, [a, b]) => {
                            self.expr(&a.expr, false);
                            let proved = proved_if(&a.expr, false, self.is_family);
                            self.under(&b.expr, false, proved);
                            return;
                        }
                        (op::CONDITIONAL, [c, then, other]) => {
                            self.expr(&c.expr, false);
                            let (yes, no) = (
                                proved_if(&c.expr, true, self.is_family),
                                proved_if(&c.expr, false, self.is_family),
                            );
                            self.under(&then.expr, false, yes);
                            self.under(&other.expr, false, no);
                            return;
                        }
                        _ => {}
                    }
                }
                if let Some(target) = &call.target {
                    self.expr(&target.expr, false);
                }
                for arg in &call.args {
                    self.expr(&arg.expr, false);
                }
            }
            Expr::List(list) => {
                for el in &list.elements {
                    self.expr(&el.expr, false);
                }
            }
            Expr::Map(map) => {
                for entry in &map.entries {
                    self.entry(&entry.expr);
                }
            }
            Expr::Struct(st) => {
                for entry in &st.entries {
                    self.entry(&entry.expr);
                }
            }
            Expr::Comprehension(c) => {
                self.expr(&c.iter_range.expr, false);
                self.expr(&c.accu_init.expr, false);
                self.expr(&c.loop_cond.expr, false);
                self.expr(&c.loop_step.expr, false);
                self.expr(&c.result.expr, false);
            }
            Expr::Literal(_) | Expr::Unspecified => {}
        }
    }

    fn entry(&mut self, entry: &EntryExpr) {
        match entry {
            EntryExpr::MapEntry(m) => {
                self.expr(&m.key.expr, false);
                self.expr(&m.value.expr, false);
            }
            EntryExpr::StructField(f) => self.expr(&f.value.expr, false),
        }
    }
}

/// The static state path of a legacy 0.31 `isSet(p)` call, or `None`.
fn is_set_arg(call: &CallExpr) -> Option<String> {
    if call.target.is_some()
        || !call.func_name.eq_ignore_ascii_case("isSet")
        || call.args.len() != 1
    {
        return None;
    }
    select_path(&call.args[0].expr).filter(|p| is_state_path(p))
}
/// The state paths provably set whenever `expr` evaluates to `outcome`:
/// `has(p)` and `'m' in <family>` ([`member_test`], 0.49.0 §5.3) prove `p`
/// / `<family>.m` when true, `!e` flips the outcome, a true `a && b` (a
/// false `a || b`) proves what either side does, and a false `a && b` (a
/// true `a || b`) only what both sides do. Anything else proves nothing.
pub(crate) fn proved_if(
    expr: &Expr,
    outcome: bool,
    is_family: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    match expr {
        Expr::Select(sel) if sel.test => match select_path(expr) {
            Some(p) if outcome && is_state_path(&p) => vec![p],
            _ => Vec::new(),
        },
        Expr::Call(call) => {
            if let Some(p) = is_set_arg(call).or_else(|| member_test(call, is_family)) {
                return if outcome { vec![p] } else { Vec::new() };
            }
            if call.target.is_some() {
                return Vec::new();
            }
            let both = |a: &Expr, b: &Expr, o: bool| -> (Vec<String>, Vec<String>) {
                (proved_if(a, o, is_family), proved_if(b, o, is_family))
            };
            match (call.func_name.as_str(), call.args.as_slice()) {
                (op::LOGICAL_NOT, [a]) => proved_if(&a.expr, !outcome, is_family),
                (op::LOGICAL_AND | op::LOGICAL_OR, [a, b]) => {
                    let (mut l, r) = both(&a.expr, &b.expr, outcome);
                    // `&&` true / `||` false: every operand took `outcome`.
                    if (call.func_name == op::LOGICAL_AND) == outcome {
                        l.extend(r);
                    } else {
                        l.retain(|p| r.contains(p));
                    }
                    l
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

/// The canonical dotted path of a static path expression — an `Ident`, then
/// `.field` selections and quoted-name indexes: `quest["zero-coke-001"].state`
/// is `quest.zero-coke-001.state`, the same path as a bare spelling
/// ([`lute_cel::path::static_path`]). `None` for anything else.
pub(crate) fn select_path(expr: &Expr) -> Option<String> {
    lute_cel::path::static_path_string(expr)
}

/// Every static path ([`select_path`]) written anywhere in `expr`, at any
/// depth — the paths a type decision over `expr` may look up.
pub(crate) fn every_static_path(expr: &Expr, out: &mut std::collections::BTreeSet<String>) {
    if let Some(path) = select_path(expr) {
        out.insert(path);
    }
    let mut sub = |e: &Expr| every_static_path(e, out);
    match expr {
        Expr::Select(sel) => sub(&sel.operand.expr),
        Expr::Call(call) => {
            if let Some(target) = &call.target {
                sub(&target.expr);
            }
            for arg in &call.args {
                sub(&arg.expr);
            }
        }
        Expr::List(list) => {
            for el in &list.elements {
                sub(&el.expr);
            }
        }
        Expr::Map(map) => {
            for entry in &map.entries {
                match &entry.expr {
                    EntryExpr::MapEntry(m) => {
                        sub(&m.key.expr);
                        sub(&m.value.expr);
                    }
                    EntryExpr::StructField(f) => sub(&f.value.expr),
                }
            }
        }
        Expr::Struct(st) => {
            for entry in &st.entries {
                match &entry.expr {
                    EntryExpr::MapEntry(m) => {
                        sub(&m.key.expr);
                        sub(&m.value.expr);
                    }
                    EntryExpr::StructField(f) => sub(&f.value.expr),
                }
            }
        }
        Expr::Comprehension(c) => {
            for e in [
                &c.iter_range,
                &c.accu_init,
                &c.loop_cond,
                &c.loop_step,
                &c.result,
            ] {
                sub(&e.expr);
            }
        }
        Expr::Ident(_) | Expr::Literal(_) | Expr::Unspecified => {}
    }
}

/// `true` for a quoted-name index that is a static path (`run.visits["lab-b2"]`):
/// the `Call` shape a walk must read as a path, like a `Select`, rather than
/// descend into.
pub(crate) fn is_path_index(expr: &Expr) -> bool {
    matches!(expr, Expr::Call(c) if c.func_name == op::INDEX) && select_path(expr).is_some()
}

/// The nearest DECLARED state path to `path` within `max_dist` edits (dsl
/// 0.5.0 §2.2): `None` when nothing declared is close enough, `path` itself
/// is already declared (distance 0 is excluded — no self-suggestion), or the
/// schema declares nothing. Ties broken by `BTreeMap` key order (stable,
/// deterministic).
pub(crate) fn nearest_declared_path(
    path: &str,
    schema: &crate::StateView,
    max_dist: usize,
) -> Option<String> {
    let keys: Vec<std::borrow::Cow<'_, str>> = schema.keys().collect();
    lute_manifest::suggest::nearest(path, keys.iter().map(std::convert::AsRef::as_ref), max_dist)
        .map(str::to_string)
}

/// The message for a read of an undeclared path under an engine namespace —
/// `quest.<id>.*`, `entry.<id>.*`, `scene.choices` / `scene.visited`, or
/// `occasion.*` — built from [`RESERVED_PATHS`] and [`FOLDED_ENGINE_PATHS`]:
/// what that namespace holds, and the nearest shape filled with the path's
/// own ids (`quest.q1.status` → `quest.q1.state`, `entry.e.everread` →
/// `entry.e.everRead`). `None` for any other path (`clock.*`, `prev.*` and
/// `season.*` are judged by their own declarations). `declared` filters a
/// `scene.*` suggestion: only this scene's branches and hubs are readable.
/// `occasion.payload.*` is the caller's (it names the occasion's `payload:`).
pub(crate) fn engine_path_hint(path: &str, declared: &dyn Fn(&str) -> bool) -> Option<String> {
    use lute_manifest::suggest::nearest;
    let segs: Vec<&str> = path.split('.').collect();
    let root = segs[0];
    let rows: Vec<&EnginePath> = RESERVED_PATHS
        .iter()
        .chain(FOLDED_ENGINE_PATHS)
        .filter(|r| r.shape.split('.').next() == Some(root))
        .collect();
    match root {
        "quest" | "entry" => {}
        "scene" => {
            let sub = segs.get(1).copied().unwrap_or_default();
            let subs = ["choices", "visited"];
            if !subs.contains(&sub) && nearest(sub, subs, 2).is_none() {
                return None;
            }
        }
        "occasion" if path == lute_manifest::semantics::beats::OCCASION_TARGET => {
            return Some(format!(
                "`{path}` has a value only in a beat or entry that targets a kind \
                 (`target=\"kind:<kind>\"`) or runs once for each member of one \
                 (`for=\"kind:<kind>\"`), and nothing here does — read `{path}` there, or read \
                 something this condition has"
            ));
        }
        "occasion" => {}
        _ => return None,
    }
    // Each shape with its `<name>` segments filled from the path's own.
    let filled: Vec<String> = rows
        .iter()
        .map(|r| {
            r.shape
                .split('.')
                .enumerate()
                .map(|(i, w)| match segs.get(i) {
                    Some(got) if w.starts_with('<') => *got,
                    _ => w,
                })
                .collect::<Vec<_>>()
                .join(".")
        })
        .collect();
    let usable = |c: &&str| !c.contains('<') && (root != "scene" || declared(c));
    let whole = nearest(path, filled.iter().map(String::as_str).filter(usable), 2);
    // Else the last segment against the leaves of the shapes that agree on
    // everything before it (`objectives.o.complete` → `done`).
    let leaf = || {
        let (prefix, leaf) = path.rsplit_once('.')?;
        let leaves = filled
            .iter()
            .filter_map(|c| c.rsplit_once('.'))
            .filter(|(p, _)| *p == prefix)
            .map(|(_, l)| l);
        let near = nearest(leaf, leaves, 2)?;
        Some(format!("{prefix}.{near}"))
    };
    let suggestion = whole
        .map(str::to_string)
        .or_else(leaf)
        .filter(|s| usable(&s.as_str()))
        .map_or_else(String::new, |s| format!(" — did you mean `{s}`?"));
    let listing = |rows: &[&EnginePath]| {
        rows.iter()
            .map(|r| format!("`{}`", r.shape))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Some(match root {
        "quest" | "entry" => {
            let head = format!("{root}.<{root}>.");
            if let Some(dotted) = dotted_id_read(path, &head, &rows) {
                return Some(dotted);
            }
            let keys: Vec<String> = rows
                .iter()
                .map(|r| format!("`{}`", r.shape.trim_start_matches(head.as_str())))
                .collect();
            format!(
                "`{path}` is not a path the engine keeps{suggestion}: every `{root}.<id>` has {} \
                 — the engine sets them, so `state:` does not declare them",
                keys.join(", ")
            )
        }
        "scene" => format!(
            "`{path}` is not a choice of this scene{suggestion}: the engine keeps {} for this \
             scene's own `<branch>` / `<hub>` ids, and `scene.*` ends with its scene — to read a \
             pick another scene made, record it with `into=\"run.…\"` on that choice",
            listing(&rows)
        ),
        _ => format!(
            "`{path}` is not a path the engine keeps{suggestion}: `occasion.*` has {} while a beat \
             answers its occasion",
            listing(&rows)
        ),
    })
}

/// A `quest.<id>…` / `entry.<id>…` read whose id has a `.` (`quest.wing.hush
/// .state`): the path is one the engine keeps once the id is one name. The
/// id is refused where it is declared (`E-PATH-IDENT`), so the read says how
/// the two go together — `None` when no split of the path reads that way.
fn dotted_id_read(path: &str, head: &str, rows: &[&EnginePath]) -> Option<String> {
    let segs: Vec<&str> = path.split('.').collect();
    let root = segs[0];
    let fits = |rest: &[&str]| {
        rows.iter().any(|r| {
            let tail: Vec<&str> = r.shape.trim_start_matches(head).split('.').collect();
            tail.len() == rest.len()
                && tail
                    .iter()
                    .zip(rest)
                    .all(|(t, s)| t.starts_with('<') || t == s)
        })
    };
    (3..segs.len()).find_map(|end| {
        let id = &segs[1..end];
        if !fits(&segs[end..]) || id.iter().any(|s| s.is_empty()) {
            return None;
        }
        let one: String = id
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mut c = s.chars();
                match c.next() {
                    Some(f) if i > 0 => f.to_uppercase().chain(c).collect(),
                    _ => (*s).to_string(),
                }
            })
            .collect();
        let rest = segs[end..].join(".");
        Some(format!(
            "`{path}` reads {root} `{}`, but a {root} id is one name (no `.`), so this path never \
             names it — rename the {root} (for example `{one}`) and read `{root}.{one}.{rest}`",
            id.join(".")
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shape with every `<name>` segment filled in.
    fn instance(shape: &str) -> String {
        shape
            .split('.')
            .map(|s| if s.starts_with('<') { "x" } else { s })
            .collect::<Vec<_>>()
            .join(".")
    }

    /// Every folded engine shape is one `state:` refuses to declare, so the
    /// table `lute context` prints cannot name a path the checker lets an
    /// author own.
    #[test]
    fn every_folded_engine_shape_is_refused_as_a_declaration() {
        for p in FOLDED_ENGINE_PATHS.iter().chain(RESERVED_PATHS) {
            let path = instance(p.shape);
            assert!(is_engine_owned_path(&path), "{path}");
        }
        assert!(!is_engine_owned_path("run.day"));
        assert!(!is_engine_owned_path("quest.q.notes"));
    }
}
