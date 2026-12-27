//! The walk driver that replays a suspended input's answers and stops at the next one.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value as Json;

use crate::Machine;
use crate::driver::{
    BridgeCall, BridgeReply, Driver, Forced, Menu, MenuKind, OnUnknown, Pick, UnknownSite, Verdict,
};
use crate::session::{ExecProject, PlayHalt, WalkDriver, Walked, World, Writes};

use super::writes::scalar_text;
use super::{
    Answer, Await, Event, HostWriteError, MenuAwait, MenuOptionAwait, resolve_bridge_writes,
};

pub(crate) struct ReplayFactory {
    project: Arc<ExecProject>,
    answers: Vec<Answer>,
    /// dsl 0.41.0 §5.3: each answer's resolved `writes`, by answer index
    /// (empty for a choice).
    writes: Arc<Vec<Writes>>,
    answer_cursor: usize,
    pub(crate) events: Vec<Event>,
    pub(crate) pending: Option<Await>,
    pub(crate) pending_cut: Option<usize>,
    /// The stage at the suspension point, taken from the suspended walk.
    pub(crate) pending_stage: Option<crate::Stage>,
    document: String,
}
impl ReplayFactory {
    /// A factory for a query: no answers to replay.
    pub(crate) fn new(project: Arc<ExecProject>, answers: Vec<Answer>) -> Self {
        Self {
            project,
            answers,
            writes: Arc::default(),
            answer_cursor: 0,
            events: Vec::new(),
            pending: None,
            pending_cut: None,
            pending_stage: None,
            document: String::new(),
        }
    }

    /// A factory replaying `answers`, each bridge answer's `writes`
    /// resolved ([`resolve_answer_writes`]); `Err` names a write that does
    /// not resolve.
    pub(crate) fn replaying(
        project: Arc<ExecProject>,
        answers: Vec<Answer>,
    ) -> Result<Self, HostWriteError> {
        let writes = answers
            .iter()
            .map(|answer| match answer {
                Answer::Bridge { writes, .. } => resolve_bridge_writes(&project, writes),
                Answer::Choice { .. } => Ok(Writes::default()),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut factory = Self::new(project, answers);
        factory.writes = Arc::new(writes);
        Ok(factory)
    }
}
pub(crate) struct ReplayDriver {
    choices: Vec<Answer>,
    writes: Arc<Vec<Writes>>,
    cursor: usize,
    document: String,
    events: Vec<Event>,
    pending: Option<Await>,
    pending_cut: Option<usize>,
    project: Arc<ExecProject>,
}
impl Driver for ReplayDriver {
    fn choose(&mut self, menu: &Menu<'_>) -> Pick {
        if self.cursor < self.choices.len()
            && let Answer::Choice { id, option } = &self.choices[self.cursor]
            && id == menu.id
        {
            self.cursor += 1;
            return Pick::Option(option.clone());
        }
        let open = menu
            .options
            .iter()
            .any(|o| matches!(o.verdict, Verdict::Open));
        if !open {
            return if menu.construct == MenuKind::Hub {
                Pick::HubAutoPass
            } else {
                Pick::AutoFirst
            };
        }
        self.pending = Some(Await::Choice {
            request: 0,
            menu: MenuAwait {
                construct: if menu.construct == MenuKind::Branch {
                    "branch".into()
                } else {
                    "hub".into()
                },
                id: menu.id.into(),
                document: self.document.clone(),
                position: menu.addr.into(),
                presentation: menu.presentation,
                prompt: menu.prompt.as_ref().map(|p| p.text.clone()),
                prompt_texts: menu.prompt.as_ref().map_or_default(|p| p.texts.clone()),
                timeout: menu.timeout,
                default: menu.default.map(str::to_owned),
                options: menu
                    .options
                    .iter()
                    .map(|o| MenuOptionAwait {
                        id: o.id.clone(),
                        text: o.text.text.clone(),
                        texts: o.text.texts.clone(),
                        verdict: match o.verdict {
                            Verdict::Open => "open",
                            Verdict::Closed(_) => "closed",
                            Verdict::Spent => "spent",
                            Verdict::Unknown(_) => "closed",
                        }
                        .into(),
                        exit: o.exit,
                        once: o.once,
                    })
                    .collect(),
            },
        });
        self.pending_cut = Some(self.events.len());
        Pick::Unscripted { scripted: 0 }
    }
    fn forced(&mut self, _menu: &Menu<'_>, _option: &str, _verdict: &Verdict) -> Forced {
        Forced::Refuse
    }
    fn bridge(&mut self, call: &BridgeCall<'_>) -> BridgeReply {
        if self.cursor < self.choices.len()
            && let Answer::Bridge { tag, fields, .. } = &self.choices[self.cursor]
            && tag == call.tag
        {
            let writes = self.writes.get(self.cursor).cloned().unwrap_or_default();
            self.cursor += 1;
            return BridgeReply::Answer {
                fields: fields
                    .iter()
                    .filter_map(|(k, v)| scalar_text(Some(v)).map(|s| (k.clone(), s)))
                    .collect(),
                writes,
            };
        }
        // dsl 0.41.0 §5.5: each result field content reads, typed by the
        // capability's `result:` (index `bridgeResults`), else by the state
        // slot it lands on.
        let results = call
            .reads
            .iter()
            .filter(|(field, _)| self.project.bridge_reads.reads(call.tag, field))
            .map(|(field, path)| {
                let declared = self
                    .project
                    .bridge_reads
                    .result_types
                    .get(call.tag)
                    .and_then(|fields| fields.get(field))
                    .cloned();
                let ty = declared.unwrap_or_else(|| {
                    self.project
                        .state_table
                        .get(path)
                        .map_or(lute_manifest::types::Type::Str, state_result_type)
                });
                (field.clone(), ty)
            })
            .collect();
        self.pending = Some(Await::Bridge {
            request: 0,
            tag: call.tag.into(),
            document: self.document.clone(),
            position: call.addr.into(),
            attrs: call.attrs.map_or_default(|attrs| {
                attrs.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
            }),
            stamps: call.stamps.map_or_default(|stamps| {
                stamps.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
            }),
            results,
        });
        self.pending_cut = Some(self.events.len());
        BridgeReply::Unanswered
    }
    fn unknown(&mut self, _site: &UnknownSite<'_>) -> OnUnknown {
        OnUnknown::Halt
    }
    fn emit(&mut self, rec: Json) {
        self.events.push(Event::Record {
            document: self.document.clone(),
            record: rec,
        });
    }
}
impl WalkDriver for ReplayFactory {
    type Driver = ReplayDriver;
    fn new_driver(
        &mut self,
        document: &str,
        _choose: &BTreeMap<String, Vec<String>>,
        _world: &World,
    ) -> Self::Driver {
        self.document = document.into();
        ReplayDriver {
            choices: self.answers.clone(),
            writes: Arc::clone(&self.writes),
            cursor: self.answer_cursor,
            document: document.into(),
            events: Vec::new(),
            pending: None,
            pending_cut: None,
            project: Arc::clone(&self.project),
        }
    }
    fn finish(&mut self, machine: Machine<Self::Driver>) -> Walked {
        let (carry, driver) = machine.into_carry();
        self.answer_cursor = driver.cursor;
        // The session reads the walk's records (a quest pass that moved,
        // a quest event's commands): the transcript is this walk's records.
        let transcript = driver
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Record { record, .. } => Some(record.clone()),
                _ => None,
            })
            .collect();
        let event_base = self.events.len();
        self.events.extend(driver.events);
        self.pending_cut = driver.pending_cut.map(|cut| event_base + cut);
        if driver.pending.is_some() {
            // The walk stops at the unanswered pick, so its carry holds the
            // stage at the await (dsl 0.40.0 §4.2).
            self.pending_stage = Some(carry.stage.clone());
        }
        self.pending = driver.pending;
        Walked {
            carry,
            transcript,
            bridges: BTreeMap::new(),
        }
    }
    fn event(&mut self, event: Event) {
        self.events.push(event);
    }
    fn halt(
        &self,
        result: Result<(), crate::WalkError>,
        outcome: &Walked,
        what: &str,
        _doc_json: &Json,
    ) -> Option<PlayHalt> {
        if self.pending.is_some() {
            return Some(PlayHalt::Incomplete(format!("{what}: awaiting host input")));
        }
        if outcome.carry.incomplete {
            return Some(PlayHalt::Incomplete(format!("{what}: walk is incomplete")));
        }
        result.err().map(|e| {
            if outcome.carry.refused_answer {
                PlayHalt::Rejected(e.message)
            } else {
                PlayHalt::Fatal(e.message)
            }
        })
    }
}

/// The type a result field landing on a state slot (its state-table
/// `entry`) answers in, when no capability declares one.
fn state_result_type(entry: &Json) -> lute_manifest::types::Type {
    use lute_manifest::types::Type;
    match entry.get("type").and_then(Json::as_str) {
        Some("bool") => Type::Bool,
        Some("int") => Type::Int,
        Some("double" | "number") => Type::Double,
        Some("enum") => Type::Enum(
            entry
                .get("domain")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect(),
        ),
        _ => Type::Str,
    }
}
