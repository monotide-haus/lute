//! YAML and serde errors of a plugin file, reworded for its author.

use super::{At, LoadError};

/// The load error for an export file `src` that failed to deserialize: a
/// YAML syntax fault in plain words ([`crate::yaml_text::yaml_fault`]); an
/// unknown key as [`LoadError::Key`] with a did-you-mean and — when the
/// offending mapping holds a key with no value — the hint that an unquoted
/// flow-map value ended at a comma (`{ description: Pick one, the player
/// picks one }` parses as `description: Pick one` plus a null-valued key `the
/// player picks one`); anything else as [`LoadError::Parse`], reworded by
/// [`data_error`].
pub(crate) fn export_error(file: &str, src: &str, e: &yaml_serde::Error) -> LoadError {
    let file = file.to_string();
    let doc = match yaml_serde::from_str::<yaml_serde::Value>(src) {
        Ok(doc) => doc,
        Err(syntax) => {
            let fault = crate::yaml_text::yaml_fault(src, &syntax);
            return LoadError::Parse {
                file,
                at: Some(crate::yaml_text::line_col(src, fault.offset)),
                msg: fault.message,
            };
        }
    };
    let at = e
        .location()
        .map(|l| crate::yaml_text::line_col(src, l.index()));
    let (path, detail) = serde_parts(e);
    if let Some((key, expected)) = unknown_field(&detail) {
        let owner = match &path {
            Some(p) => format!("`{p}`"),
            None => "this file".to_string(),
        };
        let mut msg = format!(
            "{owner} has no {}key `{key}`{}",
            if path.is_none() { "top-level " } else { "" },
            crate::suggest::did_you_mean(&key, expected.iter().map(String::as_str))
        );
        if !expected.is_empty() {
            msg.push_str(&format!(" (its keys: {})", expected.join(", ")));
        }
        if key == "writes" && is_reward_effects_path(path.as_deref()) {
            msg.push_str(" — a reward's state write is `credits:`");
        }
        if let Some(hint) = null_key_hint(&doc, &key, &expected) {
            msg.push_str("; ");
            msg.push_str(&hint);
        }
        return LoadError::Key { file, at, msg };
    }
    LoadError::Parse {
        file,
        at,
        msg: plain_data_error(path.as_deref(), &detail),
    }
}

/// `rewardKinds.<kind>.effects`: a reward kind's `effects:` mapping
/// (0.50.0 §5.1), whose state write is the kind's `credits:`.
fn is_reward_effects_path(path: Option<&str>) -> bool {
    path.and_then(|p| p.strip_prefix("rewardKinds."))
        .and_then(|rest| rest.strip_suffix(".effects"))
        .is_some_and(|kind| !kind.is_empty() && !kind.contains('.'))
}

/// A `yaml_serde` data error (the text parsed as YAML) of `src`, reworded:
/// its place and [`plain_data_error`]'s sentence.
pub(crate) fn data_error(src: &str, e: &yaml_serde::Error) -> (At, String) {
    let at = e
        .location()
        .map(|l| crate::yaml_text::line_col(src, l.index()));
    let (path, detail) = serde_parts(e);
    (at, plain_data_error(path.as_deref(), &detail))
}

/// yaml_serde's error text split into the key path it names (`occasions.talk`,
/// `directives[0]`; `None` at the top level) and the problem, without the
/// ` at line N column M` mark (the location carries it).
fn serde_parts(e: &yaml_serde::Error) -> (Option<String>, String) {
    let mut text = e.to_string();
    if let Some(l) = e.location() {
        let mark = format!(" at line {} column {}", l.line(), l.column());
        if let Some(i) = text.rfind(&mark) {
            text.replace_range(i..i + mark.len(), "");
        }
    }
    match text.split_once(": ") {
        Some((path, rest)) if !path.is_empty() && !path.contains(' ') => {
            (Some(path.to_string()), rest.to_string())
        }
        _ => (None, text),
    }
}

/// serde's data-error sentence in an author's words: no Rust type names
/// (`untagged enum Literal`, `struct AttrDecl`), YAML's own vocabulary (a
/// list, a mapping), and — for a top-level key of the wrong shape — what
/// that key holds. Messages Lute itself raised while parsing (a write
/// value's shape, a `target:`) pass through after the path.
fn plain_data_error(path: Option<&str>, detail: &str) -> String {
    let at = |s: String| match path {
        Some(p) => format!("`{p}` {s}"),
        None => format!("this file {s}"),
    };
    let example = path
        .and_then(top_level_shape)
        .map_or(String::new(), |ex| format!(" — {ex}"));
    if let Some(rest) = detail.strip_prefix("invalid type: ") {
        let (found, expected) = rest
            .split_once(", expected ")
            .unwrap_or((rest, "another shape"));
        return at(format!(
            "is {}, where {} is expected{example}",
            plain_found(found),
            plain_expected(expected)
        ));
    }
    if let Some(rest) = detail.strip_prefix("invalid value: ") {
        let (found, expected) = rest
            .split_once(", expected ")
            .unwrap_or((rest, "another value"));
        return at(format!(
            "is {}, where {} is expected",
            plain_found(found),
            plain_expected(expected)
        ));
    }
    if let Some(rest) = detail.strip_prefix("unknown variant `")
        && let Some((value, tail)) = rest.split_once('`')
    {
        let legal: Vec<&str> = tail.split('`').skip(1).step_by(2).collect();
        return at(format!(
            "is `{value}`, which is not one of {}{}",
            legal.join(", "),
            crate::suggest::did_you_mean(value, legal.iter().copied())
        ));
    }
    if let Some(field) = detail
        .strip_prefix("missing field `")
        .and_then(|r| r.strip_suffix('`'))
    {
        return at(format!("needs `{field}:`"));
    }
    if let Some(field) = detail
        .strip_prefix("duplicate field `")
        .and_then(|r| r.strip_suffix('`'))
    {
        return at(format!("writes `{field}:` twice — keep one"));
    }
    if let Some(name) = detail.strip_prefix("data did not match any variant of untagged enum ") {
        let shapes = match name {
            "Literal" => "a value: `true`/`false`, a number, text, a list or a mapping",
            "PathSegment" => "a path segment: a name, or `{ fromAttr: { name: <attr> } }`",
            _ => "one of the shapes this key takes",
        };
        return at(format!("is not {shapes}"));
    }
    match path {
        Some(p) => format!("{p}: {detail}"),
        None => detail.to_string(),
    }
}

/// What a top-level key of an export file holds, for a wrong-shape error.
fn top_level_shape(key: &str) -> Option<&'static str> {
    Some(match key {
        "occasions" => {
            "`occasions:` maps each occasion name to its declaration: `occasions: { talk: { select: first } }`"
        }
        "rewardKinds" => {
            "`rewardKinds:` maps each kind to its declaration: `rewardKinds: { GOLD: {} }`"
        }
        "cast" => {
            "`cast:` maps each speaker id to its declaration: `cast: { mira: { name: Mira } }`"
        }
        "hostTokens" => {
            "`hostTokens:` maps each token name to its declaration: `hostTokens: { playerName: { type: string } }`"
        }
        "enums" => "`enums:` maps each enum name to its members: `enums: { mood: [calm, tense] }`",
        "events" => "`events:` is a list: `events: [ { name: combatEnd } ]`",
        "directives" => {
            "`directives:` is a list: `directives: [ { name: give, attrs: [ { name: item, type: string } ] } ]`"
        }
        "stampAttrs" => {
            "`stampAttrs:` is a list: `stampAttrs: [ { name: bonusId, type: string } ]`"
        }
        "assetKinds" => "`assetKinds:` is a list of asset-kind declarations",
        "providers" | "bridge" | "defs" | "frontmatter" | "lints" | "stateShapes"
        | "stateTemplates" => "this key holds a list of declarations",
        _ => return None,
    })
}

/// serde's "found" half (`sequence`, `string "x"`, `unit value`) in YAML words.
fn plain_found(found: &str) -> String {
    match found {
        "sequence" => "a list".into(),
        "map" => "a mapping".into(),
        "unit value" => "empty".into(),
        _ => {
            for (prefix, word) in [
                ("string ", "the text"),
                ("boolean ", ""),
                ("integer ", "the number"),
                ("floating point ", "the number"),
            ] {
                if let Some(v) = found.strip_prefix(prefix) {
                    let v = v.trim_matches(['"', '`']);
                    return if word.is_empty() {
                        format!("`{v}`")
                    } else {
                        format!("{word} `{v}`")
                    };
                }
            }
            found.to_string()
        }
    }
}

/// serde's "expected" half (`a sequence`, `struct AttrDecl`, `u32`) in YAML
/// words — never a Rust type name.
fn plain_expected(expected: &str) -> String {
    match expected {
        "a sequence" => "a list".into(),
        "a map" | "a mapping" => "a mapping".into(),
        "a boolean" => "`true` or `false`".into(),
        "a string" => "text".into(),
        e if e.starts_with("struct ") || e.starts_with("a map ") => "a mapping".into(),
        e if e.starts_with("enum ") => "one of its names".into(),
        e if matches!(
            e,
            "f64" | "f32" | "u8" | "u16" | "u32" | "u64" | "usize" | "i32" | "i64"
        ) || e.starts_with("a number") =>
        {
            "a number".into()
        }
        e => e.to_string(),
    }
}

/// Split serde's "unknown field `k`, expected one of `a`, `b`" (or "expected
/// `a`", or "there are no fields") into the key and the accepted names.
fn unknown_field(msg: &str) -> Option<(String, Vec<String>)> {
    let rest = msg.strip_prefix("unknown field `")?;
    let end = rest.find('`')?;
    let key = rest[..end].to_string();
    let expected = rest[end + 1..]
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect();
    Some((key, expected))
}

/// The first mapping in `doc` holding `key`; if it also holds keys with no
/// value that are not accepted fields, the "quote it" hint naming them.
fn null_key_hint(doc: &yaml_serde::Value, key: &str, expected: &[String]) -> Option<String> {
    fn find<'a>(v: &'a yaml_serde::Value, key: &str) -> Option<&'a yaml_serde::Mapping> {
        match v {
            yaml_serde::Value::Mapping(m) => {
                if m.contains_key(key) {
                    return Some(m);
                }
                m.values().find_map(|v| find(v, key))
            }
            yaml_serde::Value::Sequence(s) => s.iter().find_map(|v| find(v, key)),
            _ => None,
        }
    }
    let map = find(doc, key)?;
    let stray: Vec<&str> = map
        .iter()
        .filter(|(_, v)| v.is_null())
        .filter_map(|(k, _)| k.as_str())
        .filter(|k| !expected.iter().any(|e| e == k))
        .collect();
    if stray.is_empty() {
        return None;
    }
    let named = stray
        .iter()
        .map(|k| format!("`{k}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let fix = match map.get("description").and_then(|d| d.as_str()) {
        Some(desc) => format!(
            "quote the description: `description: \"{desc}, {}\"`",
            stray.join(", ")
        ),
        None => "quote the value that contains the comma".to_string(),
    };
    Some(format!(
        "{named} has no value — in a flow map `{{ … }}` an unquoted value ends at the \
         first comma, so the rest became a key; {fix}"
    ))
}
