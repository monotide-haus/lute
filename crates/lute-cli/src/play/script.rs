//! Play scripts (`*.play.yaml`, dsl 0.21.0 §6, 0.22.0 §1–§4, §9, §10,
//! §13): the top level, the `steps:` with every `include:` spliced in (dsl
//! 0.24.0 §1, 0.27.0 T3-22), and each step parsed and validated — located
//! at the file line it was written on (round-5 T3-13).

use lute_model::scripts::{ScriptedPick, parse_choose};
use lute_runtime::session::{Pick, QUEST_STATES, SaveSeed};
use lute_runtime::{BridgeAnswer, WritesInput};
use lute_trace::mock::MockSet;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One authored play-script bridge answer. The runtime's public field alias
/// remains the carrier for result fields; writes retain their public input
/// shape until planning resolves them against the executable project.
#[derive(Clone, Debug)]
pub(crate) struct ScriptBridgeAnswer {
    pub(crate) fields: BridgeAnswer,
    pub(crate) writes: WritesInput,
}

/// The complete legal top-level key set of a play script.
pub(crate) const SCRIPT_KEYS: &[&str] = &[
    "bridges",
    "choose",
    "derive",
    "entriesRead",
    "expect",
    "facts",
    "presented",
    "questFacts",
    "questInstances",
    "quests",
    "state",
    "steps",
    "visited",
];

/// The script keys that ARE trace-mock surfaces, parsed by the mock grammar.
const MOCK_SURFACES: &[&str] = &["bridges", "choose", "facts", "state"];

/// The complete legal key set of one `steps:` entry.
pub(crate) const STEP_KEYS: &[&str] = &[
    "advance", "bridges", "choose", "end", "engine", "event", "expect", "label", "newRun",
    "occasion", "payload", "pick", "repeat", "target",
];

/// A play key a `*.test.yaml` reads, named as the test's — so a test key
/// written in a play says which file it belongs to (the reverse of
/// `lute test`'s own hint for a play key).
fn test_key_hint(key: &str) -> String {
    if crate::testcmd::TEST_TOP_KEYS.contains(&key) {
        format!(" (`{key}:` is a `*.test.yaml` key, not a play's)")
    } else {
        String::new()
    }
}

/// A document's spelling of a step key, named as the step's: a document
/// answers an occasion with `on` and binds a kind beat's members with `for`,
/// a step raises it with `occasion:` for a `target:`. `None` for any other
/// key (the did-you-mean then runs).
fn document_key_hint(key: &str) -> Option<&'static str> {
    Some(match key {
        "on" => {
            " — the step key is `occasion:` (`on` is a document's spelling: a scene's `on:`, \
             `<beat on=…>`, `<entry on=…>`)"
        }
        "for" => {
            " — the step key is `target:` (`for` is a document's spelling: a beat's `for=` \
             binds the members of a kind)"
        }
        _ => return None,
    })
}

/// The keys of a step that DO something — exactly one per step. The one
/// list the reserved-names table refuses as occasion names (an occasion
/// `newRun` would never be raised by `- newRun: true`).
const STEP_ACTIONS: &[&str] = lute_manifest::reserved::PLAY_STEP_ACTIONS;

/// One `state:` write of an `engine:` step / `newRun:` seed, as written.
pub(crate) enum RawWrite {
    /// A scalar literal, rendered back to text (the trace-mock idiom).
    Lit(String),
    /// `{ add: <number> }` — a numeric delta.
    Add(f64),
}

/// An `engine:` step's (or a long-form `newRun:`'s) writes, as written.
#[derive(Default)]
pub(crate) struct RawWrites {
    pub(crate) state: Vec<(String, RawWrite)>,
    pub(crate) facts: Vec<String>,
    pub(crate) retract: Vec<String>,
    /// dsl 0.26.0 §7 (T2-9): `engine: { accept: [quest ids] }` — the engine
    /// accepts these quests (a quest board, a menu) at this step.
    pub(crate) accept: Vec<String>,
}

/// What one `steps:` entry does.
pub(crate) enum StepAction {
    /// Raise `occasion` (for `target`); `pick` is the player's take on a
    /// `select: all` occasion; `choose` replaces the script's `choose:` key
    /// by key for this step's presentation (dsl 0.22.0 §2).
    Occasion {
        occasion: String,
        target: Option<String>,
        pick: Option<Pick>,
        choose: BTreeMap<String, Vec<ScriptedPick>>,
        /// dsl 0.27.0 §3: the raise's typed payload, `field -> literal`.
        payload: Vec<(String, String)>,
        /// dsl 0.27.0 §4: the step's `engine:` writes, applied before the
        /// raise (as `advance:` applies its own before the clock moves).
        writes: Option<RawWrites>,
    },
    /// Start a new run; the long form's writes seed it (dsl 0.22.0 §1.1).
    NewRun(RawWrites),
    /// Write what the engine owns (dsl 0.22.0 §1.1).
    Engine(RawWrites),
    /// Fire a declared world event (dsl 0.22.0 §9).
    Event(String),
    /// dsl 0.24.0 §1: move the declared clock forward, settle the quests,
    /// then raise the clock's `raise` occasion (when it declares one) —
    /// `pick`/`choose` are the player's take on that occasion;
    /// `occasion_expect` the first selection key the step's `expect:`
    /// judges it by (refused, like them, when the clock raises nothing).
    Advance {
        by: AdvanceBy,
        /// dsl 0.24.0 §1 (ER N16): the `engine:` writes of the same moment,
        /// applied and settled before the clock moves (dsl 0.41.0 §5.4).
        writes: RawWrites,
        pick: Option<Pick>,
        choose: BTreeMap<String, Vec<ScriptedPick>>,
        occasion_expect: Option<&'static str>,
    },
    /// `end: true` (0.23.1): the playthrough is over — later steps are
    /// skipped. A `::end` in a presentation ends only that presentation.
    End,
}

/// How far an `advance:` step moves the clock, as written.
#[derive(Clone)]
pub(crate) enum AdvanceBy {
    /// `slot`, `day` or a number of slots.
    By(lute_manifest::clock::Advance),
    /// dsl 0.26.0 §7 (T2-5): `{ to: <slot> }` / `{ to: { weekday, slot } }`
    /// — resolved against the clock when the step is planned. `weekday` is
    /// a `week.labels` label or a `clock.weekday` number.
    To {
        weekday: Option<String>,
        slot: Option<String>,
    },
}

/// One `steps:` entry.
pub(crate) struct ScriptStep {
    /// 1-based position in `steps:` — the `N` of every "step N" message.
    pub(crate) n: usize,
    /// `label:` (dsl 0.22.0 §13), printed in the transcript.
    pub(crate) label: Option<String>,
    /// `repeat:` (dsl 0.22.0 §13): how many times the step runs (≥ 1).
    pub(crate) repeat: usize,
    pub(crate) action: StepAction,
    /// `bridges:` (dsl 0.24.0 §5): answers for the plugin calls this step
    /// makes, consumed before the top-level ones.
    pub(crate) bridges: BTreeMap<String, Vec<ScriptBridgeAnswer>>,
    /// Where the step was written (round-5 T3-13).
    pub(crate) at: StepSource,
    /// dsl 0.27.0 (T3-22): the `include:` segments the step was spliced in
    /// by that carry `choose:` / `bridges:`, outermost first.
    pub(crate) segments: Vec<Arc<Segment>>,
}

/// Where a step was written (round-5 T3-13): the file its text came from —
/// the play, or an `include:`d steps file —, that text, the step's position
/// in the file's step list, and the `include:` lines that spliced it in.
/// A usage error about the step is located here, not at the play.
#[derive(Clone)]
pub(crate) struct StepSource {
    file: PathBuf,
    text: Arc<str>,
    /// The list is under a `steps:` key (a play, or an included file
    /// written as a mapping) rather than the document itself.
    under_steps: bool,
    index: usize,
    /// `file:line:col` of every `include:` that spliced the step in,
    /// innermost first.
    via: Vec<String>,
}

impl StepSource {
    /// `file:line:col` of the step, or of the node `keys` names inside it
    /// when the text has one.
    fn at(&self, keys: &[&str]) -> String {
        let span = (0..=keys.len())
            .rev()
            .find_map(|end| self.span(&keys[..end]));
        match span {
            Some(s) => format!("{}:{}:{}", self.file.display(), s.line, s.column),
            None => self.file.display().to_string(),
        }
    }

    /// The span of the node `keys` names inside the step (the step itself
    /// for none), when the text has it.
    fn span(&self, keys: &[&str]) -> Option<lute_core_span::Span> {
        use lute_trace::YamlStep::{Item, Key};
        let mut path = Vec::with_capacity(keys.len() + 2);
        if self.under_steps {
            path.push(Key("steps"));
        }
        path.push(Item(self.index));
        path.extend(keys.iter().map(|k| Key(k)));
        lute_trace::yaml_span(&self.text, &path)
    }

    /// A usage error about the step (`step N: …`), located at the key it
    /// names — its first backticked name (`` `pick: x` ``, `` `expect.winner`
    /// ``, `` unknown key `foo` ``) or the word right before it (`` occasion
    /// `chaptr` ``) — when the step has that key, else at the step, and
    /// naming the `include:` lines that spliced it in.
    pub(crate) fn locate(&self, msg: &str) -> String {
        let rest = msg.split_once(": ").map_or(msg, |(_, r)| r);
        let mut parts = rest.split('`');
        let before = parts.next().unwrap_or("");
        let quoted = parts.next().unwrap_or("");
        let ident = |t: &str| {
            let end = t
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(t.len());
            t[..end].to_string()
        };
        let candidates = [
            ident(quoted),
            before.split_whitespace().last().map_or_default(ident),
        ];
        let keys = candidates
            .iter()
            .map(|c| c.split('.').filter(|k| !k.is_empty()).collect::<Vec<_>>())
            .find(|keys| !keys.is_empty() && self.span(keys).is_some())
            .unwrap_or_default();
        self.locate_keys(&keys, msg)
    }

    /// `msg` located at the node `keys` names inside the step (the nearest
    /// one the text has), naming the `include:` lines that spliced it in.
    pub(crate) fn locate_keys(&self, keys: &[&str], msg: &str) -> String {
        let mut out = format!("{}: {msg}", self.at(keys));
        for via in &self.via {
            out.push_str(&format!(" (included from {via})"));
        }
        out
    }

    /// `msg` located at item `item` of the list `keys` names inside the
    /// step (else the nearest node [`Self::locate_keys`] finds).
    pub(crate) fn locate_item(&self, keys: &[&str], item: usize, msg: &str) -> String {
        use lute_trace::YamlStep::{Item, Key};
        let mut path = Vec::with_capacity(keys.len() + 3);
        if self.under_steps {
            path.push(Key("steps"));
        }
        path.push(Item(self.index));
        path.extend(keys.iter().map(|k| Key(k)));
        path.push(Item(item));
        let Some(s) = lute_trace::yaml_span(&self.text, &path) else {
            return self.locate_keys(keys, msg);
        };
        let mut out = format!("{}:{}:{}: {msg}", self.file.display(), s.line, s.column);
        for via in &self.via {
            out.push_str(&format!(" (included from {via})"));
        }
        out
    }

    /// `msg` located at the value of the key `keys` names inside the step
    /// (else at the key, as [`Self::locate_keys`]).
    pub(crate) fn locate_value(&self, keys: &[&str], msg: &str) -> String {
        use lute_trace::YamlStep::{Item, Key, Value};
        let mut path = Vec::with_capacity(keys.len() + 3);
        if self.under_steps {
            path.push(Key("steps"));
        }
        path.push(Item(self.index));
        path.extend(keys.iter().map(|k| Key(k)));
        path.push(Value);
        let Some(s) = lute_trace::yaml_span(&self.text, &path) else {
            return self.locate_keys(keys, msg);
        };
        let mut out = format!("{}:{}:{}: {msg}", self.file.display(), s.line, s.column);
        for via in &self.via {
            out.push_str(&format!(" (included from {via})"));
        }
        out
    }
}

/// dsl 0.27.0 (T3-22): one splice of an `include:` that carries `choose:` /
/// `bridges:` — every step spliced in reads them over the script's, and a
/// `repeat:`ed include makes one segment per repetition (its decision lists
/// consumed afresh).
pub(crate) struct Segment {
    /// `include: <file>` at `file:line:col`, for messages.
    pub(crate) include: String,
    /// Where the `include:` item was written — its `choose:` / `bridges:`
    /// usage errors are located there.
    pub(crate) at: StepSource,
    pub(crate) choose: BTreeMap<String, Vec<ScriptedPick>>,
    pub(crate) bridges: BTreeMap<String, Vec<ScriptBridgeAnswer>>,
}

/// Where a play script was written: its top-level keys (`choose:`, …) are
/// located in its text.
#[derive(Clone)]
pub(crate) struct ScriptSource {
    file: PathBuf,
    text: Arc<str>,
}

impl Default for ScriptSource {
    fn default() -> Self {
        ScriptSource {
            file: PathBuf::new(),
            text: Arc::from(""),
        }
    }
}

impl ScriptSource {
    /// `file:line:col` of the top-level node `keys` names — the deepest
    /// one the text has —, else the file.
    pub(crate) fn at(&self, keys: &[&str]) -> String {
        use lute_trace::YamlStep::Key;
        let span = (1..=keys.len()).rev().find_map(|end| {
            let path: Vec<_> = keys[..end].iter().map(|k| Key(k)).collect();
            lute_trace::yaml_span(&self.text, &path)
        });
        match span {
            Some(s) => format!("{}:{}:{}", self.file.display(), s.line, s.column),
            None => self.file.display().to_string(),
        }
    }

    /// `file:line:col` of item `item` of the top-level list `keys` names,
    /// else [`Self::at`] of the list.
    pub(crate) fn at_item(&self, keys: &[&str], item: usize) -> String {
        use lute_trace::YamlStep::{Item, Key};
        let mut path: Vec<_> = keys.iter().map(|k| Key(k)).collect();
        path.push(Item(item));
        match lute_trace::yaml_span(&self.text, &path) {
            Some(s) => format!("{}:{}:{}", self.file.display(), s.line, s.column),
            None => self.at(keys),
        }
    }

    /// `file:line:col` of the value of the top-level key `keys` names, else
    /// [`Self::at`] of the key.
    pub(crate) fn at_value(&self, keys: &[&str]) -> String {
        use lute_trace::YamlStep::{Key, Value};
        let mut path: Vec<_> = keys.iter().map(|k| Key(k)).collect();
        path.push(Value);
        match lute_trace::yaml_span(&self.text, &path) {
            Some(s) => format!("{}:{}:{}", self.file.display(), s.line, s.column),
            None => self.at(keys),
        }
    }

    /// `msg` about a top-level key located at it: the node its first
    /// backticked name spells (`` `state.run.route` `` is `state:` ›
    /// `run.route`, `` `facts:` `` is `facts:`), else the script.
    pub(crate) fn locate(&self, msg: &str) -> String {
        let name = msg.split('`').nth(1).unwrap_or("").trim_end_matches(':');
        let keys: Vec<&str> = match name.split_once('.') {
            Some((head, rest)) => vec![head, rest],
            None => vec![name],
        };
        format!("{}: {msg}", self.at(&keys))
    }
}

/// A parsed play script.
pub(crate) struct PlayScript {
    /// `state:` / `facts:` surfaces parsed by the trace-mock grammar.
    pub(crate) surfaces: MockSet,
    /// Top-level scripted bridge answers, kept with their optional writes.
    pub(crate) bridges: BTreeMap<String, Vec<ScriptBridgeAnswer>>,
    /// Top-level scripted branch/hub answers, kept typed (not mock strings).
    pub(crate) choose: BTreeMap<String, Vec<ScriptedPick>>,
    pub(crate) save: SaveSeed,
    pub(crate) steps: Vec<ScriptStep>,
    /// Where the script was written.
    pub(crate) source: ScriptSource,
    /// Every step `expect:` (dsl 0.22.0 §4): `(step n, label, expect)`.
    pub(crate) step_expects: Vec<(usize, Option<String>, yaml_serde::Value)>,
    /// The top-level (end-of-play) `expect:`.
    pub(crate) expect: Option<yaml_serde::Value>,
    /// The top-level `derive:` key (dsl 0.22.0 §6); `None` = the default.
    pub(crate) derive: Option<bool>,
}

impl PlayScript {
    pub(crate) fn has_expect(&self) -> bool {
        self.expect.is_some() || !self.step_expects.is_empty()
    }
}

/// A YAML scalar rendered back to the text a mock literal carries.
pub(crate) fn scalar_text(v: &yaml_serde::Value) -> Option<String> {
    match v {
        yaml_serde::Value::Bool(b) => Some(b.to_string()),
        yaml_serde::Value::Number(n) => Some(n.to_string()),
        yaml_serde::Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

/// A list of non-empty strings (`what` names it in the error).
fn string_list(v: &yaml_serde::Value, what: &str) -> Result<Vec<String>, String> {
    let yaml_serde::Value::Sequence(items) = v else {
        return Err(format!("{what} must be a list"));
    };
    items
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .ok_or_else(|| format!("every {what} entry must be a non-empty string"))
        })
        .collect()
}

/// A mapping whose only keys are `legal`, each an optional string list:
/// `presented: { user, run }` / `entriesRead: { run, user }`.
fn tiered_lists(v: &yaml_serde::Value, key: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let yaml_serde::Value::Mapping(m) = v else {
        return Err(format!(
            "`{key}:` must be a mapping `{{ run: [...], user: [...] }}`"
        ));
    };
    let (mut run, mut user) = (Vec::new(), Vec::new());
    for (k, v) in m {
        match k.as_str() {
            Some("run") => run = string_list(v, &format!("`{key}.run`"))?,
            Some("user") => user = string_list(v, &format!("`{key}.user`"))?,
            _ => {
                return Err(format!(
                    "`{key}:` takes only `run:` and `user:` (got `{}`)",
                    k.as_str().unwrap_or("?")
                ));
            }
        }
    }
    Ok((run, user))
}

/// Parse the play script at `path` (its text already read). Total: never
/// panics; `Err` is every usage error of the script, one per line in the
/// order they were written ([`in_file_order`]) — each located at its file
/// line (a step's in the play or the steps file an `include:` spliced it
/// from), else `invalid play script <path>: …`.
pub(crate) fn parse_script(text: &str, path: &Path) -> Result<PlayScript, String> {
    parse_script_with(text, path, true)
}

/// The top-level keys of a play script other than `steps:`.
struct ScriptTop<'v> {
    surfaces: MockSet,
    bridges: BTreeMap<String, Vec<ScriptBridgeAnswer>>,
    choose: BTreeMap<String, Vec<ScriptedPick>>,
    save: SaveSeed,
    expect: Option<yaml_serde::Value>,
    derive: Option<bool>,
    steps: Option<&'v yaml_serde::Value>,
}

/// [`parse_script`]; `steps_required: false` also admits a script that is
/// only a save (seeds and no `steps:`) — what `lute calendar --script`
/// starts every cell from.
pub(crate) fn parse_script_with(
    text: &str,
    path: &Path,
    steps_required: bool,
) -> Result<PlayScript, String> {
    let plain = |e: &str| format!("invalid play script {}: {e}", path.display());
    let value: yaml_serde::Value =
        yaml_serde::from_str(text).map_err(|e| plain(&format!("malformed YAML: {e}")))?;
    let source = ScriptSource {
        file: path.to_path_buf(),
        text: Arc::from(text),
    };
    let (top, mut errs) = parse_top(&value, &source).map_err(|e| plain(&e))?;
    let ScriptTop {
        surfaces,
        bridges,
        choose,
        save,
        expect,
        derive,
        steps,
    } = top;
    let items = match steps {
        Some(yaml_serde::Value::Sequence(items)) => {
            if items.is_empty() && steps_required {
                errs.push(format!(
                    "{}: `steps:` is empty — there is nothing to play",
                    source.at(&["steps"])
                ));
            }
            items.as_slice()
        }
        Some(_) => {
            errs.push(format!(
                "{}: `steps:` must be a list",
                source.at(&["steps"])
            ));
            &[]
        }
        None if steps_required => {
            errs.push(plain(
                "`steps:` is required — the occasions to raise, in order",
            ));
            &[]
        }
        None => &[],
    };
    // `- include: <file>` splices that file's steps in its place; steps are
    // numbered after the splice. A broken `include:` stops the splice there:
    // the steps before it keep their numbers and are checked too.
    let mut stack = vec![path.canonicalize().unwrap_or_else(|_| path.to_path_buf())];
    let from = Included {
        file: path.to_path_buf(),
        text: Arc::from(text),
        under_steps: true,
        via: Vec::new(),
        segments: Vec::new(),
        label: None,
    };
    let mut spliced = Vec::with_capacity(items.len());
    if let Err(e) = expand_includes(items, &from, &mut stack, &mut spliced) {
        errs.push(e);
    }
    let mut parsed = Vec::with_capacity(spliced.len());
    let mut step_expects = Vec::new();
    for (i, (item, at, segments)) in spliced.into_iter().enumerate() {
        match parse_step(i + 1, &item, at) {
            Ok((mut step, expect)) => {
                step.segments = segments;
                if let Some(e) = expect {
                    step_expects.push((step.n, step.label.clone(), e));
                }
                parsed.push(step);
            }
            Err(es) => errs.extend(es),
        }
    }
    if !errs.is_empty() {
        return Err(in_file_order(errs));
    }
    Ok(PlayScript {
        surfaces,
        bridges,
        choose,
        save,
        steps: parsed,
        source,
        step_expects,
        expect,
        derive,
    })
}

/// 0.41.1 §4.1: whether a `bridges:` answer is the long form
/// `{ fields: { … }, writes: { … } }` rather than a flat field map — a
/// `fields` that is a mapping, or a `writes` that is a mapping or list (a
/// flat answer maps every field to a scalar).
fn long_form_answer(answer: &yaml_serde::Value) -> bool {
    let Some(m) = answer.as_mapping() else {
        return false;
    };
    m.get("fields").is_some_and(yaml_serde::Value::is_mapping)
        || m.get("writes")
            .is_some_and(|w| w.is_mapping() || w.is_sequence())
}

/// Whether any answer of a `bridges:` mapping is the long form.
pub(crate) fn has_long_form(value: &yaml_serde::Value) -> bool {
    value.as_mapping().is_some_and(|tags| {
        tags.values()
            .filter_map(yaml_serde::Value::as_sequence)
            .flatten()
            .any(long_form_answer)
    })
}

/// A play script's `bridges:` — top level, a step's or an `include:`'s.
/// Without a long-form answer it is exactly the trace-mock grammar
/// ([`lute_trace::parse_bridges`], messages and all). With one (0.41.1
/// §4.1), each long-form answer is `fields` (the flat field map) plus an
/// optional `writes` in the runtime's own `WritesInput` shape, beside flat
/// answers in the same lists.
fn parse_play_bridges(
    value: &yaml_serde::Value,
) -> Result<BTreeMap<String, Vec<ScriptBridgeAnswer>>, String> {
    let legacy = |fields| ScriptBridgeAnswer {
        fields,
        writes: WritesInput::default(),
    };
    if !has_long_form(value) {
        return lute_trace::parse_bridges(value)
            .map(|tags| {
                tags.into_iter()
                    .map(|(tag, answers)| (tag, answers.into_iter().map(legacy).collect()))
                    .collect()
            })
            .map_err(|e| e.to_string());
    }
    let flat = |tag: &str, n: usize, what: &str, m: &yaml_serde::Mapping| {
        m.iter()
            .map(
                |(field, value)| match (field.as_str(), scalar_text(value)) {
                    (Some(field), Some(value)) => Ok((field.to_string(), value)),
                    _ => Err(format!(
                        "`bridges.{tag}` answer {n}{what} must map field names to scalar literals \
                     (bool/number/string)"
                    )),
                },
            )
            .collect::<Result<BridgeAnswer, String>>()
    };
    let mut out = BTreeMap::new();
    for (tag, answers) in value.as_mapping().into_iter().flatten() {
        let (Some(tag), Some(answers)) = (tag.as_str(), answers.as_sequence()) else {
            // The trace-mock grammar names the shape.
            return lute_trace::parse_bridges(&yaml_serde::Value::Mapping(
                [(tag.clone(), answers.clone())].into_iter().collect(),
            ))
            .map(|_| BTreeMap::new())
            .map_err(|e| e.to_string());
        };
        let mut parsed = Vec::with_capacity(answers.len());
        for (index, answer) in answers.iter().enumerate() {
            let n = index + 1;
            let Some(m) = answer.as_mapping() else {
                return Err(format!(
                    "`bridges.{tag}` answer {n} must be a mapping of bridge result field -> \
                     literal, e.g. `{{ passed: true }}`"
                ));
            };
            if !long_form_answer(answer) {
                parsed.push(legacy(flat(tag, n, "", m)?));
                continue;
            }
            if let Some(key) = m
                .keys()
                .find(|k| !matches!(k.as_str(), Some("fields" | "writes")))
            {
                return Err(format!(
                    "`bridges.{tag}` answer {n} has unknown key `{}` — a long-form answer is \
                     `{{ fields: {{ … }}, writes: {{ … }} }}`",
                    key.as_str().unwrap_or("?")
                ));
            }
            let fields = match m.get("fields") {
                Some(yaml_serde::Value::Mapping(f)) => flat(tag, n, " `fields`", f)?,
                Some(_) => {
                    return Err(format!(
                        "`bridges.{tag}` answer {n} `fields` must map field names to scalar \
                         literals (bool/number/string)"
                    ));
                }
                None => {
                    return Err(format!(
                        "`bridges.{tag}` answer {n} has `writes` but no `fields` — a long-form \
                         answer is `{{ fields: {{ … }}, writes: {{ … }} }}`"
                    ));
                }
            };
            let writes = match m.get("writes") {
                None => WritesInput::default(),
                Some(w) => yaml_serde::from_value(w.clone()).map_err(|e| {
                    format!("`bridges.{tag}` answer {n} `writes` is malformed: {e}")
                })?,
            };
            parsed.push(ScriptBridgeAnswer { fields, writes });
        }
        out.insert(tag.to_string(), parsed);
    }
    Ok(out)
}

/// A play script's top level, `steps:` left as written, and every usage
/// error of its other keys, located. `Err` when it is no mapping at all.
fn parse_top<'v>(
    value: &'v yaml_serde::Value,
    source: &ScriptSource,
) -> Result<(ScriptTop<'v>, Vec<String>), String> {
    let yaml_serde::Value::Mapping(top) = value else {
        return Err("a play script must be a YAML mapping with a `steps:` list".to_string());
    };
    let mut errs = Vec::new();
    // `expect:` errors are located at their own node (a list item too).
    let mut expect_errs = Vec::new();
    // A long-form `bridges:` is located like the mock surfaces' errors.
    let mut bridge_errs = Vec::new();
    let mut refuse = |keys: &[&str], msg: String| {
        errs.push(format!("{}: {msg}", source.at(keys)));
    };
    let mut surfaces = yaml_serde::Mapping::new();
    let mut bridges = BTreeMap::new();
    let mut choose = BTreeMap::new();
    let mut steps = None;
    let mut save = SaveSeed::default();
    let (mut expect, mut derive) = (None, None);
    for (k, v) in top {
        let Some(key) = k.as_str() else {
            refuse(
                &[],
                "a play script's top-level keys must be strings".to_string(),
            );
            continue;
        };
        match key {
            "steps" => steps = Some(v),
            // 0.41.1 §4.1: a long-form answer is the play's own surface;
            // otherwise `bridges:` stays the trace-mock grammar below.
            "bridges" if has_long_form(v) => match parse_play_bridges(v) {
                Ok(value) => bridges = value,
                Err(e) => bridge_errs.push(source.locate(&e)),
            },
            "choose" => match parse_choose(v) {
                Ok(value) => choose = value,
                Err(e) => refuse(&[key], e.to_string()),
            },
            _ if MOCK_SURFACES.contains(&key) => {
                surfaces.insert(k.clone(), v.clone());
            }
            "visited" => match string_list(v, "`visited:`") {
                Ok(ids) => save.visited = ids,
                Err(e) => refuse(&[key], e),
            },
            "presented" => match tiered_lists(v, key) {
                Ok(tiers) => (save.presented_run, save.presented_user) = tiers,
                Err(e) => refuse(&[key], e),
            },
            "entriesRead" => match tiered_lists(v, key) {
                Ok(tiers) => (save.entries_run, save.entries_user) = tiers,
                Err(e) => refuse(&[key], e),
            },
            "quests" => {
                let yaml_serde::Value::Mapping(m) = v else {
                    refuse(
                        &[key],
                        "`quests:` must be a mapping of quest id -> status".to_string(),
                    );
                    continue;
                };
                for (id, status) in m {
                    let (Some(id), Some(status)) = (id.as_str(), status.as_str()) else {
                        refuse(
                            &[key, id.as_str().unwrap_or_default()],
                            format!(
                                "`quests:` maps a quest id to one of {}",
                                QUEST_STATES.join(", ")
                            ),
                        );
                        continue;
                    };
                    save.quests.push((id.to_string(), status.to_string()));
                }
            }
            "questInstances" => {
                let yaml_serde::Value::Mapping(m) = v else {
                    refuse(
                        &[key],
                        "`questInstances:` must be a mapping of quest id -> positive integer"
                            .to_string(),
                    );
                    continue;
                };
                for (id, count) in m {
                    let Some(id) = id.as_str() else {
                        refuse(
                            &[key],
                            "`questInstances:` keys must be quest ids".to_string(),
                        );
                        continue;
                    };
                    let Some(count) = count.as_u64().filter(|n| *n > 0) else {
                        refuse(
                            &[key, id],
                            "`questInstances:` values must be positive integers".to_string(),
                        );
                        continue;
                    };
                    save.quest_instances.push((id.to_string(), count));
                }
            }
            "questFacts" => {
                let shape = "`questFacts:` must be a mapping of fact -> [quest ids]";
                let yaml_serde::Value::Mapping(m) = v else {
                    refuse(&[key], shape.to_string());
                    continue;
                };
                for (atom, owners) in m {
                    let Some(atom) = atom.as_str() else {
                        refuse(&[key], shape.to_string());
                        continue;
                    };
                    match string_list(owners, &format!("`questFacts.{atom}`")) {
                        Ok(ids) => save.quest_facts.push((atom.to_string(), ids)),
                        Err(e) => refuse(&[key, atom], e),
                    }
                }
            }
            "expect" => {
                let bad = crate::play_expect::validate(v, true);
                if bad.is_empty() {
                    expect = Some(v.clone());
                }
                for e in bad {
                    let keys: Vec<&str> = std::iter::once("expect")
                        .chain(e.keys.iter().map(String::as_str))
                        .collect();
                    let at = match e.item {
                        Some(i) => source.at_item(&keys, i),
                        None => source.at(&keys),
                    };
                    expect_errs.push(format!("{at}: {}", e.msg));
                }
            }
            "derive" => match v.as_bool() {
                Some(b) => derive = Some(b),
                None => refuse(&[key], "`derive:` must be `true` or `false`".to_string()),
            },
            _ => refuse(
                &[key],
                format!(
                    "unknown top-level key `{key}`{}{} (legal: {})",
                    lute_manifest::suggest::did_you_mean(key, SCRIPT_KEYS.iter().copied()),
                    test_key_hint(key),
                    SCRIPT_KEYS.join(", ")
                ),
            ),
        }
    }
    errs.extend(expect_errs);
    errs.extend(bridge_errs);
    let mut surfaces = if surfaces.is_empty() {
        MockSet::default()
    } else {
        let parsed = yaml_serde::to_string(&yaml_serde::Value::Mapping(surfaces))
            .map_err(|e| format!("cannot re-read `state:`/`facts:`: {e}"))
            .and_then(|text| lute_trace::parse_mock_yaml(&text).map_err(|d| d.text().into_owned()));
        match parsed {
            Ok(mocks) => mocks,
            Err(e) => {
                errs.push(source.locate(&e));
                MockSet::default()
            }
        }
    };
    // A flat `bridges:` was read by the mock grammar: its answers write
    // nothing.
    for (tag, answers) in std::mem::take(&mut surfaces.bridges) {
        let answers = answers
            .into_iter()
            .map(|fields| ScriptBridgeAnswer {
                fields,
                writes: WritesInput::default(),
            })
            .collect();
        bridges.insert(tag, answers);
    }
    Ok((
        ScriptTop {
            surfaces,
            bridges,
            choose,
            save,
            expect,
            derive,
            steps,
        },
        errs,
    ))
}

/// Where a located usage error was written — `(file, line, column)` from a
/// `<file>:<line>:<col>` prefix — else `None`.
fn position(located: &str) -> Option<(&str, usize, usize)> {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut from = 0;
    while let Some(off) = located[from..].find(':') {
        let colon = from + off;
        let rest = &located[colon + 1..];
        let l = digits(rest);
        if l > 0 && rest[l..].starts_with(':') {
            let c = digits(&rest[l + 1..]);
            if c > 0 {
                let line = rest[..l].parse().ok()?;
                let col = rest[l + 1..l + 1 + c].parse().ok()?;
                return Some((&located[..colon], line, col));
            }
        }
        from = colon + 1;
    }
    None
}

/// Every usage error of a script, one per line, in the order they were
/// written: by where each is located — a step an `include:` spliced in at
/// the play's `include:` line (its last `(included from …)`), then at its
/// own line; an error located at no line first. Stable.
pub(crate) fn in_file_order(mut errs: Vec<String>) -> String {
    errs.sort_by_cached_key(|e| {
        let own = position(e).map(|(f, l, c)| (f.to_string(), l, c));
        let outer = e
            .rsplit_once(" (included from ")
            .and_then(|(_, via)| position(via))
            .map(|(f, l, c)| (f.to_string(), l, c));
        (outer.or_else(|| own.clone()), own)
    });
    errs.dedup();
    errs.join("\n")
}

/// The file a list of steps is being spliced from: its text, whether the
/// list sits under `steps:`, the `include:` lines that brought it in
/// (innermost first) and the segments open around it.
struct Included {
    file: PathBuf,
    text: Arc<str>,
    under_steps: bool,
    via: Vec<String>,
    segments: Vec<Arc<Segment>>,
    /// The nearest enclosing `include:`'s `label:` — the label of every
    /// step it splices in that names none of its own.
    label: Option<String>,
}

impl Included {
    /// Where item `index` of this list was written.
    fn source(&self, index: usize) -> StepSource {
        StepSource {
            file: self.file.clone(),
            text: Arc::clone(&self.text),
            under_steps: self.under_steps,
            index,
            via: self.via.clone(),
        }
    }
}

/// The keys an `include:` step may carry (dsl 0.24.0 §1, 0.27.0 T3-22).
const INCLUDE_KEYS: &[&str] = &["bridges", "choose", "include", "label", "repeat"];

/// dsl 0.24.0 §1: `steps` with every `- include: <file>` entry replaced by
/// that file's steps, recursively, each pushed onto `out` with where it was
/// written and the segments around it. `from` is the file `steps` came
/// from (an include resolves against its directory); `stack` is the chain
/// of files being expanded — naming one of them again is a cycle. An
/// included file is a list of steps or a mapping whose only key is
/// `steps:`. dsl 0.27.0 (T3-22): an include MAY carry `repeat: n` (the
/// file is spliced n times) and `choose:` / `bridges:`, which script every
/// step it splices in over the script's own — each repetition a segment of
/// its own.
fn expand_includes(
    steps: &[yaml_serde::Value],
    from: &Included,
    stack: &mut Vec<PathBuf>,
    out: &mut Vec<(yaml_serde::Value, StepSource, Vec<Arc<Segment>>)>,
) -> Result<(), String> {
    for (index, item) in steps.iter().enumerate() {
        let Some(target) = item.get("include") else {
            let mut item = item.clone();
            if let (Some(label), yaml_serde::Value::Mapping(m)) = (&from.label, &mut item)
                && !m.contains_key("label")
            {
                m.insert("label".into(), label.as_str().into());
            }
            out.push((item, from.source(index), from.segments.clone()));
            continue;
        };
        let here = from.source(index);
        let err = |key: &str, msg: String| here.locate_keys(&[key], &msg);
        let yaml_serde::Value::Mapping(m) = item else {
            unreachable!("`get` found a key")
        };
        let (mut repeat, mut choose, mut bridges) = (1usize, BTreeMap::new(), BTreeMap::new());
        let mut label = from.label.clone();
        for (k, v) in m {
            let key = k.as_str().unwrap_or("?");
            match key {
                "include" => {}
                "repeat" => {
                    repeat = v
                        .as_u64()
                        .filter(|r| *r >= 1)
                        .and_then(|r| usize::try_from(r).ok())
                        .ok_or_else(|| {
                            err(key, "`repeat` must be a whole number ≥ 1".to_string())
                        })?;
                }
                "choose" => {
                    choose = parse_choose(v).map_err(|e| err(key, e.to_string()))?;
                }
                "bridges" => {
                    bridges = parse_play_bridges(v).map_err(|e| err(key, e))?;
                }
                // A section marker: it labels the steps it splices in.
                "label" => {
                    let text = v.as_str().map(str::to_string);
                    label = Some(text.ok_or_else(|| err(key, "`label` must be a string".into()))?);
                }
                _ => {
                    let sugg =
                        lute_manifest::suggest::nearest(key, INCLUDE_KEYS.iter().copied(), 2)
                            .map_or_default(|k| format!(" — did you mean `{k}`?"));
                    return Err(err(
                        key,
                        format!(
                            "`{key}` does not apply to an `include:` step{sugg} — it names the \
                             file whose steps it splices in and MAY carry `repeat`, `choose`, \
                             `bridges`, `label`; every other key belongs on the included steps"
                        ),
                    ));
                }
            }
        }
        let Some(rel) = target.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(err("include", "`include:` must name a file".to_string()));
        };
        let read = |e: lute_model::scripts::IncludeError| match e {
            lute_model::scripts::IncludeError::Read { file, reason } => err(
                "include",
                format!(
                    "cannot read `include: {rel}` ({}): {reason}",
                    file.display()
                ),
            ),
            other => other.to_string(),
        };
        let lute_model::scripts::IncludedSteps {
            file,
            canonical,
            text,
            steps: included,
            under_steps,
        } = lute_model::scripts::read_include(&from.file, rel).map_err(read)?;
        if stack.contains(&canonical) {
            return Err(err(
                "include",
                format!(
                    "`include: {rel}` is a cycle — {} is already being included",
                    file.display()
                ),
            ));
        }
        let include_at = here.at(&["include"]);
        let mut via = vec![include_at.clone()];
        via.extend(from.via.iter().cloned());
        let text: Arc<str> = Arc::from(text.as_str());
        stack.push(canonical);
        for _ in 0..repeat {
            let mut segments = from.segments.clone();
            if !choose.is_empty() || !bridges.is_empty() {
                segments.push(Arc::new(Segment {
                    include: format!("`include: {rel}` at {include_at}"),
                    at: here.clone(),
                    choose: choose.clone(),
                    bridges: bridges.clone(),
                }));
            }
            let inner = Included {
                file: file.clone(),
                text: Arc::clone(&text),
                under_steps,
                via: via.clone(),
                segments,
                label: label.clone(),
            };
            expand_includes(&included, &inner, stack, out)?;
        }
        stack.pop();
    }
    Ok(())
}

/// `engine:` / long-form `newRun:` writes. `retract` says whether
/// `retract:` and `accept:` are legal (a new run's seed only adds).
fn parse_writes(
    n: usize,
    key: &str,
    v: &yaml_serde::Value,
    retract: bool,
) -> Result<RawWrites, String> {
    let legal = if retract {
        "state, facts, retract, accept"
    } else {
        "state, facts"
    };
    let yaml_serde::Value::Mapping(m) = v else {
        return Err(format!("step {n}: `{key}:` must be a mapping ({legal})"));
    };
    let mut w = RawWrites::default();
    for (k, v) in m {
        match k.as_str() {
            Some("state") => {
                let yaml_serde::Value::Mapping(paths) = v else {
                    return Err(format!(
                        "step {n}: `{key}.state` must be a mapping of path -> value"
                    ));
                };
                for (path, value) in paths {
                    let Some(path) = path.as_str() else {
                        return Err(format!("step {n}: `{key}.state` keys must be state paths"));
                    };
                    let write = match value {
                        yaml_serde::Value::Mapping(delta) => {
                            let add = match (delta.len(), delta.get("add")) {
                                (1, Some(a)) => a.as_f64(),
                                _ => None,
                            };
                            let Some(add) = add else {
                                return Err(format!(
                                    "step {n}: `{key}.state.{path}` — a delta is `{{ add: <number> }}`"
                                ));
                            };
                            RawWrite::Add(add)
                        }
                        other => RawWrite::Lit(scalar_text(other).ok_or_else(|| {
                            format!(
                                "step {n}: `{key}.state.{path}` must be a literal or `{{ add: <number> }}`"
                            )
                        })?),
                    };
                    w.state.push((lute_trace::state_key(path), write));
                }
            }
            Some("facts") => w.facts = string_list(v, &format!("step {n}: `{key}.facts`"))?,
            Some("retract") if retract => {
                w.retract = string_list(v, &format!("step {n}: `{key}.retract`"))?;
            }
            Some("accept") if retract => {
                w.accept = string_list(v, &format!("step {n}: `{key}.accept`"))?;
            }
            other => {
                return Err(format!(
                    "step {n}: unknown `{key}:` key `{}` (legal: {legal})",
                    other.unwrap_or("?")
                ));
            }
        }
    }
    if w.state.is_empty() && w.facts.is_empty() && w.retract.is_empty() && w.accept.is_empty() {
        return Err(format!("step {n}: `{key}:` writes nothing ({legal})"));
    }
    Ok(w)
}

/// One `steps:` entry and its `expect:` (validated), or every usage error
/// of it, each located (an unknown key and every malformed `expect:` entry
/// are all reported; otherwise the step's first error).
fn parse_step(
    n: usize,
    item: &yaml_serde::Value,
    at: StepSource,
) -> Result<(ScriptStep, Option<yaml_serde::Value>), Vec<String>> {
    let mut errs = Vec::new();
    match parse_step_keys(n, item, at.clone(), &mut errs) {
        Ok(Some(step)) if errs.is_empty() => Ok(step),
        Ok(_) => Err(errs),
        Err(e) => {
            errs.push(at.locate(&e));
            Err(errs)
        }
    }
}

/// [`parse_step`]'s parse: exactly one action key ([`STEP_ACTIONS`]);
/// `target`/`pick`/`choose` only beside `occasion`; `label`/`repeat`/
/// `expect` beside any (`repeat`/`expect` not beside `end`). An unknown key
/// or a malformed `expect:` entry lands in `errs`, located, and the step's
/// keys are still read (`Ok(None)`: nothing more is judged); `Err` is the
/// step's first other error, unlocated.
fn parse_step_keys(
    n: usize,
    item: &yaml_serde::Value,
    at: StepSource,
    errs: &mut Vec<String>,
) -> Result<Option<(ScriptStep, Option<yaml_serde::Value>)>, String> {
    let shape = "one of `occasion` (with `target`, `payload`, `pick`, `choose`), `newRun`, `engine`, \
                 `event`, `advance` (with `pick`, `choose`, `engine`), `end` — plus \
                 `label`/`repeat`/`expect`";
    let yaml_serde::Value::Mapping(m) = item else {
        return Err(format!("step {n} must be a mapping — {shape}"));
    };
    if m.is_empty() {
        return Err(format!("step {n} is empty — {shape}"));
    }
    let non_empty = |key: &str, v: &yaml_serde::Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("step {n}: `{key}` must be a non-empty string"))
    };
    let mut actions: Vec<&str> = Vec::new();
    let (mut occasion, mut target, mut pick, mut event) = (None, None, None, None);
    let (mut label, mut repeat, mut expect) = (None, 1usize, None);
    let mut choose = BTreeMap::new();
    let mut writes = None;
    let mut advance = None;
    let mut bridges = BTreeMap::new();
    let mut occasion_only: Vec<&str> = Vec::new();
    let mut payload: Vec<(String, String)> = Vec::new();
    for (k, v) in m {
        let Some(key) = k.as_str() else {
            return Err(format!("step {n}: keys must be strings"));
        };
        let Some(&key) = STEP_KEYS.iter().find(|&&s| s == key) else {
            errs.push(at.locate(&format!(
                "step {n}: unknown key `{key}`{}{} (legal: {})",
                document_key_hint(key).map_or_else(
                    || lute_manifest::suggest::did_you_mean(key, STEP_KEYS.iter().copied()),
                    str::to_string
                ),
                test_key_hint(key),
                STEP_KEYS.join(", ")
            )));
            continue;
        };
        if STEP_ACTIONS.contains(&key) {
            actions.push(key);
        }
        match key {
            "occasion" => occasion = Some(non_empty(key, v)?),
            "event" => event = Some(non_empty(key, v)?),
            "label" => label = Some(non_empty(key, v)?),
            "target" => {
                occasion_only.push(key);
                target = Some(non_empty(key, v)?);
            }
            // dsl 0.27.0 §3: `payload: { copies: 2 }` — the raise's payload.
            "payload" => {
                occasion_only.push(key);
                let yaml_serde::Value::Mapping(fields) = v else {
                    return Err(format!(
                        "step {n}: `payload` must be a mapping of field -> literal"
                    ));
                };
                for (field, value) in fields {
                    let (Some(field), Some(lit)) = (field.as_str(), scalar_text(value)) else {
                        return Err(format!(
                            "step {n}: `payload` must be a mapping of field -> literal"
                        ));
                    };
                    payload.push((field.to_string(), lit));
                }
            }
            "pick" => {
                occasion_only.push(key);
                let s = non_empty(key, v)?;
                pick = Some(if s == "none" {
                    Pick::Pass
                } else {
                    Pick::Beat(s)
                });
            }
            "choose" => {
                occasion_only.push(key);
                choose = parse_choose(v).map_err(|e| format!("step {n}: `choose`: {e}"))?;
            }
            "bridges" => bridges = parse_play_bridges(v).map_err(|e| format!("step {n}: {e}"))?,
            "expect" => {
                for e in crate::play_expect::validate(v, false) {
                    let keys: Vec<&str> = std::iter::once("expect")
                        .chain(e.keys.iter().map(String::as_str))
                        .collect();
                    let msg = format!("step {n}: {}", e.msg);
                    errs.push(match e.item {
                        Some(i) => at.locate_item(&keys, i, &msg),
                        None => at.locate_keys(&keys, &msg),
                    });
                }
                expect = Some(v.clone());
            }
            "repeat" => {
                repeat = v
                    .as_u64()
                    .filter(|r| *r >= 1)
                    .and_then(|r| usize::try_from(r).ok())
                    .ok_or_else(|| format!("step {n}: `repeat` must be a whole number ≥ 1"))?;
            }
            "newRun" => {
                writes = Some(match v {
                    yaml_serde::Value::Bool(true) => RawWrites::default(),
                    yaml_serde::Value::Mapping(_) => parse_writes(n, key, v, false)?,
                    _ => {
                        return Err(format!(
                            "step {n}: `newRun` must be `true` or `{{ state: …, facts: … }}`"
                        ));
                    }
                });
            }
            "engine" => writes = Some(parse_writes(n, key, v, true)?),
            "advance" => {
                use lute_manifest::clock::Advance;
                let shape = "`advance` is `slot`, `day`, a number of slots, `{ to: <slot> }` \
                             or `{ to: { weekday: <label or number>, slot: <slot> } }`";
                advance = Some(match v {
                    yaml_serde::Value::String(s) if s.trim() == "slot" => {
                        AdvanceBy::By(Advance::Slots(1))
                    }
                    yaml_serde::Value::String(s) if s.trim() == "day" => {
                        AdvanceBy::By(Advance::Day)
                    }
                    yaml_serde::Value::Number(k) => {
                        match k.as_u64().and_then(|k| u32::try_from(k).ok()) {
                            Some(k) if k >= 1 => AdvanceBy::By(Advance::Slots(k)),
                            _ => {
                                return Err(format!(
                                    "step {n}: `advance: {k}` — a slot count is a whole number ≥ 1 \
                                 (the clock never moves backward)"
                                ));
                            }
                        }
                    }
                    // dsl 0.26.0 §7 (T2-5): forward to the next such position.
                    yaml_serde::Value::Mapping(m) if m.len() == 1 && m.contains_key("to") => {
                        match m.get("to").unwrap_or(&yaml_serde::Value::Null) {
                            yaml_serde::Value::String(slot) if !slot.trim().is_empty() => {
                                AdvanceBy::To {
                                    weekday: None,
                                    slot: Some(slot.trim().to_string()),
                                }
                            }
                            yaml_serde::Value::Mapping(to) => {
                                let (mut weekday, mut slot) = (None, None);
                                for (k, v) in to {
                                    match (k.as_str(), scalar_text(v)) {
                                        (Some("weekday"), Some(w)) => weekday = Some(w),
                                        (Some("slot"), Some(s)) => slot = Some(s),
                                        _ => return Err(format!("step {n}: {shape}")),
                                    }
                                }
                                if weekday.is_none() && slot.is_none() {
                                    return Err(format!("step {n}: {shape}"));
                                }
                                AdvanceBy::To { weekday, slot }
                            }
                            _ => return Err(format!("step {n}: {shape}")),
                        }
                    }
                    _ => return Err(format!("step {n}: {shape}")),
                });
            }
            "end" => {
                if v != &yaml_serde::Value::Bool(true) {
                    return Err(format!(
                        "step {n}: `end` must be `true` — it ends the playthrough; later \
                         steps are skipped"
                    ));
                }
            }
            _ => unreachable!("every STEP_KEYS key is matched"),
        }
    }
    // An unknown key may be the misspelt action; a malformed `expect:` says
    // nothing about the step's shape — neither is judged further.
    if !errs.is_empty() {
        return Ok(None);
    }
    // dsl 0.24.0 §1: an `advance:` may carry the `engine:` writes of the same
    // moment (applied and settled before the clock moves, dsl 0.41.0 §5.4).
    if actions.contains(&"advance") && actions.contains(&"engine") {
        actions.retain(|a| *a != "engine");
    }
    // dsl 0.27.0 §4: so may an `occasion:` (the writes land, then the raise).
    if actions.contains(&"occasion") && actions.contains(&"engine") {
        actions.retain(|a| *a != "engine");
    }
    let action = match actions.as_slice() {
        [] => return Err(format!("step {n} names no action — {shape}")),
        [a, b, ..] => {
            return Err(format!(
                "step {n}: a step raises an `occasion`, starts a `newRun`, applies `engine` \
                 writes, fires an `event`, advances the clock (`advance`, which may carry \
                 `engine` writes) or ends the playthrough (`end`) — not both `{a}` and `{b}`"
            ));
        }
        [one] => *one,
    };
    // dsl 0.24.0 §1: an `advance:` raises the clock's `raise` occasion, so
    // it takes the occasion's `pick`/`choose` and selection expectations
    // (the plan refuses them when the clock raises nothing).
    let raises = action == "occasion" || action == "advance";
    if action != "occasion" {
        let misplaced = occasion_only
            .iter()
            .find(|k| !raises || matches!(**k, "target" | "payload"));
        if let Some(key) = misplaced {
            let only = if matches!(*key, "target" | "payload") {
                "an `occasion` step"
            } else {
                "an `occasion` or `advance` step"
            };
            return Err(format!(
                "step {n}: `{key}` applies only to {only}, not `{action}`"
            ));
        }
    }
    if !raises && let Some(key) = expect.as_ref().and_then(crate::play_expect::occasion_key) {
        return Err(format!(
            "step {n}: `expect.{key}` applies only to an `occasion` or `advance` step, not \
                 `{action}` (a `{action}` step may expect quests, state, facts, notFacts)"
        ));
    }
    if expect.as_ref().is_some_and(|e| e.get("refused").is_some()) {
        if action != "occasion" {
            return Err(format!(
                "step {n}: `expect.refused` applies only to an `occasion` step, not `{action}`"
            ));
        }
        if let Some(key) = ["winner", "offered", "notOffered", "presented", "options"]
            .into_iter()
            .find(|key| expect.as_ref().is_some_and(|e| e.get(*key).is_some()))
        {
            return Err(format!(
                "step {n}: `expect.refused` cannot be combined with `expect.{key}` — a refused \
                 raise presents nothing"
            ));
        }
    }
    // `presented` keyed by occasion names the raises of an `advance:`; an
    // `occasion` step raises one occasion.
    if action == "occasion"
        && expect
            .as_ref()
            .and_then(|e| e.get("presented"))
            .is_some_and(yaml_serde::Value::is_mapping)
    {
        return Err(format!(
            "step {n}: `expect.presented` keyed by occasion applies to an `advance:` step, which \
             can raise several — an `occasion` step raises one, so list its beats: \
             `presented: [<beat id>, …]`"
        ));
    }
    if action == "end" && (repeat != 1 || expect.is_some() || !bridges.is_empty()) {
        let key = if repeat != 1 {
            "repeat"
        } else if expect.is_some() {
            "expect"
        } else {
            "bridges"
        };
        return Err(format!(
            "step {n}: `{key}` does not apply to an `end` step — it ends the playthrough \
             (put the expectation on the step before it, or at the top level)"
        ));
    }
    let action = match action {
        "occasion" => StepAction::Occasion {
            occasion: occasion.unwrap_or_default(),
            target,
            pick,
            choose,
            payload,
            writes: writes.take(),
        },
        "event" => StepAction::Event(event.unwrap_or_default()),
        "advance" => StepAction::Advance {
            by: advance.expect("an `advance` action parsed its value"),
            writes: writes.take().unwrap_or_default(),
            pick,
            choose,
            occasion_expect: expect.as_ref().and_then(crate::play_expect::occasion_key),
        },
        "newRun" => StepAction::NewRun(writes.unwrap_or_default()),
        "end" => StepAction::End,
        _ => StepAction::Engine(writes.unwrap_or_default()),
    };
    Ok(Some((
        ScriptStep {
            n,
            label,
            repeat,
            action,
            bridges,
            at,
            segments: Vec::new(),
        },
        expect,
    )))
}

#[cfg(test)]
mod tests {
    use super::{ScriptedPick, StepAction, parse_script};
    use std::path::Path;

    #[test]
    fn parses_timeout_as_a_typed_value() {
        let script = parse_script(
            "choose:\n  knock: { timeout: true }\nsteps:\n  - occasion: visit\n",
            Path::new("script.play.yaml"),
        )
        .unwrap();
        assert_eq!(script.choose["knock"], vec![ScriptedPick::Timeout]);
    }

    #[test]
    fn parses_timeout_inside_a_pick_list() {
        let script = parse_script(
            "steps:\n  - occasion: visit\n    choose:\n      knock: [{ timeout: true }, wait]\n",
            Path::new("script.play.yaml"),
        )
        .unwrap();
        let StepAction::Occasion { choose, .. } = &script.steps[0].action else {
            panic!("expected occasion step");
        };
        assert_eq!(
            choose["knock"],
            vec![ScriptedPick::Timeout, ScriptedPick::Option("wait".into())]
        );
    }

    #[test]
    fn rejects_non_true_timeout_mapping() {
        let Err(error) = parse_script(
            "choose:\n  knock: { timeout: false }\nsteps:\n  - occasion: visit\n",
            Path::new("script.play.yaml"),
        ) else {
            panic!("expected invalid timeout mapping")
        };
        assert!(
            error.contains("timeout mapping must set `timeout` to `true`"),
            "{error}"
        );
    }
}
