//! The authoring surface as deterministic JSON.

use std::collections::BTreeSet;

use lute_check::{CheckInput, RelVocab};
use lute_manifest::relations::KindShape;

use super::attr_type_str;
use super::type_labels::{literal_json, namespace_str, state_type_str};

/// Assemble the deterministic JSON authoring surface: every map is a BTreeMap
/// (key-sorted by construction) and every array is emitted in a stable order
/// (directives by name, state paths by path, components by name; attrs/params in
/// declaration order). `enums`/`assetKinds`/`providers` come straight off the
/// string (see `attr_type_str`/`state_type_str`). `branch_paths` marks the ACTUAL
/// implicit choice slots so their enum domains gain `unset` (matching compile).
/// `rel_vocab` is the ALREADY-MERGED relational vocabulary `fold_env` computes
/// (dsl 0.3.0 §3/§4, spec §5) — entity kinds, relations (+arity/domains/
/// `derive`), seed facts, rules, and project-level `enums:` — surfaced here
/// verbatim, no new resolution. Reserved quest paths and `occasion.*` are
/// not state the document declares: `stateSchema` leaves them out
/// (`reservedQuestPaths`, `enginePaths` and each occasion's `payload` list
/// them), and marks every other engine-owned path `owner: engine`.
pub(crate) fn authoring_surface(
    input: &CheckInput,
    state: &lute_check::StateView,
    rel_vocab: &RelVocab,
    branch_paths: &BTreeSet<String>,
    domains: &std::collections::BTreeMap<String, lute_manifest::snapshot::Domain>,
) -> serde_json::Value {
    use serde_json::{Map, Value};
    let snap = &input.snapshot();

    // Directives: BTreeMap key == directive name ⇒ iteration is name-sorted.
    // Attrs keep declaration order (their authoring/positional order).
    let directives: Vec<Value> = snap
        .directives
        .values()
        .filter(|d| snap.permissions.allows_directive(&d.name))
        .filter(|d| {
            d.bridge.as_ref().is_none_or(|bridge| {
                snap.permissions
                    .allows_bridge(&bridge.service, &bridge.operation)
            })
        })
        .map(|d| {
            let attrs: Vec<Value> = d
                .attrs
                .iter()
                .map(|a| {
                    let (ty, domain) = attr_type_str(&a.ty);
                    let mut o = Map::new();
                    o.insert("name".into(), a.name.clone().into());
                    o.insert("type".into(), ty.into());
                    o.insert("required".into(), a.required.into());
                    if let Some(dom) = domain {
                        o.insert("domain".into(), dom.into());
                    }
                    if let Some(def) = &a.default {
                        o.insert("default".into(), literal_json(def));
                    }
                    Value::Object(o)
                })
                .collect();
            let mut o = Map::new();
            o.insert("name".into(), d.name.clone().into());
            if let Some(layer) = &d.layer {
                o.insert("layer".into(), layer.clone().into());
            }
            o.insert("attrs".into(), attrs.into());
            o.insert("semantics".into(), d.semantics.clone().into());
            // plugin §7.4, dsl 0.27.0 §4: what a call writes / asserts / retracts.
            if let Some(effects) = d.effects.as_ref().filter(|e| !e.is_empty()) {
                o.insert(
                    "effects".into(),
                    serde_json::to_value(effects).unwrap_or(Value::Null),
                );
            }
            Value::Object(o)
        })
        .collect();

    // Bridge/reward vocabularies are authoring surfaces, not merely metadata.
    // Keep only entries admitted by the same effective snapshot policy the
    // checker and compiler enforce.
    let bridges: Vec<Value> = snap
        .bridge_capabilities
        .values()
        .filter(|bridge| {
            snap.permissions
                .allows_bridge(&bridge.service, &bridge.operation)
        })
        .map(|bridge| serde_json::to_value(bridge).unwrap_or(Value::Null))
        .collect();
    let reward_kinds = if snap.permissions.allows_rewards() {
        serde_json::to_value(&snap.reward_kinds).unwrap_or_else(|_| serde_json::json!({}))
    } else {
        serde_json::json!({})
    };

    // Folded state schema: BTreeMap key == path ⇒ iteration is path-sorted.
    let state_schema: Vec<Value> = state
        .iter()
        .filter(|(path, _)| {
            lute_manifest::semantics::cel_paths::reserved_path(path).is_none()
                && !path.starts_with("occasion.")
        })
        .map(|(path, decl)| {
            // A path folded from a real `<branch>`/`<hub>` is an implicit choice
            // slot: its authorable enum domain is choice ids ∪ `unset` (compile's
            // state-table domain), NOT the folded members alone. Author enums at
            // any other path are not in `branch_paths` and keep their members.
            let (ty, domain) = state_type_str(branch_paths.contains(path.as_ref()), &decl.ty);
            let mut o = Map::new();
            o.insert("path".into(), path.to_string().into());
            o.insert("type".into(), ty.into());
            o.insert("namespace".into(), namespace_str(decl.namespace).into());
            // dsl 0.22.0 §1.2: engine-owned paths are read-only to content —
            // declared `owner: engine`, or in a namespace the engine owns
            // (`scene.choices.*`, `clock.*`, `prev.*` …).
            if let Some(owner) = &decl.owner {
                o.insert(
                    "owner".into(),
                    serde_json::to_value(owner).unwrap_or(Value::Null),
                );
            } else if lute_check::cel_paths::is_engine_owned_path(&path) {
                o.insert("owner".into(), "engine".into());
            }
            if let Some(def) = &decl.default {
                o.insert("default".into(), literal_json(def));
            }
            if let Some(dom) = domain {
                o.insert("domain".into(), dom.into());
            }
            Value::Object(o)
        })
        .collect();

    // Imported components (dsl §13): BTreeMap key == name ⇒ name-sorted; params
    // keep source (named-arg binding) order. A declared `default:` (dsl 0.26.0
    // §3) rides as `default`, a `@def` default by its name as written.
    let components: Vec<Value> = input
        .components
        .table
        .iter()
        .map(|(name, def)| {
            let params: Vec<Value> = def
                .params
                .iter()
                .map(|(pname, pty)| {
                    // dsl 0.24.0 §4: a `speaker` param is typed `string` in
                    // `params` and named in `speakers`.
                    let (ty, domain) = if def.speakers.contains(pname) {
                        ("speaker".to_string(), None)
                    } else {
                        attr_type_str(pty)
                    };
                    let mut o = Map::new();
                    o.insert("name".into(), pname.clone().into());
                    o.insert("type".into(), ty.into());
                    if let Some(dom) = domain {
                        o.insert("domain".into(), dom.into());
                    }
                    match def.defaults.get(pname) {
                        Some(lute_syntax::ast::AttrValue::Str(s)) => {
                            o.insert("default".into(), s.clone().into());
                        }
                        Some(lute_syntax::ast::AttrValue::Ref(slot)) => {
                            o.insert("default".into(), slot.raw.clone().into());
                        }
                        Some(lute_syntax::ast::AttrValue::BoolTrue) => {
                            o.insert("default".into(), "true".into());
                        }
                        None => {}
                    }
                    Value::Object(o)
                })
                .collect();
            let mut o = Map::new();
            o.insert("name".into(), name.clone().into());
            o.insert("params".into(), params.into());
            if def.effects {
                o.insert("effects".into(), true.into());
            }
            // dsl 0.27.0 §6: a beat template's header (`<beat use="name">`).
            if let Some(t) = &def.beat {
                o.insert("template".into(), true.into());
                let header: Map<String, Value> = t
                    .keys
                    .iter()
                    .map(|k| (k.key.clone(), k.raw.clone().into()))
                    .collect();
                o.insert("beat".into(), header.into());
            }
            Value::Object(o)
        })
        .collect();

    // Entity kinds (dsl 0.3.0 §3.1): BTreeMap key == name ⇒ name-sorted. A
    // closed kind (`members: [...]`) carries its member list; an `open: true`
    // kind carries no member list (any id is legal); `Invalid` (neither/both)
    // is preserved as data (rel_schema.rs's discipline) rather than hidden.
    let entities: Vec<Value> = rel_vocab
        .kinds
        .iter()
        .map(|(name, decl)| {
            let mut o = Map::new();
            o.insert("name".into(), name.clone().into());
            match &decl.shape {
                KindShape::Members(members) => {
                    o.insert("shape".into(), "members".into());
                    o.insert("members".into(), members.clone().into());
                }
                KindShape::Open => {
                    o.insert("shape".into(), "open".into());
                }
                KindShape::Invalid => {
                    o.insert("shape".into(), "invalid".into());
                }
            }
            // dsl 0.27.0 §7: the display text `{{…}}` renders per member.
            if !decl.labels.is_empty() {
                let text: serde_json::Map<String, Value> = decl
                    .labels
                    .iter()
                    .map(|(m, l)| (m.clone(), l.text.clone().into()))
                    .collect();
                o.insert("labels".into(), Value::Object(text));
            }
            Value::Object(o)
        })
        .collect();

    // Relations (dsl 0.3.0 §4): BTreeMap key == name ⇒ name-sorted. `args` is
    // the ordered argument-domain (entity kind or enum) list; `arity` is its
    // length, surfaced explicitly so an AI need not count. `derive: true`
    // marks a Datalog-derived relation (no direct write tier, `tier_of`).
    let relations: Vec<Value> = rel_vocab
        .relations
        .iter()
        .map(|(name, decl)| {
            let mut o = Map::new();
            o.insert("name".into(), name.clone().into());
            o.insert("arity".into(), decl.args.len().into());
            o.insert("args".into(), decl.args.clone().into());
            o.insert("derive".into(), decl.derive.into());
            // The write tier (`run` when unset) and whether only the engine
            // asserts it (`reserved: true`) — a derived relation has neither.
            if !decl.derive {
                o.insert(
                    "tier".into(),
                    decl.tier.clone().unwrap_or_else(|| "run".into()).into(),
                );
            }
            o.insert("reserved".into(), decl.reserved.into());
            Value::Object(o)
        })
        .collect();

    // Seed facts (dsl 0.3.0 §4, D12): raw source text, in declaration order
    // (a `Vec`, not name-keyed — authoring order is meaningful, unlike the
    // name-sorted maps above).
    let facts: Vec<Value> = rel_vocab
        .facts
        .iter()
        .map(|f| Value::String(f.raw.clone()))
        .collect();

    // Rules (dsl 0.3.0 §7.1): raw source text, declaration order.
    let rules: Vec<Value> = rel_vocab
        .rules
        .iter()
        .map(|r| Value::String(r.raw.clone()))
        .collect();

    // dsl 0.5.1 §3: the fixed, always-present set of content-line delivery
    // flags — `{mono}`/`{os}`/`{vo}` — with their normative meanings, in
    // spec declaration order.
    let delivery_flags: Vec<Value> = [
        (
            "mono",
            "interior monologue / thought (not spoken aloud in-scene); only the document's \
             point of view (`pov:`, else the project's `defaults.pov`) or a speaker its \
             `monoSpeakers:` lists may speak it (E-MONO-POV / E-MONO-NO-POV)",
        ),
        (
            "os",
            "off-screen: the speaker is heard but not currently staged/visible",
        ),
        (
            "vo",
            "voiceover: narration-style delivery layered over the scene",
        ),
    ]
    .into_iter()
    .map(|(flag, meaning)| {
        let mut o = Map::new();
        o.insert("flag".into(), flag.into());
        o.insert("meaning".into(), meaning.into());
        Value::Object(o)
    })
    .collect();

    let mut root = Map::new();
    root.insert("capabilitySnapshot".into(), snap.version.clone().into());
    root.insert(
        "permissions".into(),
        serde_json::to_value(&snap.permissions)
            .unwrap_or_else(|_| serde_json::json!({ "layers": [] })),
    );
    root.insert("directives".into(), directives.into());
    root.insert("bridges".into(), bridges.into());
    root.insert("rewardKinds".into(), reward_kinds);
    // dsl 0.23.0 §7: the declared cast (plugins ∪ imported schemas) the
    // speakers are checked against; omitted while speakers are shape-only.
    let cast = lute_check::declared_cast(input.snapshot(), input.imports(), &[]);
    if !cast.is_empty() {
        root.insert(
            "cast".into(),
            serde_json::to_value(&cast).unwrap_or_else(|_| serde_json::json!({})),
        );
    }
    // dsl 0.21.0 §2: the occasion vocabulary beats answer with `on:`
    // (empty = shape-only). Key-sorted by the snapshot's BTreeMap.
    root.insert(
        "occasions".into(),
        serde_json::to_value(&snap.occasions).unwrap_or_else(|_| serde_json::json!({})),
    );
    // 0.50.0 §4.3: the host tokens a bare `{{name}}` may name — listed once a
    // plugin declares one, so a project with only `userName` keeps its
    // surface.
    if snap.host_tokens.values().any(|t| !t.is_core()) {
        let tokens: Vec<Value> = snap
            .host_tokens
            .iter()
            .map(|(name, t)| {
                serde_json::json!({
                    "name": name,
                    "type": serde_json::to_value(&t.ty).unwrap_or(Value::Null),
                    "plugin": t.plugin,
                })
            })
            .collect();
        root.insert("hostTokens".into(), tokens.into());
    }
    root.insert(
        "questsAllowed".into(),
        snap.permissions.allows_quests().into(),
    );
    // enums/assetKinds/providers are BTreeMaps on the snapshot: their serde-JSON
    // objects are key-sorted by construction. `to_value` is infallible for these
    // concrete shapes; a defensive empty-object fallback keeps the surface total.
    root.insert(
        "enums".into(),
        serde_json::to_value(&snap.enums).unwrap_or_else(|_| serde_json::json!({})),
    );
    root.insert(
        "assetKinds".into(),
        serde_json::to_value(&snap.asset_kinds).unwrap_or_else(|_| serde_json::json!({})),
    );
    root.insert(
        "providers".into(),
        serde_json::to_value(&snap.providers).unwrap_or_else(|_| serde_json::json!({})),
    );
    root.insert("stateSchema".into(), state_schema.into());
    root.insert("components".into(), components.into());
    // Relational vocabulary (dsl 0.3.0 §3/§4, spec §5) — `entities`/`relations`/
    // `facts`/`rules` are new keys; `projectEnums` is the project-level
    // `enums:` (`rel_vocab.enums`), kept under its OWN key so it never
    // clobbers the plugin/core `enums` key above (a distinct vocabulary).
    root.insert("entities".into(), entities.into());
    root.insert("relations".into(), relations.into());
    root.insert("facts".into(), facts.into());
    root.insert("rules".into(), rules.into());
    root.insert(
        "projectEnums".into(),
        serde_json::to_value(&rel_vocab.enums).unwrap_or_else(|_| serde_json::json!({})),
    );
    // dsl 0.5.1 §3: the fixed delivery-flag vocabulary.
    root.insert("deliveryFlags".into(), delivery_flags.into());
    root.insert("textModifiers".into(), text_modifiers(domains));
    Value::Object(root)
}

/// dsl 0.37.0 §3.6: the inline text modifiers a content line's text may
/// carry — the two core ones (fixed) and, when the project declares the
/// `textStyle` domain, its members as text-style spans.
fn text_modifiers(
    domains: &std::collections::BTreeMap<String, lute_manifest::snapshot::Domain>,
) -> serde_json::Value {
    let mut o = serde_json::Map::new();
    o.insert(
        "core".into(),
        serde_json::json!([
            {
                "name": "pause",
                "form": "leaf",
                "syntax": ":pause{s=0.5}",
                "meaning": "a pause of `s` seconds (required, non-negative) at that point of the line",
            },
            {
                "name": "speed",
                "form": "span",
                "syntax": ":speed[text]{rate=1.25}",
                "meaning": "the wrapped text is delivered at `rate` (required, positive); a nested speed uses the innermost rate",
            },
        ]),
    );
    if let Some(style) = domains.get(lute_check::content_line::TEXT_STYLE_DOMAIN) {
        o.insert("textStyle".into(), style.members.clone().into());
    }
    o.insert(
        "lowering".into(),
        "the IR `text` is the plain derivation (markup removed, escapes decoded, `{{…}}` kept, \
         one `placeholders` entry each); a modified line adds `segments`: text runs \
         {text, styles?, rate?} and {pause} leaves; in `text`, segment runs and `texts` a \
         literal `{{` is written `\\{{` and a literal backslash directly before `{{` is doubled"
            .into(),
    );
    serde_json::Value::Object(o)
}
