//! The guard-slot literal lint: comparisons a slot gets wrong.

use super::{Constant, DecideCtx, Decided, decide, domain_contains, resolve_domain};
use crate::cel_expand::{DefTable, expand_cel};
use crate::match_check::{Domain, DomainValue};
use cel_parser::ast::{EntryExpr, Expr, IdedExpr, operators as op};
use cel_parser::reference::Val;

/// One literal comparison a guard slot gets wrong. `subject` is a
/// best-effort display name for the message (a dotted state path, `$`, or a
/// bound component param's bare name); `via` names the `@def` whose body
/// writes the literal when the slot's own text does not
/// ([`crate::cel_expand::def_chain_label`]); `id` is the comparison `Call`
/// node's own arena id — used ONLY internally by
/// [`analyze_literal_comparisons`]'s causality substitution, never read
/// outside this file.
pub(crate) struct LiteralCmpHit {
    pub subject: String,
    pub kind: LiteralCmpKind,
    pub via: Option<String>,
    id: u64,
}

/// What is wrong with one [`LiteralCmpHit`].
pub(crate) enum LiteralCmpKind {
    /// dsl 0.5.2 §2.1: `S ==/!= 'unset'` with `S` a maybe-unset
    /// finite-domain subject and the string `'unset'` FOREIGN to `S`'s
    /// domain (not a declared enum member literally named `unset`) — the
    /// DSL's unset sentinel misspelt. `not_equals` distinguishes
    /// `S != 'unset'` (decides true, R2) from `S == 'unset'` (decides false —
    /// a candidate `E-ARM-DEAD` root, §2.3).
    /// `unset_test` is the subject's negated presence test
    /// ([`crate::cel_paths::presence_test`], 0.49.0 §5.3) and `spelling` the
    /// subject as a condition writes it — both for a state-path subject;
    /// `None` (`unset_test`) when no guard can be written.
    UnsetSentinel {
        not_equals: bool,
        unset_test: Option<String>,
        spelling: Option<String>,
    },
    /// dsl 0.26.0: a string literal compared (`==`, `!=`, either operand
    /// order, or an `in [...]` element) against a subject whose finite
    /// domain is a set of strings — an enum path, `occasion.target`, a
    /// quest's `state`/`failedBy`, a branch's `scene.choices.*`, an enum
    /// param — that has no such member: a typo, `E-WHEN-LITERAL-DOMAIN`.
    /// `members` is the subject's domain, in declaration order.
    ForeignMember {
        literal: String,
        members: Vec<String>,
    },
    /// dsl 0.28.0 §1: a literal of another type compared with a subject of
    /// a decided domain (`run.knows == 1`, `run.day == 'monday'`). Reported
    /// as `E-CEL-TYPE` by [`crate::cel_types`] on every slot; collected here
    /// only so the mistyped comparison owns the dead guard it causes.
    TypeMismatch,
}

/// One operand order of the dsl 0.28.0 §1 type trigger: `subject` resolves
/// to a decided domain (bools, strings, whole numbers or numbers) and
/// `other` is a literal of another type.
fn type_mismatch_operand(subject: &Expr, other: &Expr, ctx: &DecideCtx<'_>) -> bool {
    let Expr::Literal(lit) = other else {
        return false;
    };
    let Some(dom) = resolve_domain(subject, ctx).filter(|d| d.resolved) else {
        return false;
    };
    let is_str = matches!(lit, Val::String(_));
    let is_bool = matches!(lit, Val::Boolean(_));
    let is_num = matches!(lit, Val::Int(_) | Val::UInt(_) | Val::Double(_));
    match &dom.domain {
        Domain::Number | Domain::IntNumber | Domain::IntRange { .. } => is_str || is_bool,
        Domain::Finite(vals) if vals.is_empty() => false,
        Domain::Finite(vals) if vals.iter().all(|v| matches!(v, DomainValue::Bool(_))) => {
            is_str || is_num
        }
        Domain::Finite(vals) if vals.iter().all(|v| matches!(v, DomainValue::Str(_))) => {
            is_bool || is_num
        }
        _ => false,
    }
}

/// dsl 0.5.2 §2.1/§2.3: the full analysis of one CEL guard slot.
pub(crate) struct LiteralCmpAnalysis {
    /// EVERY distinct faulty comparison found (§2.1: "scans every
    /// comparison sub-expression, not only a top-level guard") — one
    /// diagnostic per hit.
    pub hits: Vec<LiteralCmpHit>,
    /// §2.3: "that comparison is its root" — `true` iff `hits` is
    /// non-empty AND substituting an UNDECIDED placeholder for every
    /// detected comparison (so the guard reasons about it exactly as
    /// little as an ordinary state-path read) no longer lets the guard
    /// decide `false`. `false` when the guard is ALSO independently dead
    /// for another reason (a literal `false`, `@never`, …) — that
    /// independent deadness must still surface as `E-ARM-DEAD`, so the
    /// diagnostics can pile on when genuinely warranted. Meaningful only
    /// when the ORIGINAL guard itself decides `Some(Decided::Bool(false))`;
    /// callers only ever consult this flag inside that branch.
    pub load_bearing_for_false: bool,
}

impl LiteralCmpAnalysis {
    /// The literal comparisons alone are why the guard decides false: the
    /// diagnostics they raise own the dead-guard root (§2.3, D4).
    pub(crate) fn owns_dead_guard(&self) -> bool {
        !self.hits.is_empty() && self.load_bearing_for_false
    }
}

/// Best-effort display name for a resolved-domain subject expr (§2.2's
/// message names the path): a dotted state path (`cel_paths::select_path`),
/// the substituted `$` marker, or a bound component param's bare name
/// (stripped of `lute_cel::REF_MARKER`) — the SAME three subject shapes
/// [`resolve_domain`] itself resolves.
fn subject_display(expr: &Expr) -> Option<String> {
    if let Expr::Ident(name) = expr {
        if name == "_" {
            return Some("$".to_string());
        }
        if let Some(param) = name.strip_prefix(lute_cel::REF_MARKER) {
            return Some(param.to_string());
        }
    }
    crate::cel_paths::select_path(expr)
}

/// One operand order of §2.1's trigger: `subject ==/!= 'unset'`. `None`
/// unless ALL THREE conditions hold: `other` is literally the STRING
/// `'unset'` (never CEL's `null` — the real *unset* sentinel, `Constant::Unset`
/// elsewhere in this file); `subject` resolves — via the SAME
/// [`resolve_domain`] R2 uses — to a `resolved`, maybe-unset, FINITE domain;
/// and `'unset'` is foreign to it (checked with the SAME [`domain_contains`]
/// R2 uses, so the lint and R2 can never disagree about domain membership).
/// Returns the subject's display name and, for a state-path subject, its
/// canonical path — `not_equals`/`id` are attached by the caller, which
/// already knows the enclosing `Call` node.
fn unset_sentinel_operand(
    subject: &Expr,
    other: &Expr,
    ctx: &DecideCtx<'_>,
) -> Option<(String, Option<String>)> {
    let Expr::Literal(Val::String(s)) = other else {
        return None;
    };
    if s != "unset" {
        return None;
    }
    let dom = resolve_domain(subject, ctx)?;
    if !dom.resolved || !dom.maybe_unset || !matches!(dom.domain, Domain::Finite(_)) {
        return None;
    }
    if domain_contains(&dom, &Constant::Value(Decided::Str(s.clone()))) {
        return None; // in-domain: a legit enum member literally named `unset`
    }
    let path =
        crate::cel_paths::select_path(subject).filter(|p| crate::cel_paths::is_state_path(p));
    Some((
        subject_display(subject).unwrap_or_else(|| "this subject".to_string()),
        path,
    ))
}

/// One operand order of the dsl 0.26.0 foreign-member trigger:
/// `subject ==/!= 'lit'` (or one `in` element), where `subject` resolves —
/// via the SAME [`resolve_domain`] R2 uses — to a `resolved` FINITE domain
/// of strings and `'lit'` is not one of them (the SAME [`domain_contains`]
/// R2 uses, so the diagnostic and R2 never disagree about membership).
/// Returns the subject's display name, the literal and the members. A
/// bool domain is left alone: a string against it is a type question.
fn foreign_member_operand(
    subject: &Expr,
    other: &Expr,
    ctx: &DecideCtx<'_>,
) -> Option<(String, String, Vec<String>)> {
    let Expr::Literal(Val::String(s)) = other else {
        return None;
    };
    let dom = resolve_domain(subject, ctx)?;
    let Domain::Finite(vals) = &dom.domain else {
        return None;
    };
    let members: Vec<String> = vals
        .iter()
        .filter_map(|v| match v {
            DomainValue::Str(m) => Some(m.clone()),
            DomainValue::Bool(_) => None,
        })
        .collect();
    if !dom.resolved
        || members.is_empty()
        || domain_contains(&dom, &Constant::Value(Decided::Str(s.clone())))
    {
        return None;
    }
    let name = subject_display(subject).unwrap_or_else(|| "this subject".to_string());
    Some((name, s.clone(), members))
}

/// The guard-slot literal lint: collect EVERY faulty literal comparison in
/// `ided`'s tree — nested inside `&&`/`||`/`!`/anything else, not only a
/// top-level comparison. Recurses the whole closed CEL-profile shape
/// (mirrors `cel_paths::walk`) AND into a matched comparison's own operands
/// (a pathological `S == (T == 'unset' ? a : b)` still finds the inner
/// mistake), so a mistake buried anywhere is found. A comparison that
/// misspells the unset sentinel (dsl 0.5.2 §2.1) is reported as that, never
/// also as a foreign member.
fn collect_literal_cmp(ided: &IdedExpr, ctx: &DecideCtx<'_>, out: &mut Vec<LiteralCmpHit>) {
    match &ided.expr {
        Expr::Call(c) => {
            if (c.func_name == op::EQUALS || c.func_name == op::NOT_EQUALS) && c.args.len() == 2 {
                let not_equals = c.func_name == op::NOT_EQUALS;
                let (a, b) = (&c.args[0].expr, &c.args[1].expr);
                if let Some((subject, path)) =
                    unset_sentinel_operand(a, b, ctx).or_else(|| unset_sentinel_operand(b, a, ctx))
                {
                    let is_family = |p: &str| ctx.schema.is_family(p);
                    out.push(LiteralCmpHit {
                        subject,
                        kind: LiteralCmpKind::UnsetSentinel {
                            not_equals,
                            unset_test: path
                                .as_deref()
                                .and_then(|p| crate::cel_paths::presence_test(p, true, &is_family)),
                            spelling: path.as_deref().map(crate::cel_paths::cel_spelling),
                        },
                        id: ided.id,
                        via: None,
                    });
                } else if let Some((subject, literal, members)) =
                    foreign_member_operand(a, b, ctx).or_else(|| foreign_member_operand(b, a, ctx))
                {
                    out.push(LiteralCmpHit {
                        subject,
                        kind: LiteralCmpKind::ForeignMember { literal, members },
                        id: ided.id,
                        via: None,
                    });
                } else if type_mismatch_operand(a, b, ctx) || type_mismatch_operand(b, a, ctx) {
                    out.push(LiteralCmpHit {
                        subject: subject_display(a).unwrap_or_default(),
                        kind: LiteralCmpKind::TypeMismatch,
                        id: ided.id,
                        via: None,
                    });
                }
            }
            if c.func_name == op::IN
                && c.args.len() == 2
                && let Expr::List(list) = &c.args[1].expr
            {
                for el in &list.elements {
                    if let Some((subject, literal, members)) =
                        foreign_member_operand(&c.args[0].expr, &el.expr, ctx)
                    {
                        out.push(LiteralCmpHit {
                            subject,
                            kind: LiteralCmpKind::ForeignMember { literal, members },
                            id: ided.id,
                            via: None,
                        });
                    } else if type_mismatch_operand(&c.args[0].expr, &el.expr, ctx) {
                        out.push(LiteralCmpHit {
                            subject: subject_display(&c.args[0].expr).unwrap_or_default(),
                            kind: LiteralCmpKind::TypeMismatch,
                            id: ided.id,
                            via: None,
                        });
                    }
                }
            }
            if let Some(target) = &c.target {
                collect_literal_cmp(target, ctx, out);
            }
            for a in &c.args {
                collect_literal_cmp(a, ctx, out);
            }
        }
        Expr::List(list) => {
            for el in &list.elements {
                collect_literal_cmp(el, ctx, out);
            }
        }
        Expr::Map(map) => {
            for e in &map.entries {
                collect_literal_cmp_entry(&e.expr, ctx, out);
            }
        }
        Expr::Struct(st) => {
            for e in &st.entries {
                collect_literal_cmp_entry(&e.expr, ctx, out);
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
                collect_literal_cmp(e, ctx, out);
            }
        }
        Expr::Select(sel) => collect_literal_cmp(&sel.operand, ctx, out),
        Expr::Ident(_) | Expr::Literal(_) | Expr::Unspecified => {}
    }
}

fn collect_literal_cmp_entry(entry: &EntryExpr, ctx: &DecideCtx<'_>, out: &mut Vec<LiteralCmpHit>) {
    match entry {
        EntryExpr::MapEntry(m) => {
            collect_literal_cmp(&m.key, ctx, out);
            collect_literal_cmp(&m.value, ctx, out);
        }
        EntryExpr::StructField(f) => collect_literal_cmp(&f.value, ctx, out),
    }
}

/// §2.3's causality marker: an ordinary, otherwise-unused CEL identifier.
/// `decide()`'s `Expr::Ident(_) => None` arm treats it — like any other
/// bare ident — as UNDECIDED, exactly what the substitution needs: "reason
/// about this node as little as an ordinary state-path read".
const UNDECIDED_PLACEHOLDER: &str = "__lute_literal_cmp_undecided__";

/// Clone `ided`'s tree, replacing every node whose id is in `ids` with
/// [`UNDECIDED_PLACEHOLDER`] (a leaf — its own children are dropped, never
/// visited). `Expr`/`IdedExpr` and friends are cheap, structural `Clone`s
/// (no interior parse state), so cloning the whole slot-sized tree is fine.
fn undecide_ids(ided: &IdedExpr, ids: &[u64]) -> IdedExpr {
    let mut out = ided.clone();
    undecide_ids_mut(&mut out, ids);
    out
}

fn undecide_ids_mut(ided: &mut IdedExpr, ids: &[u64]) {
    if ids.contains(&ided.id) {
        ided.expr = Expr::Ident(UNDECIDED_PLACEHOLDER.to_string());
        return;
    }
    match &mut ided.expr {
        Expr::Call(c) => {
            if let Some(target) = &mut c.target {
                undecide_ids_mut(target, ids);
            }
            for a in &mut c.args {
                undecide_ids_mut(a, ids);
            }
        }
        Expr::List(list) => {
            for el in &mut list.elements {
                undecide_ids_mut(el, ids);
            }
        }
        Expr::Map(map) => {
            for e in &mut map.entries {
                undecide_ids_mut_entry(&mut e.expr, ids);
            }
        }
        Expr::Struct(st) => {
            for e in &mut st.entries {
                undecide_ids_mut_entry(&mut e.expr, ids);
            }
        }
        Expr::Comprehension(c) => {
            undecide_ids_mut(&mut c.iter_range, ids);
            undecide_ids_mut(&mut c.accu_init, ids);
            undecide_ids_mut(&mut c.loop_cond, ids);
            undecide_ids_mut(&mut c.loop_step, ids);
            undecide_ids_mut(&mut c.result, ids);
        }
        Expr::Select(sel) => undecide_ids_mut(&mut sel.operand, ids),
        Expr::Ident(_) | Expr::Literal(_) | Expr::Unspecified => {}
    }
}

fn undecide_ids_mut_entry(entry: &mut EntryExpr, ids: &[u64]) {
    match entry {
        EntryExpr::MapEntry(m) => {
            undecide_ids_mut(&mut m.key, ids);
            undecide_ids_mut(&mut m.value, ids);
        }
        EntryExpr::StructField(f) => undecide_ids_mut(&mut f.value, ids),
    }
}

/// The §2.1/§2.3 entry point (mirrors [`decide_slot`](super::decide_slot)'s expand-then-parse
/// pipeline exactly, so the lint and R2 can never see different trees for
/// the same raw text): expand `@def`s, re-parse MARKED, collect every
/// faulty literal comparison, then (§2.3) re-decide a COPY of the tree with
/// every hit substituted to an undecided placeholder — `decide()`'s own
/// contract is untouched, this only ever runs on a cloned, throwaway tree.
/// An empty analysis (no hits, not load-bearing) on a parse failure —
/// mirrors `decide_slot`'s `?` chain: an unparseable guard makes no claim.
pub(crate) fn analyze_literal_comparisons(
    raw: &str,
    defs: &DefTable<'_>,
    ctx: &DecideCtx<'_>,
) -> LiteralCmpAnalysis {
    let empty = || LiteralCmpAnalysis {
        hits: Vec::new(),
        load_bearing_for_false: false,
    };
    let mut stack = Vec::new();
    let expanded = expand_cel(raw, defs, Some("$"), &mut stack).unwrap_or_else(|_| raw.to_string());
    let mut arena = lute_cel::CelArena::default();
    let Some(handle) = lute_cel::parse_slot_marked_refs(&mut arena, &expanded) else {
        return empty();
    };
    let Some(ided) = arena.get(handle) else {
        return empty();
    };
    let mut hits = Vec::new();
    collect_literal_cmp(ided, ctx, &mut hits);
    if hits.is_empty() {
        return empty();
    }
    for hit in &mut hits {
        hit.via = literal_def(raw, hit, defs);
    }
    let ids: Vec<u64> = hits.iter().map(|h| h.id).collect();
    let substituted = undecide_ids(ided, &ids);
    let load_bearing_for_false =
        !matches!(decide(&substituted.expr, ctx), Some(Decided::Bool(false)));
    LiteralCmpAnalysis {
        hits,
        load_bearing_for_false,
    }
}

/// The def a hit's literal is written in, as a message names it — `None`
/// when the slot's own text writes it (it points at the literal there).
fn literal_def(raw: &str, hit: &LiteralCmpHit, defs: &DefTable<'_>) -> Option<String> {
    let literal = match &hit.kind {
        LiteralCmpKind::UnsetSentinel { .. } => "unset",
        LiteralCmpKind::ForeignMember { literal, .. } => literal.as_str(),
        LiteralCmpKind::TypeMismatch => return None,
    };
    let writes = |text: &str| {
        ['\'', '"']
            .into_iter()
            .any(|q| text.contains(&format!("{q}{literal}{q}")))
    };
    if writes(raw) {
        return None;
    }
    lute_cel::scan_refs(raw)
        .iter()
        .filter(|r| !r.is_dollar)
        .find_map(|r| crate::cel_expand::def_chain_where(&r.name, defs, &writes))
        .map(|chain| crate::cel_expand::def_chain_label(&chain))
}
