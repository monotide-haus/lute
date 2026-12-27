//! The `--node` and `--at` reports as text lines.

use std::fmt::Write as _;

/// The entries of a report's array; none when it is not one.
fn rows(value: &serde_json::Value) -> &[serde_json::Value] {
    value.as_array().map_or_default(Vec::as_slice)
}

/// A report value as a line shows it: a string without its quotes.
fn plain(value: &serde_json::Value) -> std::borrow::Cow<'_, str> {
    match value.as_str() {
        Some(text) => text.into(),
        None => value.to_string().into(),
    }
}

/// The values of a report's array, comma-separated.
fn listed(value: &serde_json::Value) -> String {
    rows(value).iter().map(plain).collect::<Vec<_>>().join(", ")
}

/// ` (<file>:<line>)`, or nothing for what has no file.
fn located(file: &serde_json::Value, line: &serde_json::Value) -> String {
    match (file.as_str(), line.as_u64()) {
        (Some(file), Some(line)) => format!(" ({file}:{line})"),
        (Some(file), None) => format!(" ({file})"),
        (None, _) => String::new(),
    }
}

/// The `--node` report as lines: every member of the JSON answer, under its
/// name there.
pub(crate) fn node_outline(report: &serde_json::Value) -> String {
    let mut out = String::new();
    let target = &report["target"];
    let _ = writeln!(
        out,
        "target: {}:{}",
        plain(&target["kind"]),
        plain(&target["key"])
    );
    if let Some(file) = target["file"].as_str() {
        let span = &target["span"];
        match (span["line"].as_u64(), span["column"].as_u64()) {
            (Some(line), Some(column)) => {
                let _ = writeln!(
                    out,
                    "  file: {file}:{line}:{column} (bytes {}..{})",
                    span["byteStart"], span["byteEnd"]
                );
            }
            _ => {
                let _ = writeln!(out, "  file: {file}");
            }
        }
    }
    if let Some(identity) = target["identity"].as_object() {
        let parts = identity
            .iter()
            .map(|(name, value)| format!("{name}={}", plain(value)))
            .collect::<Vec<_>>();
        let _ = writeln!(out, "  identity: {}", parts.join(", "));
    }
    if let Some(excerpt) = target["excerpt"].as_str() {
        let _ = writeln!(out, "  excerpt:");
        for line in excerpt.lines() {
            let _ = writeln!(out, "    {line}");
        }
    }
    let _ = writeln!(
        out,
        "projectRevision: {}",
        plain(&report["projectRevision"])
    );
    if let Some(files) = report["files"].as_object() {
        let _ = writeln!(out, "files ({}):", files.len());
        for (file, revision) in files {
            let _ = writeln!(out, "  {file}: {}", plain(revision));
        }
    }
    for (group, name) in [
        ("declared", "reads"),
        ("declared", "writes"),
        ("declared", "queries"),
        ("declared", "asserts"),
        ("references", "in"),
        ("references", "out"),
    ] {
        let edges = rows(&report[group][name]);
        let _ = writeln!(out, "{group}.{name} ({}):", edges.len());
        for edge in edges {
            let _ = writeln!(
                out,
                "  {} [{}] {}: {}{}",
                plain(&edge["node"]),
                plain(&edge["evidence"]),
                plain(&edge["kind"]),
                plain(&edge["reason"]),
                located(&edge["file"], &edge["span"]["line"])
            );
        }
    }
    let affected = rows(&report["affected"]);
    let _ = writeln!(out, "affected ({}):", affected.len());
    for item in affected {
        let speaker = item["speaker"]
            .as_str()
            .map_or_default(|speaker| format!(" @{speaker}"));
        let _ = writeln!(
            out,
            "  {} [{}]{speaker}{}",
            plain(&item["key"]),
            plain(&item["evidence"]),
            located(&item["file"], &item["line"])
        );
        for link in rows(&item["reasons"]) {
            let _ = writeln!(
                out,
                "    - {}: {}{}",
                plain(&link["edge"]),
                plain(&link["reason"]),
                located(&link["file"], &link["line"])
            );
        }
    }
    for name in ["tests", "plays"] {
        let scripts = rows(&report[name]);
        let _ = writeln!(out, "{name} ({}):", scripts.len());
        for script in scripts {
            let _ = writeln!(
                out,
                "  {} [{}; {}]",
                plain(&script["file"]),
                plain(&script["classification"]),
                plain(&script["evidence"])
            );
        }
    }
    let vocabulary = &report["vocabulary"];
    for name in ["relations", "state", "defs"] {
        let _ = writeln!(
            out,
            "vocabulary.{name} ({}): {}",
            rows(&vocabulary[name]).len(),
            listed(&vocabulary[name])
        );
    }
    let enums = rows(&vocabulary["enums"]);
    let _ = writeln!(out, "vocabulary.enums ({}):", enums.len());
    for declared in enums {
        let _ = writeln!(
            out,
            "  {}: {}",
            plain(&declared["path"]),
            listed(&declared["members"])
        );
    }
    let omitted = rows(&report["notIncluded"]);
    let _ = writeln!(out, "notIncluded ({}):", omitted.len());
    for record in omitted {
        let limit = record["limit"]
            .as_u64()
            .map_or_default(|limit| format!(", limit {limit}"));
        let _ = writeln!(
            out,
            "  {}: {} of {} omitted ({}{limit})",
            plain(&record["kind"]),
            record["omitted"],
            record["available"],
            plain(&record["reason"])
        );
    }
    out
}

/// The `--at` report as lines.
pub(crate) fn position_outline(report: &serde_json::Value) -> String {
    let mut out = String::new();
    let cursor = &report["cursor"];
    if cursor.is_null() {
        let _ = writeln!(out, "cursor: none");
    } else {
        let span = &cursor["span"];
        let _ = writeln!(
            out,
            "cursor: {} at {}:{} (bytes {}..{})",
            plain(&cursor["kind"]),
            span["line"],
            span["column"],
            span["byte_start"],
            span["byte_end"]
        );
    }
    let _ = writeln!(
        out,
        "expectedType: {}",
        report["expectedType"].as_str().unwrap_or("none")
    );
    let symbols = rows(&report["visibleSymbols"]);
    let _ = writeln!(out, "visibleSymbols ({}):", symbols.len());
    for symbol in symbols {
        let ty = symbol["type"]
            .as_str()
            .map_or_default(|ty| format!(": {ty}"));
        let members = if symbol["members"].is_array() {
            format!(" [{}]", listed(&symbol["members"]))
        } else {
            String::new()
        };
        let declaration = &symbol["declaration"];
        let _ = writeln!(
            out,
            "  {} [{}]{ty}{members}{}",
            plain(&symbol["name"]),
            plain(&symbol["kind"]),
            located(&declaration["file"], &declaration["span"]["line"])
        );
    }
    out
}
