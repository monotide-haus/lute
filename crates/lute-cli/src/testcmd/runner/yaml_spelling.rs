//! Trace hints and messages in the spelling a `*.test.yaml` uses.

use crate::testcmd::UnresolvedEntry;

/// One unresolved atom's mock hint (`lute-trace` renders it as a `lute
/// trace` flag, `--state p=<value>` / `--fact "f"`) in the spelling a
/// `*.test.yaml` can actually use — the T9.11 rule `yaml_key_spelling`
/// applies to refusals, applied to the hint an author acts on next.
pub(crate) fn yaml_atom_hint(atom: &str) -> String {
    if let Some((path, value)) = atom
        .strip_prefix("--state ")
        .and_then(|rest| rest.split_once('='))
    {
        return format!("`state: {{ {path}: {value} }}`");
    }
    if let Some(fact) = atom.strip_prefix("--fact ") {
        return format!("`facts: [{fact}]`");
    }
    if let Some((id, list)) = atom
        .strip_prefix("--choice ")
        .and_then(|rest| rest.split_once('='))
    {
        let list = list.split(',').collect::<Vec<_>>().join(", ");
        return format!("`choose: {{ {id}: [{list}] }}`");
    }
    atom.to_string()
}

/// The hint list for one unresolved entry, `, `-joined.
pub(crate) fn yaml_atom_hints(u: &UnresolvedEntry) -> String {
    u.atoms
        .iter()
        .map(|a| yaml_atom_hint(a))
        .collect::<Vec<_>>()
        .join(", ")
}

/// T9.11's second half. `lute-trace` composes its mock diagnostics for
/// `lute trace`'s command line (`--choice id=arm`, `--state path=value`,
/// `--fact`, `--event`, `--accepted-quest`, `--entry`), but in a `*.test.yaml` the same input
/// arrived as a YAML KEY. Printing the message verbatim names a syntax the
/// file cannot use. This rewrites the flag spelling to the key spelling and
/// nothing else — the codes, ids, values and clause citations are
/// `lute-trace`'s and stay exactly as written.
pub(crate) fn yaml_key_spelling(message: &str) -> String {
    // Round-5 T3-12: a backticked mock hint (`` `--fact "f"` ``, `` `--state
    // p=<value>` ``, a refused `--choice`'s premise) becomes the YAML entry
    // a test writes, as an unresolved atom's hint does ([`yaml_atom_hint`]).
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find("`--") {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else { break };
        let inner = &after[..end];
        out.push_str(&rest[..start]);
        if inner.starts_with("--state ") || inner.starts_with("--fact ") {
            out.push_str(&yaml_atom_hint(inner));
        } else {
            out.push('`');
            out.push_str(inner);
            out.push('`');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    for (flag, key) in [
        ("--choice ", "choose: "),
        ("--state ", "state: "),
        ("--fact ", "facts: "),
        ("--event ", "events: "),
        ("--accepted-quest ", "accepts: "),
        ("--entry ", "entry: "),
        ("--beat ", "beat: "),
    ] {
        out = out.replace(flag, key);
    }
    out
}

/// Render a YAML scalar to its literal TEXT form, matching the shape
/// `lute-trace`'s mock parser coerces `state:` values through (bool/number/
/// string). A non-scalar yields `None`.
pub(crate) fn yaml_scalar_text(v: &yaml_serde::Value) -> Option<String> {
    match v {
        yaml_serde::Value::Bool(b) => Some(b.to_string()),
        yaml_serde::Value::Number(n) => Some(n.to_string()),
        yaml_serde::Value::String(s) => Some(s.clone()),
        _ => None,
    }
}
