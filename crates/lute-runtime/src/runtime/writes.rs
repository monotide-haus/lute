//! A host's `writes` and clock advance, resolved against the project.

use serde_json::Value as Json;

use crate::session::{
    ExecProject, ResolveError, Write, Writes, resolve_fact, resolve_ownerless_fact, resolve_state,
};

use super::{AdvanceBy, WritesInput};

/// Why a host's `writes` (`hostWrite`, `advanceClock`, `newRun`,
/// `raiseOccasion`, `bridgeResult`) do not resolve against the project.
/// `Display` is the runtime's `E-RUNTIME-INPUT` message.
#[derive(Clone, Debug, PartialEq)]
pub enum HostWriteError {
    /// A `bridgeResult` writes the clock's `day` / `slot` path.
    ClockPath { path: String },
    /// A state `value` that is not a JSON scalar.
    NotScalar { path: String },
    /// An `int` path written (`value` or `add`) outside `±2^53`, or a
    /// fractional `add`; `value` is the number as written.
    OutOfBound { path: String, value: String },
    /// A state write without exactly one of `value` / `add`.
    ValueOrAdd { path: String },
    /// A state value or fact the project refuses — [`resolve_state`]'s /
    /// [`resolve_fact`]'s reason, unprefixed.
    Resolve(ResolveError),
    /// An `accept` naming no declared quest.
    UnknownQuest { quest: String },
}

impl std::fmt::Display for HostWriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ClockPath { path } => write!(
                f,
                "bridgeResult writes `{path}`, the clock's path — the clock cannot move inside a \
                 walk; move it with `advanceClock` after the answer"
            ),
            Self::NotScalar { path } => write!(f, "state `{path}` must be a scalar"),
            Self::OutOfBound { path, value } => write!(
                f,
                "state `{path}` is an `int`: it takes an integer within ±2^53, not `{value}`"
            ),
            Self::ValueOrAdd { path } => write!(
                f,
                "state write `{path}` must have exactly one of value or add"
            ),
            Self::Resolve(source) => source.fmt(f),
            Self::UnknownQuest { quest } => write!(f, "unknown quest `{quest}`"),
        }
    }
}

impl std::error::Error for HostWriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Resolve(source) => Some(source),
            Self::ClockPath { .. }
            | Self::NotScalar { .. }
            | Self::OutOfBound { .. }
            | Self::ValueOrAdd { .. }
            | Self::UnknownQuest { .. } => None,
        }
    }
}

impl From<ResolveError> for HostWriteError {
    fn from(source: ResolveError) -> Self {
        Self::Resolve(source)
    }
}

/// dsl 0.41.0 §5.3 rule 2: a `bridgeResult`'s `writes`, resolved as
/// `hostWrite`'s are; a write to the clock's `day` / `slot` path is refused
/// (the clock cannot move inside a walk).
pub fn resolve_bridge_writes(p: &ExecProject, raw: &WritesInput) -> Result<Writes, HostWriteError> {
    if let Some(clock) = &p.index.clock
        && let Some(w) = raw
            .state
            .iter()
            .find(|w| w.path == clock.day || clock.slot.as_deref() == Some(w.path.as_str()))
    {
        return Err(HostWriteError::ClockPath {
            path: w.path.clone(),
        });
    }
    resolve_writes(p, raw, true)
}

pub(crate) fn scalar_text(v: Option<&Json>) -> Option<String> {
    match v? {
        Json::String(s) => Some(s.clone()),
        Json::Bool(b) => Some(b.to_string()),
        Json::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `hostWrite`'s (and `advanceClock` / `newRun` / `bridgeResult`'s) `writes`
/// against the project. An `int` path takes, as `value` or `add`, an integer
/// within `±2^53` — the bound every host-passed `int` has ([`def_args`](super::query::def_args),
/// [`validate_bridge`](super::step::validate_bridge)) — so no write is accepted that the walk then cannot
/// apply.
pub(crate) fn resolve_writes(
    p: &ExecProject,
    raw: &WritesInput,
    answers_call: bool,
) -> Result<Writes, HostWriteError> {
    use crate::expr::INT_BOUND;
    let mut out = Writes::default();
    for w in &raw.state {
        let out_of_bound = |n: &dyn std::fmt::Display| HostWriteError::OutOfBound {
            path: w.path.clone(),
            value: n.to_string(),
        };
        let write = match (&w.value, w.add) {
            (Some(v), None) => {
                let value = resolve_state(
                    p,
                    &w.path,
                    &scalar_text(Some(v)).ok_or_else(|| HostWriteError::NotScalar {
                        path: w.path.clone(),
                    })?,
                )?;
                if let crate::Value::Int(n) = value
                    && !(-INT_BOUND..=INT_BOUND).contains(&n)
                {
                    return Err(out_of_bound(&n));
                }
                Write::Set(value)
            }
            (None, Some(n)) => {
                let int = p
                    .state_table
                    .get(&w.path)
                    .and_then(|e| e.get("type"))
                    .and_then(Json::as_str)
                    == Some("int");
                // Exact: every integer within ±2^53 is an `f64`.
                let bound = INT_BOUND as f64;
                if int && (n.fract() != 0.0 || !(-bound..=bound).contains(&n)) {
                    return Err(out_of_bound(&n));
                }
                Write::Add(n)
            }
            _ => {
                return Err(HostWriteError::ValueOrAdd {
                    path: w.path.clone(),
                });
            }
        };
        out.state.push((w.path.clone(), write));
    }
    let fact = if answers_call {
        resolve_fact
    } else {
        resolve_ownerless_fact
    };
    for f in &raw.facts {
        out.facts.push(fact(p, f, None)?);
    }
    for f in &raw.retract {
        out.retract.push(fact(p, f, None)?);
    }
    for q in &raw.accept {
        if !p.quest_objectives.contains_key(q) {
            return Err(HostWriteError::UnknownQuest { quest: q.clone() });
        }
        out.accept.push(q.clone());
    }
    Ok(out)
}

pub(crate) fn resolve_advance(
    p: &ExecProject,
    by: &AdvanceBy,
) -> Result<lute_manifest::clock::Advance, String> {
    match by {
        AdvanceBy::Named(s) => match s.as_str() {
            "slot" => Ok(lute_manifest::clock::Advance::Slots(1)),
            "day" => Ok(lute_manifest::clock::Advance::Day),
            _ => Err(format!(
                "advance `{s}` is not `slot` or `day` — a destination is `{{\"to\": …}}`"
            )),
        },
        AdvanceBy::Slots(n) => Ok(lute_manifest::clock::Advance::Slots(*n)),
        AdvanceBy::ToSlot { to } => {
            let c = p.index.clock.as_ref().ok_or("project declares no clock")?;
            let slot = c
                .slots
                .iter()
                .position(|name| name == to)
                .ok_or_else(|| format!("unknown clock slot `{to}`"))?;
            Ok(lute_manifest::clock::Advance::To {
                weekday: None,
                slot: Some(slot),
            })
        }
        AdvanceBy::To { to } => {
            if to.weekday.is_none() && to.slot.is_none() {
                return Err("advance destination must contain `weekday` or `slot`".into());
            }
            let c = p.index.clock.as_ref().ok_or("project declares no clock")?;
            let weekday = to
                .weekday
                .as_deref()
                .map(|weekday| {
                    let week = c.week.as_ref().ok_or("the clock declares no `week:`")?;
                    match week.labels.iter().position(|x| x == weekday) {
                        Some(i) => {
                            Some(i64::try_from(i).expect("a position is at most isize::MAX"))
                        }
                        None => weekday
                            .parse::<i64>()
                            .ok()
                            .filter(|i| (0..i64::from(week.length)).contains(i)),
                    }
                    .ok_or_else(|| format!("unknown weekday `{weekday}`"))
                })
                .transpose()?;
            let slot = to
                .slot
                .as_deref()
                .map(|slot| {
                    c.slots
                        .iter()
                        .position(|x| x == slot)
                        .ok_or_else(|| format!("unknown clock slot `{slot}`"))
                })
                .transpose()?;
            Ok(lute_manifest::clock::Advance::To { weekday, slot })
        }
    }
}
