//! Why the clock's positions decide a guard or connective.

use super::{Formula, PLAIN, Settle, build, parse, positions};
use crate::cel_expand::DefTable;
use crate::decide::{DecideCtx, Decided};
use crate::solution::contains;
use cel_parser::ast::{IdedExpr, operators as op};
use lute_manifest::clock::{ClockAt, ClockDecl};

/// A connective (`name`, `&&` or `||`, over `args`) decided by
/// the clock's positions — `Some(b)` when it reads `b` at every position
/// the clock can stand at. Only with at least two atoms over clock paths
/// (one alone is the per-path rules' concern).
pub(crate) fn decide_connective(
    name: &str,
    args: &[IdedExpr],
    ctx: &DecideCtx<'_>,
) -> Option<bool> {
    let clock = ctx.schema.clock()?;
    let parts = args
        .iter()
        .map(|a| build(&a.expr, ctx, clock, &PLAIN))
        .collect();
    let f = match name {
        op::LOGICAL_AND => Formula::And(parts),
        op::LOGICAL_OR => Formula::Or(parts),
        _ => return None,
    };
    if f.clock_atoms() < 2 {
        return None;
    }
    uniform(&f, clock, ctx.schema)
}

/// The value `f` has at every position, when it has one.
fn uniform(f: &Formula, clock: &ClockDecl, schema: &crate::StateView) -> Option<bool> {
    let all = positions(clock, schema, &[f], false)?;
    let (first, rest) = all.split_first()?;
    let v = f.eval(clock, *first, Settle::Within)?;
    rest.iter()
        .all(|at| f.eval(clock, *at, Settle::Within) == Some(v))
        .then_some(v)
}

/// Why guard `raw` is provably false when no clock position satisfies it —
/// the reason an unreachable `when`, a dead arm or a deadline that never
/// holds gives. `None` when the clock's positions do not decide it false.
pub fn position_reason(raw: &str, defs: &DefTable<'_>, ctx: &DecideCtx<'_>) -> Option<String> {
    let clock = ctx.schema.clock()?;
    let mut arena = lute_cel::CelArena::default();
    let ided = parse(raw, defs, &mut arena)?;
    let f = build(&ided.expr, ctx, clock, &PLAIN);
    if f.clock_atoms() < 2 || uniform(&f, clock, ctx.schema) != Some(false) {
        return None;
    }
    // The conjuncts over clock paths, when the guard is a conjunction whose
    // clock reads are all plain atoms.
    let mut conjuncts = Vec::new();
    let listed = flat_conjuncts(&f, &mut conjuncts);
    let ends = clock.last_at().filter(|_| {
        positions(clock, ctx.schema, &[&f], true).is_some_and(|all| {
            all.iter()
                .any(|at| f.eval(clock, *at, Settle::Within) != Some(false))
        })
    });
    if let (Some(last), true) = (ends, listed)
        && let Some(why) = last_day_slots(clock, ctx.schema, last, &conjuncts)
    {
        return Some(why);
    }
    let what = match (
        listed,
        conjuncts
            .iter()
            .map(|(_, t)| t.clone())
            .collect::<Option<Vec<_>>>(),
    ) {
        (true, Some(texts)) => format!("no clock position has {}", join_and(&texts)),
        _ => "no clock position satisfies it".to_string(),
    };
    Some(match ends {
        Some(last) => format!(
            "the clock ends at its last position ({}), so {what}",
            clock.describe(last)
        ),
        None => what,
    })
}

/// Collect the clock atoms of a conjunction (as `(atom, text)`); `false`
/// when a clock read sits under anything but `&&` (a `||`, a `!` over a
/// connective) or has no rendering.
fn flat_conjuncts<'f>(f: &'f Formula, out: &mut Vec<(&'f Formula, Option<String>)>) -> bool {
    match f {
        Formula::And(fs) => fs.iter().all(|x| flat_conjuncts(x, out)),
        Formula::Clock { text, .. } => {
            out.push((f, text.clone().map(|t| format!("`{t}`"))));
            text.is_some()
        }
        Formula::Not(inner) => match &**inner {
            Formula::Clock { text, .. } => {
                out.push((f, text.clone().map(|t| format!("`!({t})`"))));
                text.is_some()
            }
            other => other.clock_atoms() == 0,
        },
        other => other.clock_atoms() == 0,
    }
}

/// The wording for a day equal to the clock's last day beside reads of one
/// slot path: on that day the slot only reaches the last slot.
fn last_day_slots(
    clock: &ClockDecl,
    schema: &crate::StateView,
    last: ClockAt,
    conjuncts: &[(&Formula, Option<String>)],
) -> Option<String> {
    let slot_key =
        |k: &str| clock.slot.as_deref() == Some(k) || k == lute_manifest::clock::CLOCK_SLOT;
    let mut day_eq = 0;
    let mut slot: Option<&str> = None;
    for (f, _) in conjuncts {
        let Formula::Clock { key, truth, .. } = f else {
            return None;
        };
        if *key == clock.day || key == lute_manifest::clock::CLOCK_DAY {
            let holds = |d: i64| {
                truth
                    .set
                    .as_ref()
                    .is_none_or(|s| contains(s, &Decided::Num(d as f64)))
            };
            if !(holds(last.day) && !holds(last.day - 1) && !holds(last.day + 1)) {
                return None;
            }
            day_eq += 1;
        } else if slot_key(key) && slot.is_none_or(|s| s == key) {
            slot = Some(key);
        } else {
            return None;
        }
    }
    let slot = slot.filter(|_| day_eq > 0)?;
    let first = crate::clock::first_at(clock, schema);
    let from = if first.day == last.day { first.slot } else { 0 };
    let members = clock.slots.get(from..=last.slot)?;
    Some(format!(
        "the clock ends at its last position, so on day {} `{slot}` only holds {}",
        last.day,
        members.join(", ")
    ))
}

fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}
