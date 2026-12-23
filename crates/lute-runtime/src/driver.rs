//! The [`Driver`] seam of the [`crate::Machine`]: the only places the
//! runtimes (`lute run`, `lute play`, `lute trace`) may differ
//! (`docs/design/runtime-unification.md` §3.3). Everything else — guards,
//! effects, derivation, quests, handlers, jumps — is one rule in the Machine.

use std::collections::{BTreeMap, VecDeque};

use crate::input::BridgeAnswer;
use crate::value::UnresolvedAtom;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// What a runtime decides for the walk the [`crate::Machine`] drives.
pub trait Driver {
    /// A `<branch>` / `<hub>` presentation. Option verdicts are already judged.
    fn choose(&mut self, menu: &Menu<'_>) -> Pick;
    /// A picked option whose verdict is not [`Verdict::Open`].
    fn forced(&mut self, menu: &Menu<'_>, option: &str, verdict: &Verdict) -> Forced;
    /// A plugin call that reads a bridge result.
    fn bridge(&mut self, call: &BridgeCall<'_>) -> BridgeReply;
    /// A value the walk needs but cannot decide.
    fn unknown(&mut self, site: &UnknownSite<'_>) -> OnUnknown;
    /// Every transcript record, in execution order.
    fn emit(&mut self, rec: Json);
    /// A judgment that wrote no transcript record — an objective still
    /// pending, a handler whose `when` is false, a quest that will never
    /// start or awaits an accept, a seeded quest status, an accept spent
    /// without effect (shapes in `exec/mod.rs`). Only `lute trace` reports
    /// them; the default ignores them.
    fn observe(&mut self, _rec: Json) {}
    /// Whether this driver is the three-valued trace preview rather than a
    /// concrete run/play/test store.
    fn is_preview(&self) -> bool {
        false
    }
    /// What changes one read of a scripted pick's closed guard, as the
    /// refusal names it after the read (`guard_premise`). The default: the
    /// mock entry ([`GuardRead::yaml_mock`]).
    fn premise_hint(&self, read: &GuardRead) -> String {
        format!("mock {}", read.yaml_mock())
    }
}

impl<D: Driver + ?Sized> Driver for &mut D {
    fn choose(&mut self, menu: &Menu<'_>) -> Pick {
        (**self).choose(menu)
    }
    fn forced(&mut self, menu: &Menu<'_>, option: &str, verdict: &Verdict) -> Forced {
        (**self).forced(menu, option, verdict)
    }
    fn bridge(&mut self, call: &BridgeCall<'_>) -> BridgeReply {
        (**self).bridge(call)
    }
    fn unknown(&mut self, site: &UnknownSite<'_>) -> OnUnknown {
        (**self).unknown(site)
    }
    fn emit(&mut self, rec: Json) {
        (**self).emit(rec);
    }
    fn observe(&mut self, rec: Json) {
        (**self).observe(rec);
    }
    fn is_preview(&self) -> bool {
        (**self).is_preview()
    }
    fn premise_hint(&self, read: &GuardRead) -> String {
        (**self).premise_hint(read)
    }
}

/// Which construct presents a [`Menu`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    Branch,
    Hub,
}

/// One presentation of a `choice` (`<branch>`) or `hub` record.
#[derive(Debug)]
pub struct Menu<'a> {
    pub construct: MenuKind,
    /// The branch id (`branchId`) or hub id.
    pub id: &'a str,
    /// The presenting record's `addr`.
    pub addr: &'a str,
    /// A hub: how many presentations this visit of the hub made before this
    /// one (`0` first). A branch: always `0` — a branch presented again is a
    /// new visit, and its scripted cursor lives in the driver.
    pub presentation: usize,
    /// The prompt rendered at this presentation (0.52.0 §6.3), when authored.
    pub prompt: Option<MenuText>,
    pub options: &'a [MenuOption],
    /// Branch timeout in seconds, when authored.
    pub timeout: Option<u32>,
    /// Branch default option id, when authored.
    pub default: Option<&'a str>,
}

/// One option of a [`Menu`], judged at this presentation point.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuOption {
    pub id: String,
    /// The label rendered at this presentation (0.52.0 §6.3).
    pub text: MenuText,
    pub verdict: Verdict,
    pub exit: bool,
    pub once: bool,
}

/// A menu text — an option label or a prompt — rendered at one presentation
/// as a line is (0.52.0 §6.3): the source text with its `{{…}}` markers
/// rendered (an unknown marker or a host token keeps its verbatim text), and
/// each translation with the values the source gave its markers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuText {
    pub text: String,
    /// Locale tag → rendered translation; empty when the IR carries none.
    pub texts: BTreeMap<String, String>,
}

/// An option's eligibility at a presentation point.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Open,
    /// Its guard decided false. Where a scripted pick of it is ruled on
    /// ([`Driver::forced`]) the reads the guard is false over are named
    /// (round-5 T3-12): what a mock would have to change to open it. Empty
    /// on a menu, where nothing needs them.
    Closed(Vec<GuardRead>),
    /// Its guard is undecided; the atoms say why.
    Unknown(Vec<UnresolvedAtom>),
    /// A hub `once` option already taken in this visit of the hub.
    Spent,
}

/// One read of a guard that decided false, as the premise a refusal names
/// (round-5 T3-12): a state path (with the value it held), a fact pattern
/// that does not hold, a scene `visited(…)` has not seen — or, under a
/// negation (OT-F-10), a fact that holds, a scene that is visited.
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum GuardRead {
    Path(String, crate::Value),
    Fact(String),
    /// HW27-10: a ground fact of a derived relation that does not hold,
    /// with every rule that could conclude it (as written) and the
    /// premises that rule misses (`` `holding(brassKey)` does not hold ``);
    /// `base`: the missing atoms no rule explains further — what has to be
    /// asserted (or mocked) for a rule to fire.
    Derived {
        fact: String,
        rules: Vec<(String, Vec<String>)>,
        base: Vec<String>,
    },
    Visited(String),
    /// OT-F-10: a ground fact that holds, read under a negation.
    Holds(String),
    /// OT-F-10: a scene `visited(…)` has seen, read under a negation.
    Seen(String),
}

impl GuardRead {
    /// What the guard found: "`run.x` is 3", "`found(receipt)` does not
    /// hold", "scene `a` is not visited"; a derived fact names the rules
    /// that could conclude it and what each misses: "`canEnter(office)`
    /// does not hold (`canEnter(office) :- holding(brassKey)`:
    /// `holding(brassKey)` does not hold)".
    pub fn found(&self) -> String {
        use crate::datalog::fact_spelling as f_;
        match self {
            GuardRead::Path(p, v) => {
                let p = lute_manifest::text::bracket_spelling_of(p);
                match crate::value_text(v) {
                    Some(t) => format!("`{p}` is {t}"),
                    None => format!("`{p}` is unset"),
                }
            }
            GuardRead::Fact(f) => format!("`{}` does not hold", f_(f)),
            GuardRead::Derived { fact, rules, .. } if rules.is_empty() => {
                format!("`{}` does not hold", f_(fact))
            }
            GuardRead::Derived { fact, rules, .. } => format!(
                "`{}` does not hold ({})",
                f_(fact),
                rules
                    .iter()
                    .map(|(rule, missing)| format!("`{rule}`: {}", missing.join(", ")))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            GuardRead::Visited(k) => format!("scene `{k}` is not visited"),
            GuardRead::Holds(f) => format!("`{}` holds", f_(f)),
            GuardRead::Seen(k) => format!("scene `{k}` is visited"),
        }
    }

    /// The mock entry that changes it, in the YAML key spelling a play
    /// script, a `*.test.yaml` and a `--mock` file share; a derived fact's
    /// base premises, not the conclusion a rule would draw from them.
    pub fn yaml_mock(&self) -> String {
        use crate::datalog::fact_spelling as f_;
        match self {
            GuardRead::Path(p, _) => match crate::session::quest_state_id(p) {
                Some(q) => format!("`quests: {{ {q}: <state> }}`"),
                None => format!("`state: {{ {p}: <value> }}`"),
            },
            GuardRead::Derived { base, .. } if !base.is_empty() => format!(
                "`facts: [{}]`",
                base.iter().map(|b| f_(b)).collect::<Vec<_>>().join(", ")
            ),
            GuardRead::Fact(f) | GuardRead::Derived { fact: f, .. } => {
                format!("`facts: [{}]`", f_(f))
            }
            GuardRead::Visited(k) => format!("`visited: [{k}]`"),
            GuardRead::Holds(f) => format!("`facts:` without `{}`", f_(f)),
            GuardRead::Seen(k) => format!("`visited:` without `{k}`"),
        }
    }
}

/// The premise a refused pick of a guard-closed option names: every read
/// the guard is false over followed by what changes it (`hint`, in
/// parentheses; nothing when it is empty), `; `-joined — empty when the
/// guard reads nothing.
pub fn guard_premise(reads: &[GuardRead], hint: impl Fn(&GuardRead) -> String) -> String {
    reads
        .iter()
        .map(|r| match hint(r) {
            h if h.is_empty() => r.found(),
            h => format!("{} ({h})", r.found()),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The driver's answer to a [`Menu`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Take this option id (a scripted decision).
    Option(String),
    /// Take the first [`Verdict::Open`] option; none → the walk is incomplete.
    AutoFirst,
    /// A hub without a script: one document-order pass over the open
    /// non-`exit` options (each judged fresh at its turn), then the first
    /// open `exit`; none → the walk is incomplete.
    HubAutoPass,
    /// No decision. A branch halts incomplete; a hub converges when nothing
    /// is open and halts incomplete otherwise. `scripted` is how many
    /// decisions a scripted list held when it ran out (`0`: no list).
    Unscripted { scripted: usize },
}

/// The driver's ruling on a picked option that is not [`Verdict::Open`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forced {
    /// Take it anyway.
    Take,
    /// Drop the decision: a hub moves to its next presentation (the decision
    /// is consumed); a branch halts incomplete.
    Skip,
    /// Refuse it (`E-TRACE-CHOICE`): the walk halts, `refused`.
    Refuse,
}

/// A plugin call whose effects read bridge results.
#[derive(Debug)]
pub struct BridgeCall<'a> {
    /// The plugin directive tag.
    pub tag: &'a str,
    pub addr: &'a str,
    /// `(bridgeResult field, state path it lands on)`, in effect order.
    pub reads: &'a [(String, String)],
    /// dsl 0.41.0 §5.5: the call's attributes as executed — the IR
    /// command's `fields`, `occasion.target` bound to its member.
    pub attrs: Option<&'a serde_json::Map<String, Json>>,
    /// 0.49.0 §3.1: the IR command's plugin stamps (its nested `stamps`
    /// object), beside and never merged into `attrs`; `None` when the
    /// command carries none.
    pub stamps: Option<&'a serde_json::Map<String, Json>>,
}

/// The driver's answer to a [`BridgeCall`].
#[derive(Clone, Debug, PartialEq)]
pub enum BridgeReply {
    /// The answered result fields, and the host's writes (dsl 0.41.0 §5.3)
    /// applied at the call after its declared effects.
    Answer {
        fields: BridgeAnswer,
        writes: crate::session::Writes,
    },
    Unanswered,
}

/// A place the walk met a value it cannot decide.
#[derive(Debug)]
pub struct UnknownSite<'a> {
    pub kind: SiteKind,
    /// The construct's id (a branch/hub/quest/objective id, a match subject,
    /// an event name, a plugin tag…).
    pub id: &'a str,
    /// The deciding record's `addr` (the `match`, `choice`, `hub`, `on`,
    /// `plugin`, `entry` or `beat` record; empty for a quest-level site).
    pub addr: &'a str,
    /// The undecided CEL text (empty when the site has none).
    pub raw: &'a str,
    pub atoms: &'a [UnresolvedAtom],
    /// The enclosing quest of a quest, objective, handler or reward site.
    pub quest: Option<&'a str>,
    /// A match arm's 0-based index.
    pub arm: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind {
    Arm,
    BranchAllUnknown,
    HubAllUnknown,
    Guard,
    SetValue,
    QuestStart,
    QuestFail,
    ObjectiveDone,
    ObjectiveBy,
    ObjectiveUntil,
    Handler,
    Reward,
    /// A plugin call without an answer whose result content reads.
    BridgeResult,
    OccasionTarget,
    EntryWhen,
    BeatWhen,
    /// A line interpolating an `occasion.payload.<field>` the raise did not
    /// carry (`id` is the path): the line would print its marker raw.
    Payload,
}

/// Whether the walk halts (incomplete) at an [`UnknownSite`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnUnknown {
    Halt,
    Continue,
}

/// Scripted `choose:` decisions (a mock's, a play step's), shared by every
/// driver that replays a script.
#[derive(Clone, Debug, Default)]
pub struct ScriptedChoices {
    /// branch/hub id → the ordered decisions.
    pub choose: BTreeMap<String, Vec<String>>,
    /// Per `<branch>` id: how many decisions of a multi-decision list
    /// earlier presentations consumed.
    pub cursor: BTreeMap<String, usize>,
}

impl ScriptedChoices {
    pub fn new(choose: BTreeMap<String, Vec<String>>, cursor: BTreeMap<String, usize>) -> Self {
        ScriptedChoices { choose, cursor }
    }

    /// The scripted decision for `menu`. A branch: a single decision answers
    /// every presentation; a list of two or more is consumed one decision
    /// per presentation, in order (the cursor), never silently truncated to
    /// its head. A hub: the list is its visit sequence — presentation `n`
    /// of one visit takes decision `n`.
    pub fn pick(&mut self, menu: &Menu<'_>) -> Pick {
        let list = self.choose.get(menu.id).map_or(&[][..], Vec::as_slice);
        match menu.construct {
            MenuKind::Hub => match list.get(menu.presentation) {
                Some(id) => Pick::Option(id.clone()),
                None => Pick::Unscripted {
                    scripted: list.len(),
                },
            },
            MenuKind::Branch => match list {
                [] => Pick::Unscripted { scripted: 0 },
                [only] => Pick::Option(only.clone()),
                list => {
                    let used = self.cursor.entry(menu.id.to_string()).or_insert(0);
                    match list.get(*used) {
                        Some(id) => {
                            *used += 1;
                            Pick::Option(id.clone())
                        }
                        None => Pick::Unscripted {
                            scripted: list.len(),
                        },
                    }
                }
            },
        }
    }
}

/// dsl 0.24.0 §5: the bridge answers a walk consumes — per plugin directive
/// tag, one answer per call, in call order. `step` (a `lute play` step's own
/// `bridges:`) is consumed before `top` (the play's top-level `bridges:`, or
/// a `lute run --mock`'s).
///
/// `A` is the answer: the runtime's field map by default; `lute play` carries
/// each answer's host writes (0.41.1 §4.1) beside it.
#[derive(Clone, Debug, Default)]
pub struct BridgeQueues<A = BridgeAnswer> {
    pub step: BTreeMap<String, VecDeque<A>>,
    pub top: BTreeMap<String, VecDeque<A>>,
}

impl<A: Clone> BridgeQueues<A> {
    /// A `bridges:` surface as a queue.
    pub fn queue(answers: &BTreeMap<String, Vec<A>>) -> BTreeMap<String, VecDeque<A>> {
        answers
            .iter()
            .filter(|(_, list)| !list.is_empty())
            .map(|(tag, list)| (tag.clone(), list.iter().cloned().collect()))
            .collect()
    }

    /// The next answer for a call of `tag`: the step's first, then the top
    /// level's.
    pub fn next(&mut self, tag: &str) -> Option<A> {
        for tier in [&mut self.step, &mut self.top] {
            if let Some(q) = tier.get_mut(tag)
                && let Some(a) = q.pop_front()
            {
                if q.is_empty() {
                    tier.remove(tag);
                }
                return Some(a);
            }
        }
        None
    }
}
