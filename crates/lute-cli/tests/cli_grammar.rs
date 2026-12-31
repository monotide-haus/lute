//! 0.48.0 §6 & ATIP L1: the CLI grammar (`docs/design/cli-grammar.md`)
//! enforced over `lute schema --json` and the two checked-in files beside it
//! (`cli-vocabulary.jsonl`, `cli-commands.tsv`); a new command or option cannot
//! drift without a row.
//!
//! Rules (the number is the §6 number):
//! 1. option names are lowercase kebab-case;
//! 2. one option name has one value name and one arity (takes a value,
//!    the value is optional) across commands;
//! 3. every option is in `cli-vocabulary.jsonl` (with its value name) and every
//!    vocabulary entry is used;
//! 4. every placeholder token of a value name is in grammar §5;
//! 5. a valued option's name is not a denylisted verb;
//! 6. each command's options equal its row of `cli-commands.tsv`, and commands
//!    and rows pair up;
//! 7. no short alias but `-o`.
//! 8. every command has at least one enveloped output with a `schemaVersion`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::support;

const BIN: &str = env!("CARGO_BIN_EXE_lute");

fn vocabulary_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/cli-vocabulary/cli-vocabulary.jsonl")
}

fn design_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/design")
}

// ---------------------------------------------------------------------------
// The surface (projected from ATIP 2.0 CLI L1 `lute schema --json`)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Opt {
    name: String,
    short: Option<String>,
    value_name: Option<String>,
    takes_value: bool,
    value_optional: bool,
}

#[derive(Clone, Debug)]
struct Cmd {
    id: String,
    options: Vec<Opt>,
    operands: Vec<String>,
    outputs: Vec<(String, Option<String>)>,
}

impl Cmd {
    fn has(&self, option: &str) -> bool {
        self.options.iter().any(|o| o.name == option)
    }
}

fn camel_to_kebab(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn camel_to_upper_snake(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(ch.to_ascii_uppercase());
    }
    out
}

fn lute_schema(args: &[&str]) -> Value {
    let out = Command::new(BIN)
        .arg("schema")
        .args(args)
        .arg("--json")
        .output()
        .expect("run lute schema");
    assert!(out.status.success(), "lute schema {args:?} failed");
    support::data(&out)
}

fn surface_from_binary() -> Vec<Cmd> {
    let tree = lute_schema(&[]);
    let shared: BTreeMap<String, Value> = tree["arguments"]
        .as_array()
        .expect("tree.arguments")
        .iter()
        .map(|a| (a["name"].as_str().unwrap().to_string(), a.clone()))
        .collect();

    let mut op_ids: Vec<String> = tree["operations"]
        .as_array()
        .expect("tree.operations")
        .iter()
        .map(|o| o["operation"].as_str().unwrap().to_string())
        .filter(|op| !op.contains('.'))
        .collect();
    for col in tree["collections"].as_array().expect("tree.collections") {
        let name = col["collection"].as_str().unwrap();
        let col_doc = lute_schema(&["--collection", name]);
        for op in col_doc["operations"].as_array().expect("col.operations") {
            op_ids.push(op["operation"].as_str().unwrap().to_string());
        }
    }
    op_ids.sort();

    let mut out = Vec::with_capacity(op_ids.len());
    for op_id in op_ids {
        let doc = lute_schema(&[&op_id]);
        let mut options = vec![
            Opt {
                name: "--json".into(),
                short: None,
                value_name: None,
                takes_value: false,
                value_optional: false,
            },
            Opt {
                name: "--input".into(),
                short: None,
                value_name: Some("JSON|FILE|-".into()),
                takes_value: true,
                value_optional: false,
            },
        ];
        let mut operands = Vec::new();
        for raw in doc["arguments"].as_array().map_or(&[][..], Vec::as_slice) {
            let arg = match raw {
                Value::String(name) => &shared[name],
                obj => obj,
            };
            let arg_name = arg["name"].as_str().unwrap();
            let takes_value = arg["valueType"].as_str() != Some("boolean");
            let value_name = arg["cli"]["valueName"]
                .as_str()
                .map(str::to_string)
                .or_else(|| takes_value.then(|| camel_to_upper_snake(arg_name)));
            if arg["cli"]["position"].is_number() {
                if let Some(vn) = value_name {
                    operands.push(vn);
                }
                continue;
            }
            let name = format!("--{}", camel_to_kebab(arg_name));
            let short = arg["cli"]["short"].as_str().map(|s| format!("-{s}"));
            options.push(Opt {
                name,
                short,
                value_name: takes_value.then_some(value_name).flatten(),
                takes_value,
                value_optional: false,
            });
        }
        let outputs = doc["outputs"]
            .as_array()
            .expect("op.outputs")
            .iter()
            .map(|o| {
                (
                    o["kind"].as_str().unwrap_or("report").to_string(),
                    o["schemaRef"]
                        .as_str()
                        .map(|_| o["schemaVersion"].as_str().unwrap_or("1.0").to_string()),
                )
            })
            .collect();
        out.push(Cmd {
            id: op_id.replace('.', " "),
            options,
            operands,
            outputs,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// The checked-in files
// ---------------------------------------------------------------------------

/// `cli-vocabulary.jsonl`: `--<id> -> (valueName or "-", concept)`.
fn vocabulary(path: &Path) -> (BTreeMap<String, (String, String)>, Vec<String>) {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut rows = BTreeMap::new();
    let mut malformed = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parsed: Result<Value, _> = serde_json::from_str(line);
        let Ok(obj) = parsed else {
            malformed.push(format!("line {}: invalid JSON", idx + 1));
            continue;
        };
        let Some(id) = obj.get("id").and_then(Value::as_str) else {
            malformed.push(format!("line {}: missing id", idx + 1));
            continue;
        };
        let Some(concept) = obj
            .get("concept")
            .and_then(Value::as_str)
            .filter(|c| !c.trim().is_empty())
        else {
            malformed.push(format!("line {}: missing concept for `{id}`", idx + 1));
            continue;
        };
        let value = obj
            .get("valueName")
            .and_then(Value::as_str)
            .unwrap_or("-")
            .to_string();
        let option = format!("--{id}");
        if rows
            .insert(option.clone(), (value, concept.to_string()))
            .is_some()
        {
            malformed.push(format!("duplicate vocabulary row `{option}`"));
        }
    }
    (rows, malformed)
}

/// Data rows of a TSV: `#` comment lines, blank lines and the header row are skipped.
fn tsv_rows(path: &Path) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .skip(1)
        .map(|l| l.split('\t').map(str::to_string).collect())
        .collect()
}

/// `command id -> [project, providers, permission-profile, json, gate]`.
fn command_rows(path: &Path) -> (BTreeMap<String, [String; 5]>, Vec<String>) {
    let mut rows = BTreeMap::new();
    let mut malformed = Vec::new();
    for row in tsv_rows(path) {
        match row.as_slice() {
            [id, a, b, c, d, e] => {
                if rows
                    .insert(
                        id.clone(),
                        [a.clone(), b.clone(), c.clone(), d.clone(), e.clone()],
                    )
                    .is_some()
                {
                    malformed.push(format!("duplicate command row `{id}`"));
                }
            }
            other => malformed.push(format!("malformed command row {other:?}")),
        }
    }
    (rows, malformed)
}

/// The uppercase placeholder words grammar §5 allows: every `<WORD>` between
/// the `## 5.` and `## 6.` headings, so the list lives in one place.
fn grammar_placeholders() -> BTreeSet<String> {
    let text = std::fs::read_to_string(design_dir().join("cli-grammar.md")).expect("grammar");
    let start = text.find("\n## 5. ").expect("grammar §5");
    let section = &text[start + 1..];
    let end = section[3..].find("\n## ").map_or(section.len(), |i| i + 3);
    let section = &section[..end];
    let mut words = BTreeSet::new();
    let mut rest = section;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else { break };
        let word = &after[..close];
        if !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b == b'_' || b == b'-' || b == b'|')
        {
            words.insert(word.to_string());
        }
        rest = &after[close + 1..];
    }
    words
}

// ---------------------------------------------------------------------------
// The rules
// ---------------------------------------------------------------------------

const DENYLIST: &[&str] = &["choose", "accept", "run", "explain", "out"];

/// ATIP's built-in `schema` command uses these three standard placeholders.
const ATIP_SCHEMA_PLACEHOLDERS: &[&str] = &["COLLECTION", "OPERATION", "TASK"];

fn is_kebab(name: &str) -> bool {
    let Some(body) = name.strip_prefix("--") else {
        return false;
    };
    !body.is_empty()
        && body.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
        && body.as_bytes()[0].is_ascii_lowercase()
}

fn tokens(value_name: &str) -> Vec<String> {
    value_name
        .split(['=', ':', '.', ',', '@', '[', ']', '…'])
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn placeholder_allowed(cmd_id: &str, token: &str, placeholders: &BTreeSet<String>) -> bool {
    placeholders.contains(token)
        || (cmd_id == "schema" && ATIP_SCHEMA_PLACEHOLDERS.contains(&token))
}

/// `(rule, message)` for every violation on `surface`.
fn violations(
    surface: &[Cmd],
    vocab: &BTreeMap<String, (String, String)>,
    vocab_problems: &[String],
    rows: &BTreeMap<String, [String; 5]>,
    row_problems: &[String],
    placeholders: &BTreeSet<String>,
) -> Vec<(u8, String)> {
    let mut out: Vec<(u8, String)> = Vec::new();
    let mut value_names: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut arities: BTreeMap<&str, BTreeSet<(bool, bool)>> = BTreeMap::new();
    let mut used: BTreeSet<&str> = BTreeSet::new();

    for cmd in surface {
        for opt in &cmd.options {
            let name = opt.name.as_str();
            // 7: short aliases.
            let single_dash = name.starts_with('-') && !name.starts_with("--");
            if single_dash && name != "-o" {
                out.push((7, format!("{}: short option `{name}`", cmd.id)));
            }
            if let Some(short) = &opt.short
                && short != "-o"
            {
                out.push((7, format!("{}: `{name}` has short alias `{short}`", cmd.id)));
            }
            if single_dash {
                continue;
            }
            // 1: kebab-case.
            if !is_kebab(name) {
                out.push((1, format!("{}: option `{name}` is not kebab-case", cmd.id)));
            }
            used.insert(name);
            // 2: one value name and one arity per option name.
            value_names
                .entry(name)
                .or_default()
                .insert(opt.value_name.clone().unwrap_or_else(|| "-".into()));
            arities
                .entry(name)
                .or_default()
                .insert((opt.takes_value, opt.takes_value && opt.value_optional));
            // 4: placeholders.
            if let Some(value) = &opt.value_name {
                for token in tokens(value) {
                    if !placeholder_allowed(&cmd.id, &token, placeholders) {
                        out.push((
                            4,
                            format!(
                                "{}: `{name}` value name `{value}` uses `{token}` outside grammar §5",
                                cmd.id
                            ),
                        ));
                    }
                }
            }
            // 5: denylisted verbs on valued options.
            if opt.takes_value {
                let bare = &name[2..];
                if DENYLIST.contains(&bare) || bare.starts_with("dump-") {
                    out.push((5, format!("{}: valued option `{name}` is a verb", cmd.id)));
                }
            }
        }
        for operand in &cmd.operands {
            for token in tokens(operand) {
                if !placeholder_allowed(&cmd.id, &token, placeholders) {
                    out.push((
                        4,
                        format!(
                            "{}: operand `{operand}` uses `{token}` outside grammar §5",
                            cmd.id
                        ),
                    ));
                }
            }
        }
    }

    for (name, names) in &value_names {
        if names.len() > 1 {
            out.push((2, format!("`{name}` has several value names: {names:?}")));
        }
    }
    for (name, set) in &arities {
        if set.len() > 1 {
            out.push((2, format!("`{name}` has several arities: {set:?}")));
        }
    }

    // 3: the vocabulary.
    for problem in vocab_problems {
        out.push((3, problem.clone()));
    }
    for name in &used {
        match vocab.get(*name) {
            None => out.push((3, format!("`{name}` is not in cli-vocabulary.jsonl"))),
            Some((value, _)) => {
                let actual: BTreeSet<&String> = value_names[name].iter().collect();
                if !actual.iter().any(|a| *a == value) {
                    out.push((
                        3,
                        format!("`{name}`: vocabulary says `{value}`, the surface says {actual:?}"),
                    ));
                }
            }
        }
    }
    for name in vocab.keys() {
        if !used.contains(name.as_str()) {
            out.push((3, format!("vocabulary row `{name}` is unused")));
        }
    }

    // 6 and 8: the commands file.
    for problem in row_problems {
        out.push((6, problem.clone()));
    }
    let yes = |b: bool| if b { "yes" } else { "no" };
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for cmd in surface {
        seen.insert(cmd.id.as_str());
        let Some(row) = rows.get(&cmd.id) else {
            out.push((
                6,
                format!("command `{}` has no row in cli-commands.tsv", cmd.id),
            ));
            continue;
        };
        let json = if cmd.has("--json") { "yes" } else { "exempt" };
        let gate = cmd.has("--deny") && cmd.has("--deny-warnings");
        let partial = cmd.has("--deny") != cmd.has("--deny-warnings");
        let actual = [
            yes(cmd.has("--project")),
            yes(cmd.has("--providers")),
            yes(cmd.has("--permission-profile")),
            json,
            yes(gate),
        ];
        for ((column, want), got) in [
            "--project",
            "--providers",
            "--permission-profile",
            "--json",
            "gate",
        ]
        .iter()
        .zip(row.iter())
        .zip(actual)
        {
            if want != got {
                out.push((
                    6,
                    format!(
                        "{}: {column} is `{got}` on the surface, `{want}` in cli-commands.tsv",
                        cmd.id
                    ),
                ));
            }
        }
        if partial {
            out.push((
                6,
                format!("{}: only one of --deny / --deny-warnings", cmd.id),
            ));
        }
        // 8: every command declares at least one versioned output.
        if cmd.outputs.is_empty() {
            out.push((8, format!("{}: has no outputs in schema", cmd.id)));
        }
        for (kind, version) in &cmd.outputs {
            if version.is_none() {
                out.push((8, format!("{}: {kind} output has no schemaVersion", cmd.id)));
            }
        }
    }
    for id in rows.keys() {
        if !seen.contains(id.as_str()) {
            out.push((
                6,
                format!("row `{id}` of cli-commands.tsv matches no command"),
            ));
        }
    }
    out
}

fn check(surface: &[Cmd]) -> Vec<(u8, String)> {
    let (vocab, vocab_problems) = vocabulary(&vocabulary_path());
    let (rows, row_problems) = command_rows(&design_dir().join("cli-commands.tsv"));
    violations(
        surface,
        &vocab,
        &vocab_problems,
        &rows,
        &row_problems,
        &grammar_placeholders(),
    )
}

fn counts(found: &[(u8, String)]) -> BTreeMap<u8, usize> {
    let mut counts = BTreeMap::new();
    for (rule, _) in found {
        *counts.entry(*rule).or_insert(0) += 1;
    }
    counts
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn the_cli_surface_obeys_the_grammar() {
    let found = check(&surface_from_binary());
    assert!(
        found.is_empty(),
        "grammar violations by rule {:?}:\n{}",
        counts(&found),
        found
            .iter()
            .map(|(rule, message)| format!("  rule {rule}: {message}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn the_binary_lists_every_command_the_files_describe() {
    let surface = surface_from_binary();
    let ids: BTreeSet<&str> = surface.iter().map(|c| c.id.as_str()).collect();
    for id in [
        "check",
        "compile",
        "explain",
        "tag",
        "fix",
        "fmt",
        "init",
        "new scene",
        "new quest",
        "new lore",
        "new schema",
        "loc import",
        "catalog refresh",
        "scenario graph",
        "scenario reach",
        "schema",
    ] {
        assert!(ids.contains(id), "lute schema lists `{id}`");
    }
    assert!(!ids.contains("check-project") && !ids.contains("compile-stream"));
}

/// The vocabulary is exactly the options of the surface — no stale rows.
#[test]
fn the_vocabulary_rows_are_the_surface_options() {
    let (vocab, problems) = vocabulary(&vocabulary_path());
    assert!(problems.is_empty(), "{problems:?}");
    let surface = surface_from_binary();
    let used: BTreeSet<String> = surface
        .iter()
        .flat_map(|c| c.options.iter().map(|o| o.name.clone()))
        .collect();
    assert_eq!(vocab.keys().cloned().collect::<BTreeSet<_>>(), used);
}

#[test]
fn the_placeholder_vocabulary_is_parsed_from_the_grammar() {
    let expected: BTreeSet<String> = [
        "DIR",
        "FILE",
        "PATH",
        "NODE",
        "OCCASION",
        "TARGET",
        "CODE",
        "NAME",
        "EXPR",
        "FORMAT",
        "LOCALE",
        "N",
        "ATOM",
        "ID",
        "STEP",
        "KIND",
        "RELATION",
        "QUEST",
        "COMMAND",
        "BEFORE",
        "AFTER",
        "AXES",
        "AXIS",
        "VALUES",
        "DIRECTIVE",
        "ATTR",
        "BRANCH",
        "CHOICE",
        "LITERAL",
        "LINE",
        "COLUMN",
        "JSON|FILE|-",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(grammar_placeholders(), expected);
}

// --- each rule trips on a mutated copy of the real surface -----------------

fn mutated(edit: impl FnOnce(&mut Vec<Cmd>)) -> BTreeMap<u8, usize> {
    let mut surface = surface_from_binary();
    edit(&mut surface);
    counts(&check(&surface))
}

fn option(cmd: &mut Cmd, name: &str) -> usize {
    cmd.options
        .iter()
        .position(|o| o.name == name)
        .unwrap_or_else(|| panic!("{} has {name}", cmd.id))
}

fn command<'a>(surface: &'a mut [Cmd], id: &str) -> &'a mut Cmd {
    surface.iter_mut().find(|c| c.id == id).expect("command")
}

#[test]
fn rule_1_catches_an_option_that_is_not_kebab_case() {
    let found = mutated(|s| {
        let cmd = command(s, "check");
        let at = option(cmd, "--wip");
        cmd.options[at].name = "--Wip_mode".into();
    });
    assert!(found.contains_key(&1), "{found:?}");
}

#[test]
fn rule_2_catches_two_value_names_and_two_arities() {
    let found = mutated(|s| {
        let cmd = command(s, "check");
        let at = option(cmd, "--providers");
        cmd.options[at].value_name = Some("PATH".into());
    });
    assert!(found.contains_key(&2), "{found:?}");
    let found = mutated(|s| {
        let cmd = command(s, "check");
        let at = option(cmd, "--project");
        cmd.options[at].value_optional = true;
    });
    assert!(found.contains_key(&2), "{found:?}");
}

#[test]
fn rule_3_catches_a_missing_and_an_unused_vocabulary_row() {
    let found = mutated(|s| {
        let cmd = command(s, "check");
        cmd.options.push(Opt {
            name: "--brand-new".into(),
            short: None,
            value_name: None,
            takes_value: false,
            value_optional: false,
        });
    });
    assert!(found.contains_key(&3), "{found:?}");
    let found = mutated(|s| {
        let cmd = command(s, "check");
        let at = option(cmd, "--wip");
        cmd.options.remove(at);
    });
    assert!(found.contains_key(&3), "{found:?}");
}

#[test]
fn rule_4_catches_a_placeholder_outside_the_grammar() {
    let found = mutated(|s| {
        let cmd = command(s, "check");
        let at = option(cmd, "--engine");
        cmd.options[at].value_name = Some("MAX_ITEMS".into());
    });
    assert!(found.contains_key(&4), "{found:?}");
    let found = mutated(|s| command(s, "check").operands = vec!["PATHS".into()]);
    assert!(found.contains_key(&4), "{found:?}");
    for bad in ["NODE_ID", "CHOICE_ID", "file", "EXECUTION-IR"] {
        let found = mutated(|s| {
            let cmd = command(s, "check");
            let at = option(cmd, "--engine");
            cmd.options[at].value_name = Some(bad.into());
        });
        assert!(found.contains_key(&4), "{bad}: {found:?}");
        let found = mutated(|s| command(s, "check").operands = vec![bad.into()]);
        assert!(found.contains_key(&4), "operand {bad}: {found:?}");
    }
    for good in [
        "BRANCH=CHOICE",
        "FILE:LINE:COLUMN",
        "DIRECTIVE.ATTR",
        "OCCASION=AXES",
    ] {
        let found = mutated(|s| command(s, "check").operands = vec![good.into()]);
        assert!(!found.contains_key(&4), "{good}: {found:?}");
    }
}

#[test]
fn rule_5_catches_a_verb_as_a_valued_option() {
    let found = mutated(|s| {
        let cmd = command(s, "trace");
        let at = option(cmd, "--choice");
        cmd.options[at].name = "--choose".into();
    });
    assert!(found.contains_key(&5), "{found:?}");
    let found = mutated(|s| {
        let cmd = command(s, "play");
        let at = option(cmd, "--conditions-output");
        cmd.options[at].name = "--dump-conditions".into();
    });
    assert!(found.contains_key(&5), "{found:?}");
}

#[test]
fn rule_6_catches_a_command_that_differs_from_its_row() {
    let found = mutated(|s| {
        let cmd = command(s, "beats");
        cmd.options.retain(|o| o.name != "--project");
    });
    assert!(found.contains_key(&6), "{found:?}");
    let found = mutated(|s| {
        let cmd = command(s, "fmt");
        cmd.options.retain(|o| o.name != "--json");
    });
    assert!(found.contains_key(&6), "{found:?}");
    let found = mutated(|s| {
        s.retain(|c| c.id != "loc import");
    });
    assert!(found.contains_key(&6), "a row without a command: {found:?}");
    let found = mutated(|s| {
        let mut extra = command(s, "version").clone();
        extra.id = "extra".into();
        s.push(extra);
    });
    assert!(found.contains_key(&6), "a command without a row: {found:?}");
}

#[test]
fn rule_7_catches_a_short_alias() {
    let found = mutated(|s| {
        let cmd = command(s, "check");
        let at = option(cmd, "--wip");
        cmd.options[at].short = Some("-w".into());
    });
    assert!(found.contains_key(&7), "{found:?}");
}

#[test]
fn rule_8_catches_a_json_command_without_a_report_entry() {
    let found = mutated(|s| command(s, "tag").outputs.clear());
    assert!(found.contains_key(&8), "{found:?}");
    let found = mutated(|s| {
        let cmd = command(s, "fix");
        cmd.outputs[0].1 = None;
    });
    assert!(found.contains_key(&8), "{found:?}");
}
