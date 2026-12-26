//! `lute play <PROJECT_DIR> --script <FILE>` — the occasion-driven reference
//! playthrough (dsl 0.21.0 §6, `docs/proposals/scenario-dsl/0.21.0.md`).
//!
//! A play script raises a sequence of **occasions**. For each one this module
//! computes the candidate **beats** (`ProjectIndex.beats` rows answering the
//! occasion, restricted by target), decides each candidate's verdict against
//! the LIVE playthrough — `once` spending, `after:` over the real `visited` /
//! `completed` / `active` sets, `when` through the reference runner's CEL
//! evaluator — orders the eligible ones by priority then index order (§4),
//! presents the winner (or the script's `pick` for a `select: all` occasion)
//! and then advances every quest lifecycle, so the next step's `when` over
//! `quest.*` and `after: completed(…)` see real progress (D-H). Then the
//! raised occasion judges the `<objective on="<occasion>">` objectives of
//! every active quest (§7a.2) — an occasion only objectives answer is a
//! legal step. A presentation's `::accept` activates its accept-driven
//! quest at that advance (§7a.3), and CEL `visited('<id>')` reads the
//! presented scenes (§7a.1). A presentation that runs `::end` still gets
//! both — the advance and the occasion's judging — before the playthrough
//! stops.
//!
//! ## Runs
//! One `lute play` invocation is one player profile. `once: run` is spent by
//! a presentation until the next `newRun` step; `once: user` stays spent for
//! the rest of the invocation (spending across separate invocations is not
//! modelled — put the runs in one script, separated by `newRun`, or start
//! from a save: `visited:` / `presented:` / `quests:` / `entriesRead:`, dsl
//! 0.22.0 §3). A `newRun` resets `run.*` state and `entry.<id>.read` flags
//! (run-tier, dsl 0.19.0 §5) to their declared defaults, run-tier facts to
//! the project's seed facts and `<quest tier="run">` quests to `unset` (dsl
//! 0.22.0 §7), then applies its long form's seed; `user.*`/`app.*` state,
//! user-tier quests, `entry.<id>.everRead`, other facts and the `visited`
//! history persist.
//!
//! ## The engine's part (dsl 0.22.0 §1, §9)
//! An `engine:` step writes what the engine owns — declared state (literal
//! or `{ add: n }`), facts of any declared base relation (reserved ones
//! included) and retractions — presents nothing, and the quest lifecycle
//! settles after it. An `event:` step fires a declared world event: active
//! quests' `<on event>` handlers run, as trace `events:` fires them.
//!
//! ## Assertions (dsl 0.22.0 §4)
//! Step and top-level `expect:` are judged by [`crate::play_expect`] against
//! the [`PlayOutcome`](crate::play_expect::PlayOutcome) the walk fills; a miss exits 1.
//!
//! ## What is reused, never re-implemented
//! - Whole-project compile + gate: [`lute_model::reconciled_project_results`] +
//!   [`crate::gate_for_doc`] + `lute_compile::compile_with_check`, the loop
//!   whole-project `compile` ([`crate::compile_all`]) runs, kept in memory.
//! - Beat table and declaration union: `lute_compile::index::build_index` —
//!   the SAME `beats` rows (and tiebreak order), rules, seed facts and
//!   relation tiers whole-project `compile` writes to `project.index.json`.
//! - Execution: [`lute_runtime::machine::Machine`] — the walker `lute run` uses
//!   — driven by [`PlayDriver`], runs every scene beat, every entry beat
//!   (its `--entry` path: first-read effects, `entry.<id>.read`), every
//!   quest-lifecycle advance ([`Machine::advance_quests`]) and every `when`
//!   ([`Machine::eval_guard`]).
//! - Script surfaces: `state:` / `facts:` use the trace-mock grammar, while
//!   `choose:` is parsed here so scripted timeout answers remain typed; only
//!   `steps:` is otherwise this module's own.
//!
//! ## Honesty
//! Nothing the reference runner cannot decide is decided silently: a `when`
//! that evaluates unknown and could change the outcome, an unscripted
//! choice/hub, an undecidable required quest objective, `now()` /
//! `validAt(...)`, and an unresolved plugin `bridgeResult` all halt the walk
//! incomplete (exit 1), naming what could not be decided.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

use lute_runtime::BridgeQueues;
use lute_runtime::session::{
    ExecProject, PlayHalt, Played, Presented, Session, SessionEvalObserver, StepBody, Verdict,
    World, domain_members, entry_flag, is_candidate, json_to_value, kind_label, resolve_fact,
    resolve_state, value_to_json,
};
use serde_json::{Value as Json, json};

use crate::play_expect::ExpectMiss;

pub(crate) mod calendar;
mod driver;
pub mod events;
mod human;
mod json;
mod outcome;
mod plan;
mod producers;
mod project;
mod provenance;
mod run;
mod script;
use crate::envelope::{self, CliError, ErrorCode, Outcome, outputs};
use driver::PlayDriverState;
use human::{RULE, View, render_human};
use json::render_json;
use outcome::{PlayedChoice, judge, play_outcome, played_choices};
use plan::{Step, bridge_queues, locate_step_error, plan_script, plan_steps};
pub(crate) use project::{Build, Stop, model_options};
#[cfg(test)]
pub(crate) use project::{PLAY, assemble_project_from_model, build_project_model, manifest_gate};
use project::{compile_bundle, compile_project, require_directory};
use provenance::fact_origins;
use run::execute;
use script::{PlayScript, ScriptStep, parse_script, parse_script_with};
pub(crate) use script::{SCRIPT_KEYS, STEP_KEYS};

/// Return the authored node ids named by a validated play script. Parsing
/// through the normal loader is important here: included step files are part
/// of the script's typed view and must contribute the same references.
pub(crate) fn static_context_references(path: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read play script {}: {error}", path.display()))?;
    let script = parse_script(&text, path)?;
    let script::PlayScript {
        surfaces,
        save,
        steps,
        step_expects,
        expect,
        ..
    } = script;
    let mut refs = BTreeSet::new();
    refs.extend(save.visited);
    refs.extend(save.presented_user);
    refs.extend(save.presented_run);
    refs.extend(save.quests.into_iter().map(|(id, _)| id));
    refs.extend(save.entries_run);
    refs.extend(save.entries_user);
    refs.extend(surfaces.visited);
    refs.extend(surfaces.accepts);
    for step in steps {
        match step.action {
            script::StepAction::Occasion { writes, .. } => {
                if let Some(writes) = writes {
                    refs.extend(writes.accept);
                }
            }
            script::StepAction::NewRun(writes)
            | script::StepAction::Engine(writes)
            | script::StepAction::Advance { writes, .. } => refs.extend(writes.accept),
            script::StepAction::Event(_) | script::StepAction::End => {}
        }
        if let Some(expect) = step_expects
            .iter()
            .find(|(n, _, _)| *n == step.n)
            .map(|(_, _, expect)| expect)
        {
            collect_expect_context_references(expect, &mut refs);
        }
    }
    if let Some(expect) = expect.as_ref() {
        collect_expect_context_references(expect, &mut refs);
    }
    Ok(refs.into_iter().collect())
}

fn collect_expect_context_references(value: &yaml_serde::Value, refs: &mut BTreeSet<String>) {
    let Some(map) = value.as_mapping() else {
        return;
    };
    for (key, value) in map {
        let Some(key) = key.as_str() else { continue };
        match key {
            "winner" => {
                if let Some(id) = value.as_str() {
                    refs.insert(id.to_string());
                }
            }
            "offered" | "notOffered" => {
                if let Some(ids) = value.as_sequence() {
                    refs.extend(ids.iter().filter_map(|id| id.as_str().map(str::to_string)));
                }
            }
            "presented" => match value {
                yaml_serde::Value::Sequence(ids) => {
                    refs.extend(ids.iter().filter_map(|id| id.as_str().map(str::to_string)));
                }
                yaml_serde::Value::Mapping(occasions) => {
                    for ids in occasions.values() {
                        if let Some(ids) = ids.as_sequence() {
                            refs.extend(
                                ids.iter().filter_map(|id| id.as_str().map(str::to_string)),
                            );
                        }
                    }
                }
                _ => {}
            },
            "quests" => {
                if let Some(quests) = value.as_mapping() {
                    refs.extend(
                        quests
                            .keys()
                            .filter_map(|id| id.as_str().map(str::to_string)),
                    );
                }
            }
            _ => {}
        }
    }
}

// ===========================================================================
// CLI entry point.
// ===========================================================================

/// A script parsed, its project compiled, its steps planned and its save
/// seeded — everything before the walk.
struct Loaded {
    script: PlayScript,
    project: ExecProject,
    plan: Vec<Step>,
    world: World,
}
/// The play driver for `script`. Its top-level `bridges:` writes were
/// resolved by [`plan_script`] (the calendar's replay checks them itself).
fn driver_for(
    project: &ExecProject,
    script: &PlayScript,
    observer: Option<SessionEvalObserver>,
) -> PlayDriverState {
    let bridges = BridgeQueues {
        step: Default::default(),
        top: bridge_queues(project, "top level", &script.bridges)
            .expect("the top-level bridge writes were resolved before the walk"),
    };
    PlayDriverState::for_project(project, script.choose.clone(), bridges).with_observer(observer)
}

/// Why a play script does not load or plan: every usage error, one per line.
#[derive(Debug)]
pub(crate) struct ScriptError {
    /// The failure's kind, when the file cannot be read.
    unread: Option<std::io::ErrorKind>,
    message: String,
}

impl From<String> for ScriptError {
    fn from(message: String) -> Self {
        ScriptError {
            unread: None,
            message,
        }
    }
}

/// Why a play did not load.
enum LoadError {
    /// The script does not load or plan.
    Script(ScriptError),
    /// The project has no compiled form.
    Project(Stop),
}

/// Load a play.
fn load(
    dir: &Path,
    script_path: &Path,
    no_derive: bool,
    matrix: &crate::EngineMatrix,
    build: &Build,
) -> Result<Loaded, LoadError> {
    let script = load_script(script_path).map_err(LoadError::Script)?;
    play_directory(dir).map_err(LoadError::Project)?;
    let (project, needles) = compile_project(
        &lute_model::ModelMemo::default(),
        dir,
        project::PLAY,
        matrix,
        build,
    )
    .map_err(LoadError::Project)?;
    let (plan, world) = plan_script(&project, &needles, &script, script_path, no_derive)
        .map_err(|message| LoadError::Script(message.into()))?;
    Ok(Loaded {
        script,
        project,
        plan,
        world,
    })
}

/// `dir` as a project `lute play` can compile.
fn play_directory(dir: &Path) -> Result<(), Stop> {
    require_directory(dir)
        .map_err(|message| Stop::Refused(CliError::not_a_directory(dir, play_human(&message))))
}

fn play_human(message: &str) -> String {
    message
        .lines()
        .map(|line| format!("lute play: {}", lute_core_span::plain_message(line)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn play_script_failure(script_path: &Path, error: ScriptError) -> ExitCode {
    let human = play_human(&error.message);
    let error = match error.unread {
        Some(kind) => CliError::io(script_path, kind, human),
        None => CliError::input(script_path, human),
    };
    envelope::fail(error)
}

/// Read and parse a play script; `Err` is why it cannot be.
fn load_script(script_path: &Path) -> Result<PlayScript, ScriptError> {
    let text = std::fs::read_to_string(script_path).map_err(|e| {
        let kind = e.kind();
        let e = lute_manifest::io_reason(&e);
        ScriptError {
            unread: Some(kind),
            message: format!("cannot read play script {}: {e}", script_path.display()),
        }
    })?;
    Ok(parse_script(&text, script_path)?)
}

/// Write the conditions dump of `driver`'s walk to `path`: a header now and a
/// line per evaluation. `Ok` holds why a line of the walk could not be
/// written, once one could not.
fn install_condition_dump(
    project: &ExecProject,
    driver: &mut PlayDriverState,
    path: &Path,
) -> Result<Rc<OnceCell<std::io::Error>>, CliError> {
    let file = std::fs::File::create(path).map_err(|e| {
        CliError::output(
            path,
            format!(
                "lute play: cannot create conditions-output file {}: {e}",
                path.display()
            ),
        )
    })?;
    let file = Rc::new(RefCell::new(file));
    let mut env = project
        .eval_json
        .get("celEnv")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let roots: BTreeSet<String> = project
        .state_table
        .keys()
        .filter_map(|path| path.split('.').next())
        .map(str::to_string)
        .chain(
            ["prev", "occasion", "clock", "entry"]
                .into_iter()
                .map(str::to_string),
        )
        .collect();
    if let Json::Object(map) = &mut env {
        let variables = map.entry("variables").or_insert_with(|| json!([]));
        if let Json::Array(variables) = variables {
            for root in roots {
                if !variables
                    .iter()
                    .any(|v| v.get("name").and_then(Json::as_str) == Some(&root))
                {
                    variables.push(json!({"name": root, "type": "map(string, dyn)"}));
                }
            }
        }
    }
    if let Ok(mut f) = file.try_borrow_mut() {
        serde_json::to_writer(&mut *f, &json!({"kind": "env", "env": env}))
            .map_err(std::io::Error::from)
            .and_then(|()| writeln!(f))
            .map_err(|e| {
                CliError::output(
                    path,
                    format!("lute play: cannot write conditions-output header: {e}"),
                )
            })?;
    }
    let defaults: std::collections::BTreeMap<String, lute_runtime::Value> = project
        .state_table
        .iter()
        .filter_map(|(path, entry)| {
            entry
                .get("default")
                .and_then(json_to_value)
                .map(|v| (path.clone(), v))
        })
        .collect();
    let exprs = crate::runner::ExprIndex::new(project.artifacts.values());
    let lost = Rc::new(OnceCell::new());
    let failed = Rc::clone(&lost);
    let observer: SessionEvalObserver = Rc::new(move |raw, value, _atoms, snapshot| {
        // A dump that lost a line is not written further.
        if failed.get().is_some() {
            return;
        }
        let condition = exprs.get(raw);
        let expr = condition.map_or(Json::Null, |condition| condition.expr.clone());
        let no_relations = BTreeSet::new();
        let (relations, needs_visited) = condition.map_or((&no_relations, false), |condition| {
            (&condition.relations, condition.needs_visited)
        });
        let paths: BTreeSet<String> = snapshot.reads.iter().map(|(p, _)| p.clone()).collect();
        // Only paths `activation_json_paths` can emit: cloning the whole state
        // and every default per evaluation dominated large dumps.
        let wanted = |path: &str| crate::runner::path_wanted(&paths, path);
        let mut dump_state: std::collections::BTreeMap<String, lute_runtime::Value> = snapshot
            .state
            .iter()
            .filter(|(path, _)| wanted(path))
            .map(|(path, value)| (path.clone(), value.clone()))
            .collect();
        for (path, read) in snapshot.reads {
            if let lute_runtime::Read::Value(value) = read {
                dump_state.insert(path.clone(), value.clone());
            }
        }
        for (id, status) in snapshot.quest_status {
            let path = format!("quest.{id}.state");
            if wanted(&path) {
                dump_state.insert(path, lute_runtime::Value::Str(status.clone()));
            }
        }
        if let Some(target) = snapshot.occasion_target {
            dump_state.insert(
                "occasion.target".to_string(),
                lute_runtime::Value::Str(target.to_string()),
            );
        }
        for (path, default) in &defaults {
            if !dump_state.contains_key(path) && wanted(path) {
                dump_state.insert(path.clone(), default.clone());
            }
        }
        let mut line = json!({
            "cel": raw,
            "expr": expr,
            "activation": crate::runner::activation_json_paths(&dump_state, snapshot.state_types, &paths),
            "facts": crate::runner::condition_facts(snapshot.facts, relations),
            "result": crate::runner::typed_value(value),
        });
        if needs_visited {
            line["visited"] = snapshot.visited.iter().cloned().collect::<Vec<_>>().into();
        }
        // One write per line: the dump file is unbuffered, and serializing
        // straight into it issues a syscall per JSON token.
        if let (Ok(mut f), Ok(mut bytes)) = (file.try_borrow_mut(), serde_json::to_vec(&line)) {
            bytes.push(b'\n');
            if let Err(e) = f.write_all(&bytes) {
                let _ = failed.set(e);
            }
        }
    });
    driver.set_observer(Some(observer));
    Ok(lost)
}

/// `lute play --events` (spec 0.38.0 §10.2): the script through the public
/// runtime, as JSON Lines on stdout.
fn run_play_events(dir: &Path, script_path: &Path, no_derive: bool, build: &Build) -> ExitCode {
    let run = match events::script_run_with(dir, script_path, no_derive, build) {
        Ok(run) => run,
        // Each stop answers as `lute play`'s does.
        Err(events::NoRun::Script(error)) => return play_script_failure(script_path, error),
        Err(events::NoRun::Project(stop)) => return stop.answer(),
        Err(events::NoRun::Runtime(rejected)) => {
            return envelope::fail(CliError::new(
                ErrorCode::PlayFailed,
                format!("lute play: {}: {}", rejected.code, rejected.message),
            ));
        }
    };
    let (out, code, message) = events::run_events(&run);
    let outcome = match code {
        0 => Outcome::Success,
        3 => Outcome::Incomplete,
        _ => Outcome::Failed,
    };
    let exit = envelope::emit_text(&out, outcome);
    if let Some(message) = message {
        eprintln!("lute play: {message}");
    }
    exit
}

/// `lute play`'s flags (0.48.0 §3.12), resolved by the dispatcher.
pub struct PlayOptions<'a> {
    pub dir: &'a Path,
    pub script: &'a Path,
    pub engine: Option<&'a Path>,
    pub events: bool,
    pub json: bool,
    pub no_derive: bool,
    /// `--derivation <FACT>`: the facts whose derivation to print.
    pub derivation: &'a [String],
    pub ir: bool,
    pub quiet: bool,
    pub conditions_output: Option<&'a Path>,
    pub build: Build<'a>,
}

/// See [`crate::Command::Play`].
pub fn run_play(options: &PlayOptions) -> ExitCode {
    let PlayOptions {
        dir,
        script: script_path,
        engine,
        events,
        json,
        no_derive,
        derivation: explain,
        ir,
        quiet,
        conditions_output: dump_conditions,
        build,
    } = options;
    let (dir, script_path, engine, events, json, no_derive, explain, ir, quiet, dump_conditions) = (
        *dir,
        *script_path,
        *engine,
        *events,
        *json,
        *no_derive,
        *explain,
        *ir,
        *quiet,
        *dump_conditions,
    );
    if events {
        if json || ir || !explain.is_empty() || dump_conditions.is_some() {
            return envelope::fail(CliError::conflict(
                "--events",
                "lute play: --events prints the runtime stream; it cannot be combined with \
                 --json, --ir, --derivation or --conditions-output",
            ));
        }
        return run_play_events(dir, script_path, no_derive, build);
    }
    let matrix = match crate::EngineMatrix::load(engine) {
        Ok(m) => m,
        Err(crate::engine_matrix::EngineMatrixError::Io {
            path,
            kind,
            message,
        }) => {
            return envelope::fail(CliError::io(&path, kind, format!("lute play: {message}")));
        }
        Err(crate::engine_matrix::EngineMatrixError::Input { path, message }) => {
            return envelope::fail(CliError::input(&path, format!("lute play: {message}")));
        }
    };
    let Loaded {
        script,
        project,
        plan,
        world,
    } = match load(dir, script_path, no_derive, &matrix, build) {
        Ok(l) => l,
        Err(LoadError::Script(error)) => return play_script_failure(script_path, error),
        Err(LoadError::Project(stop)) => return stop.answer(),
    };
    // Judged before the conditions dump is created: a refusal writes nothing.
    let goals = match crate::explain::parse_goals(explain) {
        Ok(goals) => goals,
        Err(e) => {
            let message = format!(
                "lute play: --derivation: {}",
                lute_core_span::plain_message(&e)
            );
            // The parser's message repeats the atom (§4.2).
            let shown = envelope::shown(
                &message,
                "lute play: --derivation takes a ground atom such as `rel(a, b)` \
                 (variables and `_` are not allowed)",
            );
            return envelope::fail(CliError::usage(shown).with_argument("--derivation"));
        }
    };
    let mut driver = driver_for(&project, &script, None);
    // A dump that cannot be created or written fails the play, which still
    // walks: its transcript is the report.
    let dump =
        dump_conditions.map(|path| (path, install_condition_dump(&project, &mut driver, path)));
    let initial_facts = if goals.is_empty() {
        lute_runtime::datalog::Facts::default()
    } else {
        world.facts.clone()
    };
    let play = execute(
        &script,
        &plan,
        Session::resume(&project, world, &mut driver),
    );
    let mut failure = None;
    let mut unwritten = false;
    if let Some((path, installed)) = dump {
        let error = match installed {
            Ok(lost) => lost.get().map(|e| {
                CliError::output(
                    path,
                    format!(
                        "lute play: cannot write conditions-output file {}: {e}",
                        path.display()
                    ),
                )
            }),
            Err(error) => Some(error),
        };
        if let Some(error) = error {
            envelope::write_failed(&mut failure, error);
            unwritten = true;
        }
    }
    // Expectations judge the presented content (`said`); `--ir` changes
    // only what is printed.
    let explained = (!goals.is_empty()).then(|| {
        let w = &play.world;
        let kinds = lute_runtime::datalog::closed_kinds(&project.kinds);
        let origins = fact_origins(&play, &initial_facts);
        crate::explain::render(
            &project.rules,
            kinds,
            &project.seed_facts,
            &origins,
            &w.state,
            &w.facts,
            &goals,
        )
    });
    let outcome = play_outcome(&project, &play);
    let misses = judge(&script, &outcome);
    let result = match &play.outcome {
        _ if unwritten => Outcome::Failed,
        Err(PlayHalt::Incomplete(_)) if misses.is_empty() => Outcome::Incomplete,
        Err(_) => Outcome::Failed,
        Ok(_) => Outcome::passed(misses.is_empty()),
    };
    if json {
        let mut v = render_json(&play);
        if let Json::Object(root) = &mut v {
            if script.has_expect() {
                root.insert(
                    "expect".into(),
                    json!({
                        "evidence": "witnessed",
                        "script": script_path.display().to_string(),
                        "misses": misses.iter().map(ExpectMiss::to_json).collect::<Vec<_>>()
                    }),
                );
            }
            if let Some((_, j)) = explained {
                root.insert("explain".into(), j);
            }
        }
        return envelope::emit_report_failing(&outputs::PLAY, result, failure, &v);
    }
    let mut text = render_human(
        &project,
        &play,
        View {
            ir,
            quiet,
            ended_game: false,
        },
    );
    if let Some((h, _)) = &explained {
        text.push_str(h);
        if !h.ends_with('\n') {
            text.push('\n');
        }
    }
    if script.has_expect() {
        if misses.is_empty() {
            text.push_str(&format!("── expect: every expectation held {RULE}\n"));
        } else {
            text.push_str(&format!("── expect: {} missed {RULE}\n", misses.len()));
            for m in &misses {
                text.push_str(&format!("  ✗ {m}\n"));
            }
        }
    }
    envelope::emit_text(&text, result)
}

#[derive(Clone, Debug)]
pub(crate) struct PlayedArm {
    pub(crate) document: String,
    pub(crate) position: String,
    pub(crate) result: String,
    pub(crate) label: String,
    pub(crate) total: usize,
}

pub(crate) struct PlayTestRun {
    pub misses: Vec<ExpectMiss>,
    /// `complete | incomplete | error`.
    pub exit: &'static str,
    /// How the play ended: `complete | terminal | incomplete | error`.
    pub end: &'static str,
    /// Project-relative (forward-slash) source paths of every document a
    /// presentation came from — `--coverage`'s numerator.
    pub presented_docs: BTreeSet<String>,
    pub presented: BTreeSet<(String, String)>,
    pub choices: Vec<PlayedChoice>,
    pub arms: Vec<PlayedArm>,
    pub notes: Vec<String>,
    /// Quest ids that transition to complete during a step, excluding quests
    /// already complete in the initial saved state.
    pub completed_quests: BTreeSet<String>,
}

/// A project compiled once for every play of one `lute test` run (T2-1):
/// `Err` is why no play can run over it — that it is no directory, or that it
/// does not compile (the compile gate's diagnostics are already printed).
#[derive(Debug)]
pub(crate) struct PlayProject(
    Result<
        (
            ExecProject,
            lute_trace::exec::record::NeedleVocab,
            project::CoverageMaps,
        ),
        String,
    >,
);

impl PlayProject {
    /// Compile the project at `dir` for play ([`compile_project`]).
    pub(crate) fn compile(dir: &Path, build: &Build) -> Self {
        Self::compile_in(&lute_model::ModelMemo::default(), dir, build)
    }

    /// [`PlayProject::compile`] over `memo`'s model of the project.
    pub(crate) fn compile_in(memo: &lute_model::ModelMemo, dir: &Path, build: &Build) -> Self {
        const NOT_COMPILED: &str = "the project does not compile (diagnostics above)";
        PlayProject(require_directory(dir).and_then(|()| {
            compile_bundle(
                memo,
                dir,
                project::TEST,
                &crate::EngineMatrix::reference(),
                build,
            )
            .and_then(project::PlayBundle::load_with_coverage)
            .map_err(|stop| {
                stop.print();
                NOT_COMPILED.to_string()
            })
        }))
    }
    pub(crate) fn coverage_maps(&self) -> Option<&project::CoverageMaps> {
        self.0.as_ref().ok().map(|(_, _, maps)| maps)
    }

    /// Why no play can run over it, if it did not compile.
    pub(crate) fn error(&self) -> Option<&str> {
        self.0.as_ref().err().map(String::as_str)
    }
}

/// Run `script` over the compiled `project` in process for `lute test`.
/// `Err` is a usage or compile failure.
pub(crate) fn run_play_for_test(
    project: &PlayProject,
    script: &Path,
    derive: bool,
) -> Result<PlayTestRun, String> {
    run_play_for_test_inner(project, script, derive)
}

fn run_play_for_test_inner(
    project: &PlayProject,
    script: &Path,
    derive: bool,
) -> Result<PlayTestRun, String> {
    let script_path = script;
    let script = load_script(script_path).map_err(|e| e.message)?;
    let (p, needles, _) = project.0.as_ref().map_err(String::clone)?;
    let (plan, world) = plan_script(p, needles, &script, script_path, !derive)?;
    let mut driver = driver_for(p, &script, None);
    let play = execute(&script, &plan, Session::resume(p, world, &mut driver));
    let outcome = play_outcome(p, &play);
    let misses = judge(&script, &outcome);
    // A presented beat — an `occasion:` step's, or one the occasion an
    // `advance:` step's clock raised — and a quest document whose lifecycle
    // transitioned or whose handlers played during the play.
    let mut beats: Vec<&Presented> = Vec::new();
    for s in &play.steps {
        if let Some(StepBody::Occasion { presented, .. }) = s.body.occasion() {
            for pr in presented {
                collect_presented(pr, &mut beats);
            }
        }
        for played in s.body.days_played() {
            if let Played::Beat(pr) = played {
                collect_presented(pr, &mut beats);
            }
        }
    }
    let quests: Vec<(&str, &[Json])> = play
        .start
        .iter()
        .chain(
            play.steps
                .iter()
                .flat_map(|s| s.body.settled().chain(&s.quests)),
        )
        .map(|q| (q.document.as_str(), q.transcript.as_slice()))
        .chain(play.steps.iter().flat_map(|s| {
            s.body
                .days_played()
                .into_iter()
                .filter_map(|played| match played {
                    Played::Quest(q) => Some((q.document.as_str(), q.transcript.as_slice())),
                    Played::Beat(_) => None,
                })
        }))
        .collect();
    let presented_docs = beats
        .iter()
        .map(|pr| pr.document.clone())
        .chain(quests.iter().map(|(doc, _)| doc.to_string()))
        .collect();
    let presented = beats
        .iter()
        .map(|pr| (pr.document.clone(), pr.id.clone()))
        .collect();
    let mut choices = Vec::new();
    for (document, transcript) in beats
        .iter()
        .map(|pr| (pr.document.as_str(), pr.transcript.as_slice()))
        .chain(quests.iter().copied())
    {
        played_choices(p, document, transcript, &mut choices);
    }
    let mut arms = Vec::new();
    for (document, record) in &driver.records {
        collect_arms(p, document, std::slice::from_ref(record), &mut arms);
    }
    let initial_complete: BTreeSet<String> = play
        .start
        .iter()
        .flat_map(|q| completed_quests(q.transcript.as_slice()))
        .collect();
    let completed_quests: BTreeSet<String> = quests
        .iter()
        .flat_map(|(_, transcript)| completed_quests(transcript))
        .filter(|id| !initial_complete.contains(id))
        .collect();
    Ok(PlayTestRun {
        misses,
        // The exit class of how the play ended: a terminal ending completed.
        exit: match outcome.ended {
            "terminal" => "complete",
            ended => ended,
        },
        end: outcome.ended,
        presented_docs,
        presented,
        choices,
        arms,
        notes: play
            .outcome
            .as_ref()
            .err()
            .map(|h| h.message().to_string())
            .into_iter()
            .collect(),
        completed_quests,
    })
}
fn collect_arms(p: &ExecProject, document: &str, transcript: &[Json], out: &mut Vec<PlayedArm>) {
    for record in transcript {
        let kind = record.get("kind").and_then(Json::as_str);
        if kind != Some("match") && kind != Some("guard") {
            continue;
        }
        let (Some(position), Some(result)) = (
            record.get("position").and_then(Json::as_str),
            record.get("result").and_then(Json::as_str),
        ) else {
            continue;
        };
        let command = p
            .artifacts
            .get(document)
            .and_then(|a| a.get("commands"))
            .and_then(Json::as_array)
            .and_then(|commands| {
                commands.iter().find(|c| {
                    c.get("kind").and_then(Json::as_str) == Some("match")
                        && c.get("position").and_then(Json::as_str) == Some(position)
                })
            });
        let Some(command) = command else {
            continue;
        };
        let label = command
            .pointer("/subject/cel")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string();
        let total = command
            .get("arms")
            .and_then(Json::as_array)
            .map_or(0, Vec::len)
            + usize::from(command.get("otherwise").is_some());
        out.push(PlayedArm {
            document: document.to_string(),
            position: position.to_string(),
            result: result.to_string(),
            label,
            total,
        });
    }
}

/// The quests a transcript records as complete: a play's settled quest
/// transitions (`{"kind":"quest","quest":…,"state":"complete"}`) and the
/// final `quests` map of a test trace (`{id: "complete"}`).
fn completed_quests(transcript: &[Json]) -> BTreeSet<String> {
    fn walk(value: &Json, out: &mut BTreeSet<String>) {
        match value {
            Json::Object(map) => {
                if map.get("kind").and_then(Json::as_str) == Some("quest")
                    && map.get("state").and_then(Json::as_str) == Some("complete")
                    && let Some(id) = map.get("quest").and_then(Json::as_str)
                {
                    out.insert(id.to_string());
                }
                if let Some(quests) = map.get("quests").and_then(Json::as_object) {
                    for (id, state) in quests {
                        if state.as_str() == Some("complete") {
                            out.insert(id.clone());
                        }
                    }
                }
                for value in map.values() {
                    walk(value, out);
                }
            }
            Json::Array(values) => {
                for value in values {
                    walk(value, out);
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    for value in transcript {
        walk(value, &mut out);
    }
    out
}

fn collect_presented<'a>(beat: &'a Presented, out: &mut Vec<&'a Presented>) {
    out.push(beat);
    for raised in &beat.raised {
        collect_presented(raised, out);
    }
}

/// One presentation a play made, as the differential harness replays it
/// (`crate::differential_test`, docs/design/runtime-unification.md §4.3).
#[cfg(test)]
pub(crate) struct PlayedBeat {
    pub(crate) presented: Presented,
    /// The last presentation of a step that ended holding exclusive relations
    /// together (`StepRecord::exclusive`), which fails the play there.
    pub(crate) step_exclusive: bool,
    /// The play halted at this presentation's step and it is the last one:
    /// [`PlayHalt::exit_label`].
    pub(crate) halted: Option<&'static str>,
}

/// Run the play at `script_path` over the project at `dir` in process and
/// hand back every presentation it made, in order (an `advance:`'s midnight
/// raises before its slot raise). A script without `steps:` is a save — what
/// `lute calendar --script` starts every cell from, read the calendar's way —
/// and presents nothing.
#[cfg(test)]
pub(crate) fn presentations_for_diff(
    project: &ExecProject,
    needles: &lute_trace::exec::record::NeedleVocab,
    script_path: &Path,
) -> Result<Vec<PlayedBeat>, String> {
    let text = std::fs::read_to_string(script_path)
        .map_err(|e| format!("cannot read play script: {}", lute_manifest::io_reason(&e)))?;
    let script = parse_script_with(&text, script_path, false)?;
    if script.steps.is_empty() {
        return Ok(Vec::new());
    }
    let (plan, world) = plan_script(project, needles, &script, script_path, false)?;
    let mut driver = driver_for(project, &script, None);
    let play = execute(&script, &plan, Session::resume(project, world, &mut driver));
    let halt = play.outcome.as_ref().err().map(PlayHalt::exit_label);
    let mut out: Vec<PlayedBeat> = Vec::new();
    let steps = play.steps.len();
    for (i, s) in play.steps.iter().enumerate() {
        let before = out.len();
        let days = s.body.days_played();
        let raised = match s.body.occasion() {
            Some(StepBody::Occasion { presented, .. }) => presented.iter().collect(),
            _ => Vec::new(),
        };
        let beats = days
            .into_iter()
            .filter_map(|p| match p {
                Played::Beat(pr) => Some(pr),
                Played::Quest(_) => None,
            })
            .chain(raised);
        let mut presentations = Vec::new();
        for pr in beats {
            collect_presented(pr, &mut presentations);
        }
        for pr in presentations {
            out.push(PlayedBeat {
                presented: pr.clone(),
                step_exclusive: false,
                halted: None,
            });
        }
        if out.len() > before {
            let last = out.last_mut().expect("pushed above");
            last.step_exclusive = !s.exclusive.is_empty();
            if i + 1 == steps {
                last.halted = halt;
            }
        }
    }
    Ok(out)
}
