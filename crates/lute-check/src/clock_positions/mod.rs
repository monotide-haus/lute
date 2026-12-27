//! The declared clock's positions as a model of guards that read it. A guard
//! is read as a formula whose atoms over clock paths (the clock's day and
//! slot paths, `clock.index`, `clock.day`, `clock.slot`, `clock.weekday`,
//! `clock.weekdayLabel`) are decided at each position the clock can stand
//! at; every other atom stays unknown unless the decider already settles it.
//!
//! Two uses: a conjunction of clock atoms that no position satisfies is
//! provably false (`run.day == 3 && run.slot == 'afternoon' && clock.index
//! > 7`, or a slot on the clock's last day that comes after its last slot),
//! and an objective whose `done` can only hold once its `by=` deadline
//! already does fails before it can be done ([`W_DEADLINE_BEFORE_WINDOW`]).
//!
//! The positions run from where the clock starts (its paths' defaults) to
//! its last position; a clock that never ends is cut off past every day and
//! index its atoms compare against plus one week, beyond which every atom
//! repeats. Bounded: a model needing more than [`MAX_POSITIONS`] positions
//! is not built and nothing is claimed.

mod deadline;
mod objective;
mod raise;
mod reason;

pub use deadline::{W_DEADLINE_BEFORE_WINDOW, check_project_deadline_windows};
pub use objective::{
    ObjectiveSlotResult, W_OBJECTIVE_STRANDED, W_SLOT_CONTENTION,
    check_project_objective_clock_windows, project_objective_slot_results,
};
pub(crate) use raise::chapter_window;
pub use raise::{
    E_ADVANCE_CASCADE, RaiseRule, W_BEAT_UNRAISED, check_project_advance_cascades,
    check_project_unraised, terminal_on_end,
};
pub(crate) use reason::decide_connective;
pub use reason::position_reason;

use crate::cel_expand::{DefTable, expand_cel};
use crate::decide::{DecideCtx, Decided, decide, literal_truth};
use crate::rel_schema::RelVocab;
use crate::solution::{Truth, contains, number_spans};
use cel_parser::ast::{Expr, IdedExpr, operators as op};
use cel_parser::reference::Val;
use lute_manifest::clock::{Advance, ClockAt, ClockDecl, ClockValue};

/// The most positions a model enumerates.
const MAX_POSITIONS: usize = 20_000;

/// A guard read over clock positions.
enum Formula {
    And(Vec<Formula>),
    Or(Vec<Formula>),
    Not(Box<Formula>),
    /// A comparison over one clock path: the path, the values that make it
    /// true, and how it reads (`None` when it has no simple rendering).
    Clock {
        key: String,
        truth: Truth,
        text: Option<String>,
    },
    /// `visited('<beat>')`: false until the beat has been presented, which
    /// is at the earliest at this position; unknown from then on.
    Visited(ClockAt),
    /// `clock.ended` (read only with [`Reads::ended`]): false at every
    /// position but the last, where it is unknown — the clock stands there
    /// both before and after the advance that ends it.
    Ended,
    /// Any other atom: its decided value, `None` when undecided.
    Const(Option<bool>),
}

/// Which settle of a position a formula is judged at: on arrival (before any
/// beat of the position is presented) or within it (after one may have
/// been). Only `visited` tells them apart.
#[derive(Clone, Copy, PartialEq)]
enum Settle {
    Arrival,
    Within,
}

/// How relational calls read while building a formula.
#[expect(
    clippy::type_complexity,
    reason = "clock readers carry optional schedule and visitor callbacks"
)]
struct Reads<'r> {
    /// A pure-schedule derived list-form `holds('rel', [c…])` reads as its
    /// rules' `cel()` guards.
    schedule: Option<(&'r RelVocab, &'r DefTable<'r>)>,
    /// `visited('<id>')` reads as the earliest position its beat can be
    /// eligible at; `None` leaves it unknown.
    visited: Option<&'r dyn Fn(&str) -> Option<ClockAt>>,
    /// `clock.ended` reads as [`Formula::Ended`].
    ended: bool,
}

const PLAIN: Reads<'static> = Reads {
    schedule: None,
    visited: None,
    ended: false,
};

/// The clock paths a formula decides at a position.
fn is_clock_key(clock: &ClockDecl, key: &str) -> bool {
    use lute_manifest::clock::{
        CLOCK_DAY, CLOCK_INDEX, CLOCK_SLOT, CLOCK_WEEKDAY, CLOCK_WEEKDAY_LABEL,
    };
    key == clock.day
        || clock.slot.as_deref() == Some(key)
        || [
            CLOCK_INDEX,
            CLOCK_DAY,
            CLOCK_SLOT,
            CLOCK_WEEKDAY,
            CLOCK_WEEKDAY_LABEL,
        ]
        .contains(&key)
}

/// The value clock path `key` holds at `at`.
fn value_at(clock: &ClockDecl, at: ClockAt, key: &str) -> Option<Decided> {
    if key == clock.day {
        return Some(Decided::Num(at.day as f64));
    }
    if clock.slot.as_deref() == Some(key) {
        return clock
            .slot_name(at.slot)
            .map(|s| Decided::Str(s.to_string()));
    }
    clock
        .values(at)
        .into_iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| match v {
            ClockValue::Int(n) => Decided::Num(n as f64),
            ClockValue::Str(s) => Decided::Str(s),
        })
}

fn build(expr: &Expr, ctx: &DecideCtx<'_>, clock: &ClockDecl, reads: &Reads<'_>) -> Formula {
    if let Expr::Call(c) = expr
        && c.target.is_none()
    {
        match (c.func_name.as_str(), c.args.as_slice()) {
            (op::LOGICAL_NOT, [a]) => {
                return Formula::Not(Box::new(build(&a.expr, ctx, clock, reads)));
            }
            (op::LOGICAL_AND, [a, b]) => {
                return Formula::And(vec![
                    build(&a.expr, ctx, clock, reads),
                    build(&b.expr, ctx, clock, reads),
                ]);
            }
            (op::LOGICAL_OR, [a, b]) => {
                return Formula::Or(vec![
                    build(&a.expr, ctx, clock, reads),
                    build(&b.expr, ctx, clock, reads),
                ]);
            }
            ("holds", [_, _]) if crate::cel_resolve::is_profile_fact_query(c) => {
                if let Some(f) = reads
                    .schedule
                    .and_then(|(vocab, defs)| schedule(c, vocab, defs, ctx, clock))
                {
                    return f;
                }
            }
            (crate::cel_resolve::VISITED_FN, [a]) => {
                if let (Some(resolve), Expr::Literal(Val::String(id))) = (reads.visited, &a.expr) {
                    return match resolve(id) {
                        Some(at) => Formula::Visited(at),
                        None => Formula::Const(None),
                    };
                }
            }
            _ => {}
        }
    }
    if reads.ended
        && matches!(expr, Expr::Select(_))
        && crate::cel_paths::select_path(expr).as_deref() == Some(lute_manifest::clock::CLOCK_ENDED)
    {
        return Formula::Ended;
    }
    if let Some((key, dom, truth)) = literal_truth(expr, true, ctx)
        && is_clock_key(clock, &key)
        && !dom.maybe_unset
        && !ctx.schema.is_faulty(&key)
    {
        return Formula::Clock {
            key,
            truth,
            text: render(expr),
        };
    }
    Formula::Const(match decide(expr, ctx) {
        Some(Decided::Bool(b)) => Some(b),
        _ => None,
    })
}

/// A positive list-form `holds('rel', [c…])` query of a pure-schedule atom —
/// `rel` is `derive: true` and not engine-reserved, no seed fact is the atom,
/// and every rule whose head unifies with it is a ground head over `cel()`
/// guards only — holds exactly when one of those rules' guards all do.
/// `None` otherwise.
fn schedule(
    query: &cel_parser::ast::CallExpr,
    vocab: &RelVocab,
    defs: &DefTable<'_>,
    ctx: &DecideCtx<'_>,
    clock: &ClockDecl,
) -> Option<Formula> {
    use lute_manifest::fact::FactTerm;
    use lute_syntax::datalog::{BodyLiteral, RuleTerm};
    let query = crate::fact_env::QueryPattern::from_call(query)?;
    let consts = query
        .args
        .iter()
        .cloned()
        .collect::<Option<Vec<String>>>()?;
    let rel = query.relation.as_str();
    if !vocab
        .relations
        .get(rel)
        .is_some_and(|d| d.derive && !d.reserved)
    {
        return None;
    }
    let seeded = vocab.facts.iter().any(|f| {
        f.fact.relation == rel
            && f.fact.args.len() == consts.len()
            && f.fact.args.iter().zip(&consts).all(|(a, k)| match &a.term {
                FactTerm::Ident(i) => i == k,
                FactTerm::Bool(b) => b.to_string() == *k,
                _ => true,
            })
    });
    if seeded {
        return None;
    }
    let mut rules = Vec::new();
    for r in vocab.rules.iter().filter(|r| r.rule.head.relation == rel) {
        let head = &r.rule.head.terms;
        if head.len() != consts.len() {
            continue;
        }
        let mut unifies = true;
        for (t, k) in head.iter().zip(&consts) {
            match t {
                RuleTerm::Const(v) => unifies &= v == k,
                RuleTerm::Bool(b) => unifies &= b.to_string() == *k,
                _ => return None,
            }
        }
        if !unifies {
            continue;
        }
        if r.rule.body.is_empty() {
            return None;
        }
        let mut guards = Vec::new();
        for lit in &r.rule.body {
            let BodyLiteral::Guard { cel, .. } = lit else {
                return None;
            };
            let mut arena = lute_cel::CelArena::default();
            let ided = parse(cel, defs, &mut arena)?;
            guards.push(build(&ided.expr, ctx, clock, &PLAIN));
        }
        rules.push(Formula::And(guards));
    }
    (!rules.is_empty()).then_some(Formula::Or(rules))
}

/// Expand `raw`'s `@def`s and parse it (marked, as the decider does).
fn parse<'a>(
    raw: &str,
    defs: &DefTable<'_>,
    arena: &'a mut lute_cel::CelArena,
) -> Option<&'a IdedExpr> {
    let mut stack = Vec::new();
    let expanded = expand_cel(raw, defs, Some("$"), &mut stack).unwrap_or_else(|_| raw.to_string());
    let handle = lute_cel::parse_slot_marked_refs(arena, &expanded)?;
    arena.get(handle)
}

impl Formula {
    /// Kleene evaluation at `at`: `None` when unknown.
    fn eval(&self, clock: &ClockDecl, at: ClockAt, settle: Settle) -> Option<bool> {
        match self {
            Formula::And(fs) => {
                let mut all = Some(true);
                for f in fs {
                    match f.eval(clock, at, settle) {
                        Some(false) => return Some(false),
                        None => all = None,
                        Some(true) => {}
                    }
                }
                all
            }
            Formula::Or(fs) => {
                let mut any = Some(false);
                for f in fs {
                    match f.eval(clock, at, settle) {
                        Some(true) => return Some(true),
                        None => any = None,
                        Some(false) => {}
                    }
                }
                any
            }
            Formula::Not(f) => f.eval(clock, at, settle).map(|b| !b),
            Formula::Clock { key, truth, .. } => {
                let v = value_at(clock, at, key)?;
                Some(truth.set.as_ref().is_none_or(|s| contains(s, &v)))
            }
            Formula::Visited(from) => {
                let before = match settle {
                    Settle::Arrival => at <= *from,
                    Settle::Within => at < *from,
                };
                before.then_some(false)
            }
            Formula::Ended => {
                if clock.last_at() == Some(at) {
                    None
                } else {
                    Some(false)
                }
            }
            Formula::Const(b) => *b,
        }
    }

    fn visit<'f>(&'f self, f: &mut impl FnMut(&'f Formula)) {
        f(self);
        match self {
            Formula::And(fs) | Formula::Or(fs) => {
                for x in fs {
                    x.visit(f);
                }
            }
            Formula::Not(x) => x.visit(f),
            _ => {}
        }
    }

    fn clock_atoms(&self) -> usize {
        let mut n = 0;
        self.visit(&mut |f| n += usize::from(matches!(f, Formula::Clock { .. })));
        n
    }

    /// The days past which every atom of this formula reads the same: one
    /// past the largest day, or day of an index, it compares against.
    fn horizon(&self, clock: &ClockDecl) -> Option<i64> {
        let per_day = clock.slot_count() as f64;
        let mut out: Option<i64> = None;
        let mut ok = true;
        self.visit(&mut |f| {
            let day = match f {
                Formula::Clock { key, truth, .. } => {
                    let index = key == lute_manifest::clock::CLOCK_INDEX;
                    if !index && *key != clock.day && key != lute_manifest::clock::CLOCK_DAY {
                        return;
                    }
                    let ends = number_spans(truth.set.as_ref())
                        .into_iter()
                        .flat_map(|(lo, _, hi, _)| [lo, hi])
                        .filter(|x| x.is_finite())
                        .fold(None::<f64>, |m, x| Some(m.map_or(x, |m| m.max(x))));
                    match ends {
                        None => return,
                        Some(x) if index => x / per_day + 2.0,
                        Some(x) => x + 1.0,
                    }
                }
                Formula::Visited(at) => at.day as f64 + 1.0,
                _ => return,
            };
            if day.abs() > 1e9 {
                ok = false;
                return;
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "|day| <= 1e9 (checked above), so the ceiling is exact in i64"
            )]
            let day = day.ceil() as i64;
            out = Some(out.map_or(day, |d| d.max(day)));
        });
        ok.then_some(out.unwrap_or(1))
    }
}

/// Where the clock starts, and the positions it can stand at — `None` when
/// it has more than [`MAX_POSITIONS`]. A clock that never ends (or
/// `unbounded`, as if it did not) is cut off one week past `horizon`.
fn positions(
    clock: &ClockDecl,
    schema: &crate::StateView,
    formulas: &[&Formula],
    unbounded: bool,
) -> Option<Vec<ClockAt>> {
    let first = crate::clock::first_at(clock, schema);
    let last = match clock.last_at().filter(|_| !unbounded) {
        Some(last) => last,
        None => {
            let mut horizon = first.day;
            for f in formulas {
                horizon = horizon.max(f.horizon(clock)?);
            }
            let period = clock
                .week
                .as_ref()
                .map_or(1, |w| i64::from(w.length.max(1)));
            ClockAt {
                day: horizon.checked_add(period)?,
                slot: clock.slot_count() - 1,
            }
        }
    };
    if first > last {
        return Some(Vec::new());
    }
    let slots = i64::try_from(clock.slot_count()).expect("a length is at most isize::MAX");
    let span = (last.day - first.day + 1).checked_mul(slots)?;
    if span > i64::try_from(MAX_POSITIONS).expect("MAX_POSITIONS is a small constant") {
        return None;
    }
    let mut out = Vec::with_capacity(
        usize::try_from(span).expect("first <= last, so 0 < span <= MAX_POSITIONS"),
    );
    let mut at = first;
    while at <= last {
        out.push(at);
        at = clock.advance(at, Advance::Slots(1));
    }
    Some(out)
}

/// A plain rendering of an atom: paths, literals, comparisons, `in`, `!`.
fn render(expr: &Expr) -> Option<String> {
    Some(match expr {
        Expr::Ident(n) if !n.starts_with(lute_cel::REF_MARKER) && n != "_" => n.clone(),
        Expr::Select(sel) if !sel.test => format!("{}.{}", render(&sel.operand.expr)?, sel.field),
        Expr::Literal(Val::String(s)) => format!("'{s}'"),
        Expr::Literal(Val::Int(i)) => i.to_string(),
        Expr::Literal(Val::UInt(u)) => u.to_string(),
        Expr::Literal(Val::Double(d)) => d.to_string(),
        Expr::Literal(Val::Boolean(b)) => b.to_string(),
        Expr::List(list) => {
            let items: Option<Vec<String>> =
                list.elements.iter().map(|e| render(&e.expr)).collect();
            format!("[{}]", items?.join(", "))
        }
        Expr::Call(c) if c.target.is_none() => match (c.func_name.as_str(), c.args.as_slice()) {
            (op::LOGICAL_NOT, [a]) => format!("!{}", render(&a.expr)?),
            (name, [a, b]) => {
                let sym = match name {
                    op::EQUALS => "==",
                    op::NOT_EQUALS => "!=",
                    op::LESS => "<",
                    op::LESS_EQUALS => "<=",
                    op::GREATER => ">",
                    op::GREATER_EQUALS => ">=",
                    op::IN => "in",
                    _ => return None,
                };
                format!("{} {sym} {}", render(&a.expr)?, render(&b.expr)?)
            }
            (name, [a]) if name.eq_ignore_ascii_case("isSet") => {
                format!("{name}({})", render(&a.expr)?)
            }
            _ => return None,
        },
        _ => return None,
    })
}
