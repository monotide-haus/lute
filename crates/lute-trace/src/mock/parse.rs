//! Reading a mock YAML document.

use lute_core_span::Diagnostic;

use super::diagnostics::{E_TRACE_MOCK_PARSE, diag, synthetic_span};
use super::{BridgeSpans, ChooseSpans, MockSet, YamlStep, parse_bridges, yaml_span};

/// A state path as a seed or expectation writes it — bare
/// (`run.visits.lab2`) or quoted (`run.visits["lab-b2"]`) — in its canonical
/// dotted form, the one spelling the store keys on. Text that is not a
/// static path comes back as written, for the validation that follows to
/// name.
pub fn state_key(raw: &str) -> String {
    lute_cel::path::parse_path_text(raw).map_or_else(
        || raw.to_string(),
        |segs| lute_manifest::text::render_path(&segs),
    )
}

/// Render a YAML scalar to its literal TEXT form — the same shape a CLI
/// `--state path=literal` flag arrives in: `Bool` -> `true`/`false`,
/// `Number` -> its `Display` text, `String` verbatim. Any other shape (a
/// nested sequence/mapping, `null`, a tagged value) has no `--state` analog
/// and yields `None` — the caller reports it as a malformed mock.
pub(crate) fn scalar_to_text(v: &yaml_serde::Value) -> Option<String> {
    match v {
        yaml_serde::Value::Bool(b) => Some(b.to_string()),
        yaml_serde::Value::Number(n) => Some(n.to_string()),
        yaml_serde::Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

/// The complete legal top-level key set of a `--mock` / `mocks/*.yaml`
/// document — the surfaces [`parse_mock_yaml`] reads (`accept`/`accepts`
/// are two spellings of one key; `visited`/`occasions` are dsl 0.21.0 §7a;
/// `quests`/`entriesRead` are dsl 0.22.0 §3's save-history seeds) plus
/// `file:`, the subject key **D-AC** made required.
///
/// **CLOSED as of 0.10.0 (#2(a), D-B).** D-B's rationale names this exact
/// failure — *"a mis-keyed `choose:` currently passes while running the arm it
/// excludes"* — and 0.10.0 shipped the closed set for `*.test.yaml` only, so a
/// mock spelling `selections:` was still dropped in silence and `lute trace`
/// still auto-picked the arm the file excluded, at exit 0.
///
/// **The two families' key sets are NOT identical.** `*.test.yaml`'s set
/// (`lute-cli/src/testcmd.rs::TEST_TOP_KEYS`) is this one plus the
/// harness's own `expect:` and `entry:`/`entries:` (dsl 0.22.0 §5); none of
/// them means anything in a `mocks/*.yaml` — nothing runs it — so they are
/// unknown keys here. That difference is asserted by `testcmd.rs`'s
/// `the_test_key_set_is_the_mock_key_set_plus_the_harness_keys`.
pub const MOCK_TOP_KEYS: &[&str] = &[
    "accepts",
    "bridges",
    "choose",
    "derive",
    "entriesRead",
    "events",
    "facts",
    "file",
    "occasions",
    "quests",
    "state",
    "visited",
];

/// Parse a `--mock <file.yaml>` document (dsl 0.4.0 §4.3, 0.10.0 §8):
/// `state:` (a map of path -> literal), `facts:` (a list of quoted
/// ground-fact-pattern strings, the `0.3 §4` `facts:` shape), `choose:` (a map
/// of branch/hub id -> one choice id or a list of them), `events:` (a list of
/// event names), `accepts:` (quest ids), `visited:` (scene ids) and
/// `occasions:` (occasion names, dsl 0.21.0 §7a) — every key optional; an
/// absent/empty/`null` document yields
/// an empty [`MockSet`]. Every literal/pattern/id is carried as raw TEXT,
/// never resolved against a schema here — that is [`validate`](fn@super::validate)'s job, run
/// AFTER [`merge`](fn@super::merge). Malformed YAML or a shape violating this contract is
/// `Err`; this function never panics.
///
/// The top-level key set is **CLOSED** ([`MOCK_TOP_KEYS`]) — an unknown key is
/// `E-TRACE-MOCK-PARSE`, the same channel every other mock-grammar violation
/// already travels, so the diagnostic reaches `lute trace --mock`,
/// `lute run --mock`, whole-project `check`'s `mocks/*.yaml` pass (§8) and the wasm
/// preview without a new code and without a new wiring point. Enforcing it
/// HERE rather than at each call site is the point: a mock document cannot be
/// consumed anywhere without the gate.
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(
        clippy::result_large_err,
        reason = "`Diagnostic` is the crate's error currency (span and fixits travel with every refusal); boxing it would ripple through every `?` caller for a cold path. On wasm32 it is under the size limit"
    )
)]
pub fn parse_mock_yaml(text: &str) -> Result<MockSet, Diagnostic> {
    parse_mock_document(text, Some(MOCK_TOP_KEYS))
}

/// [`parse_mock_yaml`]'s surfaces WITHOUT the closed-key gate.
///
/// One caller, and it is the reason the split exists: `lute test` reads a
/// `*.test.yaml` through this same parser, and that family's legal set is
/// [`MOCK_TOP_KEYS`] **plus `expect:`, `entry:` and `entries:`**. It also reports a key violation
/// differently — a per-test FAILURE naming *every* offender in one run
/// (`E-TEST-KEY`, exit 1, D-B), not a first-offender parse error (exit 2) —
/// so it cannot delegate the gate here even for the keys the sets share.
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(
        clippy::result_large_err,
        reason = "`Diagnostic` is the crate's error currency (span and fixits travel with every refusal); boxing it would ripple through every `?` caller for a cold path. On wasm32 it is under the size limit"
    )
)]
pub fn parse_mock_surfaces(text: &str) -> Result<MockSet, Diagnostic> {
    parse_mock_document(text, None)
}

/// The one mock parser. `legal` is `Some` for the closed mock grammar and
/// `None` for `lute test`'s open read; see the two public wrappers.
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(
        clippy::result_large_err,
        reason = "`Diagnostic` is the crate's error currency (span and fixits travel with every refusal); boxing it would ripple through every `?` caller for a cold path. On wasm32 it is under the size limit"
    )
)]
fn parse_mock_document(text: &str, legal: Option<&[&str]>) -> Result<MockSet, Diagnostic> {
    let span = synthetic_span();
    let value: yaml_serde::Value = yaml_serde::from_str(text).map_err(|e| {
        diag(
            E_TRACE_MOCK_PARSE,
            format!("malformed `--mock` YAML: {e}"),
            span,
        )
    })?;
    if matches!(value, yaml_serde::Value::Null) {
        return Ok(MockSet::default());
    }
    let yaml_serde::Value::Mapping(top) = value else {
        return Err(diag(
            E_TRACE_MOCK_PARSE,
            "a `--mock` file must be a YAML mapping with `state:`/`facts:`/`choose:`/`events:` \
             keys"
                .to_string(),
            span,
        ));
    };

    // #2(a)/D-B, extended to the mock family: an unknown top-level key is an
    // ERROR, not a silent drop. Checked before the surfaces so that a
    // `selections:` typo is reported as the typo it is, rather than as
    // whatever the surviving surfaces happen to say next.
    if let Some(legal) = legal {
        for (k, _) in &top {
            let Some(key) = k.as_str() else {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    "a mock's top-level keys must be strings".to_string(),
                    span,
                ));
            };
            if legal.contains(&key) {
                continue;
            }
            let sugg = lute_manifest::suggest::nearest(key, legal.iter().copied(), 2)
                .map_or_default(|k| format!(" — did you mean `{k}`?"));
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                format!(
                    "unknown top-level key `{key}` in a mock{sugg} (legal: {})",
                    legal.join(", ")
                ),
                span,
            ));
        }
    }

    let mut mocks = MockSet::default();

    if let Some(v) = top.get("state") {
        let yaml_serde::Value::Mapping(m) = v else {
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                "`state:` must be a mapping of path -> literal".to_string(),
                span,
            ));
        };
        for (k, v) in m {
            let Some(path) = k.as_str() else {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    "`state:` keys must be strings".to_string(),
                    span,
                ));
            };
            let Some(literal) = scalar_to_text(v) else {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    format!("`state.{path}` must be a scalar literal (bool/number/string)"),
                    span,
                ));
            };
            let at = yaml_span(text, &[YamlStep::Key("state"), YamlStep::Key(path)]);
            mocks.state.push((state_key(path), literal, at));
        }
    }

    if let Some(v) = top.get("facts") {
        let yaml_serde::Value::Sequence(items) = v else {
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                "`facts:` must be a list of quoted fact patterns".to_string(),
                span,
            ));
        };
        for item in items {
            let Some(s) = item.as_str() else {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    "every `facts:` entry must be a string".to_string(),
                    span,
                ));
            };
            mocks.facts.push(s.to_string());
        }
    }

    if let Some(v) = top.get("choose") {
        let yaml_serde::Value::Mapping(m) = v else {
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                "`choose:` must be a mapping of branch/hub id -> choice id(s)".to_string(),
                span,
            ));
        };
        for (k, v) in m {
            let Some(id) = k.as_str() else {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    "`choose:` keys must be strings".to_string(),
                    span,
                ));
            };
            let ids = match v {
                yaml_serde::Value::String(s) => vec![s.clone()],
                yaml_serde::Value::Sequence(items) => {
                    let mut out = Vec::new();
                    for item in items {
                        let Some(s) = item.as_str() else {
                            return Err(diag(
                                E_TRACE_MOCK_PARSE,
                                format!("`choose.{id}` list entries must be strings"),
                                span,
                            ));
                        };
                        out.push(s.to_string());
                    }
                    out
                }
                _ => {
                    return Err(diag(
                        E_TRACE_MOCK_PARSE,
                        format!("`choose.{id}` must be a choice id or a list of choice ids"),
                        span,
                    ));
                }
            };
            mocks.choose.insert(id.to_string(), ids);
        }
        mocks.choose_spans = ChooseSpans::locate(text, &mocks.choose);
    }

    if let Some(v) = top.get("events") {
        let yaml_serde::Value::Sequence(items) = v else {
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                "`events:` must be a list of event names".to_string(),
                span,
            ));
        };
        for item in items {
            let Some(s) = item.as_str() else {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    "every `events:` entry must be a string".to_string(),
                    span,
                ));
            };
            mocks.events.push(s.to_string());
        }
    }

    // `accepts:` — a list of quest ids (§4.4).
    if let Some(v) = top.get("accepts") {
        let yaml_serde::Value::Sequence(items) = v else {
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                "`accepts:` must be a list of quest ids".to_string(),
                span,
            ));
        };
        for item in items {
            let Some(s) = item.as_str() else {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    "every `accepts:` entry must be a string".to_string(),
                    span,
                ));
            };
            mocks.accepts.push(s.to_string());
        }
    }

    // dsl 0.21.0 §7a: `visited:` (scene ids) and `occasions:` (occasion
    // names) — both plain lists of strings.
    for (key, what) in [("visited", "scene ids"), ("occasions", "occasion names")] {
        let Some(v) = top.get(key) else { continue };
        let yaml_serde::Value::Sequence(items) = v else {
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                format!("`{key}:` must be a list of {what}"),
                span,
            ));
        };
        let out = if key == "visited" {
            &mut mocks.visited
        } else {
            &mut mocks.occasions
        };
        for item in items {
            let Some(s) = item.as_str() else {
                // T3-42: `{ occasion: talk, target: npc.mira }` (or
                // `{ talk: npc.mira }`) — the raise is one string here.
                let joined = item.as_mapping().and_then(|m| {
                    let text = |k: &str| m.get(k).and_then(yaml_serde::Value::as_str);
                    match (text("occasion"), text("target"), m.iter().next()) {
                        (Some(o), Some(t), _) => Some(format!("{o}@{t}")),
                        (None, None, Some((o, t))) if m.len() == 1 => {
                            Some(format!("{}@{}", o.as_str()?, t.as_str()?))
                        }
                        _ => None,
                    }
                });
                let message = match joined {
                    Some(joined) if key == "occasions" => format!(
                        "every `occasions:` entry is a string — a raise for a target is written \
                         `<occasion>@<target>`: `{joined}`"
                    ),
                    _ => format!("every `{key}:` entry must be a string"),
                };
                return Err(diag(E_TRACE_MOCK_PARSE, message, span));
            };
            if key == "occasions" {
                let (name, target) = lute_runtime::split_occasion(s);
                if name.is_empty() || target.is_some_and(str::is_empty) {
                    return Err(diag(
                        E_TRACE_MOCK_PARSE,
                        format!(
                            "`occasions:` entry `{s}` must be an occasion name, or \
                             `<occasion>@<target>` for a raise for a target"
                        ),
                        span,
                    ));
                }
            }
            out.push(s.to_string());
        }
    }

    // dsl 0.22.0 §3: `quests:` / `entriesRead:` seed the save's history.
    // Both are spellings of reserved state paths, so they are carried AS
    // those `state:` seeds — the same admission rule (the document must
    // reference or declare the path), the same reserved domains and the
    // same seeding every `state: { quest.<id>.state: … }` mock already
    // gets, never a second channel.
    if let Some(v) = top.get("quests") {
        let yaml_serde::Value::Mapping(m) = v else {
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                "`quests:` must be a map of quest id -> unset | active | complete | failed \
                "
                .to_string(),
                span,
            ));
        };
        for (k, status) in m {
            let (Some(id), Some(status)) = (k.as_str(), status.as_str()) else {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    "every `quests:` entry must be `<quest id>: <status>`".to_string(),
                    span,
                ));
            };
            if !matches!(status, "unset" | "active" | "complete" | "failed") {
                return Err(diag(
                    E_TRACE_MOCK_PARSE,
                    format!(
                        "`quests: {{ {id}: {status} }}` — a quest status is one of unset, \
                         active, complete, failed"
                    ),
                    span,
                ));
            }
            let at = yaml_span(text, &[YamlStep::Key("quests"), YamlStep::Key(id)]);
            mocks
                .state
                .push((format!("quest.{id}.state"), status.to_string(), at));
        }
    }
    if let Some(v) = top.get("entriesRead") {
        let shape = "`entriesRead:` must be a map `{ run: [entry ids], user: [entry ids] }` \
                    ";
        let yaml_serde::Value::Mapping(m) = v else {
            return Err(diag(E_TRACE_MOCK_PARSE, shape.to_string(), span));
        };
        for (tier, ids) in m {
            let tier = tier.as_str().unwrap_or_default();
            let (yaml_serde::Value::Sequence(ids), "run" | "user") = (ids, tier) else {
                return Err(diag(E_TRACE_MOCK_PARSE, shape.to_string(), span));
            };
            for (i, id) in ids.iter().enumerate() {
                let Some(id) = id.as_str() else {
                    return Err(diag(E_TRACE_MOCK_PARSE, shape.to_string(), span));
                };
                let at = yaml_span(
                    text,
                    &[
                        YamlStep::Key("entriesRead"),
                        YamlStep::Key(tier),
                        YamlStep::Item(i),
                    ],
                );
                // `run`: `entry.<id>.read`; `user`: `entry.<id>.everRead`
                // (dsl 0.22.0 §7). A new run clears `read` and keeps
                // `everRead`; read this run is read ever — as a `lute play`
                // save seeds it.
                if tier == "run" {
                    mocks
                        .state
                        .push((lute_check::entry_read_path(id), "true".to_string(), at));
                }
                mocks
                    .state
                    .push((format!("entry.{id}.everRead"), "true".to_string(), at));
            }
        }
    }

    // dsl 0.24.0 §5: `bridges:` answers plugin calls, per tag, in order.
    if let Some(v) = top.get("bridges") {
        mocks.bridges =
            parse_bridges(v).map_err(|e| diag(E_TRACE_MOCK_PARSE, e.to_string(), span))?;
        mocks.bridge_spans = BridgeSpans::locate(text, &mocks.bridges);
    }

    // dsl 0.22.0 §6: `derive: false` restores the 0.21 lookup-only model.
    if let Some(v) = top.get("derive") {
        let Some(b) = v.as_bool() else {
            return Err(diag(
                E_TRACE_MOCK_PARSE,
                "`derive:` must be `true` or `false`".to_string(),
                span,
            ));
        };
        mocks.derive = Some(b);
    }

    Ok(mocks)
}

/// The document a mock previews, from its `file:` key (0.10.0 §8, D-AC) —
/// the SAME key, spelling and base rule a `*.test.yaml` has carried since
/// 0.4.0 (`lute-cli/src/testcmd.rs`), resolved by the caller against the
/// mock's own parent directory.
///
/// `Ok(None)` when the key is absent. Required-ness is NOT enforced here:
/// `lute trace <doc> --mock m.yaml` supplies the subject on the command line
/// and that wins, and the six `conformance/*/mock.yaml` acceptance fixtures
/// legitimately carry none. whole-project `check`'s pass over `mocks/*.yaml` is
/// where the key is required.
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(
        clippy::result_large_err,
        reason = "`Diagnostic` is the crate's error currency (span and fixits travel with every refusal); boxing it would ripple through every `?` caller for a cold path. On wasm32 it is under the size limit"
    )
)]
pub fn mock_subject(text: &str) -> Result<Option<String>, Diagnostic> {
    let span = synthetic_span();
    let value: yaml_serde::Value = yaml_serde::from_str(text).map_err(|e| {
        diag(
            E_TRACE_MOCK_PARSE,
            format!("malformed mock YAML: {e}"),
            span,
        )
    })?;
    let Some(top) = value.as_mapping() else {
        return Ok(None);
    };
    match top.get("file") {
        None => Ok(None),
        Some(yaml_serde::Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(diag(
            E_TRACE_MOCK_PARSE,
            "`file:` must be a path to the document this mock previews, relative to this file \
            "
            .to_string(),
            span,
        )),
    }
}
