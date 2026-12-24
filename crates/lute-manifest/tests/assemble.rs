use lute_manifest::assemble::{AssembleError, assemble_snapshot};
use lute_manifest::loader::LoadedPlugin;
use lute_manifest::resolve::{ActivePlugin, InstalledPlugin, InstalledPlugins};
use lute_manifest::schema::{
    AssetKindDecl, AssetResolve, AttrDecl, DirectiveDecl, EventDecl, Lowering, PluginManifest,
};
use lute_manifest::stamps::{DeclaredStampAttr, StampSurface};
use lute_manifest::types::Type;
use std::collections::BTreeMap;

fn plugin_with_directive(id: &str, dname: &str) -> LoadedPlugin {
    LoadedPlugin {
        manifest: PluginManifest {
            id: id.into(),
            version: "0.1.0".into(),
            kind: "capability".into(),
            depends: vec![],
            exports: BTreeMap::new(),
            options: vec![],
        },
        directives: vec![DirectiveDecl {
            name: dname.into(),
            layer: Some("bridge".into()),
            attrs: vec![AttrDecl {
                name: "x".into(),
                required: false,
                ty: Type::Bool,
                default: None,
            }],
            semantics: vec![],
            state: None,
            effects: None,
            bridge: None,
            lower: Lowering::Builtin {
                kind: "builtin".into(),
                name: "n".into(),
            },
        }],
        enums: BTreeMap::new(),
        state_shapes: vec![],
        state_templates: vec![],
        providers: vec![],
        bridge: vec![],
        defs: vec![],
        frontmatter: BTreeMap::new(),
        asset_kinds: vec![],
        events: vec![],
        stamp_attrs: vec![],
        reward_kinds: vec![],
        occasions: vec![],
        lints: vec![],
        cast: vec![],
        host_tokens: BTreeMap::new(),
        sites: Default::default(),
        invalid: Vec::new(),
        docs: BTreeMap::new(),
    }
}

#[test]
fn active_plugin_directive_lands_in_snapshot() {
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin {
                loaded: plugin_with_directive("arcia.minigame", "minigame"),
            },
        )]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(
        snap.directive("minigame").is_some(),
        "plugin directive merged"
    );
    assert!(snap.directive("bg").is_some(), "core directive retained");
    assert!(!snap.version.is_empty());
}

/// plugin §6.7: a plugin's `docs/<name>.md` reaches the snapshot for the
/// declaration it names and changes nothing of the capability surface, so
/// no artifact is restamped by writing documentation.
#[test]
fn plugin_docs_do_not_change_the_capability_version() {
    let assemble = |docs: BTreeMap<String, String>| {
        let mut pkg = plugin_with_directive("arcia.minigame", "minigame");
        pkg.docs = docs;
        let reg = InstalledPlugins {
            by_id: BTreeMap::from([(
                "arcia.minigame".to_string(),
                InstalledPlugin { loaded: pkg },
            )]),
            ..Default::default()
        };
        let active = vec![ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        }];
        assemble_snapshot(&active, &reg).0
    };
    let plain = assemble(BTreeMap::new());
    let documented = assemble(BTreeMap::from([(
        "minigame".to_string(),
        "Plays a minigame.".to_string(),
    )]));
    assert_eq!(
        documented.doc("directive", "minigame"),
        Some("Plays a minigame.")
    );
    assert_eq!(documented.version, plain.version);
}

#[test]
fn inactive_plugin_is_indexed_not_merged() {
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin {
                loaded: plugin_with_directive("arcia.minigame", "minigame"),
            },
        )]),
        ..Default::default()
    };
    // only core active
    let active = vec![ActivePlugin {
        id: "lute.core".into(),
        options: BTreeMap::new(),
    }];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(
        snap.directive("minigame").is_none(),
        "inactive directive must NOT merge"
    );
    assert_eq!(
        snap.inactive.get("minigame"),
        Some(&"arcia.minigame".to_string())
    );
}

#[test]
fn plugin_directive_with_bad_semantics_flag_is_rejected() {
    let mut pkg = plugin_with_directive("a.bad", "boom");
    pkg.directives[0].semantics = vec!["totallyMadeUp".into()];
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([("a.bad".to_string(), InstalledPlugin { loaded: pkg })]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "a.bad".into(),
            options: BTreeMap::new(),
        },
    ];
    let (_snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            lute_manifest::assemble::AssembleError::InvalidDirective { .. }
        )),
        "{errs:?}"
    );
}

#[test]
fn cyclic_state_shapes_are_rejected() {
    use lute_manifest::schema::StateShape;
    use lute_manifest::types::Field;
    // A.child -> shape B, B.parent -> shape A: a mutual cycle.
    let mut pkg = plugin_with_directive("a.cyc", "cyc");
    pkg.state_shapes.push(StateShape {
        name: "A".into(),
        fields: vec![Field {
            name: "child".into(),
            ty: Type::Bool,
            default: None,
            required: false,
            shape: Some("B".into()),
        }],
    });
    pkg.state_shapes.push(StateShape {
        name: "B".into(),
        fields: vec![Field {
            name: "parent".into(),
            ty: Type::Bool,
            default: None,
            required: false,
            shape: Some("A".into()),
        }],
    });
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([("a.cyc".to_string(), InstalledPlugin { loaded: pkg })]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "a.cyc".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        snap.state_shapes.contains_key("A") && snap.state_shapes.contains_key("B"),
        "shapes must be merged into the snapshot"
    );
    let cyc: std::collections::BTreeSet<String> = errs
        .iter()
        .filter_map(|e| match e {
            lute_manifest::assemble::AssembleError::CyclicStateShape { shape } => {
                Some(shape.clone())
            }
            _ => None,
        })
        .collect();
    assert!(
        cyc.contains("A") && cyc.contains("B"),
        "both cycle members reported, got {cyc:?}"
    );
}

/// A shape whose field references itself (S -> S) is a self-cycle: it must be
/// reported exactly once, as just "S".
#[test]
fn self_cycle_state_shape_reports_single_member() {
    use lute_manifest::schema::StateShape;
    use lute_manifest::types::Field;
    let mut pkg = plugin_with_directive("a.self", "sel");
    pkg.state_shapes.push(StateShape {
        name: "S".into(),
        fields: vec![Field {
            name: "me".into(),
            ty: Type::Bool,
            default: None,
            required: false,
            shape: Some("S".into()),
        }],
    });
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([("a.self".to_string(), InstalledPlugin { loaded: pkg })]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "a.self".into(),
            options: BTreeMap::new(),
        },
    ];
    let (_snap, errs) = assemble_snapshot(&active, &reg);
    let cyc: Vec<String> = errs
        .iter()
        .filter_map(|e| match e {
            lute_manifest::assemble::AssembleError::CyclicStateShape { shape } => {
                Some(shape.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(cyc, vec!["S".to_string()], "self-cycle reports exactly [S]");
}

/// A diamond (A -> B, A -> C, B -> D, C -> D) is acyclic: it must report ZERO
/// cyclic state shapes despite the shared descendant D.
#[test]
fn acyclic_diamond_state_shapes_report_no_cycle() {
    use lute_manifest::schema::StateShape;
    use lute_manifest::types::Field;
    fn shape(name: &str, refs: &[&str]) -> StateShape {
        StateShape {
            name: name.into(),
            fields: refs
                .iter()
                .enumerate()
                .map(|(i, r)| Field {
                    name: format!("f{i}"),
                    ty: Type::Bool,
                    default: None,
                    required: false,
                    shape: Some((*r).into()),
                })
                .collect(),
        }
    }
    let mut pkg = plugin_with_directive("a.dia", "dia");
    pkg.state_shapes.push(shape("A", &["B", "C"]));
    pkg.state_shapes.push(shape("B", &["D"]));
    pkg.state_shapes.push(shape("C", &["D"]));
    pkg.state_shapes.push(shape("D", &[]));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([("a.dia".to_string(), InstalledPlugin { loaded: pkg })]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "a.dia".into(),
            options: BTreeMap::new(),
        },
    ];
    let (_snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        !errs.iter().any(|e| matches!(
            e,
            lute_manifest::assemble::AssembleError::CyclicStateShape { .. }
        )),
        "acyclic diamond must report no cycle, got {errs:?}"
    );
}

fn asset_kind(kind: &str) -> AssetKindDecl {
    AssetKindDecl {
        kind: kind.into(),
        sep: ".".into(),
        resolve: AssetResolve::Compose,
        segments: vec![],
        provider: None,
        match_: vec![],
        aliases: BTreeMap::new(),
        fallback: vec![],
        persistence: None,
    }
}

#[test]
fn assemble_merges_asset_kinds() {
    let mut pkg = plugin_with_directive("arcia.minigame", "minigame");
    pkg.asset_kinds.push(asset_kind("CH"));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin { loaded: pkg },
        )]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(
        snap.asset_kinds.contains_key("CH"),
        "plugin asset kind merged into snapshot"
    );
}

#[test]
fn assemble_rejects_cross_plugin_asset_kind_dup() {
    let mut a = plugin_with_directive("plug.a", "da");
    a.asset_kinds.push(asset_kind("CH"));
    let mut b = plugin_with_directive("plug.b", "db");
    b.asset_kinds.push(asset_kind("CH"));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([
            ("plug.a".to_string(), InstalledPlugin { loaded: a }),
            ("plug.b".to_string(), InstalledPlugin { loaded: b }),
        ]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.a".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.b".into(),
            options: BTreeMap::new(),
        },
    ];
    let (_snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            lute_manifest::assemble::AssembleError::DuplicateAcrossPlugins { kind, id, .. }
                if kind == "assetKind" && id == "CH"
        )),
        "cross-plugin dup asset kind must be DuplicateAcrossPlugins{{kind:\"assetKind\"}}, got {errs:?}"
    );
}

/// A plugin with one directive (`plugin_with_directive`) plus a single enum
/// declaration — the `enums` export that A2 folds into `snap.domains`.
fn plugin_with_enum(id: &str, dname: &str, ename: &str, members: &[&str]) -> LoadedPlugin {
    let mut p = plugin_with_directive(id, dname);
    p.enums.insert(
        ename.into(),
        lute_manifest::snapshot::Domain {
            members: members
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
            ..Default::default()
        },
    );
    p
}

#[test]
fn assemble_rejects_cross_plugin_domain_dup() {
    // "genre" (not a `lute.core` baseline enum — see enums.yaml) keeps this
    // a pure plugin-vs-plugin collision; core-seeded domains (foundation A2
    // hardening) are covered separately.
    let a = plugin_with_enum("plug.a", "da", "genre", &["calm"]);
    let b = plugin_with_enum("plug.b", "db", "genre", &["tense"]);
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([
            ("plug.a".to_string(), InstalledPlugin { loaded: a }),
            ("plug.b".to_string(), InstalledPlugin { loaded: b }),
        ]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.a".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.b".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.iter().any(|e| e.code() == "E-DOMAIN-DUP"),
        "cross-plugin dup enum name must emit E-DOMAIN-DUP on `domains`, got {errs:?}"
    );
    // first owner wins: `genre` keeps plug.a's members, plug.b's are dropped.
    assert_eq!(
        snap.domains.get("genre").map(|d| d.members.clone()),
        Some(vec!["calm".to_string()])
    );
}

#[test]
fn assemble_unions_distinct_domain_names() {
    // "genre"/"tone" (neither is a `lute.core` baseline enum) keep this
    // scoped to plugin-vs-plugin union, not core-shadowing.
    let a = plugin_with_enum("plug.a", "da", "genre", &["calm"]);
    let b = plugin_with_enum("plug.b", "db", "tone", &["formal"]);
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([
            ("plug.a".to_string(), InstalledPlugin { loaded: a }),
            ("plug.b".to_string(), InstalledPlugin { loaded: b }),
        ]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.a".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.b".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        !errs.iter().any(|e| e.code() == "E-DOMAIN-DUP"),
        "distinct enum names must union, not dup, got {errs:?}"
    );
    assert_eq!(
        snap.domains.get("genre").map(|d| d.members.clone()),
        Some(vec!["calm".to_string()])
    );
    assert_eq!(
        snap.domains.get("tone").map(|d| d.members.clone()),
        Some(vec!["formal".to_string()])
    );
}

/// A directive whose attr is typed `assetKind(kind)`, with `assetId` name.
fn directive_with_asset_ref(dname: &str, kind: &str) -> DirectiveDecl {
    DirectiveDecl {
        name: dname.into(),
        layer: None,
        attrs: vec![AttrDecl {
            name: "assetId".into(),
            required: true,
            ty: Type::AssetKind(kind.into()),
            default: None,
        }],
        semantics: vec![],
        state: None,
        effects: None,
        bridge: None,
        lower: Lowering::Builtin {
            kind: "builtin".into(),
            name: "n".into(),
        },
    }
}

#[test]
fn assemble_rejects_unknown_asset_kind() {
    use lute_manifest::assemble::AssembleError;
    let mut pkg = plugin_with_directive("arcia.minigame", "minigame");
    // `CH` is declared, so a directive referencing it must NOT error.
    pkg.asset_kinds.push(asset_kind("CH"));
    pkg.directives
        .push(directive_with_asset_ref("present", "CH"));
    // `NOPE` is never declared/assembled: a dangling assetKind ref.
    pkg.directives
        .push(directive_with_asset_ref("dangling", "NOPE"));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin { loaded: pkg },
        )]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let (_snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            AssembleError::UnknownAssetKind { directive, attr, kind }
                if directive == "dangling" && attr == "assetId" && kind == "NOPE"
        )),
        "dangling assetKind ref must be UnknownAssetKind{{kind:\"NOPE\"}}, got {errs:?}"
    );
    assert!(
        !errs.iter().any(|e| matches!(
            e,
            AssembleError::UnknownAssetKind { kind, .. } if kind == "CH"
        )),
        "a present assetKind ref must not error, got {errs:?}"
    );
    assert_eq!(
        AssembleError::UnknownAssetKind {
            directive: "d".into(),
            attr: "a".into(),
            kind: "k".into(),
        }
        .code(),
        "E-PLUGIN-UNKNOWN-ASSETKIND"
    );
}

fn event_decl(name: &str) -> EventDecl {
    EventDecl { name: name.into() }
}

#[test]
fn assemble_merges_events() {
    let mut pkg = plugin_with_directive("arcia.minigame", "minigame");
    pkg.events.push(event_decl("combatEnd"));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin { loaded: pkg },
        )]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(
        snap.events.contains_key("combatEnd"),
        "plugin event merged into snapshot"
    );
}

#[test]
fn assemble_rejects_cross_plugin_event_dup() {
    let mut a = plugin_with_directive("plug.a", "da");
    a.events.push(event_decl("combatEnd"));
    let mut b = plugin_with_directive("plug.b", "db");
    b.events.push(event_decl("combatEnd"));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([
            ("plug.a".to_string(), InstalledPlugin { loaded: a }),
            ("plug.b".to_string(), InstalledPlugin { loaded: b }),
        ]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.a".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.b".into(),
            options: BTreeMap::new(),
        },
    ];
    let (_snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            lute_manifest::assemble::AssembleError::DuplicateAcrossPlugins { kind, id, .. }
                if kind == "event" && id == "combatEnd"
        )),
        "cross-plugin dup event must be DuplicateAcrossPlugins{{kind:\"event\"}}, got {errs:?}"
    );
}

#[test]
fn assemble_rejects_reserved_builtin_event_name() {
    let mut pkg = plugin_with_directive("arcia.minigame", "minigame");
    pkg.events.push(event_decl("questComplete"));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin { loaded: pkg },
        )]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let (_snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            lute_manifest::assemble::AssembleError::ReservedName { id, .. } if id == "questComplete"
        )),
        "reserved builtin lifecycle event name must be ReservedName, got {errs:?}"
    );
}

/// dsl 0.28.0 §1 (T1-11): a plugin directive named like a core statement
/// (`use`, `set`, `assert`, `retract`, `accept`, `body`), a core block tag
/// (`match`, `branch`, `hub`, `choice`, `when`, `otherwise`, `entry`, `beat`,
/// and the quest surface `on`/`quest`/`objective`) or a `lute.core`
/// directive (`end`, `mark`, `bg`) used to load silently while content kept
/// reading the core one. Each is `E-PLUGIN-RESERVED-NAME` saying what the
/// name already is, and the directive is not merged.
#[test]
fn assemble_rejects_core_names_as_plugin_directive_names() {
    for (reserved, says) in [
        (
            "use",
            "it is a core statement: content always reads `::use{…}`",
        ),
        ("set", "reads `::set{…}` as the core one"),
        ("assert", "a core statement"),
        ("retract", "reads `::retract{…}` as the core one"),
        ("accept", "a core statement"),
        ("body", "a core statement"),
        (
            "match",
            "it is a core block tag (`<match>`), which content always reads",
        ),
        ("branch", "a core block tag"),
        ("hub", "(`<hub>`)"),
        ("choice", "a core block tag"),
        ("when", "a core block tag"),
        ("otherwise", "a core block tag"),
        ("entry", "a core block tag"),
        ("beat", "a core block tag"),
        ("on", "a core block tag"),
        ("quest", "(`<quest>`)"),
        ("objective", "a core block tag"),
        (
            "end",
            "it is a core directive, which content always reads as the core `::end`",
        ),
        ("label", "the core `::label`"),
        ("bg", "a core directive"),
    ] {
        let reg = InstalledPlugins {
            by_id: BTreeMap::from([(
                "arcia.minigame".to_string(),
                InstalledPlugin {
                    loaded: plugin_with_directive("arcia.minigame", reserved),
                },
            )]),
            ..Default::default()
        };
        let active = vec![
            ActivePlugin {
                id: "lute.core".into(),
                options: BTreeMap::new(),
            },
            ActivePlugin {
                id: "arcia.minigame".into(),
                options: BTreeMap::new(),
            },
        ];
        let (snap, errs) = assemble_snapshot(&active, &reg);
        assert_eq!(errs.len(), 1, "{reserved}: {errs:?}");
        assert_eq!(errs[0].code(), "E-PLUGIN-RESERVED-NAME", "{reserved}");
        let msg = errs[0].to_string();
        assert!(msg.contains(says), "{reserved}: {msg}");
        assert!(
            msg.contains("cannot name a plugin directive"),
            "{reserved}: {msg}"
        );
        let core_owned = ["end", "label", "bg"].contains(&reserved);
        assert_eq!(
            snap.directive(reserved).is_some(),
            core_owned,
            "reserved directive `{reserved}` must not be merged (a core one stays core's)"
        );
        if core_owned {
            assert_eq!(snap.directive_owners[reserved], "lute.core");
        }
    }
}

/// T1-11 / audit#32: the refusal points at the plugin file and line, and an
/// occasion named like a lifecycle event is refused too (still merged, so the
/// beats answering it are not unknown besides).
#[test]
fn reserved_plugin_names_point_at_their_file_and_line() {
    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute_reserved_site");
    let pkg = root.join("p");
    std::fs::create_dir_all(pkg.join("directives")).unwrap();
    std::fs::create_dir_all(pkg.join("occasions")).unwrap();
    std::fs::write(
        pkg.join("plugin.yaml"),
        "id: p\nversion: 0.1.0\nkind: capability\n\
         exports: { directives: directives/, occasions: occasions/ }\n",
    )
    .unwrap();
    std::fs::write(
        pkg.join("directives/d.yaml"),
        "directives:\n  - name: give\n  - name: use\n    attrs: [ { name: item, type: string } ]\n",
    )
    .unwrap();
    std::fs::write(
        pkg.join("occasions/o.yaml"),
        "occasions:\n  talk: {}\n  questComplete: {}\n",
    )
    .unwrap();
    let (reg, lerrs) = lute_manifest::loader::load_plugins_dir(&root);
    assert!(lerrs.is_empty(), "{lerrs:?}");
    let active = vec![ActivePlugin {
        id: "p".into(),
        options: BTreeMap::new(),
    }];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    let msgs: Vec<String> = errs.iter().map(ToString::to_string).collect();
    assert_eq!(msgs.len(), 2, "{msgs:?}");
    assert!(
        msgs.iter().any(|m| m.contains(
            "d.yaml:3:11: plugin `p`: `use` cannot name a plugin directive because it is a core \
                 statement"
        )),
        "{msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains(
            "o.yaml:3:3: plugin `p`: `questComplete` cannot name a plugin occasion because it is an \
             engine lifecycle event (`<on event=\"questComplete\">`)"
        )),
        "{msgs:?}"
    );
    assert!(snap.directive("give").is_some() && snap.directive("use").is_none());
    assert!(snap.occasions.contains_key("questComplete"));
}

/// A cast id two plugins declare names both files and lines, anchored at the
/// later plugin's declaration; the first plugin's member is kept.
#[test]
fn cross_plugin_duplicate_names_both_files() {
    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute_dup_across");
    for (id, name) in [("east", "Captain Orla"), ("isles", "Orla Again")] {
        let pkg = root.join(id);
        std::fs::create_dir_all(pkg.join("cast")).unwrap();
        std::fs::write(
            pkg.join("plugin.yaml"),
            format!("id: {id}\nversion: 0.1.0\nkind: capability\nexports: {{ cast: cast/ }}\n"),
        )
        .unwrap();
        std::fs::write(
            pkg.join("cast/c.yaml"),
            format!("cast:\n  {id}Guide: {{ name: Guide }}\n  orla: {{ name: {name} }}\n"),
        )
        .unwrap();
    }
    let (reg, lerrs) = lute_manifest::loader::load_plugins_dir(&root);
    assert!(lerrs.is_empty(), "{lerrs:?}");
    let active: Vec<ActivePlugin> = ["east", "isles"]
        .map(|id| ActivePlugin {
            id: id.into(),
            options: BTreeMap::new(),
        })
        .into();
    let (snap, errs) = assemble_snapshot(&active, &reg);
    let msgs: Vec<String> = errs.iter().map(ToString::to_string).collect();
    let [msg] = msgs.as_slice() else {
        panic!("expected one duplicate, got {msgs:?}");
    };
    let file = |id: &str| root.join(id).join("cast").join("c.yaml");
    let (later, first) = (file("isles"), file("east"));
    let (later, first) = (later.display(), first.display());
    assert!(
        msg.starts_with(&format!(
            "{later}:3:3: cast `orla` is declared by both `east` (at {first}:3) and `isles`"
        )),
        "{msg}"
    );
    assert_eq!(snap.cast["orla"].name.as_deref(), Some("Captain Orla"));
}

/// A plugin directive whose lone attr is named `attr_name` (instead of the
/// default `x` used by [`plugin_with_directive`]).
fn plugin_with_directive_attr(id: &str, dname: &str, attr_name: &str) -> LoadedPlugin {
    let mut p = plugin_with_directive(id, dname);
    p.directives[0].attrs[0].name = attr_name.into();
    p
}

/// plugin §14 / Appendix C4: every key the CORE stamp owns — the dsl §7.5/§10
/// timing keys `at`/`duration`/`delay`/`wait` PLUS `timeline`/`provenance`/
/// `source` — is reserved against a plugin's directive attrs. Each, used as a
/// plugin directive's attr name, must be rejected as `ReservedStampAttr`
/// (`E-PLUGIN-RESERVED-STAMP-ATTR`) and the offending directive must NOT be
/// merged into the snapshot.
#[test]
fn assemble_rejects_reserved_stamp_attr_names_on_plugin_directives() {
    for reserved in [
        "at",
        "duration",
        "delay",
        "wait",
        "timeline",
        "timing",
        "provenance",
        "source",
    ] {
        let reg = InstalledPlugins {
            by_id: BTreeMap::from([(
                "arcia.minigame".to_string(),
                InstalledPlugin {
                    loaded: plugin_with_directive_attr("arcia.minigame", "minigame", reserved),
                },
            )]),
            ..Default::default()
        };
        let active = vec![
            ActivePlugin {
                id: "lute.core".into(),
                options: BTreeMap::new(),
            },
            ActivePlugin {
                id: "arcia.minigame".into(),
                options: BTreeMap::new(),
            },
        ];
        let (snap, errs) = assemble_snapshot(&active, &reg);
        let hit = errs
            .iter()
            .find(|e| matches!(
                e,
                lute_manifest::assemble::AssembleError::ReservedStampAttr { plugin, name, shadows: None }
                    if name == reserved && plugin == "arcia.minigame"
            ))
            .unwrap_or_else(|| {
                panic!("reserved stamp attr `{reserved}` on a plugin directive must be ReservedStampAttr, got {errs:?}")
            });
        assert_eq!(hit.code(), "E-PLUGIN-RESERVED-STAMP-ATTR");
        assert_eq!(
            hit.to_string(),
            format!(
                "plugin `arcia.minigame` declares reserved stamp attribute `{reserved}`; \
                 `at`/`duration`/`delay`/`wait`/`timeline`/`timing`/`provenance`/`source` \
                 are owned by the core stamp (plugin §14)"
            )
        );
        assert!(
            snap.directive("minigame").is_none(),
            "a plugin directive declaring reserved stamp attr `{reserved}` must not be merged"
        );
    }
}

/// The SAME reservation on the OTHER surface: a `stampAttrs` entry naming a
/// core stamp key is rejected and never merged, while its non-reserved
/// siblings in the same export still land in `snapshot.stamp_attrs`.
#[test]
fn assemble_rejects_reserved_names_in_stamp_attrs_export() {
    for reserved in [
        "at",
        "duration",
        "delay",
        "wait",
        "timeline",
        "timing",
        "provenance",
        "source",
    ] {
        let mut p = plugin_with_directive("arcia.minigame", "minigame");
        p.stamp_attrs = cross_cutting(vec![
            AttrDecl {
                name: reserved.into(),
                required: false,
                ty: Type::Str,
                default: None,
            },
            AttrDecl {
                name: "bonusId".into(),
                required: false,
                ty: Type::Str,
                default: None,
            },
        ]);
        let reg = InstalledPlugins {
            by_id: BTreeMap::from([("arcia.minigame".to_string(), InstalledPlugin { loaded: p })]),
            ..Default::default()
        };
        let active = vec![
            ActivePlugin {
                id: "lute.core".into(),
                options: BTreeMap::new(),
            },
            ActivePlugin {
                id: "arcia.minigame".into(),
                options: BTreeMap::new(),
            },
        ];
        let (snap, errs) = assemble_snapshot(&active, &reg);
        assert!(
            errs.iter()
                .any(|e| e.code() == "E-PLUGIN-RESERVED-STAMP-ATTR"),
            "reserved `stampAttrs` name `{reserved}` must be rejected, got {errs:?}"
        );
        assert!(
            !snap.stamp_attrs.contains(reserved),
            "reserved `stampAttrs` name `{reserved}` must NOT be merged"
        );
        assert!(
            snap.stamp_attrs.contains("bonusId"),
            "a non-reserved sibling in the same export must still merge"
        );
    }
}

/// The three attribute types no authored scalar can satisfy (0.49.0 §3.2).
fn structured_types() -> [Type; 3] {
    use lute_manifest::types::Field;
    [
        Type::List(Box::new(Type::Enum(vec!["a".into(), "b".into()]))),
        Type::Map {
            key: Box::new(Type::Str),
            value: Box::new(Type::Int),
        },
        Type::Record(vec![Field {
            name: "x".into(),
            ty: Type::Int,
            default: None,
            required: false,
            shape: None,
        }]),
    ]
}

fn assemble_one(
    p: LoadedPlugin,
) -> (
    lute_manifest::snapshot::CapabilitySnapshot,
    Vec<AssembleError>,
) {
    let id = p.manifest.id.clone();
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(id.clone(), InstalledPlugin { loaded: p })]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id,
            options: BTreeMap::new(),
        },
    ];
    assemble_snapshot(&active, &reg)
}

/// #176: a directive attribute declared `list`/`map`/`record` is refused as
/// `E-PLUGIN-INVALID-DIRECTIVE`, naming the directive and the attribute. The
/// hint (0.51.0 §7) offers the scalar decompositions, `text` included.
#[test]
fn a_structured_directive_attr_type_is_refused() {
    for ty in structured_types() {
        let mut p = plugin_with_directive("arcia.minigame", "tagged");
        p.directives[0].attrs[0].name = "tags".into();
        p.directives[0].attrs[0].ty = ty.clone();
        let (_, errs) = assemble_one(p);
        let shown = lute_manifest::types::type_str(&ty);
        assert_eq!(
            errs,
            [AssembleError::InvalidDirective {
                plugin: "arcia.minigame".into(),
                directive: "tagged".into(),
                code: "E-PLUGIN-INVALID-DIRECTIVE",
                msg: format!(
                    "directive `::tagged` declares attribute `tags` as `{shown}`; an attribute \
                     value is written as one scalar (string, number, bool, an enum or entity \
                     member, a provider or asset id), so no `.lute` value can satisfy a `list`, \
                     `map` or `record` (structured attribute values are not supported yet): \
                     where it fits, give each field its own attribute (a stamp can be scoped to \
                     its surfaces with `on:`), use a `text` attribute for player-visible text in \
                     several languages, or write a list of options as `<choice>` elements"
                ),
            }]
        );
    }
}

/// #176: a `stampAttrs` entry declared `list`/`map`/`record` is refused the
/// same way and never merged; a scalar sibling still merges. A stamp cannot
/// be `text`, so its hint has no `text` clause (0.51.0 §7).
#[test]
fn a_structured_stamp_attr_type_is_refused() {
    for ty in structured_types() {
        let mut p = plugin_with_directive("arcia.minigame", "minigame");
        p.stamp_attrs = cross_cutting(vec![
            AttrDecl {
                name: "tags".into(),
                required: false,
                ty: ty.clone(),
                default: None,
            },
            AttrDecl {
                name: "bonusId".into(),
                required: false,
                ty: Type::Str,
                default: None,
            },
        ]);
        let (snap, errs) = assemble_one(p);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code(), "E-PLUGIN-INVALID-DIRECTIVE");
        let msg = errs[0].to_string();
        assert_eq!(
            msg,
            format!(
                "plugin `arcia.minigame` declares stamp attribute `tags` as `{}`; an attribute \
                 value is written as one scalar (string, number, bool, an enum or entity member, \
                 a provider or asset id), so no `.lute` value can satisfy a `list`, `map` or \
                 `record` (structured attribute values are not supported yet): where it fits, \
                 give each field its own attribute (a stamp can be scoped to its surfaces with \
                 `on:`), or write a list of options as `<choice>` elements",
                lute_manifest::types::type_str(&ty)
            )
        );
        assert!(!snap.stamp_attrs.contains("tags"));
        assert!(snap.stamp_attrs.contains("bonusId"));
    }
}

/// 0.51.0 §5.1: a declaration that never came from a file is judged at
/// assembly — `text` on a builtin-lowered or bridge directive, with a
/// `default:`, or beside a declared `code` (`E-PLUGIN-PARSE`); a `text` stamp
/// is refused beside the structured types (`E-PLUGIN-INVALID-DIRECTIVE`).
#[test]
fn text_attrs_and_stamps_are_judged_at_assembly() {
    let mut p = plugin_with_directive("acme.ui", "banner");
    p.directives[0].layer = None;
    p.directives[0].attrs = vec![
        AttrDecl {
            name: "title".into(),
            required: false,
            ty: Type::Text,
            default: Some(lute_manifest::types::Literal::Str("hi".into())),
        },
        AttrDecl {
            name: "code".into(),
            required: false,
            ty: Type::Str,
            default: None,
        },
    ];
    let mut bridged = p.directives[0].clone();
    bridged.name = "ask".into();
    bridged.attrs.truncate(1);
    bridged.attrs[0].default = None;
    bridged.lower = Lowering::Passthrough;
    bridged.bridge = Some(lute_manifest::schema::BridgeRef {
        service: "chat".into(),
        operation: "ask".into(),
    });
    p.directives.push(bridged);
    p.stamp_attrs = cross_cutting(vec![AttrDecl {
        name: "note".into(),
        required: false,
        ty: Type::Text,
        default: None,
    }]);
    let (snap, errs) = assemble_one(p);
    let shown: Vec<(&str, String)> = errs.iter().map(|e| (e.code(), e.to_string())).collect();
    for (code, needle) in [
        (
            "E-PLUGIN-PARSE",
            "`title` of `::banner` is `text`, but `::banner` lowers through the builtin `n` \
             hook, which carries no localized text",
        ),
        (
            "E-PLUGIN-PARSE",
            "`title` of `::banner` is `text` with `default: \"hi\"`",
        ),
        (
            "E-PLUGIN-PARSE",
            "directive `::banner` declares an attribute `code` beside its `text` attribute \
             `title`",
        ),
        (
            "E-PLUGIN-PARSE",
            "`title` of `::ask` is `text`, but `::ask` is a bridge call (`bridge:`), whose \
             signature carries no localized text",
        ),
        (
            "E-PLUGIN-INVALID-DIRECTIVE",
            "plugin `acme.ui` declares stamp attribute `note` as `text`; `text` is admitted \
             only in the `attrs:` of a directive that compiles to a `plugin` record",
        ),
    ] {
        assert!(
            shown.iter().any(|(c, m)| *c == code && m.contains(needle)),
            "{code}: {needle}\n{shown:#?}"
        );
    }
    assert!(!snap.stamp_attrs.contains("note"));
}

/// A clean `stampAttrs` export merges into the snapshot AND moves
/// `capabilitySnapshot` — a changed cross-cutting vocabulary is a changed
/// capability surface (plugin §14.1). A plugin with NO `stampAttrs` must
/// hash identically to the pre-`stampAttrs` baseline (guarded fold).
#[test]
fn stamp_attrs_merge_and_participate_in_capability_version() {
    let base = plugin_with_directive("arcia.minigame", "minigame");
    let mut with_attrs = base.clone();
    with_attrs.stamp_attrs = cross_cutting(vec![
        AttrDecl {
            name: "bonusId".into(),
            required: false,
            ty: Type::Str,
            default: None,
        },
        AttrDecl {
            name: "bonusScore".into(),
            required: false,
            ty: Type::Int,
            default: None,
        },
    ]);
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let assemble = |loaded: LoadedPlugin| {
        let reg = InstalledPlugins {
            by_id: BTreeMap::from([("arcia.minigame".to_string(), InstalledPlugin { loaded })]),
            ..Default::default()
        };
        assemble_snapshot(&active, &reg)
    };

    let (plain, errs) = assemble(base);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(plain.stamp_attrs.is_empty());

    let (stamped, errs) = assemble(with_attrs);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(matches!(
        stamped
            .stamp_attrs
            .get(&StampSurface::Line, "bonusScore")
            .map(|a| &a.ty),
        Some(Type::Int)
    ));
    assert_ne!(
        plain.version, stamped.version,
        "a populated `stampAttrs` vocabulary must move `capabilitySnapshot`"
    );
}

/// Byte-stability guard for the guarded hash fold: an EMPTY `stamp_attrs`
/// must leave `capabilitySnapshot` byte-identical to a snapshot assembled
/// before the field existed — i.e. the core-only baseline is untouched.
#[test]
fn empty_stamp_attrs_leaves_capability_version_untouched() {
    let core = lute_manifest::core::load_core_snapshot();
    let mut probe = core.clone();
    probe.stamp_attrs = lute_manifest::stamps::StampAttrs::default();
    assert_eq!(
        core.version,
        lute_manifest::snapshot::capability_version(&probe),
        "an empty `stamp_attrs` must not perturb the core capabilitySnapshot"
    );
}

/// A plugin directive with an ordinary (non-reserved) attr name must assemble
/// clean, and `lute.core`'s OWN timing-keyed attrs (`camera`'s
/// `duration`/`delay`/`wait`, `video`'s `wait`) must survive assembly
/// untouched — the reservation is scoped to plugin exports only, never core's
/// own embedded declarations.
#[test]
fn assemble_leaves_core_timing_attrs_and_normal_plugin_attrs_untouched() {
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin {
                loaded: plugin_with_directive("arcia.minigame", "minigame"),
            },
        )]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(
        snap.directive("minigame").is_some(),
        "plugin directive with a normal (non-reserved) attr name must merge"
    );
    let camera = snap.directive("camera").expect("core `camera` directive");
    for reserved in ["duration", "delay", "wait"] {
        assert!(
            camera.attrs.iter().any(|a| a.name == reserved),
            "core `camera` must keep its own `{reserved}` attr"
        );
    }
    let video = snap.directive("video").expect("core `video` directive");
    assert!(
        video.attrs.iter().any(|a| a.name == "wait"),
        "core `video` must keep its own `wait` attr"
    );
}

// -------------------------------------------------------------------------
// dsl 0.16.0 §4: `rewardKinds:` — plugin-declared reward vocabulary. Merges
// like `events`, gated on target-provider existence like `assetKind` refs.
// -------------------------------------------------------------------------

use lute_manifest::schema::{ProviderDecl, RewardKindDecl, RewardTarget};

fn provider(name: &str) -> ProviderDecl {
    ProviderDecl {
        name: name.into(),
        id_shape: None,
        snapshot: "static".into(),
    }
}

fn reward_kind(name: &str, target: Option<&str>) -> RewardKindDecl {
    RewardKindDecl {
        name: name.into(),
        target: target.map(|p| RewardTarget {
            provider: Some(p.into()),
            ..Default::default()
        }),
        attrs: vec![],
        credits: None,
        effects: None,
    }
}

#[test]
fn assemble_merges_reward_kinds() {
    let mut pkg = plugin_with_directive("arcia.minigame", "minigame");
    pkg.providers.push(provider("item"));
    pkg.reward_kinds.push(reward_kind("SHARD", None));
    pkg.reward_kinds.push(reward_kind("ITEM", Some("item")));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin { loaded: pkg },
        )]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(
        snap.reward_kinds.contains_key("SHARD"),
        "shape-only reward kind must merge"
    );
    let item = snap
        .reward_kinds
        .get("ITEM")
        .expect("ITEM reward kind merged");
    assert_eq!(
        item.target
            .as_ref()
            .expect("ITEM target")
            .provider
            .as_deref(),
        Some("item"),
        "target contract must survive the merge verbatim"
    );
}

#[test]
fn assemble_rejects_cross_plugin_reward_kind_dup() {
    let mut a = plugin_with_directive("plug.a", "da");
    a.reward_kinds.push(reward_kind("SHARD", None));
    let mut b = plugin_with_directive("plug.b", "db");
    b.reward_kinds.push(reward_kind("SHARD", None));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([
            ("plug.a".to_string(), InstalledPlugin { loaded: a }),
            ("plug.b".to_string(), InstalledPlugin { loaded: b }),
        ]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.a".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "plug.b".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            lute_manifest::assemble::AssembleError::DuplicateAcrossPlugins { kind, id, first, second, .. }
                if kind == "rewardKind" && id == "SHARD" && first == "plug.a" && second == "plug.b"
        )),
        "cross-plugin dup rewardKind must be DuplicateAcrossPlugins{{kind:\"rewardKind\"}} with owner attribution, got {errs:?}"
    );
    // First owner wins: SHARD lands from `plug.a`, `plug.b`'s copy is dropped.
    assert!(snap.reward_kinds.contains_key("SHARD"));
}

#[test]
fn assemble_rejects_reward_kind_with_unknown_target_provider() {
    let mut pkg = plugin_with_directive("arcia.minigame", "minigame");
    // NO provider named `item` anywhere.
    pkg.reward_kinds.push(reward_kind("ITEM", Some("item")));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([(
            "arcia.minigame".to_string(),
            InstalledPlugin { loaded: pkg },
        )]),
        ..Default::default()
    };
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            lute_manifest::assemble::AssembleError::UnknownRewardKindTarget { plugin, kind, provider }
                if plugin == "arcia.minigame" && kind == "ITEM" && provider == "item"
        )),
        "reward kind pinning an absent provider must be UnknownRewardKindTarget, got {errs:?}"
    );
    assert!(
        !snap.reward_kinds.contains_key("ITEM"),
        "a kind with a dangling target must NOT be merged (checker would silently accept any target for it)"
    );
    assert_eq!(
        lute_manifest::assemble::AssembleError::UnknownRewardKindTarget {
            plugin: "p".into(),
            kind: "K".into(),
            provider: "prov".into(),
        }
        .code(),
        "E-PLUGIN-UNKNOWN-REWARD-TARGET"
    );
}

/// A target provider declared by a LATER-iterated plugin must still resolve —
/// target validation runs post-loop against the fully-merged providers map,
/// exactly like `validate_asset_kind_refs`.
#[test]
fn assemble_reward_kind_resolves_peer_declared_provider() {
    let mut kind_pkg = plugin_with_directive("arcia.rewards", "rewards");
    kind_pkg
        .reward_kinds
        .push(reward_kind("ITEM", Some("item")));
    let mut prov_pkg = plugin_with_directive("arcia.items", "items");
    prov_pkg.providers.push(provider("item"));
    let reg = InstalledPlugins {
        by_id: BTreeMap::from([
            (
                "arcia.rewards".to_string(),
                InstalledPlugin { loaded: kind_pkg },
            ),
            (
                "arcia.items".to_string(),
                InstalledPlugin { loaded: prov_pkg },
            ),
        ]),
        ..Default::default()
    };
    // `rewards` is active BEFORE `items` — verifies the post-loop validation.
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.rewards".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.items".into(),
            options: BTreeMap::new(),
        },
    ];
    let (snap, errs) = assemble_snapshot(&active, &reg);
    assert!(
        errs.is_empty(),
        "peer-declared provider must resolve: {errs:?}"
    );
    assert!(snap.reward_kinds.contains_key("ITEM"));
}

/// A clean `rewardKinds` export merges AND moves `capabilitySnapshot` — a
/// changed vocabulary IS a changed capability surface (spec D-E). Mirrors
/// the `stampAttrs` sibling below.
#[test]
fn reward_kinds_merge_and_participate_in_capability_version() {
    let base = plugin_with_directive("arcia.minigame", "minigame");
    let mut with_rk = base.clone();
    with_rk.reward_kinds.push(reward_kind("SHARD", None));
    let active = vec![
        ActivePlugin {
            id: "lute.core".into(),
            options: BTreeMap::new(),
        },
        ActivePlugin {
            id: "arcia.minigame".into(),
            options: BTreeMap::new(),
        },
    ];
    let assemble = |loaded: LoadedPlugin| {
        let reg = InstalledPlugins {
            by_id: BTreeMap::from([("arcia.minigame".to_string(), InstalledPlugin { loaded })]),
            ..Default::default()
        };
        assemble_snapshot(&active, &reg)
    };

    let (plain, errs) = assemble(base);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(plain.reward_kinds.is_empty());

    let (stamped, errs) = assemble(with_rk);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(stamped.reward_kinds.contains_key("SHARD"));
    assert_ne!(
        plain.version, stamped.version,
        "a populated `rewardKinds` vocabulary must move `capabilitySnapshot`"
    );
}

/// Byte-stability guard for the guarded hash fold: an EMPTY `reward_kinds`
/// must leave `capabilitySnapshot` byte-identical to a snapshot assembled
/// before the field existed — i.e. the core-only baseline is untouched.
#[test]
fn empty_reward_kinds_leaves_capability_version_untouched() {
    let core = lute_manifest::core::load_core_snapshot();
    let mut probe = core.clone();
    probe.reward_kinds.clear();
    assert_eq!(
        core.version,
        lute_manifest::snapshot::capability_version(&probe),
        "an empty `reward_kinds` must not perturb the core capabilitySnapshot"
    );
}

// -------------------------------------------------------------------------
// dsl 0.21.0 §2: `occasions:` — plugin-declared occasion vocabulary, the
// `rewardKinds` precedent (merge, cross-plugin dup, guarded hash section).
// -------------------------------------------------------------------------

use lute_manifest::schema::{OccasionDecl, OccasionSelect};

fn occasion(name: &str, select: OccasionSelect, target: bool) -> OccasionDecl {
    OccasionDecl {
        name: name.into(),
        select,
        target: target.into(),
        description: None,
        ..Default::default()
    }
}

fn assemble_core_plus(
    plugins: Vec<LoadedPlugin>,
) -> (
    lute_manifest::snapshot::CapabilitySnapshot,
    Vec<lute_manifest::assemble::AssembleError>,
) {
    let mut active = vec![ActivePlugin {
        id: "lute.core".into(),
        options: BTreeMap::new(),
    }];
    let mut by_id = BTreeMap::new();
    for loaded in plugins {
        active.push(ActivePlugin {
            id: loaded.manifest.id.clone(),
            options: BTreeMap::new(),
        });
        by_id.insert(loaded.manifest.id.clone(), InstalledPlugin { loaded });
    }
    assemble_snapshot(
        &active,
        &InstalledPlugins {
            by_id,
            ..Default::default()
        },
    )
}

#[test]
fn occasions_merge_and_move_capability_version() {
    let base = plugin_with_directive("hades.engine", "boon");
    let mut with_oc = base.clone();
    with_oc
        .occasions
        .push(occasion("talk", OccasionSelect::First, true));
    with_oc
        .occasions
        .push(occasion("inbox", OccasionSelect::All, false));

    let (plain, errs) = assemble_core_plus(vec![base]);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(plain.occasions.is_empty());
    let core = lute_manifest::core::load_core_snapshot();
    let mut probe = core.clone();
    probe.occasions.clear();
    assert_eq!(
        core.version,
        lute_manifest::snapshot::capability_version(&probe),
        "an empty `occasions` section must not perturb the core capabilitySnapshot"
    );

    let (stamped, errs) = assemble_core_plus(vec![with_oc]);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(
        stamped.occasions.get("talk"),
        Some(&occasion("talk", OccasionSelect::First, true)),
        "the declaration survives the merge verbatim"
    );
    assert_eq!(stamped.occasions["inbox"].select, OccasionSelect::All);
    assert_ne!(
        plain.version, stamped.version,
        "a populated `occasions` vocabulary must move `capabilitySnapshot`"
    );
}

#[test]
fn assemble_rejects_cross_plugin_occasion_dup() {
    let mut a = plugin_with_directive("plug.a", "da");
    a.occasions
        .push(occasion("talk", OccasionSelect::First, true));
    let mut b = plugin_with_directive("plug.b", "db");
    b.occasions
        .push(occasion("talk", OccasionSelect::All, false));
    let (snap, errs) = assemble_core_plus(vec![a, b]);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            lute_manifest::assemble::AssembleError::DuplicateAcrossPlugins { kind, id, first, second, .. }
                if kind == "occasion" && id == "talk" && first == "plug.a" && second == "plug.b"
        )),
        "cross-plugin dup occasion must be DuplicateAcrossPlugins with owner attribution: {errs:?}"
    );
    assert!(
        snap.occasions["talk"].target.takes_target(),
        "first owner wins"
    );
}

/// Cross-cutting `stampAttrs` entries (no `on:`), as a package loads them.
fn cross_cutting(decls: Vec<AttrDecl>) -> Vec<DeclaredStampAttr> {
    decls
        .into_iter()
        .map(|decl| DeclaredStampAttr {
            decl,
            on: None,
            site: None,
        })
        .collect()
}
