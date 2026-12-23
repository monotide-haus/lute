//! dsl 0.21.0 §7b: the declaration shape of one `defs:` entry — `E-DEF-DECL`.
//!
//! A def is either the SHORTHAND `name: "<CEL>"` or the long form
//! `name: { type?: <Type>, params?: { p: <Type> }, cel: "<CEL>" }`. Both lift
//! to one canonical mapping here, so every consumer of `TypedMeta.defs` reads
//! the body from `cel:` and never has to know the shorthand exists — the
//! defect this module closes was exactly a def whose NAME resolved while its
//! body was invisible to `fold_env`, which then passed `check` and failed
//! `compile` with `E-COMPILE-EXPAND`.
//!
//! Two stages, because they need different context:
//!
//! 1. [`lift_def`] — structural, context-free, run by the meta parse on every
//!    document (a scene's frontmatter, an imported `.schema.yaml`, a
//!    standalone `lute check <schema.yaml>`).
//! 2. [`settle_def_type`] — the produced type. An absent `type:` is INFERRED
//!    from the body by the same closed procedure `E-SET-TYPE` uses
//!    ([`crate::set_type::decide_raw`]), against the folded state schema, so
//!    it runs in `fold_env` where that schema exists.

use lute_manifest::types::Type;
use yaml_serde::Value;

use crate::cel_resolve::{compatible, ty_desc};
use crate::ctx::ExpectedType;
use crate::meta::yaml_shape;
use crate::set_type::{Decision, DefTypes, decide_raw};

pub const E_DEF_DECL: &str = "E-DEF-DECL";

/// The keys a long-form def may carry (dsl 0.1.0 §8.1); `host` (0.41.0 §3.5)
/// only in a project schema file.
const DEF_KEYS: [&str; 4] = ["type", "params", "cel", "host"];

/// 0.41.0 §3.2: the key [`mark_invalid`] adds to a lifted def whose type or
/// parameter is `number`. [`lift_def`] refuses it from an author (it is no
/// def key), so only the checker writes it.
const INVALID_DEF: &str = "invalid";

/// Mark a lifted def invalid: kept by name (its references resolve and
/// expand), but neither typed, settled, nor body-checked.
pub(crate) fn mark_invalid(def: &mut Value) {
    if let Some(m) = def.as_mapping_mut() {
        m.insert(Value::String(INVALID_DEF.into()), Value::Bool(true));
    }
}

/// Whether [`mark_invalid`] marked `def` (0.41.0 §3.2): such a def resolves
/// by name but is never exported (the project index `defs`, `lute expr`).
pub fn is_invalid(def: &Value) -> bool {
    def.get(INVALID_DEF).is_some()
}

/// 0.41.0 §3.5: whether a lifted def declares `host: true`.
pub fn is_host(def: &Value) -> bool {
    def.get("host").and_then(Value::as_bool) == Some(true)
}

/// Lift one `defs:` value to its canonical long-form mapping, or return the
/// `E-DEF-DECL` message naming what is wrong with it. `schema`: the def is
/// declared in a project schema file, the one place `host:` is a def key.
///
/// Each arm returns its message WHOLE as a single `format!` literal, the
/// convention `state_decl_message` documents: `scripts/check-doc-snippets.py`
/// pins quoted diagnostics against the scraped literals in `crates/*/src`.
pub(crate) fn lift_def(name: &str, v: &Value, schema: bool) -> Result<Value, String> {
    let map = match v {
        Value::String(cel) => {
            let mut m = yaml_serde::Mapping::new();
            m.insert(Value::String("cel".into()), Value::String(cel.clone()));
            return Ok(Value::Mapping(m));
        }
        Value::Mapping(m) => m,
        other => {
            return Err(format!(
                "invalid def `{name}`: a def is a CEL string, `{name}: \"<CEL>\"`, or a \
                 mapping, `{name}: {{ type: bool, cel: \"…\" }}` — but this is {} \
                 (dsl 0.21.0 §7b)",
                yaml_shape(other)
            ));
        }
    };
    if let Some(key) = map.keys().find(|k| {
        !k.as_str()
            .is_some_and(|k| DEF_KEYS.contains(&k) && (schema || k != "host"))
    }) {
        let key = key
            .as_str()
            .map_or_else(|| yaml_shape(key).to_string(), str::to_string);
        if key == "host" {
            return Err(format!(
                "invalid def `{name}`: `host:` is not a def key; a def is \
                 `{{ type: bool, cel: \"…\" }}` with an optional `params: {{ p: <type> }}`, or \
                 the shorthand `{name}: \"<CEL>\"` — a frontmatter def is local to its \
                 document; declare a host def in a project schema file (dsl 0.21.0 §7b, 0.41.0 §3.5)"
            ));
        }
        return Err(format!(
            "invalid def `{name}`: `{key}:` is not a def key; a def is \
             `{{ type: bool, cel: \"…\" }}` with an optional `params: {{ p: <type> }}`, or \
             the shorthand `{name}: \"<CEL>\"` (dsl 0.21.0 §7b)"
        ));
    }
    if let Some(host) = map.get("host").filter(|h| !h.is_bool()) {
        return Err(format!(
            "invalid def `{name}`: `host:` must be `true` or `false`, but this is {} \
             (0.41.0 §3.5)",
            yaml_shape(host)
        ));
    }
    match v.get("cel") {
        Some(Value::String(_)) => {}
        None => {
            return Err(format!(
                "invalid def `{name}`: the def has no `cel:` key, the CEL body it expands \
                 to — write `{name}: {{ type: <bool|number|enum>, cel: \"…\" }}`, or the \
                 shorthand `{name}: \"<CEL>\"` (dsl 0.21.0 §7b)"
            ));
        }
        Some(other) => {
            return Err(format!(
                "invalid def `{name}`: `cel:` must be a string of CEL, but this is {}; quote \
                 it, as `{{ type: bool, cel: \"…\" }}` (dsl 0.21.0 §7b)",
                yaml_shape(other)
            ));
        }
    }
    match v.get("type") {
        Some(t) if yaml_serde::from_value::<Type>(t.clone()).is_err() => Err(format!(
            "invalid def `{name}`: `type:` is not a type; a def produces `bool`, `number`, \
             `string` or an `enum`, as `{{ type: bool, cel: \"…\" }}` or \
             `{{ type: {{ enum: [...] }}, cel: \"…\" }}` — or drop `type:` and let the body's \
             type be inferred (dsl 0.21.0 §7b)"
        )),
        None if v.get("params").is_some() => Err(format!(
            "invalid def `{name}`: a def with `params:` must declare its `type:` — its body \
             reads parameters whose values arrive at each call, so its type cannot be \
             inferred; write `{{ type: <bool|number|enum>, params: {{ p: <type> }}, cel: \"…\" }}` \
             (dsl 0.21.0 §7b)"
        )),
        _ => Ok(v.clone()),
    }
}

/// Settle a LIFTED def's produced type against the folded `schema`
/// (dsl 0.21.0 §7b). An absent `type:` is inferred from the body and written
/// into `def`, so every downstream reader of `type:` sees it exactly as if
/// the author had spelled it. An explicit `type:` is kept, and must agree with
/// the body's type whenever that type is decidable.
///
/// Returns the `E-DEF-DECL` message when the type is neither inferable nor
/// consistent. Returns `None` — and changes nothing — for a def [`lift_def`]
/// already rejected, and for a body that does not parse (malformed CEL is
/// `E-CEL-PARSE`'s, never a type question).
pub(crate) fn settle_def_type(
    name: &str,
    def: &mut Value,
    schema: &crate::StateView,
    defs: &DefTypes,
) -> Option<String> {
    if is_invalid(def) {
        return None;
    }
    let cel = def.get("cel")?.as_str()?.to_string();
    let declared = match def.get("type") {
        Some(t) => Some(yaml_serde::from_value::<Type>(t.clone()).ok()?),
        None => None,
    };
    let decision = decide_raw(&cel, schema, defs)?;
    match (declared, decision) {
        (Some(declared), Decision::Ty(produced)) => {
            if compatible(&produced, &ExpectedType::Ty(declared.clone())) {
                None
            } else {
                Some(format!(
                    "def `{name}` declares `type:` {} but its body `{cel}` produces {} — drop \
                     `type:` to take the body's type, or fix the body (dsl 0.21.0 §7b)",
                    ty_desc(&declared),
                    ty_desc(&produced)
                ))
            }
        }
        (Some(_), _) => None,
        // `lift_def` rejects `params:` without `type:`; nothing to settle.
        (None, _) if def.get("params").is_some() => None,
        (None, Decision::Ty(produced)) => {
            let ty = yaml_serde::to_value(&produced).ok()?;
            if let Value::Mapping(m) = def {
                m.insert(Value::String("type".into()), ty);
            }
            None
        }
        (None, Decision::Ill(what)) => Some(format!(
            "def `{name}` has no `type:`, and its body `{cel}` is ill-typed: {what} \
             (dsl 0.21.0 §7b)"
        )),
        // 0.21.1 T1-6: the hint names the type as a placeholder. It used to
        // say `type: bool` here — a guess, and wrong for `run.day % 7`.
        (None, Decision::Undecidable) => Some(format!(
            "def `{name}` has no `type:`, and the type its body `{cel}` produces cannot be \
             inferred; write the long form, `{name}: {{ type: <bool|number|enum>, cel: {cel:?} }}`, \
             naming the type it produces (dsl 0.21.0 §7b)"
        )),
    }
}

/// The settled `type:` of a lifted def, when it has one.
fn def_type(def: &Value) -> Option<Type> {
    if is_invalid(def) {
        return None;
    }
    yaml_serde::from_value(def.get("type")?.clone()).ok()
}

/// Round-5 T3-14: settle every imported and inline def ([`settle_def_type`])
/// in dependency order, so a def whose body only calls another def
/// (`harvest: "@onDays(8, 14)"`) takes that def's declared or inferred type.
///
/// `plugin` seeds the table; an inline def overrides an imported one of the
/// same name, as in the checker's `def_types` table. Untyped defs are
/// inferred round by round until a round settles nothing new; what is left
/// (a reference cycle, or a body that is undecidable on its own) keeps the
/// ordinary `E-DEF-DECL` message. Returns each def's message, imported
/// first, in name order.
#[expect(
    clippy::type_complexity,
    reason = "definition settling returns messages and inferred declarations separately"
)]
pub(crate) fn settle_defs(
    imported: &mut std::collections::BTreeMap<String, Value>,
    inline: &mut std::collections::BTreeMap<String, Value>,
    plugin: impl Iterator<Item = (String, Type)>,
    schema: &crate::StateView,
) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let seed: DefTypes = plugin.collect();
    let known = |imported: &std::collections::BTreeMap<String, Value>,
                 inline: &std::collections::BTreeMap<String, Value>| {
        let mut t = seed.clone();
        for (name, def) in imported.iter().chain(inline.iter()) {
            if let Some(ty) = def_type(def) {
                t.insert(name.clone(), ty);
            }
        }
        t
    };
    loop {
        let table = known(imported, inline);
        let mut progress = false;
        for (name, def) in imported.iter_mut().chain(inline.iter_mut()) {
            if def.get("type").is_none() {
                settle_def_type(name, def, schema, &table);
                progress |= def.get("type").is_some();
            }
        }
        if !progress {
            break;
        }
    }
    let table = known(imported, inline);
    let report = |defs: &mut std::collections::BTreeMap<String, Value>| {
        defs.iter_mut()
            .filter_map(|(name, def)| {
                settle_def_type(name, def, schema, &table).map(|m| (name.clone(), m))
            })
            .collect::<Vec<_>>()
    };
    let imported_msgs = report(imported);
    let inline_msgs = report(inline);
    (imported_msgs, inline_msgs)
}
