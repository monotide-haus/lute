use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{
    ArtifactMeta, BeatCmd, BeatIr, Command, EntryCmd, ExecutionIr, Placeholder, QuestCmd,
    QuestTier, RewardEntry, Stamp,
};
use lute_ir::{BodyEntry, CelPair, ExprNode, PrereqEdge};
/// A stable semantic capability identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemanticId(&'static str);

impl SemanticId {
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// One registered engine-visible behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticEntry {
    pub id: SemanticId,
    pub module: &'static str,
    pub behavior: &'static str,
}

const CORE: SemanticId = SemanticId("lute.core/1");
const BOUNDED_JUMP: SemanticId = SemanticId("lute.core.boundedJump/1");
const HUB_LEAVE: SemanticId = SemanticId("lute.core.hubLeave/1");
const STAGING: SemanticId = SemanticId("lute.staging/1");
const TIMELINE: SemanticId = SemanticId("lute.timeline/1");
const QUEST_LIFECYCLE: SemanticId = SemanticId("lute.quest.lifecycle/1");
const QUEST_REWARDS: SemanticId = SemanticId("lute.quest.rewards/1");
const REWARD_EFFECTS: SemanticId = SemanticId("lute.quest.rewardEffects/1");
const CLOCK: SemanticId = SemanticId("lute.time.clock/1");
const CADENCE: SemanticId = SemanticId("lute.time.cadence/1");
const SEASONS: SemanticId = SemanticId("lute.time.seasons/1");
const SELECTION: SemanticId = SemanticId("lute.occasions.selection/1");
const GATES: SemanticId = SemanticId("lute.occasions.gates/1");
const FACTS: SemanticId = SemanticId("lute.knowledge.facts/1");
const RULES: SemanticId = SemanticId("lute.knowledge.rules/1");
const TEMPORAL: SemanticId = SemanticId("lute.knowledge.temporal/1");
const LORE: SemanticId = SemanticId("lute.lore/1");
const IDENTITY_RENAMES: SemanticId = SemanticId("lute.identity.renames/1");

pub const REGISTRY: &[SemanticEntry] = &[
    SemanticEntry {
        id: CORE,
        module: "core",
        behavior: "baseline execution",
    },
    SemanticEntry {
        id: BOUNDED_JUMP,
        module: "core",
        behavior: "bounded backward jumps",
    },
    SemanticEntry {
        id: HUB_LEAVE,
        module: "core",
        behavior: "jumps that leave a hub",
    },
    SemanticEntry {
        id: STAGING,
        module: "staging",
        behavior: "presentation requests",
    },
    SemanticEntry {
        id: TIMELINE,
        module: "timeline",
        behavior: "timeline ordering and joins",
    },
    SemanticEntry {
        id: QUEST_LIFECYCLE,
        module: "quest",
        behavior: "quest lifecycle",
    },
    SemanticEntry {
        id: QUEST_REWARDS,
        module: "quest",
        behavior: "quest rewards and grants",
    },
    SemanticEntry {
        id: REWARD_EFFECTS,
        module: "quest",
        behavior: "reward fact and accept effects",
    },
    SemanticEntry {
        id: CLOCK,
        module: "time",
        behavior: "narrative clock",
    },
    SemanticEntry {
        id: CADENCE,
        module: "time",
        behavior: "cadence spending",
    },
    SemanticEntry {
        id: SEASONS,
        module: "time",
        behavior: "season resets",
    },
    SemanticEntry {
        id: SELECTION,
        module: "occasions",
        behavior: "occasion selection",
    },
    SemanticEntry {
        id: GATES,
        module: "occasions",
        behavior: "occasion gates",
    },
    SemanticEntry {
        id: FACTS,
        module: "knowledge",
        behavior: "facts and queries",
    },
    SemanticEntry {
        id: RULES,
        module: "knowledge",
        behavior: "Datalog rules",
    },
    SemanticEntry {
        id: TEMPORAL,
        module: "knowledge",
        behavior: "temporal fact queries",
    },
    SemanticEntry {
        id: LORE,
        module: "lore",
        behavior: "lore disclosure and read state",
    },
    SemanticEntry {
        id: IDENTITY_RENAMES,
        module: "identity",
        behavior: "save identity migrations",
    },
];
/// Serialized keys covered by the semantic-field invariant. Dynamic maps
/// (`extra`, plugin `stamps` and `fields`, labels, and locale text) are
/// intentionally traversed only at their containing key.
pub const FIELD_TABLE: &[&str] = &[
    "accept",
    "accepts",
    "action",
    "activate",
    "active",
    "advances",
    "after",
    "also",
    "amount",
    "amountMax",
    "amountMin",
    "anchor",
    "and",
    "applies",
    "args",
    "arms",
    "as",
    "asserts",
    "assetId",
    "at",
    "atom",
    "attrs",
    "authored",
    "beat",
    "body",
    "bool",
    "branchId",
    "bridgeResult",
    "by",
    "call",
    "capabilitySnapshot",
    "category",
    "cel",
    "celEnv",
    "character",
    "clock",
    "commands",
    "complete",
    "completed",
    "component",
    "cond",
    "contentLang",
    "converge",
    "costume",
    "credits",
    "day",
    "dayEnd",
    "dayStart",
    "days",
    "default",
    "delay",
    "derive",
    "dialogMotion",
    "display",
    "distinct",
    "document",
    "domain",
    "done",
    "double",
    "duration",
    "dynamic",
    "effects",
    "else",
    "emotion",
    "entities",
    "entityKind",
    "enums",
    "episode",
    "episodeId",
    "event",
    "excludes",
    "exit",
    "explanation",
    "expr",
    "extra",
    "fail",
    "family",
    "fields",
    "first",
    "focus",
    "follows",
    "forKind",
    "format",
    "forms",
    "formula",
    "framing",
    "from",
    "functions",
    "gates",
    "has",
    "head",
    "heading",
    "id",
    "identityRenames",
    "indefinite",
    "index",
    "int",
    "irVersion",
    "is",
    "key",
    "kind",
    "l",
    "label",
    "labelForms",
    "labels",
    "last",
    "layout",
    "leaves",
    "length",
    "lhs",
    "lineId",
    "list",
    "live",
    "localeSegments",
    "localized",
    "location",
    "lute",
    "max",
    "members",
    "meta",
    "mood",
    "move",
    "n",
    "name",
    "negated",
    "node",
    "objectives",
    "occasion",
    "on",
    "once",
    "op",
    "open",
    "optional",
    "options",
    "or",
    "order",
    "otherwise",
    "outcome",
    "outsideRun",
    "overloads",
    "owner",
    "param",
    "params",
    "path",
    "pause",
    "placeholders",
    "playback",
    "plugin",
    "posReset",
    "position",
    "prefix",
    "preload",
    "prereqEdges",
    "priority",
    "prompt",
    "promptLineId",
    "promptPlaceholders",
    "promptTexts",
    "provenance",
    "quest",
    "r",
    "raise",
    "raiseAtStart",
    "raisedWhen",
    "raises",
    "rate",
    "raw",
    "rearm",
    "reason",
    "ref",
    "relation",
    "relations",
    "requiredSemantics",
    "reserved",
    "result",
    "retracts",
    "return",
    "rewards",
    "rhs",
    "role",
    "rules",
    "season",
    "seasons",
    "section",
    "sections",
    "seedFacts",
    "segments",
    "selectionKey",
    "series",
    "share",
    "slot",
    "slots",
    "sound",
    "source",
    "speaker",
    "spentBy",
    "stamps",
    "start",
    "state",
    "stop",
    "string",
    "styles",
    "subject",
    "tag",
    "target",
    "targetKind",
    "terminal",
    "terminalPersists",
    "terms",
    "test",
    "text",
    "texts",
    "then",
    "tier",
    "time",
    "timeline",
    "timeout",
    "timing",
    "title",
    "titleLineId",
    "to",
    "token",
    "transition",
    "type",
    "until",
    "value",
    "variables",
    "variant",
    "visibleWhen",
    "visited",
    "voiceKey",
    "volume",
    "wait",
    "week",
    "when",
];

pub fn field_is_registered(field: &str) -> bool {
    FIELD_TABLE.binary_search(&field).is_ok()
}

pub fn is_registered(id: &str) -> bool {
    REGISTRY.iter().any(|entry| entry.id.as_str() == id)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provenance {
    pub addr: Option<String>,
    pub what: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collected {
    pub ids: BTreeSet<&'static str>,
    pub provenance: BTreeMap<&'static str, Vec<Provenance>>,
}

impl Collected {
    fn add(&mut self, id: SemanticId, addr: Option<&str>, what: impl Into<String>) {
        let id = id.as_str();
        self.ids.insert(id);
        self.provenance.entry(id).or_default().push(Provenance {
            addr: addr.map(str::to_owned),
            what: what.into(),
        });
    }
}

/// Collect engine-visible semantics from already lowered IR.
///
/// This deliberately walks records and fields rather than source text. The
/// baseline is unconditional: even a metadata-only artifact is loadable by an
/// engine only under the core execution contract.
pub fn collect(ir: &ExecutionIr) -> Collected {
    let mut out = Collected::default();
    out.add(CORE, None, "execution IR envelope");
    if !ir.identity_renames.is_empty() {
        out.add(IDENTITY_RENAMES, None, "identity rename ledger");
    }
    if !ir.entities.is_empty() || !ir.relations.is_empty() || !ir.seed_facts.is_empty() {
        out.add(FACTS, None, "relational vocabulary or seed facts");
    }
    if !ir.rules.is_empty() {
        out.add(RULES, None, "Datalog rules");
    }
    if ir.relations.iter().any(|r| r.derive) {
        out.add(RULES, None, "derived relation");
    }
    for edge in &ir.prereq_edges {
        if matches!(edge.edge, PrereqEdge::After(_)) {
            out.add(SELECTION, Some(&edge.node), "after prerequisite");
        }
    }
    for rule in &ir.rules {
        for body in &rule.body {
            if let BodyEntry::Guard { cel } = body {
                scan_cel(&mut out, cel, None, "Datalog guard");
            }
        }
    }
    if !ir.sections.is_empty() {
        out.add(CORE, None, "section records");
    }
    if ir.clock.is_some() {
        out.add(CLOCK, None, "clock declaration");
    }
    if !ir.gates.is_empty()
        || ir.terminal.is_some()
        || ir.terminal_persists
        || !ir.outside_run.is_empty()
    {
        out.add(GATES, None, "occasion gate or terminal policy");
    }
    if !ir.seasons.is_empty() {
        out.add(SEASONS, None, "season declaration");
    }
    for gate in &ir.gates {
        scan_cel(
            &mut out,
            &gate.raised_when,
            Some(&gate.occasion),
            "gate condition",
        );
    }
    if let Some(terminal) = &ir.terminal {
        scan_cel(&mut out, terminal, None, "terminal condition");
    }
    for season in &ir.seasons {
        scan_cel(
            &mut out,
            &season.live,
            Some(&season.name),
            "season live condition",
        );
    }

    // Only `entry.*` and `quest.*` rows can add a semantic: read those
    // ranges of the sorted table, in path order, instead of every row.
    for state in ir
        .state
        .with_prefix("entry.")
        .chain(ir.state.with_prefix("quest."))
    {
        if state.path.starts_with("entry.")
            && (state.path.ends_with(".read") || state.path.ends_with(".everRead"))
        {
            out.add(LORE, Some(&state.path), "lore read state");
        }
        if state.owner == Some(lute_manifest::types::Owner::Engine)
            && state.path.starts_with("quest.")
        {
            out.add(
                QUEST_LIFECYCLE,
                Some(&state.path),
                "engine-owned quest state",
            );
        }
    }

    match &ir.meta {
        ArtifactMeta::Scene(meta) => {
            if let Some(beat) = &meta.beat {
                out.add(SELECTION, None, "scene beat candidate");
                scan_beat_ir(&mut out, beat);
            }
        }
        ArtifactMeta::Quest(_) | ArtifactMeta::Lore(_) => {}
    }
    for command in &ir.commands {
        collect_command(&mut out, command);
    }
    out
}

fn add_stamp(out: &mut Collected, stamp: &Stamp, addr: Option<&str>, owner: SemanticId) {
    if stamp.timing.timeline.is_some() || stamp.timing.at.is_some() {
        out.add(TIMELINE, addr, "timeline clip placement");
    }
    if stamp.timing.wait.is_some()
        || stamp.timing.duration.is_some()
        || stamp.timing.delay.is_some()
    {
        out.add(
            if owner == STAGING { STAGING } else { CORE },
            addr,
            "command timing",
        );
    }
    if stamp.provenance.is_some() || stamp.source.is_some() || !stamp.stamps.is_empty() {
        out.add(CORE, addr, "record provenance or plugin stamp data");
    }
}

fn scan_cel(out: &mut Collected, pair: &CelPair, addr: Option<&str>, what: &str) {
    scan_expr(out, &pair.expr, addr, what);
}

fn scan_expr(out: &mut Collected, expr: &ExprNode, addr: Option<&str>, what: &str) {
    match expr {
        ExprNode::Call { call, args } => {
            match call.as_str() {
                "holds" | "count" | "countDistinct" => out.add(FACTS, addr, what),
                "validAt" | "now" => out.add(TEMPORAL, addr, what),
                _ => {}
            }
            for arg in args {
                scan_expr(out, arg, addr, what);
            }
        }
        ExprNode::Unary { l, .. } => scan_expr(out, l, addr, what),
        ExprNode::Binary { l, r, .. } => {
            scan_expr(out, l, addr, what);
            scan_expr(out, r, addr, what);
        }
        ExprNode::Cond {
            cond,
            then,
            otherwise,
        } => {
            scan_expr(out, cond, addr, what);
            scan_expr(out, then, addr, what);
            scan_expr(out, otherwise, addr, what);
        }
        ExprNode::List { list } => {
            for item in list {
                scan_expr(out, item, addr, what);
            }
        }
        ExprNode::Index { index, key } => {
            scan_expr(out, index, addr, what);
            scan_expr(out, key, addr, what);
        }
        ExprNode::Lit { .. }
        | ExprNode::Path { .. }
        | ExprNode::Has { .. }
        | ExprNode::Param { .. } => {}
    }
}

fn scan_placeholder(out: &mut Collected, placeholder: &Placeholder, addr: Option<&str>) {
    if let Placeholder::Ref {
        expr: Some(pair), ..
    } = placeholder
    {
        scan_cel(out, pair, addr, "placeholder expression");
    }
}

fn scan_placeholders(out: &mut Collected, placeholders: &[Placeholder], addr: Option<&str>) {
    for placeholder in placeholders {
        scan_placeholder(out, placeholder, addr);
    }
}

fn collect_command(out: &mut Collected, command: &Command) {
    match command {
        Command::Line(c) => {
            out.add(CORE, Some(&c.position), "line command");
            scan_placeholders(out, &c.placeholders, Some(&c.position));
            add_stamp(out, &c.stamp, Some(&c.position), CORE);
        }
        Command::Bg(c) => {
            out.add(STAGING, Some(&c.position), "bg command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Music(c) => {
            out.add(STAGING, Some(&c.position), "music command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Sfx(c) => {
            out.add(STAGING, Some(&c.position), "sfx command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Vfx(c) => {
            out.add(STAGING, Some(&c.position), "vfx command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Actor(c) => {
            out.add(STAGING, Some(&c.position), "actor command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Camera(c) => {
            out.add(STAGING, Some(&c.position), "camera command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Cg(c) => {
            out.add(STAGING, Some(&c.position), "cg command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Video(c) => {
            out.add(STAGING, Some(&c.position), "video command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Sequence(c) => {
            out.add(STAGING, Some(&c.position), "sequence command");
            add_stamp(out, &c.stamp, Some(&c.position), STAGING);
        }
        Command::Set(c) => {
            out.add(CORE, Some(&c.position), "set command");
            scan_cel(out, &c.value, Some(&c.position), "set value");
            add_stamp(out, &c.stamp, Some(&c.position), CORE);
        }
        Command::Assert(c) => {
            out.add(FACTS, Some(&c.position), "assert command");
            add_stamp(out, &c.stamp, Some(&c.position), FACTS);
        }
        Command::Retract(c) => {
            out.add(FACTS, Some(&c.position), "retract command");
            add_stamp(out, &c.stamp, Some(&c.position), FACTS);
        }
        Command::Choice(c) => {
            out.add(CORE, Some(&c.position), "choice command");
            // dsl 0.52.0 §6.2: a prompt's placeholders read as a label's.
            scan_placeholders(out, &c.prompt_placeholders, Some(&c.position));
            for option in &c.options {
                if let Some(pair) = &option.when {
                    scan_cel(out, pair, Some(&c.position), "choice option guard");
                }
                scan_placeholders(out, &option.placeholders, Some(&c.position));
            }
            add_stamp(out, &c.stamp, Some(&c.position), CORE);
        }
        Command::Match(c) => {
            out.add(CORE, Some(&c.position), "match command");
            if let Some(pair) = &c.subject {
                scan_cel(out, pair, Some(&c.position), "match subject");
            }
            for arm in &c.arms {
                scan_cel(out, &arm.test, Some(&c.position), "match arm test");
            }
            add_stamp(out, &c.stamp, Some(&c.position), CORE);
        }
        Command::Hub(c) => {
            out.add(CORE, Some(&c.position), "hub command");
            scan_placeholders(out, &c.prompt_placeholders, Some(&c.position));
            for option in &c.options {
                if let Some(pair) = &option.when {
                    scan_cel(out, pair, Some(&c.position), "hub option guard");
                }
                scan_placeholders(out, &option.placeholders, Some(&c.position));
            }
            add_stamp(out, &c.stamp, Some(&c.position), CORE);
        }
        Command::Jump(c) => {
            out.add(CORE, Some(&c.position), "jump command");
            // dsl 0.51.0 §3.6 (D5): an engine that ignores `max` either
            // loops without bound or never loops, so the field changes
            // meaning — its own id.
            if c.max.is_some() {
                out.add(BOUNDED_JUMP, Some(&c.position), "bounded jump");
            }
            // dsl 0.52.0 §5.2 (D5): an engine that ignores `leaves` presents
            // the hub again instead of leaving it — its own id.
            if c.leaves.is_some() {
                out.add(HUB_LEAVE, Some(&c.position), "hub leave");
            }
        }
        Command::End(c) => {
            out.add(CORE, Some(&c.position), "end command");
            add_stamp(out, &c.stamp, Some(&c.position), CORE);
        }
        Command::Barrier(c) => out.add(TIMELINE, Some(&c.position), "timeline barrier"),
        Command::Quest(c) => collect_quest(out, c),
        Command::On(c) => {
            out.add(QUEST_LIFECYCLE, Some(&c.position), "quest handler");
            if let Some(pair) = &c.when {
                scan_cel(out, pair, Some(&c.position), "handler condition");
            }
            add_stamp(out, &c.stamp, Some(&c.position), QUEST_LIFECYCLE);
        }
        Command::Plugin(c) => {
            out.add(CORE, Some(&c.position), "plugin record");
            // 0.51.0 §5.4: `localized` is descriptive; a `{{@def}}` in it
            // reads CEL like a label's.
            for text in c.localized.values() {
                scan_placeholders(out, &text.placeholders, Some(&c.position));
            }
            add_stamp(out, &c.stamp, Some(&c.position), CORE);
        }
        Command::Entry(c) => collect_entry(out, c),
        Command::Accept(c) => {
            out.add(QUEST_LIFECYCLE, Some(&c.position), "accept command");
            add_stamp(out, &c.stamp, Some(&c.position), QUEST_LIFECYCLE);
        }
        Command::Beat(c) => collect_beat(out, c),
    }
}

fn collect_quest(out: &mut Collected, c: &QuestCmd) {
    out.add(QUEST_LIFECYCLE, Some(&c.position), "quest command");
    if let Some(pair) = &c.start {
        scan_cel(out, pair, Some(&c.position), "quest start");
    }
    if let Some(pair) = &c.fail {
        scan_cel(out, pair, Some(&c.position), "quest fail");
    }
    if c.tier
        .as_ref()
        .is_some_and(|tier| matches!(tier, QuestTier::Season(_)))
    {
        out.add(SEASONS, Some(&c.position), "season quest tier");
    }
    if c.rearm.is_some() {
        out.add(SEASONS, Some(&c.position), "quest rearm");
    }
    collect_rewards(out, &c.rewards, Some(&c.position));
    for objective in &c.objectives {
        out.add(QUEST_LIFECYCLE, Some(&c.position), "objective lifecycle");
        scan_cel(out, &objective.done, Some(&c.position), "objective done");
        if let Some(pair) = &objective.visible_when {
            scan_cel(out, pair, Some(&c.position), "objective visibility");
        }
        if let Some(pair) = &objective.by {
            scan_cel(out, pair, Some(&c.position), "objective deadline");
        }
        if let Some(pair) = &objective.until {
            scan_cel(out, pair, Some(&c.position), "objective deadline");
        }
        collect_rewards(out, &objective.rewards, Some(&c.position));
    }
    add_stamp(out, &c.stamp, Some(&c.position), QUEST_LIFECYCLE);
}

fn collect_rewards(out: &mut Collected, rewards: &[RewardEntry], addr: Option<&str>) {
    if rewards.is_empty() {
        return;
    }
    out.add(QUEST_REWARDS, addr, "reward declarations");
    for reward in rewards {
        if let Some(pair) = &reward.when {
            scan_cel(out, pair, addr, "reward condition");
        }
        // 0.50.0 §5.5 (D5): an engine that ignores these loses facts and
        // quest activations — meaning-changing, so its own id.
        if !reward.retracts.is_empty() || !reward.asserts.is_empty() || !reward.accepts.is_empty() {
            out.add(REWARD_EFFECTS, addr, "reward effects");
        }
    }
}

fn collect_entry(out: &mut Collected, c: &EntryCmd) {
    out.add(LORE, Some(&c.position), "entry command");
    if c.on.is_some() || c.priority.is_some() || c.target_kind.is_some() || c.for_kind.is_some() {
        out.add(SELECTION, Some(&c.position), "entry occasion selection");
    }
    if c.once.is_some() || c.share.is_some() || c.spent_by.is_some() {
        out.add(CADENCE, Some(&c.position), "entry cadence");
    }
    if c.advances.is_some() {
        out.add(CLOCK, Some(&c.position), "entry clock advance");
    }
    if let Some(pair) = &c.when {
        scan_cel(out, pair, Some(&c.position), "entry condition");
    }
    if let Some(pair) = &c.spent_by {
        scan_cel(out, pair, Some(&c.position), "entry spentBy");
    }
    add_stamp(out, &c.stamp, Some(&c.position), LORE);
}

fn collect_beat(out: &mut Collected, c: &BeatCmd) {
    out.add(LORE, Some(&c.position), "bundle beat command");
    out.add(SELECTION, Some(&c.position), "bundle beat candidate");
    out.add(CADENCE, Some(&c.position), "bundle beat cadence");
    if c.advances.is_some() {
        out.add(CLOCK, Some(&c.position), "bundle beat clock advance");
    }
    if let Some(pair) = &c.when {
        scan_cel(out, pair, Some(&c.position), "bundle beat condition");
    }
    if let Some(pair) = &c.spent_by {
        scan_cel(out, pair, Some(&c.position), "bundle beat spentBy");
    }
    add_stamp(out, &c.stamp, Some(&c.position), LORE);
}

fn scan_beat_ir(out: &mut Collected, beat: &BeatIr) {
    out.add(CADENCE, None, "scene beat cadence");
    if let Some(pair) = &beat.when {
        scan_cel(out, pair, None, "scene beat condition");
    }
    if let Some(pair) = &beat.spent_by {
        scan_cel(out, pair, None, "scene beat spentBy");
    }
    if beat.advances.is_some() {
        out.add(CLOCK, None, "scene beat clock advance");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{CelEnv, SceneMeta, StateTable};
    use lute_ir::{DocKind, EnumEntry, PrereqEdgeEntry};

    #[test]
    fn registry_has_all_eighteen_ids() {
        assert_eq!(REGISTRY.len(), 18);
        assert!(
            REGISTRY
                .iter()
                .all(|entry| is_registered(entry.id.as_str()))
        );
    }

    fn with_jump(max: Option<u8>, leaves: Option<u32>) -> Collected {
        let mut ir = test_ir();
        ir.commands.push(Command::Jump(crate::ir::JumpCmd {
            position: "001-0300".into(),
            target: "001-0100".into(),
            max,
            leaves: leaves.map(|n| {
                lute_check::next_labels::HubLeave::new(n).expect("a test count is at least 1")
            }),
        }));
        collect(&ir)
    }

    /// dsl 0.51.0 §3.6: `lute.core.boundedJump/1` only when a `jump` carries
    /// `max`; a forward or converge jump needs only the core id.
    #[test]
    fn bounded_jumps_are_collected_only_when_present() {
        let forward = with_jump(None, None);
        assert!(forward.ids.contains(CORE.as_str()));
        assert!(!forward.ids.contains(BOUNDED_JUMP.as_str()));
        let bounded = with_jump(Some(2), None);
        assert!(bounded.ids.contains(BOUNDED_JUMP.as_str()));
        assert_eq!(
            bounded.provenance[BOUNDED_JUMP.as_str()][0].what,
            "bounded jump"
        );
    }

    /// dsl 0.52.0 §5.2: `lute.core.hubLeave/1` only when a `jump` carries
    /// `leaves`.
    #[test]
    fn hub_leaves_are_collected_only_when_present() {
        let stays = with_jump(None, None);
        assert!(!stays.ids.contains(HUB_LEAVE.as_str()));
        let leaves = with_jump(None, Some(2));
        assert!(leaves.ids.contains(HUB_LEAVE.as_str()));
        assert!(!leaves.ids.contains(BOUNDED_JUMP.as_str()));
        assert_eq!(leaves.provenance[HUB_LEAVE.as_str()][0].what, "hub leave");
    }

    #[test]
    fn follows_is_not_selection() {
        let mut ir = test_ir();
        ir.prereq_edges.push(PrereqEdgeEntry {
            node: "q".into(),
            edge: PrereqEdge::Follows("p".into()),
            formula: None,
        });
        assert!(!collect(&ir).ids.contains(SELECTION.as_str()));
    }

    #[test]
    fn rewardless_quest_is_not_rewards() {
        let mut ir = test_ir();
        ir.commands.push(Command::Quest(QuestCmd {
            position: "q".into(),
            id: "q".into(),
            title: None,
            title_line_id: None,
            start: None,
            fail: None,
            objectives: vec![],
            rewards: vec![],
            tier: None,
            activate: None,
            complete: None,
            accept: None,
            rearm: None,
            stamp: Stamp::default(),
        }));
        let got = collect(&ir);
        assert!(got.ids.contains(QUEST_LIFECYCLE.as_str()));
        assert!(!got.ids.contains(QUEST_REWARDS.as_str()));
    }

    /// 0.50.0 §5.5: `lute.quest.rewardEffects/1` only when a reward carries
    /// a resolved effect; a reward without one needs only the rewards id.
    #[test]
    fn reward_effects_are_collected_only_when_present() {
        let quest = |reward: RewardEntry| {
            let mut ir = test_ir();
            ir.commands.push(Command::Quest(QuestCmd {
                position: "q".into(),
                id: "q".into(),
                title: None,
                title_line_id: None,
                start: None,
                fail: None,
                objectives: vec![],
                rewards: vec![reward],
                tier: None,
                activate: None,
                complete: None,
                accept: None,
                rearm: None,
                stamp: Stamp::default(),
            }));
            collect(&ir)
        };
        let plain = RewardEntry {
            id: None,
            kind: "COINS".into(),
            target: None,
            amount: Some(1),
            amount_min: None,
            amount_max: None,
            when: None,
            outcome: None,
            credits: None,
            retracts: vec![],
            asserts: vec![],
            accepts: vec![],
            raises: vec![],
            attrs: BTreeMap::new(),
        };
        let without = quest(plain.clone());
        assert!(without.ids.contains(QUEST_REWARDS.as_str()));
        assert!(!without.ids.contains(REWARD_EFFECTS.as_str()));
        // 0.51.0 §4.6: a declared raise is descriptive — the runtime acts on
        // nothing, so a raises-only reward needs no effects id either.
        let raises_only = quest(RewardEntry {
            raises: vec![crate::ir::RaiseRecord {
                occasion: "cutscene".into(),
                target: Some("scene.chapter2".into()),
                dynamic: false,
            }],
            ..plain.clone()
        });
        assert!(raises_only.ids.contains(QUEST_REWARDS.as_str()));
        assert!(!raises_only.ids.contains(REWARD_EFFECTS.as_str()));
        // 0.52.0 §7.4: a reward's `attrs` are descriptive — no new id.
        let attrs_only = quest(RewardEntry {
            attrs: [("rarity".to_string(), serde_json::json!("gold"))]
                .into_iter()
                .collect(),
            ..plain.clone()
        });
        assert_eq!(attrs_only.ids, without.ids);
        for with in [
            RewardEntry {
                accepts: vec!["second".into()],
                ..plain.clone()
            },
            RewardEntry {
                asserts: vec![crate::ir::FactRecord {
                    relation: "met".into(),
                    args: vec!["mira".into()],
                }],
                ..plain.clone()
            },
            RewardEntry {
                retracts: vec![crate::ir::FactRecord {
                    relation: "met".into(),
                    args: vec!["_".into()],
                }],
                ..plain
            },
        ] {
            let got = quest(with);
            assert!(got.ids.contains(REWARD_EFFECTS.as_str()));
            assert_eq!(
                got.provenance[REWARD_EFFECTS.as_str()][0].what,
                "reward effects"
            );
        }
    }

    #[test]
    fn state_enums_alone_are_not_knowledge_facts() {
        let mut ir = test_ir();
        ir.enums.push(EnumEntry {
            name: "mood".into(),
            members: vec!["calm".into()],
            labels: Default::default(),
        });
        assert!(!collect(&ir).ids.contains(FACTS.as_str()));
    }

    /// Appendix B closing rule, independent of corpus coverage: every
    /// property the IR schema can serialize must have a field-table row, so a
    /// new IR field fails here even before any fixture exercises it.
    #[test]
    fn every_schema_property_has_a_field_table_row() {
        fn walk(node: &serde_json::Value, path: &str, missing: &mut Vec<String>) {
            match node {
                serde_json::Value::Object(map) => {
                    if let Some(serde_json::Value::Object(props)) = map.get("properties") {
                        for (name, sub) in props {
                            if !field_is_registered(name) {
                                missing.push(format!("{path}.{name}"));
                            }
                            walk(sub, &format!("{path}.{name}"), missing);
                        }
                    }
                    for (key, sub) in map {
                        // 0.41.0 §4.4: the generated index `$defs` describe
                        // `project.index.json`, never an artifact.
                        if key != "properties"
                            && !(path == "/$defs" && INDEX_ONLY.contains(&key.as_str()))
                        {
                            walk(sub, &format!("{path}/{key}"), missing);
                        }
                    }
                }
                serde_json::Value::Array(items) => {
                    for (i, sub) in items.iter().enumerate() {
                        walk(sub, &format!("{path}[{i}]"), missing);
                    }
                }
                _ => {}
            }
        }
        const INDEX_ONLY: [&str; 8] = [
            "projectIndex",
            "indexDocument",
            "indexEntry",
            "indexBeat",
            "indexOccasion",
            "indexStateDomain",
            "indexDef",
            "fieldType",
        ];
        let minor = crate::LUTE_IR_VERSION.rsplit_once('.').expect("x.y.z").0;
        let schema_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../schemas/lute-ir-{minor}.schema.json"));
        let text = std::fs::read_to_string(&schema_path)
            .unwrap_or_else(|e| panic!("{}: {e}", schema_path.display()));
        let schema: serde_json::Value = serde_json::from_str(&text).expect("schema parses");
        let mut missing = Vec::new();
        walk(&schema, "", &mut missing);
        assert!(
            missing.is_empty(),
            "schema properties without a field-table row: {missing:#?}"
        );
    }

    #[test]
    fn field_table_is_sorted_for_binary_search() {
        assert!(
            FIELD_TABLE.windows(2).all(|w| w[0] < w[1]),
            "FIELD_TABLE must be sorted and unique"
        );
    }

    fn test_ir() -> ExecutionIr {
        ExecutionIr {
            kind: DocKind::Scene,
            lute: "0.55.0".into(),
            ir_version: "0.55.0".into(),
            capability_snapshot: "cap".into(),
            identity_renames: vec![],
            required_semantics: vec![],
            meta: ArtifactMeta::Scene(Box::new(SceneMeta {
                id: "s".into(),
                character: None,
                season: None,
                episode: None,
                episode_id: None,
                title: None,
                extra: BTreeMap::new(),
                plugin: BTreeMap::new(),
                beat: None,
            })),
            state: StateTable::default(),
            entities: vec![],
            enums: vec![],
            relations: vec![],
            seed_facts: vec![],
            rules: vec![],
            commands: vec![],
            prereq_edges: vec![],
            sections: vec![],
            clock: None,
            gates: vec![],
            terminal: None,
            terminal_persists: false,
            seasons: vec![],
            outside_run: vec![],
            cel_env: CelEnv::default(),
        }
    }
    #[test]
    fn identity_rename_ledger_requires_registered_semantic() {
        let mut ir = test_ir();
        ir.identity_renames
            .push(lute_manifest::project::IdentityRename {
                from: "quest:old".into(),
                to: "quest:new".into(),
            });
        let collected = collect(&ir);
        assert!(collected.ids.contains("lute.identity.renames/1"));
        assert!(is_registered("lute.identity.renames/1"));
        assert!(field_is_registered("identityRenames"));
    }
}
