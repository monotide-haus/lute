//! The authoring surface as a human outline.

use std::fmt::Write as _;

use crate::context;

/// The attribute a `{ fromAttr: … }` names — `{ name: <attr> }` in a path
/// segment, the bare name in a write value.
fn from_attr_name(v: &serde_json::Value) -> &str {
    v.as_str().or_else(|| v["name"].as_str()).unwrap_or("")
}

/// A directive's declared write, read aloud: `= true`, `= <attr>` (the
/// value the call passes), `= bridge result `passed``, `+= 1`, `-= <attr>`.
fn write_value_outline(v: &serde_json::Value) -> (&'static str, String) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a whole double below 1e15 in magnitude (checked by the guard), so the cast is exact"
    )]
    let number = |n: &serde_json::Value| match n.as_f64() {
        Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
        _ => n.to_string(),
    };
    if let Some(field) = v
        .get("fromBridgeResult")
        .and_then(serde_json::Value::as_str)
    {
        return ("=", format!("bridge result `{field}`"));
    }
    if let Some(a) = v.get("fromAttr") {
        return ("=", format!("<{}>", from_attr_name(a)));
    }
    if let Some(op) = v.get("op").and_then(serde_json::Value::as_str) {
        let by = match v.get("by") {
            Some(b) if b.is_number() => number(b),
            Some(b) => format!("<{}>", from_attr_name(&b["fromAttr"])),
            None => "1".into(),
        };
        return (if op == "decrement" { "-=" } else { "+=" }, by);
    }
    (
        "=",
        if v.is_number() {
            number(v)
        } else {
            v.to_string()
        },
    )
}

/// The effective permission layers, read aloud: `unrestricted` with none;
/// else each layer's restricted categories (an absent one is unrestricted).
fn permissions_outline(p: &serde_json::Value) -> String {
    let layers: Vec<String> = p["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|layer| {
            let parts: Vec<String> = layer
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| match (v.as_array(), v.as_bool()) {
                    (Some(xs), _) if xs.is_empty() => format!("{k}: none"),
                    (Some(xs), _) => format!(
                        "{k}: {}",
                        xs.iter()
                            .filter_map(|x| x.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    (_, Some(true)) => format!("{k}: allowed"),
                    (_, Some(false)) => format!("{k}: denied"),
                    _ => format!("{k}: {v}"),
                })
                .collect();
            if parts.is_empty() {
                "unrestricted".into()
            } else {
                parts.join("; ")
            }
        })
        .collect();
    match layers.as_slice() {
        [] => "unrestricted".into(),
        [one] => one.clone(),
        many => many
            .iter()
            .enumerate()
            .map(|(i, l)| format!("layer {}: {l}", i + 1))
            .collect::<Vec<_>>()
            .join(" | "),
    }
}

/// A compact human outline of the authoring surface (non-`--json` mode): the
/// capabilitySnapshot, directive names + attr keys + semantics flags, enum
/// names WITH their members, state paths (with enum domains), the referenced
/// reserved quest paths (dsl 0.5.1 §2), the relational vocabulary (entity
/// kinds, relations w/ arity+domains+`derive`, seed facts, rules,
/// project-level enums), the fixed delivery-flag vocabulary (dsl 0.5.1 §3),
/// and component names. `--json` is the machine surface; this is a short
/// at-a-glance view.
pub(crate) fn context_outline(surface: &serde_json::Value) -> String {
    let mut out = String::new();
    out.push_str("\nCEL conditions (standard CEL profile):\n");
    out.push_str(
        "  numbers: int and double are distinct; arithmetic/comparison do not mix them; \
use int(x) or double(x) explicitly; int / int truncates toward zero; % is int-only\n",
    );
    out.push_str(
        "  presence: has(path) tests whether path has an effective value; \
\"key\" in map tests key presence\n",
    );
    out.push_str("  host functions:\n");
    out.push_str("    holds(string, list(dyn)) -> bool\n");
    out.push_str("    count(string, list(dyn)) -> int\n");
    out.push_str("    countDistinct(string, list(dyn), int) -> int\n");
    out.push_str("    validAt(string, list(dyn), int) -> bool\n");
    out.push_str("    now() -> int\n");
    out.push_str("    visited(string) -> bool\n");
    out.push_str(
        "  relation arguments: use list form, e.g. holds('inParty', ['elena', '_']); \
single quotes are required inside double-quoted attributes\n",
    );
    let _ = writeln!(
        out,
        "capabilitySnapshot: {}",
        surface["capabilitySnapshot"].as_str().unwrap_or("")
    );
    let permissions = permissions_outline(&surface["permissions"]);
    let _ = writeln!(
        out,
        "permissions: {permissions} (authoring/compile-time restrictions; not runtime sandbox enforcement)"
    );
    if let Some(dirs) = surface["directives"].as_array() {
        let _ = writeln!(out, "directives ({}):", dirs.len());
        for d in dirs {
            let name = d["name"].as_str().unwrap_or("");
            let layer = d["layer"].as_str().map_or_default(|l| format!(" [{l}]"));
            // The attribute types the checker holds each value to.
            let attrs: Vec<String> = d["attrs"].as_array().map_or_default(|a| {
                a.iter()
                    .map(|x| {
                        let dom = x["domain"].as_array().map_or_default(|d| {
                            let m: Vec<&str> = d.iter().filter_map(|v| v.as_str()).collect();
                            format!("[{}]", m.join(", "))
                        });
                        let req = if x["required"].as_bool().unwrap_or(false) {
                            " (required)"
                        } else {
                            ""
                        };
                        format!(
                            "{}: {}{dom}{req}",
                            x["name"].as_str().unwrap_or(""),
                            x["type"].as_str().unwrap_or("")
                        )
                    })
                    .collect()
            });
            // #32 / T2.5: `--json` has always carried these and the human
            // outline dropped them. `mayExitCharacter` is the machine-readable
            // statement that `::actor` is the construct that ends a presence,
            // and it is on no page of the shipped website.
            let semantics: Vec<&str> = d["semantics"]
                .as_array()
                .map_or_default(|a| a.iter().filter_map(|x| x.as_str()).collect());
            let sem = if semantics.is_empty() {
                String::new()
            } else {
                format!("   [{}]", semantics.join(" "))
            };
            let _ = writeln!(out, "  {name}{layer}: {}{sem}", attrs.join(", "));
            let effects = &d["effects"];
            let mut parts = Vec::new();
            for w in effects["writes"].as_array().into_iter().flatten() {
                let mut path = vec![w["scope"].as_str().unwrap_or("").to_string()];
                for seg in w["path"].as_array().into_iter().flatten() {
                    path.push(match seg.as_str() {
                        Some(s) => s.to_string(),
                        None => format!("<{}>", from_attr_name(&seg["fromAttr"])),
                    });
                }
                let (op, value) = write_value_outline(&w["value"]);
                parts.push(format!("writes {} {op} {value}", path.join(".")));
            }
            for (key, verb) in [("asserts", "asserts"), ("retracts", "retracts")] {
                for f in effects[key].as_array().into_iter().flatten() {
                    parts.push(format!("{verb} {}", f.as_str().unwrap_or("")));
                }
            }
            if !parts.is_empty() {
                let _ = writeln!(out, "    effects: {}", parts.join("; "));
            }
        }
    }
    if let Some(bridges) = surface["bridges"].as_array() {
        let _ = writeln!(out, "bridges ({}):", bridges.len());
        for bridge in bridges {
            let service = bridge["service"].as_str().unwrap_or("");
            let operation = bridge["operation"].as_str().unwrap_or("");
            let _ = writeln!(out, "  {service}/{operation}");
        }
    }
    if let Some(cast) = surface.get("cast").and_then(serde_json::Value::as_object) {
        let _ = writeln!(out, "cast ({}):", cast.len());
        for (id, m) in cast {
            match m["name"].as_str() {
                Some(name) => {
                    let _ = writeln!(out, "  {id} — {name}");
                }
                None => {
                    let _ = writeln!(out, "  {id}");
                }
            }
        }
    }
    if let Some(reward_kinds) = surface["rewardKinds"].as_object() {
        let _ = writeln!(out, "rewardKinds ({}):", reward_kinds.len());
        for name in reward_kinds.keys() {
            let _ = writeln!(out, "  {name}");
        }
    }
    if let Some(tokens) = surface
        .get("hostTokens")
        .and_then(serde_json::Value::as_array)
    {
        let _ = writeln!(out, "hostTokens ({}):", tokens.len());
        for t in tokens {
            let ty = match &t["type"] {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let _ = writeln!(
                out,
                "  {{{{{}}}}}: {ty} ({})",
                t["name"].as_str().unwrap_or(""),
                t["plugin"].as_str().unwrap_or("")
            );
        }
    }
    if let Some(occasions) = surface["occasions"].as_object() {
        let _ = writeln!(out, "occasions ({}):", occasions.len());
        for (name, o) in occasions {
            let select = o["select"].as_str().unwrap_or("first");
            // dsl 0.22.0 §8: a domain target names its vocabulary.
            let target = match &o["target"] {
                serde_json::Value::Bool(true) => ", target".to_string(),
                serde_json::Value::Object(d) => format!(
                    ", target: {}.<{}>",
                    d.get("prefix").and_then(|v| v.as_str()).unwrap_or(""),
                    d.get("entity").and_then(|v| v.as_str()).unwrap_or("")
                ),
                _ => String::new(),
            };
            // dsl 0.27.0 §3/§4: the typed payload and the gate.
            let mut extra = String::new();
            if let Some(payload) = o["payload"].as_object() {
                // Payload, not state: each field is read as
                // `occasion.payload.<field>` in a beat answering it.
                let fields: Vec<String> = payload
                    .iter()
                    .map(|(f, ty)| match ty.as_str() {
                        Some(t) => format!("occasion.payload.{f}: {t}"),
                        None => format!("occasion.payload.{f}: {ty}"),
                    })
                    .collect();
                let _ = write!(extra, ", payload: {{ {} }}", fields.join(", "));
            }
            if let Some(gate) = o["raisedWhen"].as_str() {
                let _ = write!(extra, ", raisedWhen: {gate}");
            }
            // dsl 0.24.0 §2: `on=` objectives judged before the beats.
            if let Some(judge) = o["judge"].as_str() {
                let _ = write!(extra, ", judge: {judge}");
            }
            if o["outsideRun"].as_bool() == Some(true) {
                extra.push_str(", outsideRun");
            }
            let description = o["description"]
                .as_str()
                .map_or_default(|d| format!(" — {d}"));
            let _ = writeln!(
                out,
                "  {name} (select: {select}{target}{extra}){description}"
            );
        }
    }
    let _ = writeln!(
        out,
        "questsAllowed: {}",
        surface["questsAllowed"].as_bool().unwrap_or(true)
    );
    if let Some(enums) = surface["enums"].as_object() {
        // Members, not just names (spec §5) — an author choosing an
        // `emotion="…"` value sees the legal set without `--json`.
        let _ = writeln!(out, "enums ({}):", enums.len());
        for (name, members) in enums {
            let member_strs: Vec<&str> = members
                .as_array()
                .map_or_default(|a| a.iter().filter_map(|x| x.as_str()).collect());
            let _ = writeln!(out, "  {name}: {}", member_strs.join(", "));
        }
    }
    if let Some(state) = surface["stateSchema"].as_array() {
        let _ = writeln!(out, "stateSchema ({}):", state.len());
        for s in state {
            let path = crate::output::spelled_path(s["path"].as_str().unwrap_or(""));
            let ty = s["type"].as_str().unwrap_or("");
            let dom = s["domain"].as_array().map_or_default(|d| {
                let members: Vec<&str> = d.iter().filter_map(|x| x.as_str()).collect();
                format!(" [{}]", members.join(", "))
            });
            let owner = s["owner"]
                .as_str()
                .map_or_default(|o| format!(" (owner: {o})"));
            let _ = writeln!(out, "  {path}: {ty}{dom}{owner}");
        }
    }
    // Every reserved path of every declared (or read) quest, typed by the
    // checker's reserved-path table — never part of `stateSchema`.
    if let Some(reserved) = surface["reservedQuestPaths"].as_array()
        && !reserved.is_empty()
    {
        let _ = writeln!(
            out,
            "reservedQuestPaths ({}; engine-owned, read-only):",
            reserved.len()
        );
        for s in reserved {
            let path = crate::output::spelled_path(s["path"].as_str().unwrap_or(""));
            let ty = s["type"].as_str().unwrap_or("");
            let dom = s["domain"].as_array().map_or_default(|d| {
                let members: Vec<&str> = d.iter().filter_map(|x| x.as_str()).collect();
                format!(" [{}]", members.join(", "))
            });
            let _ = writeln!(out, "  {path}: {ty}{dom}");
        }
    }
    // dsl 0.5.1 §3: the fixed `{mono}`/`{os}`/`{vo}` delivery-flag
    // vocabulary — always present (a document either uses a flag or
    // doesn't; the set itself is fixed and never varies per document).
    if let Some(flags) = surface["deliveryFlags"].as_array() {
        let _ = writeln!(out, "deliveryFlags ({}):", flags.len());
        for f in flags {
            let flag = f["flag"].as_str().unwrap_or("");
            let meaning = f["meaning"].as_str().unwrap_or("");
            let _ = writeln!(out, "  {{{flag}}}: {meaning}");
        }
    }
    // dsl 0.37.0 §3.6: the inline text modifiers.
    let mods = &surface["textModifiers"];
    if mods.is_object() {
        let _ = writeln!(out, "textModifiers (inline, content-line text only):");
        for m in mods["core"].as_array().into_iter().flatten() {
            let _ = writeln!(
                out,
                "  {} [{}]: {}",
                m["syntax"].as_str().unwrap_or(""),
                m["form"].as_str().unwrap_or(""),
                m["meaning"].as_str().unwrap_or("")
            );
        }
        match mods["textStyle"].as_array() {
            Some(styles) => {
                let spans: Vec<String> = styles
                    .iter()
                    .filter_map(|s| s.as_str())
                    .map(|s| format!(":{s}[text]"))
                    .collect();
                let _ = writeln!(out, "  textStyle spans (no attrs): {}", spans.join(", "));
            }
            None => {
                let _ = writeln!(
                    out,
                    "  textStyle: not declared (declare `textStyle` in `enums:` for style spans)"
                );
            }
        }
        let _ = writeln!(out, "  {}", mods["lowering"].as_str().unwrap_or(""));
    }
    // Relational vocabulary (dsl 0.3.0 §3/§4, spec §5): entity kinds,
    // relations (name/arity/domains/derive), seed facts, rules, and the
    // project-level `enums:` — kept separate from the plugin/core `enums`
    // block above.
    if let Some(entities) = surface["entities"].as_array()
        && !entities.is_empty()
    {
        let _ = writeln!(out, "entities ({}):", entities.len());
        for e in entities {
            let name = e["name"].as_str().unwrap_or("");
            let shape = e["shape"].as_str().unwrap_or("");
            if shape == "members" {
                // dsl 0.27.0 §7: a labelled member shows its display text.
                let members: Vec<String> = e["members"].as_array().map_or_default(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .map(|m| match e["labels"][m].as_str() {
                            Some(label) => format!("{m} ({label:?})"),
                            None => m.to_string(),
                        })
                        .collect()
                });
                let _ = writeln!(out, "  {name}: {}", members.join(", "));
            } else {
                let _ = writeln!(out, "  {name}: {shape}");
            }
        }
    }
    if let Some(relations) = surface["relations"].as_array()
        && !relations.is_empty()
    {
        let _ = writeln!(out, "relations ({}):", relations.len());
        for r in relations {
            let name = r["name"].as_str().unwrap_or("");
            let arity = r["arity"].as_u64().unwrap_or(0);
            let args: Vec<&str> = r["args"]
                .as_array()
                .map_or_default(|a| a.iter().filter_map(|x| x.as_str()).collect());
            // `[derive]`, or the write tier plus `reserved` (engine-asserted).
            let tag = if r["derive"].as_bool().unwrap_or(false) {
                " [derive]".to_string()
            } else {
                let tier = r["tier"].as_str().unwrap_or("run");
                if r["reserved"].as_bool().unwrap_or(false) {
                    format!(" [{tier}, reserved]")
                } else {
                    format!(" [{tier}]")
                }
            };
            let _ = writeln!(out, "  {name}/{arity}({}){tag}", args.join(", "));
        }
    }
    if let Some(facts) = surface["facts"].as_array()
        && !facts.is_empty()
    {
        let _ = writeln!(out, "facts ({}):", facts.len());
        for f in facts {
            let _ = writeln!(out, "  {}", f.as_str().unwrap_or(""));
        }
    }
    if let Some(rules) = surface["rules"].as_array()
        && !rules.is_empty()
    {
        let _ = writeln!(out, "rules ({}):", rules.len());
        for r in rules {
            let _ = writeln!(out, "  {}", r.as_str().unwrap_or(""));
        }
    }
    if let Some(penums) = surface["projectEnums"].as_object()
        && !penums.is_empty()
    {
        let _ = writeln!(out, "projectEnums ({}):", penums.len());
        for (name, members) in penums {
            let member_strs: Vec<&str> = members
                .as_array()
                .map_or_default(|a| a.iter().filter_map(|x| x.as_str()).collect());
            let _ = writeln!(out, "  {name}: {}", member_strs.join(", "));
        }
    }
    if let Some(comps) = surface["components"].as_array()
        && !comps.is_empty()
    {
        // Signatures, not just names: `::use` binds these by name.
        let _ = writeln!(out, "components ({}):", comps.len());
        for c in comps {
            let params: Vec<String> = c["params"].as_array().map_or_default(|ps| {
                ps.iter()
                    .map(|p| {
                        let dom = p["domain"].as_array().map_or_default(|d| {
                            let m: Vec<&str> = d.iter().filter_map(|x| x.as_str()).collect();
                            format!("[{}]", m.join(", "))
                        });
                        // `= <default>`: a string default quoted,
                        // anything else (enum member, number, `@def`)
                        // as written.
                        let default = match p["default"].as_str() {
                            Some(d) if p["type"] == "string" && !d.starts_with('@') => {
                                format!(" = {d:?}")
                            }
                            Some(d) => format!(" = {d}"),
                            None => String::new(),
                        };
                        format!(
                            "{}: {}{dom}{default}",
                            p["name"].as_str().unwrap_or(""),
                            p["type"].as_str().unwrap_or("")
                        )
                    })
                    .collect()
            });
            let mut tags = Vec::new();
            if c["template"].as_bool() == Some(true) {
                tags.push(format!(
                    "template: <beat use=\"{}\">",
                    c["name"].as_str().unwrap_or("")
                ));
            }
            if c["effects"].as_bool() == Some(true) {
                tags.push("effects: its body may write state".to_string());
            }
            let tags = if tags.is_empty() {
                String::new()
            } else {
                format!("   [{}]", tags.join("; "))
            };
            let _ = writeln!(
                out,
                "  {}({}){tags}",
                c["name"].as_str().unwrap_or(""),
                params.join(", ")
            );
            // dsl 0.27.0 §6: a beat template's header, for `<beat use>`.
            if let Some(header) = c["beat"].as_object() {
                let keys: Vec<String> = header
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or("")))
                    .collect();
                let _ = writeln!(out, "    beat: {}", keys.join(", "));
            }
        }
    }
    context::outline_extras(&mut out, surface);
    out
}
