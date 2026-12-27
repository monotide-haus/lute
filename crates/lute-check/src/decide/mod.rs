//! §5.1: the decided-constant fragment (`dsl 0.4.0 §5.1`) — the ONE
//! reusable primitive of this release, consumed by reachability (T4/T5),
//! param-scoped `<match>` (T7), the `§6.4` compile-time fold (T8), `when=`
//! dead guards (T10), and `lute trace`'s ground-op evaluator (T17, D3).
//!
//! `decide()` implements R1–R5 plus dsl 0.23.0 §9's per-path rule for the
//! connectives (see [`decide_chain`]); nothing stronger (no SAT, no
//! cross-path narrowing, no cross-shot state flow). It is TOTAL (never
//! panics) and returns `None` ("undecided") for everything outside the
//! fragment, including a non-finite numeric result (overflow, `/0`). A
//! decided constant is provably the expression's runtime value on EVERY
//! reachable run (soundness, §5.1) — `decide()` never guesses.
//!
//! D1: this is a closed static constant-folder, not an evaluator — it reads
//! no runtime state and `lute-cel` stays parse-only.
//!
//! dsl 0.20.0 §5: with a fact envelope in scope (`DecideCtx::facts`, set
//! only by whole-project `check`'s guard pass), R5's fact-query firewall opens for
//! `holds`/`count`: a relational call decides from the project's may/must
//! sets (`fact_env.rs`), and `count(P) ⋈ n` decides over its interval. It
//! is still a closed fold — the envelope is precomputed, never evaluated.

mod chain;
mod implies;
mod literal;
mod truth;

pub(crate) use chain::{and_chain_holds, exclusive_pairs, stated};
pub(crate) use implies::implies_slot;
pub(crate) use literal::{
    LiteralCmpAnalysis, LiteralCmpHit, LiteralCmpKind, analyze_literal_comparisons,
};
pub(crate) use truth::literal_truth;

use chain::decide_chain;
use truth::decide_int_range_cmp;

use std::collections::BTreeMap;

use cel_parser::ast::{CallExpr, Expr, operators as op};
use cel_parser::reference::Val;

use crate::cel_expand::{DefTable, expand_cel};
use crate::fact_env::{CountInterval, FactScope, HoldsVerdict, QueryPattern};
use crate::match_check::{Domain, DomainInfo, DomainValue, infer_domain};

/// A §5.1-decided constant — provably the expression's value in EVERY
/// reachable runtime state (soundness note, dsl 0.4.0 §5.1).
#[derive(Clone, Debug, PartialEq)]
pub enum Decided {
    Bool(bool),
    Num(f64),
    Str(String),
}

/// What `$` denotes while deciding (`parse_slot`/`parse_slot_marked_refs`
/// substitutes `$` -> `Ident("_")`).
#[derive(Debug)]
pub enum DollarBinding<'a> {
    /// Checker contexts: `$` is a finite-domain subject, value unknown (R2).
    Domain(&'a DomainInfo),
    /// Compile-time §6.4 fold: the subject itself already decided — `$`
    /// participates like any other literal (R1/R3), not just in R2's
    /// restricted `==`/`!=`/`in` domain check.
    Value(Decided),
}

#[derive(Debug)]
pub struct DecideCtx<'a> {
    pub schema: &'a crate::StateView,
    pub dollar: Option<DollarBinding<'a>>,
    /// Component params (name -> domain) for §6 slots; empty elsewhere.
    pub params: &'a BTreeMap<String, DomainInfo>,
    /// dsl 0.20.0 §5: the project's fact envelope bound to the slot being
    /// decided. `None` (single-file `check`, the LSP, the compiler) keeps
    /// every relational call undecided (R5); `Some` resolves `holds(P)` /
    /// `count(P)` from the may/must sets. `validAt` and `now()` stay
    /// undecided either way.
    pub facts: Option<FactScope<'a>>,
}

/// Wrap a `f64` arithmetic/negation result: non-finite (overflow, `/0`)
/// stays undecided rather than deciding to `NaN`/`inf` (totality note,
/// §5.1 R3).
fn finite(x: f64) -> Option<Decided> {
    x.is_finite().then_some(Decided::Num(x))
}

/// R3 ground-operation semantics, shared with `lute-trace`'s evaluator (D3).
/// `op` is the CEL synthetic operator name (`_&&_`, `_==_`, `_+_`, `_?_:_`,
/// `@in`, `!_`, … — the `is_profile_operator` vocabulary, cel_resolve.rs).
/// `@in`'s args are flattened: `args[0]` is the needle, `args[1..]` the
/// (already-decided) list members. Total: an unrecognized `op`/arity/operand
/// shape, or a non-finite numeric result, decides to `None`.
pub fn apply_op(name: &str, args: &[Decided]) -> Option<Decided> {
    match args {
        [Decided::Bool(b)] if name == op::LOGICAL_NOT => Some(Decided::Bool(!*b)),
        [Decided::Num(x)] if name == op::NEGATE => finite(-x),
        [Decided::Num(a), Decided::Num(b)] if name == op::ADD => finite(a + b),
        [Decided::Num(a), Decided::Num(b)] if name == op::SUBSTRACT => finite(a - b),
        [Decided::Num(a), Decided::Num(b)] if name == op::MULTIPLY => finite(a * b),
        [Decided::Num(a), Decided::Num(b)] if name == op::DIVIDE => finite(a / b),
        // dsl 0.24.0 §1: integer `%`, CEL's truncated remainder (the sign of
        // the dividend, as Rust's `%` on integers). A fractional operand or a
        // zero divisor decides nothing — the runtime rule every evaluator
        // shares (docs/runtime/cel-and-facts.md).
        [Decided::Num(a), Decided::Num(b)] if name == op::MODULO => {
            if a.fract() != 0.0 || b.fract() != 0.0 || *b == 0.0 {
                return None;
            }
            // `+ 0.0` folds `-0` (`-4 % 2`) into `0`.
            finite(a % b + 0.0)
        }
        [Decided::Num(a), Decided::Num(b)] if name == op::GREATER => Some(Decided::Bool(a > b)),
        [Decided::Num(a), Decided::Num(b)] if name == op::GREATER_EQUALS => {
            Some(Decided::Bool(a >= b))
        }
        [Decided::Num(a), Decided::Num(b)] if name == op::LESS => Some(Decided::Bool(a < b)),
        [Decided::Num(a), Decided::Num(b)] if name == op::LESS_EQUALS => {
            Some(Decided::Bool(a <= b))
        }
        // Heterogeneous equality (string/bool/enum, dsl §5.1 R3): different
        // `Decided` variants are simply unequal, matching CEL semantics.
        [a, b] if name == op::EQUALS => Some(Decided::Bool(a == b)),
        [a, b] if name == op::NOT_EQUALS => Some(Decided::Bool(a != b)),
        [Decided::Bool(c), t, e] if name == op::CONDITIONAL => {
            Some(if *c { t.clone() } else { e.clone() })
        }
        [needle, rest @ ..] if name == op::IN => Some(Decided::Bool(rest.contains(needle))),
        _ => None,
    }
}

/// Either the CEL `null` literal — the DSL's `unset` value (`0.1 §11.2`) —
/// or an ordinary decided scalar. Only meaningful on the non-subject side of
/// an R2 domain-membership comparison (`const_side`).
enum Constant {
    Unset,
    Value(Decided),
}

fn literal_to_decided(v: &Val) -> Option<Decided> {
    match v {
        Val::Boolean(b) => Some(Decided::Bool(*b)),
        Val::Int(i) => finite(*i as f64),
        Val::UInt(u) => finite(*u as f64),
        Val::Double(d) => finite(*d),
        Val::String(s) => Some(Decided::Str(s.clone())),
        // `null` is only ever meaningful as R2's unset marker (`const_side`);
        // a bare `null` node elsewhere has no `Decided` counterpart. `Bytes`
        // never appears in the closed Lute-CEL profile.
        Val::Null | Val::Bytes(_) => None,
    }
}

/// Decide `expr` as a comparison-side constant (R2): the CEL `null` literal
/// decides to [`Constant::Unset`]; anything else is decided ordinarily
/// (R1/R3/R4) and wrapped as [`Constant::Value`]. `None` means this side
/// isn't itself decided — R2 cannot rule on an unknown value.
fn const_side(expr: &Expr, ctx: &DecideCtx<'_>) -> Option<Constant> {
    if matches!(expr, Expr::Literal(Val::Null)) {
        return Some(Constant::Unset);
    }
    decide(expr, ctx).map(Constant::Value)
}

/// R2 domain membership: `unset` is a member only when `dom.maybe_unset` (a
/// defaulted path or a bound param is never unset, §5.1 R2); a scalar is a
/// member when it matches one of `dom`'s `Finite` values, and a number when
/// it is one of an `IntRange`'s whole numbers (`clock.weekday`, dsl 0.24.0
/// §1). A plain `Domain::Number` never reaches here (R2 leaves it undecided
/// exactly like `Domain::Infinite`); a string or bool against an `IntRange`
/// counts as a member — its type error is `E-CEL-TYPE`'s, never a dead arm.
fn domain_contains(dom: &DomainInfo, value: &Constant) -> bool {
    match (value, &dom.domain) {
        (Constant::Unset, _) => dom.maybe_unset,
        (Constant::Value(Decided::Num(n)), Domain::IntRange { lo, hi }) => {
            n.fract() == 0.0 && (*lo as f64) <= *n && *n <= (*hi as f64)
        }
        (Constant::Value(_), Domain::IntRange { .. }) => true,
        (Constant::Value(Decided::Str(s)), Domain::Finite(vals)) => vals
            .iter()
            .any(|v| matches!(v, DomainValue::Str(x) if x == s)),
        (Constant::Value(Decided::Bool(b)), Domain::Finite(vals)) => vals
            .iter()
            .any(|v| matches!(v, DomainValue::Bool(x) if x == b)),
        (Constant::Value(_), _) => false,
    }
}

/// Resolve `expr` as a §5.1 R2 finite-domain SUBJECT: the substituted `$`
/// bound to a domain (not an already-decided value — that's the compile-time
/// §6.4 fold, handled by `decide`'s own `Ident("_")` base case), a marker
/// `@ref` ident naming a bound component param, or a plain dotted state path
/// (`infer_domain`). Returns an OWNED [`DomainInfo`] — cheap, at most a
/// handful of enum members — so the borrowed (dollar/param) and
/// freshly-inferred (path) cases share one return type.
fn resolve_domain(expr: &Expr, ctx: &DecideCtx<'_>) -> Option<DomainInfo> {
    if let Expr::Ident(name) = expr {
        if name == "_" {
            return match &ctx.dollar {
                Some(DollarBinding::Domain(d)) => Some((*d).clone()),
                _ => None,
            };
        }
        if let Some(param) = name.strip_prefix(lute_cel::REF_MARKER) {
            return ctx.params.get(param).cloned();
        }
        // Any other bare ident (a state-tier root alone, e.g.) falls through
        // to the dotted-path attempt below via `select_path`.
    }
    let path = crate::cel_paths::select_path(expr)?;
    // T3-1: a path whose own declaration was reported has no domain to
    // judge a literal against, nor to decide a guard by.
    if ctx.schema.is_faulty(&path) {
        return None;
    }
    Some(infer_domain(Some(&path), ctx.schema))
}

/// R2's `==`/`!=`: try resolving EITHER side as a finite-domain subject
/// (`S == lit` / `lit == S`). Returns `None` — falling through to the R3
/// collect-and-`apply_op` path in the caller — when neither side resolves,
/// the resolved domain is `Infinite` (R2 requires FINITE), or the other side
/// isn't itself decided.
fn decide_domain_equality(
    op_name: &str,
    lhs: &Expr,
    rhs: &Expr,
    ctx: &DecideCtx<'_>,
) -> Option<Decided> {
    let (dom, subject, other) = resolve_domain(lhs, ctx)
        .map(|d| (d, lhs, rhs))
        .or_else(|| resolve_domain(rhs, ctx).map(|d| (d, rhs, lhs)))?;
    if !matches!(dom.domain, Domain::Finite(_) | Domain::IntRange { .. }) {
        return None;
    }
    let value = const_side(other, ctx)?;
    if !domain_contains(&dom, &value) {
        return Some(Decided::Bool(op_name == op::NOT_EQUALS));
    }
    // dsl 0.28.0 (T3-40): a member a finite clock never reaches is as
    // absent as a foreign one (`!=` holds only on a never-unset subject).
    let unreached = clock_unreached(subject, &value, ctx);
    match op_name {
        op::EQUALS if unreached => Some(Decided::Bool(false)),
        op::NOT_EQUALS if unreached && !dom.maybe_unset => Some(Decided::Bool(true)),
        _ => None, // a literal INSIDE the domain: the actual value is still unknown
    }
}

/// dsl 0.28.0 (T3-40): `value` is a member of `subject`'s type that a finite
/// clock never lets it hold ([`crate::meta::StateSchema::clock_excludes`]).
fn clock_unreached(subject: &Expr, value: &Constant, ctx: &DecideCtx<'_>) -> bool {
    let Constant::Value(Decided::Str(s)) = value else {
        return false;
    };
    crate::cel_paths::select_path(subject).is_some_and(|p| ctx.schema.clock_excludes(&p, s))
}

/// R2's `in`: `S in [lit, …]` decides **false** iff NONE of the list's
/// (fully decided) elements are members of `S`'s finite domain. Any domain
/// member present, or any undecidable element, falls through to the R3
/// fallback in the caller — an unknown element might equal `S`'s eventual
/// value, so non-membership can't be proven.
fn decide_domain_in(needle: &Expr, container: &Expr, ctx: &DecideCtx<'_>) -> Option<Decided> {
    let dom = resolve_domain(needle, ctx)?;
    if !matches!(dom.domain, Domain::Finite(_) | Domain::IntRange { .. }) {
        return None;
    }
    let Expr::List(list) = container else {
        return None;
    };
    for el in &list.elements {
        let value = const_side(&el.expr, ctx)?;
        if domain_contains(&dom, &value) && !clock_unreached(needle, &value, ctx) {
            return None; // a domain member is present: the subject might pick it
        }
    }
    Some(Decided::Bool(false))
}

/// The connective an operand chain belongs to (dsl 0.23.0 §9).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chain {
    And,
    Or,
}

fn decide_call(c: &CallExpr, ctx: &DecideCtx<'_>) -> Option<Decided> {
    let name = c.func_name.as_str();

    // R5: an unexpanded `@ref(args)` marker (a bodiless def — a component
    // param — or any other expansion failure `decide_slot` left intact,
    // D3), legacy `isSet()`, and `visited()` (dsl 0.21.0 §7a.1 — presentation
    // history is never known per file) are always undecided — `decide()`
    // never reads runtime state or resolves an unrecognized macro.
    if name.starts_with(lute_cel::REF_MARKER)
        || name.eq_ignore_ascii_case("isSet")
        || name == crate::cel_resolve::VISITED_FN
    {
        return None;
    }
    // A fact-query/`now()` call (`is_profile_fact_query`, cel_resolve.rs) is
    // undecided unless a fact envelope is in scope (dsl 0.20.0 §5).
    if crate::cel_resolve::is_profile_fact_query(c) {
        return decide_fact_query(c, ctx);
    }

    match (name, c.args.as_slice()) {
        // R4 — connectives, Kleene-style short circuit. NEVER collect-then-
        // `apply_op`: a decided short-circuit must win even when the OTHER
        // side is undecided (`1 > 2 && run.flag` decides false).
        (n, [a]) if n == op::LOGICAL_NOT => {
            decide(&a.expr, ctx).and_then(|d| apply_op(op::LOGICAL_NOT, std::slice::from_ref(&d)))
        }
        (op::LOGICAL_AND, [a, b]) => match (decide(&a.expr, ctx), decide(&b.expr, ctx)) {
            (Some(Decided::Bool(false)), _) | (_, Some(Decided::Bool(false))) => {
                Some(Decided::Bool(false))
            }
            (Some(Decided::Bool(true)), Some(Decided::Bool(true))) => Some(Decided::Bool(true)),
            _ if decide_chain(&c.args, Chain::And, ctx) => Some(Decided::Bool(false)),
            // The clock's positions: no position satisfies its clock reads.
            _ => crate::clock_positions::decide_connective(name, &c.args, ctx).map(Decided::Bool),
        },
        (op::LOGICAL_OR, [a, b]) => match (decide(&a.expr, ctx), decide(&b.expr, ctx)) {
            (Some(Decided::Bool(true)), _) | (_, Some(Decided::Bool(true))) => {
                Some(Decided::Bool(true))
            }
            (Some(Decided::Bool(false)), Some(Decided::Bool(false))) => Some(Decided::Bool(false)),
            _ if decide_chain(&c.args, Chain::Or, ctx) => Some(Decided::Bool(true)),
            _ => crate::clock_positions::decide_connective(name, &c.args, ctx).map(Decided::Bool),
        },
        (op::CONDITIONAL, [cnd, t, e]) => match decide(&cnd.expr, ctx)? {
            Decided::Bool(true) => decide(&t.expr, ctx),
            Decided::Bool(false) => decide(&e.expr, ctx),
            _ => None, // an ill-typed condition; never guess
        },
        // R2 first (can decide even when the subject side is itself
        // undecided), then the R3 fallback: both sides fully decided.
        (n, [a, b]) if n == op::EQUALS || n == op::NOT_EQUALS => {
            decide_count_cmp(n, &a.expr, &b.expr, ctx)
                .or_else(|| decide_domain_equality(n, &a.expr, &b.expr, ctx))
                .or_else(|| decide_int_range_cmp(n, &a.expr, &b.expr, ctx))
                .or_else(|| {
                    let da = decide(&a.expr, ctx)?;
                    let db = decide(&b.expr, ctx)?;
                    apply_op(n, &[da, db])
                })
        }
        (op::IN, [a, b]) => decide_domain_in(&a.expr, &b.expr, ctx).or_else(|| {
            let needle = decide(&a.expr, ctx)?;
            let Expr::List(list) = &b.expr else {
                return None;
            };
            let mut vals = Vec::with_capacity(list.elements.len() + 1);
            vals.push(needle);
            for el in &list.elements {
                vals.push(decide(&el.expr, ctx)?);
            }
            apply_op(op::IN, &vals)
        }),
        // R3 — ordinary ground operators: both operands must decide.
        (n, [a]) if n == op::NEGATE => {
            decide(&a.expr, ctx).and_then(|d| apply_op(n, std::slice::from_ref(&d)))
        }
        (op::ADD | op::SUBSTRACT | op::MULTIPLY | op::DIVIDE | op::MODULO, [a, b]) => {
            let da = decide(&a.expr, ctx)?;
            let db = decide(&b.expr, ctx)?;
            apply_op(name, &[da, db])
        }
        (op::GREATER | op::GREATER_EQUALS | op::LESS | op::LESS_EQUALS, [a, b]) => {
            decide_count_cmp(name, &a.expr, &b.expr, ctx)
                .or_else(|| decide_int_range_cmp(name, &a.expr, &b.expr, ctx))
                .or_else(|| {
                    let da = decide(&a.expr, ctx)?;
                    let db = decide(&b.expr, ctx)?;
                    apply_op(name, &[da, db])
                })
        }
        _ => None, // R5: unrecognized shape (index, unknown fn, wrong arity, …)
    }
}

/// dsl 0.20.0 §5: a well-shaped fact query under a fact envelope.
/// `holds(P)` decides `false` when no may-fact matches `P` and `true` when a
/// must-fact at the slot does; `count(P)` decides only when its interval is a
/// single point. `validAt` and `now()` never decide (narrative time is not
/// part of the envelope).
fn decide_fact_query(c: &CallExpr, ctx: &DecideCtx<'_>) -> Option<Decided> {
    let scope = ctx.facts?;
    let pattern = QueryPattern::from_call(c)?;
    match c.func_name.as_str() {
        "holds" => match scope.holds(&pattern) {
            HoldsVerdict::Impossible | HoldsVerdict::Excluded(_) => Some(Decided::Bool(false)),
            // Some member's fact is not the bound member's.
            HoldsVerdict::Guaranteed(_) => {
                (!crate::fact_env::reads_unbound_target(c)).then_some(Decided::Bool(true))
            }
            HoldsVerdict::Possible => None,
        },
        "count" | "countDistinct" => {
            let iv = count_of(scope, c)?;
            (iv.hi == Some(iv.lo)).then_some(Decided::Num(iv.lo as f64))
        }
        _ => None,
    }
}

/// The `count(P)` / `countDistinct(P, V)` interval of `expr` when it is
/// directly such a call and a fact envelope is in scope.
fn count_interval(expr: &Expr, ctx: &DecideCtx<'_>) -> Option<CountInterval> {
    let scope = ctx.facts?;
    let Expr::Call(c) = expr else {
        return None;
    };
    count_of(scope, c)
}

/// The interval of one `count` / `countDistinct` call; with an unbound
/// `occasion.target`, the bound member's own count may be zero.
fn count_of(scope: FactScope<'_>, c: &CallExpr) -> Option<CountInterval> {
    let (q, column) = crate::fact_env::count_query(c)?;
    let mut iv = scope.count_in(&q, column)?;
    if crate::fact_env::reads_unbound_target(c) {
        iv.lo = 0;
    }
    Some(iv)
}

/// dsl 0.20.0 §5: `count(P) ⋈ n` (either operand order) decided over the
/// interval `[|Must ∩ P|, |May ∩ P|]` rather than a point — `count(P) >= 5`
/// is false when at most two facts can ever match, whatever the run.
fn decide_count_cmp(op_name: &str, lhs: &Expr, rhs: &Expr, ctx: &DecideCtx<'_>) -> Option<Decided> {
    let (iv, other, op_name) = match count_interval(lhs, ctx) {
        Some(iv) => (iv, rhs, op_name),
        None => (count_interval(rhs, ctx)?, lhs, flip_comparison(op_name)?),
    };
    let Decided::Num(n) = decide(other, ctx)? else {
        return None;
    };
    iv.compare(op_name, n).map(Decided::Bool)
}

/// A comparison operator with its operands exchanged (`n < x` is `x > n`).
fn flip_comparison(op_name: &str) -> Option<&'static str> {
    Some(match op_name {
        op::GREATER => op::LESS,
        op::GREATER_EQUALS => op::LESS_EQUALS,
        op::LESS => op::GREATER,
        op::LESS_EQUALS => op::GREATER_EQUALS,
        op::EQUALS => op::EQUALS,
        op::NOT_EQUALS => op::NOT_EQUALS,
        _ => return None,
    })
}

/// Decide a MARKED CEL AST (`lute_cel::parse_slot_marked_refs`) under R1–R5
/// (dsl 0.4.0 §5.1). Implements EXACTLY the rule map — the spec's Closure
/// clause forbids stronger reasoning.
pub fn decide(expr: &Expr, ctx: &DecideCtx<'_>) -> Option<Decided> {
    match expr {
        // R1: a literal decides to itself.
        Expr::Literal(v) => literal_to_decided(v),
        // The substituted `$` (dsl §8.1): decided directly ONLY in the
        // compile-time §6.4 fold, where the subject is already a decided
        // value (R1-like). Everywhere else `$` is a domain with an unknown
        // value — R2 resolves it there, via `resolve_domain`, never here.
        Expr::Ident(name) if name == "_" => match &ctx.dollar {
            Some(DollarBinding::Value(v)) => Some(v.clone()),
            _ => None,
        },
        // R5: any other bare identifier — a marker `@ref` (a component
        // param has a domain, not a value), a bare state-tier root, or
        // anything else — is a read with no value here.
        Expr::Ident(_) => None,
        // R5: a field selection is always a path read, including the
        // test-only `Select` the `has()` macro expands to.
        Expr::Select(_) => None,
        Expr::Call(c) => decide_call(c, ctx),
        // R5: everything else — list/map/struct literals (a bare list only
        // ever reaches here outside `in`'s special handling), comprehension
        // macros, and the unspecified placeholder — is undecided.
        Expr::List(_)
        | Expr::Map(_)
        | Expr::Struct(_)
        | Expr::Comprehension(_)
        | Expr::Unspecified => None,
    }
}

/// The §5.1 entry point: textually expand `@def`s (`cel_expand`; D2), then
/// re-parse MARKED into a scratch [`lute_cel::CelArena`] and `decide`.
///
/// `$` is threaded through `expand_cel` as the LITERAL text `"$"` — never
/// the real subject text — so a live `$` token survives expansion: a
/// non-bare subject is parenthesized (`subject_text`), so `"$"` -> `"($)"`,
/// still a `$` for `parse_slot_marked_refs` to mark as `Ident("_")` below.
/// This lets an `@def` body that itself reads `$` resolve through R2/the
/// dollar-value case at the AST level, rather than baking in a fixed text.
///
/// A bodiless ref (a component param) or ANY other expansion failure
/// (cycle, unresolved def, arity mismatch) leaves the ORIGINAL raw text
/// intact (D3): the marked re-parse then resolves a param ref via its
/// marker ident (R2) and anything else genuinely unresolved lands in R5.
pub fn decide_slot(raw: &str, defs: &DefTable<'_>, ctx: &DecideCtx<'_>) -> Option<Decided> {
    let mut arena = lute_cel::CelArena::default();
    let handle = parse_expanded(raw, defs, &mut arena)?;
    decide(&arena.get(handle)?.expr, ctx)
}

/// `raw` with its `@def`s expanded, parsed MARKED into `arena` — the
/// [`decide_slot`] front half.
fn parse_expanded(
    raw: &str,
    defs: &DefTable<'_>,
    arena: &mut lute_cel::CelArena,
) -> Option<lute_syntax::cel_ast::CelAstHandle> {
    let mut stack = Vec::new();
    let expanded = expand_cel(raw, defs, Some("$"), &mut stack).unwrap_or_else(|_| raw.to_string());
    lute_cel::parse_slot_marked_refs(arena, &expanded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truth_table_not() {
        assert_eq!(
            apply_op(op::LOGICAL_NOT, &[Decided::Bool(true)]),
            Some(Decided::Bool(false))
        );
        assert_eq!(
            apply_op(op::LOGICAL_NOT, &[Decided::Bool(false)]),
            Some(Decided::Bool(true))
        );
    }

    #[test]
    fn negate_flips_sign() {
        assert_eq!(
            apply_op(op::NEGATE, &[Decided::Num(3.0)]),
            Some(Decided::Num(-3.0))
        );
    }

    #[test]
    fn numeric_compare() {
        assert_eq!(
            apply_op(op::GREATER, &[Decided::Num(3.0), Decided::Num(2.0)]),
            Some(Decided::Bool(true))
        );
        assert_eq!(
            apply_op(op::LESS_EQUALS, &[Decided::Num(2.0), Decided::Num(2.0)]),
            Some(Decided::Bool(true))
        );
        assert_eq!(
            apply_op(op::GREATER_EQUALS, &[Decided::Num(1.0), Decided::Num(2.0)]),
            Some(Decided::Bool(false))
        );
    }

    #[test]
    fn arithmetic() {
        assert_eq!(
            apply_op(op::ADD, &[Decided::Num(2.0), Decided::Num(3.0)]),
            Some(Decided::Num(5.0))
        );
        assert_eq!(
            apply_op(op::MULTIPLY, &[Decided::Num(2.0), Decided::Num(3.0)]),
            Some(Decided::Num(6.0))
        );
    }

    #[test]
    fn string_equality() {
        assert_eq!(
            apply_op(
                op::EQUALS,
                &[Decided::Str("a".to_string()), Decided::Str("a".to_string())]
            ),
            Some(Decided::Bool(true))
        );
        // Heterogeneous equality (different `Decided` variants) is false,
        // never a type error — matches CEL semantics.
        assert_eq!(
            apply_op(
                op::EQUALS,
                &[Decided::Str("a".to_string()), Decided::Bool(true)]
            ),
            Some(Decided::Bool(false))
        );
    }

    #[test]
    fn in_list() {
        assert_eq!(
            apply_op(
                op::IN,
                &[
                    Decided::Str("b".to_string()),
                    Decided::Str("a".to_string()),
                    Decided::Str("b".to_string())
                ]
            ),
            Some(Decided::Bool(true))
        );
        assert_eq!(
            apply_op(
                op::IN,
                &[Decided::Str("z".to_string()), Decided::Str("a".to_string())]
            ),
            Some(Decided::Bool(false))
        );
    }

    #[test]
    fn conditional_selects_branch() {
        assert_eq!(
            apply_op(
                op::CONDITIONAL,
                &[Decided::Bool(true), Decided::Num(1.0), Decided::Num(2.0)]
            ),
            Some(Decided::Num(1.0))
        );
        assert_eq!(
            apply_op(
                op::CONDITIONAL,
                &[Decided::Bool(false), Decided::Num(1.0), Decided::Num(2.0)]
            ),
            Some(Decided::Num(2.0))
        );
    }

    #[test]
    fn non_finite_is_undecided() {
        // Division by zero.
        assert_eq!(
            apply_op(op::DIVIDE, &[Decided::Num(1.0), Decided::Num(0.0)]),
            None
        );
        // Overflow.
        assert_eq!(
            apply_op(
                op::MULTIPLY,
                &[Decided::Num(f64::MAX), Decided::Num(f64::MAX)]
            ),
            None
        );
    }

    #[test]
    fn unrecognized_op_is_undecided() {
        assert_eq!(
            apply_op(op::INDEX, &[Decided::Num(1.0), Decided::Num(0.0)]),
            None
        );
    }

    /// dsl 0.24.0 §1: `%` is the integer truncated remainder; a fractional
    /// operand or a zero divisor is undecided, never a float remainder.
    #[test]
    fn modulo_is_integer_truncated_remainder() {
        let m = |a: f64, b: f64| apply_op(op::MODULO, &[Decided::Num(a), Decided::Num(b)]);
        assert_eq!(m(14.0, 7.0), Some(Decided::Num(0.0)));
        assert_eq!(m(15.0, 7.0), Some(Decided::Num(1.0)));
        assert_eq!(m(-7.0, 3.0), Some(Decided::Num(-1.0)));
        assert_eq!(m(7.0, -3.0), Some(Decided::Num(1.0)));
        assert_eq!(m(-4.0, 2.0), Some(Decided::Num(0.0)));
        assert_eq!(m(5.0, 0.0), None);
        assert_eq!(m(5.5, 2.0), None);
        assert_eq!(m(5.0, 2.5), None);
    }
}
