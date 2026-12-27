//! Beginning and stepping a state: the seed world, the input, the next await.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value as Json;

use crate::session::{PlayHalt, SaveSeed, Session, StepBody, WalkDriver, World, WorldSeed};

use super::replay::ReplayFactory;
use super::writes::{resolve_advance, resolve_writes, scalar_text};
use super::{
    Answer, Await, Continuation, Input, Output, Phase, PickInput, Rejected, Runtime, Seed, State,
    WritesInput, reject, resolve_bridge_writes,
};

impl Runtime {
    pub fn begin(&self, seed: Seed) -> Result<(State, Output), Rejected> {
        let world = self.seed_world(&seed)?;
        self.run_input(world, seed_input(), Vec::new(), 0, 0)
    }

    #[expect(
        clippy::result_large_err,
        reason = "rejection returns the pre-step state required for deterministic recovery"
    )]
    pub fn step(
        &self,
        mut state: State,
        input: Input,
    ) -> Result<(State, Output), (State, Rejected)> {
        let unchanged = state.clone();
        if let Phase::Halted { message, .. } = state.phase.clone() {
            return Err((
                unchanged,
                Rejected {
                    code: "E-RUNTIME-HALTED".into(),
                    message,
                },
            ));
        }
        if matches!(state.phase, Phase::Ended)
            && !matches!(input, Input::NewRun { .. } | Input::RaiseOccasion { .. })
        {
            // dsl 0.44.0 §3.2: a host write cannot follow the ending; the
            // refusal says where such a write belongs.
            let message = if matches!(input, Input::HostWrite { .. }) {
                "the runtime has ended; only newRun or an outsideRun raise is accepted \
                 \u{2014} a write that belongs to the ending rides as `writes` on the input \
                 that ends the run"
            } else {
                "the runtime has ended; only newRun or an outsideRun raise is accepted"
            };
            return Err((unchanged, reject("E-RUNTIME-BUSY", message)));
        }
        let (base, original, answers, delivered) = match state.continuation.take() {
            Some(c) => match (&input, &c.pending) {
                (
                    Input::Choose { request, option },
                    Await::Choice {
                        request: expected,
                        menu,
                    },
                ) => {
                    if request != expected {
                        return Err((
                            unchanged,
                            reject(
                                "E-RUNTIME-REQUEST",
                                "choose request does not match the pending await",
                            ),
                        ));
                    }
                    let Some(item) = menu.options.iter().find(|o| o.id == *option) else {
                        return Err((
                            unchanged,
                            reject(
                                "E-RUNTIME-OPTION",
                                format!("option `{option}` is not in menu `{}`", menu.id),
                            ),
                        ));
                    };
                    if item.verdict != "open" {
                        return Err((
                            unchanged,
                            reject("E-RUNTIME-OPTION", format!("option `{option}` is not open")),
                        ));
                    }
                    let mut a = c.answers;
                    a.push(Answer::Choice {
                        id: menu.id.clone(),
                        option: option.clone(),
                    });
                    ((*c.before).clone(), c.input, a, c.delivered)
                }
                (
                    Input::Timeout { request },
                    Await::Choice {
                        request: expected,
                        menu,
                    },
                ) => {
                    if request != expected {
                        return Err((
                            unchanged,
                            reject(
                                "E-RUNTIME-REQUEST",
                                "timeout request does not match the pending await",
                            ),
                        ));
                    }
                    let Some(default) = menu.default.clone() else {
                        return Err((
                            unchanged,
                            reject(
                                "E-RUNTIME-TIMEOUT",
                                "the pending await is not a timed choice",
                            ),
                        ));
                    };
                    if menu.timeout.is_none() {
                        return Err((
                            unchanged,
                            reject(
                                "E-RUNTIME-TIMEOUT",
                                "the pending await is not a timed choice",
                            ),
                        ));
                    }
                    let mut a = c.answers;
                    a.push(Answer::Choice {
                        id: menu.id.clone(),
                        option: default,
                    });
                    ((*c.before).clone(), c.input, a, c.delivered)
                }
                (Input::Timeout { .. }, _) => {
                    return Err((
                        unchanged,
                        reject(
                            "E-RUNTIME-TIMEOUT",
                            "the pending await is not a timed choice",
                        ),
                    ));
                }
                (
                    Input::BridgeResult {
                        request,
                        fields,
                        writes,
                    },
                    Await::Bridge {
                        request: expected,
                        tag,
                        results,
                        ..
                    },
                ) => {
                    if request != expected {
                        return Err((
                            unchanged,
                            reject(
                                "E-RUNTIME-REQUEST",
                                "bridge request does not match the pending await",
                            ),
                        ));
                    }
                    if let Err(m) = validate_bridge(results, fields) {
                        return Err((unchanged, reject("E-RUNTIME-BRIDGE-SHAPE", m)));
                    }
                    // dsl 0.41.0 §5.3: the writes resolve when the input
                    // arrives, as `hostWrite`'s do.
                    if let Err(m) = resolve_bridge_writes(&self.project, writes) {
                        return Err((unchanged, reject("E-RUNTIME-INPUT", m)));
                    }
                    let mut a = c.answers;
                    a.push(Answer::Bridge {
                        tag: tag.clone(),
                        fields: fields.clone(),
                        writes: writes.clone(),
                    });
                    ((*c.before).clone(), c.input, a, c.delivered)
                }
                _ => {
                    return Err((
                        unchanged,
                        reject("E-RUNTIME-BUSY", "an input is already suspended"),
                    ));
                }
            },
            None => {
                if matches!(input, Input::Choose { .. } | Input::BridgeResult { .. }) {
                    return Err((
                        unchanged,
                        reject("E-RUNTIME-BUSY", "no choice or bridge await is pending"),
                    ));
                }
                if matches!(input, Input::Timeout { .. }) {
                    return Err((
                        unchanged,
                        reject(
                            "E-RUNTIME-TIMEOUT",
                            "the pending await is not a timed choice",
                        ),
                    ));
                }
                ((*state.world).clone(), input, Vec::new(), 0)
            }
        };
        match self.run_input(base, original, answers, delivered, state.request) {
            Ok(next) => Ok(next),
            Err(rej) => Err((unchanged, rej)),
        }
    }

    fn seed_world(&self, seed: &Seed) -> Result<World, Rejected> {
        let state = seed
            .state
            .iter()
            .map(|w| {
                if w.add.is_some() || w.value.is_none() {
                    Err(format!(
                        "seed state `{}` must contain a scalar value",
                        w.path
                    ))
                } else {
                    scalar_text(w.value.as_ref())
                        .map(|v| (w.path.clone(), v, None))
                        .ok_or_else(|| {
                            format!("seed state `{}` must contain a scalar value", w.path)
                        })
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|m| reject("E-RUNTIME-INPUT", m))?;
        let surfaces: crate::MockSet<(), ()> = crate::MockSet {
            state,
            facts: seed.facts.clone(),
            ..Default::default()
        };
        let save = SaveSeed {
            visited: seed.save.visited.clone(),
            presented_user: seed.save.presented.get("user").cloned().unwrap_or_default(),
            presented_run: seed.save.presented.get("run").cloned().unwrap_or_default(),
            quests: seed
                .save
                .quests
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            quest_instances: seed
                .save
                .quest_instances
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
            entries_run: seed
                .save
                .entries_read
                .get("run")
                .cloned()
                .unwrap_or_default(),
            entries_user: seed
                .save
                .entries_read
                .get("user")
                .cloned()
                .unwrap_or_default(),
            quest_facts: seed
                .save
                .quest_facts
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        let ws = WorldSeed {
            surfaces: &surfaces,
            save: &save,
            derive: (!seed.derive).then_some(false),
        };
        crate::session::seed_world(&self.project, &ws).map_err(|errs| {
            reject(
                "E-RUNTIME-INPUT",
                errs.into_iter()
                    .map(|e| e.msg)
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        })
    }

    fn run_input(
        &self,
        world: World,
        input: Input,
        answers: Vec<Answer>,
        delivered: usize,
        request: u64,
    ) -> Result<(State, Output), Rejected> {
        let mut factory = ReplayFactory::replaying(Arc::clone(&self.project), answers.clone())
            .map_err(|m| reject("E-RUNTIME-INPUT", m))?;
        let (stop, final_world, ended) = {
            let mut session = Session::resume(&self.project, world.clone(), &mut factory);
            let outcome =
                execute_input(&mut session, &input).map_err(|m| reject("E-RUNTIME-INPUT", m))?;
            let (_, _, stop) = outcome;
            let ended = stop.is_none() && session.terminal();
            (stop, session.world.clone(), ended)
        };
        match &stop {
            // dsl 0.41.0 §5.2: a raise the engine would not make is rejected —
            // the state stays as it was, the input's own writes and payload
            // included — never a halt.
            Some(refused @ PlayHalt::Refused(_)) => {
                return Err(reject("E-OCCASION-GATE", refused.message()));
            }
            // 0.55.0 §5.1: so is a bridge answer its call cannot take; the
            // await stays pending.
            Some(rejected @ PlayHalt::Rejected(_)) => {
                return Err(reject("E-RUNTIME-INPUT", rejected.message()));
            }
            _ => {}
        }
        let events = factory.events.clone();
        if let Some(await_) = factory.pending.take() {
            let cut = factory
                .pending_cut
                .unwrap_or(events.len())
                .min(events.len());
            let await_ = set_request(await_, request + 1);
            let state = State {
                world: Arc::new(world.clone()),
                continuation: Some(Continuation {
                    before: Arc::new(world),
                    input,
                    answers,
                    pending: await_.clone(),
                    delivered: cut,
                    stage: factory.pending_stage.take().unwrap_or_default(),
                }),
                request: request + 1,
                phase: Phase::Idle,
            };
            return Ok((
                state,
                Output::new(events[delivered.min(cut)..cut].to_vec(), await_),
            ));
        }
        if let Some(halt) = stop {
            let message = halt.message().into_owned();
            let kind = halt.exit_label().to_string();
            let await_ = Await::Halted {
                kind: kind.clone(),
                message: message.clone(),
                site: None,
            };
            let state = State {
                world: Arc::new(final_world),
                continuation: None,
                request,
                phase: Phase::Halted { kind, message },
            };
            return Ok((
                state,
                Output::new(events[delivered.min(events.len())..].to_vec(), await_),
            ));
        }
        let await_ = if ended {
            Await::Ended {
                reason: "terminal".into(),
            }
        } else {
            Await::Idle
        };
        let state = State {
            world: Arc::new(final_world),
            continuation: None,
            request,
            phase: if ended { Phase::Ended } else { Phase::Idle },
        };
        Ok((
            state,
            Output::new(events[delivered.min(events.len())..].to_vec(), await_),
        ))
    }
}

fn seed_input() -> Input {
    Input::HostWrite {
        writes: WritesInput::default(),
    }
}

fn set_request(await_: Await, request: u64) -> Await {
    match await_ {
        Await::Choice { menu, .. } => Await::Choice { request, menu },
        Await::Bridge {
            tag,
            document,
            position,
            attrs,
            stamps,
            results,
            ..
        } => Await::Bridge {
            request,
            tag,
            document,
            position,
            attrs,
            stamps,
            results,
        },
        other => other,
    }
}

fn execute_input<F: WalkDriver>(
    s: &mut Session<'_, '_, F>,
    input: &Input,
) -> Result<
    (
        StepBody,
        Vec<crate::session::QuestAdvance>,
        Option<PlayHalt>,
    ),
    String,
> {
    match input {
        Input::RaiseOccasion {
            occasion,
            target,
            payload,
            pick,
            writes,
        } => {
            // dsl 0.27.0 §4: the writes land first — their own record, then
            // the settle — so the raise, its `raisedWhen` gate included,
            // sees them.
            if !writes.is_empty() {
                let writes =
                    resolve_writes(s.project(), writes, false).map_err(|e| e.to_string())?;
                let landed = s.engine(0, &writes);
                if landed.2.is_some() {
                    return Ok(landed);
                }
            }
            let payload = payload
                .iter()
                .map(|(k, v)| {
                    scalar_text(Some(v))
                        .map(|value| (k.clone(), value))
                        .ok_or_else(|| format!("payload `{k}` must be scalar"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if !payload.is_empty() {
                let vals = crate::session::typed_payload(s.project(), occasion, &payload)
                    .map_err(|e| e.to_string())?;
                s.bind_payload(&vals);
            }
            let p = pick.as_ref().map(PickInput::session).transpose()?;
            Ok(s.occasion(0, occasion, target, &p, &BTreeMap::new()))
        }
        Input::AdvanceClock { by, writes, pick } => {
            let w = resolve_writes(s.project(), writes, false).map_err(|e| e.to_string())?;
            let by = resolve_advance(s.project(), by)?;
            let raise = s
                .project()
                .index
                .clock
                .as_ref()
                .and_then(|c| c.raise.as_ref())
                .map_or_else(Default::default, lute_manifest::clock::ClockRaise::moments);
            let p = pick.as_ref().map(PickInput::session).transpose()?;
            Ok(s.advance(0, by, &w, &raise, &p, &BTreeMap::new()))
        }
        Input::HostWrite { writes } => {
            let w = resolve_writes(s.project(), writes, false).map_err(|e| e.to_string())?;
            Ok(s.engine(0, &w))
        }
        Input::WorldEvent { name } => Ok(s.event(name)),
        Input::NewRun { writes } => {
            let w = resolve_writes(s.project(), writes, false).map_err(|e| e.to_string())?;
            Ok(s.new_run(0, &w))
        }
        Input::Choose { .. } | Input::Timeout { .. } | Input::BridgeResult { .. } => {
            Err("answer input cannot execute without a continuation".into())
        }
    }
}

/// dsl 0.41.0 §5.5 rule 2: a `bridgeResult`'s `fields` against the await's
/// `results` types — `int` an integer within `±2^53` (the bound of every
/// host-passed `int`, as [`def_args`](super::query::def_args)), `double` a number, `bool` a
/// boolean, `string` a string, `enum` a member string, `domain` / `entity`
/// a string.
fn validate_bridge(
    results: &BTreeMap<String, lute_manifest::types::Type>,
    fields: &BTreeMap<String, Json>,
) -> Result<(), String> {
    use lute_manifest::types::Type;
    for (name, ty) in results {
        let Some(v) = fields.get(name) else {
            return Err(format!("bridge field `{name}` is required"));
        };
        let (good, what) = match ty {
            Type::Bool => (v.is_boolean(), "a boolean".to_string()),
            Type::Int => (
                crate::expr::host_int(v).is_some(),
                "an integer within ±2^53".to_string(),
            ),
            Type::Double => (v.is_number(), "a number".to_string()),
            Type::Enum(members) => (
                v.as_str().is_some_and(|s| members.iter().any(|m| m == s)),
                format!("one of {}", members.join(", ")),
            ),
            _ => (v.is_string(), "a string".to_string()),
        };
        if !good {
            return Err(format!("bridge field `{name}` must be {what}, not `{v}`"));
        }
    }
    Ok(())
}
