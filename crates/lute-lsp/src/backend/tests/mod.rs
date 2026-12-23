use super::document::{claimed_declaration_yaml, uri_to_path};
use super::positions::position_to_byte;
use super::yaml_spans::find_key_span;
use super::*;
use lute_core_span::{Span, TextIndex};
use tower_lsp_server::ls_types::{Position, Range, TextEdit as LspTextEdit};

mod declarations;

#[test]
fn formatting_edit_uses_cli_formatter_and_full_document_range() {
    let text = "## S\r\n@narrator: hi  \r\n";
    let cli = lute_syntax::format_source(text, &lute_syntax::FormatOptions::default()).unwrap();
    let idx = TextIndex::new(text);
    let end = idx.position(text.len());
    let edit = LspTextEdit {
        range: Range {
            start: Position {
                line: 0,
                character: 0,
            },
            end: Position {
                line: end.line - 1,
                character: end.utf16_col,
            },
        },
        new_text: cli.text.clone(),
    };
    assert_eq!(edit.new_text, cli.text);
    assert_eq!(
        edit.range.start,
        Position {
            line: 0,
            character: 0
        }
    );
    assert_eq!(edit.range.end.line, 2);
    assert_eq!(edit.range.end.character, 0);
}

/// `position_to_byte` is the exact inverse of `TextIndex::position` on a
/// multibyte document: every byte offset round-trips through its own Position.
#[test]
fn position_to_byte_round_trips_through_text_index() {
    let text = "## Shot 1.\n::café{x=\"π\"}\n:Ω: 世界\n";
    let idx = TextIndex::new(text);
    for byte in 0..=text.len() {
        // Only test char boundaries; a byte mid-char has no LSP position.
        if !text.is_char_boundary(byte) {
            continue;
        }
        let p = idx.position(byte);
        let pos = Position {
            line: p.line - 1,
            character: p.utf16_col,
        };
        assert_eq!(
            position_to_byte(text, pos),
            byte,
            "byte {byte} did not round-trip"
        );
    }
}

#[test]
fn position_to_byte_clamps_out_of_range() {
    let text = "ab\ncd\n";
    // Character past line end clamps to the line end (before the `\n`).
    assert_eq!(
        position_to_byte(
            text,
            Position {
                line: 0,
                character: 99
            }
        ),
        2
    );
    // Line past EOF clamps to text end.
    assert_eq!(
        position_to_byte(
            text,
            Position {
                line: 50,
                character: 0
            }
        ),
        text.len()
    );
}

#[test]
fn span_to_range_maps_utf16_columns() {
    let text = "π::x\n"; // `π` is 2 bytes, 1 UTF-16 unit.
    let idx = TextIndex::new(text);
    // Span over `::x` starts at byte 2 (after the 2-byte π) => UTF-16 col 1.
    let span = Span {
        byte_start: 2,
        byte_end: 5,
        line: 0,
        column: 0,
        utf16_range: (0, 0),
    };
    let range = span_to_range(&span, &idx);
    assert_eq!(
        range.start,
        Position {
            line: 0,
            character: 1
        }
    );
    assert_eq!(
        range.end,
        Position {
            line: 0,
            character: 4
        }
    );
}

#[test]
fn cli_at_and_lsp_position_use_the_same_resolution_fixture() {
    let text = "---\nkind: scene\nstate:\n  user.bond: { type: int }\n---\n\n## Query\n\n::set{user.bond = 1}\n";
    let (doc, _) = lute_syntax::parse(text);
    let byte = text.find("user.bond").unwrap();
    let index = TextIndex::new(text);
    let position = index.position(byte);
    let lsp_byte = position_to_byte(
        text,
        Position {
            line: position.line - 1,
            character: position.utf16_col,
        },
    );
    let snapshot = lute_manifest::core::load_core_snapshot();
    let cli = lute_resolve::resolve_position(
        lute_resolve::PositionQuery {
            document: &doc,
            source: text,
            byte_offset: byte,
        },
        &lute_check::SchemaImports::default(),
        &snapshot,
    )
    .unwrap();
    let lsp = lute_resolve::resolve_position(
        lute_resolve::PositionQuery {
            document: &doc,
            source: text,
            byte_offset: lsp_byte,
        },
        &lute_check::SchemaImports::default(),
        &snapshot,
    )
    .unwrap();
    assert_eq!(cli.expected_type, lsp.expected_type);
    assert_eq!(
        cli.visible_symbols
            .iter()
            .map(|symbol| (&symbol.name, &symbol.ty))
            .collect::<Vec<_>>(),
        lsp.visible_symbols
            .iter()
            .map(|symbol| (&symbol.name, &symbol.ty))
            .collect::<Vec<_>>()
    );
}

/// S1: closing a document MUST publish an EMPTY diagnostics set for its URI.
/// LSP diagnostics are server-owned and persist in the client until replaced,
/// so without this the last analyze()'s squiggles linger after the buffer is
/// gone. Drives a real `LspService<Backend>`: initialize -> didOpen (expect a
/// non-empty publish) -> didClose (expect an empty publish for the same URI).
#[tokio::test(flavor = "current_thread")]
async fn did_close_publishes_empty_diagnostics() {
    use futures::StreamExt;
    use tower::{Service, ServiceExt};
    use tower_lsp_server::jsonrpc::Request as RpcRequest;
    use tower_lsp_server::LspService;

    let (mut service, mut socket) = LspService::new(Backend::new);
    let uri_str = "file:///t.lute";
    // A body line that matches no §4.3 rule → a guaranteed parse diagnostic.
    let text = "## Shot 1.\ngarbage prose line\n";

    let init = RpcRequest::build("initialize")
        .params(serde_json::json!({ "capabilities": {} }))
        .id(1)
        .finish();
    service.ready().await.unwrap().call(init).await.unwrap();

    let open = RpcRequest::build("textDocument/didOpen")
        .params(serde_json::json!({
            "textDocument": {
                "uri": uri_str, "languageId": "lute", "version": 1, "text": text
            }
        }))
        .finish();
    service.ready().await.unwrap().call(open).await.unwrap();
    let opened = socket.next().await.expect("didOpen should publish");
    assert_eq!(opened.method(), "textDocument/publishDiagnostics");
    let odiags = opened
        .params()
        .and_then(|p| p.get("diagnostics"))
        .and_then(|d| d.as_array())
        .expect("publish carries a diagnostics array");
    assert!(
        !odiags.is_empty(),
        "an errored open doc should publish squiggles"
    );

    let close = RpcRequest::build("textDocument/didClose")
        .params(serde_json::json!({ "textDocument": { "uri": uri_str } }))
        .finish();
    service.ready().await.unwrap().call(close).await.unwrap();
    let closed = tokio::time::timeout(std::time::Duration::from_secs(2), socket.next())
        .await
        .expect("did_close must publish (empty) diagnostics; none arrived")
        .expect("socket closed without a close-publish");
    assert_eq!(closed.method(), "textDocument/publishDiagnostics");
    let cparams = closed.params().expect("close publish carries params");
    assert_eq!(
        cparams.get("uri").and_then(|u| u.as_str()),
        Some(uri_str),
        "close publish targets the closed URI"
    );
    let cdiags = cparams
        .get("diagnostics")
        .and_then(|d| d.as_array())
        .expect("close publish carries a diagnostics array");
    assert!(
        cdiags.is_empty(),
        "closing must clear diagnostics, got {cdiags:?}"
    );
}

#[test]
fn uri_to_path_rejects_non_file_schemes() {
    use std::str::FromStr;
    // file: URI -> Some path
    let f = Uri::from_str("file:///tmp/x/doc.lute").unwrap();
    assert!(
        uri_to_path(&f).is_some(),
        "file: URI must resolve to a path"
    );
    // non-file (virtual/unsaved) schemes -> None (core-only fallback)
    for s in [
        "untitled:/repo/sub/doc.lute",
        "vscode-vfs://host/repo/doc.lute",
        "untitled:Untitled-1",
    ] {
        let u = Uri::from_str(s).unwrap();
        assert!(
            uri_to_path(&u).is_none(),
            "non-file URI {s:?} must NOT resolve to a filesystem path"
        );
    }
}

/// FINDING 1 guard: a document under a project whose plugin graph has a
/// `DependsCycle` MUST publish that resolver diagnostic as an LSP diagnostic,
/// even when the document itself is core-clean. Before the model assembly
/// path was wired through, `analyze` discarded resolver diagnostics and the
/// editor silently mis-validated against a broken project. Drives a
/// real `LspService<Backend>` end to end: initialize -> didOpen a `file://`
/// scene under a temp project with two mutually-depending plugins, then assert
/// the published set carries a `DependsCycle` diagnostic sourced "lute" at the
/// document start.
#[tokio::test(flavor = "current_thread")]
async fn analyze_publishes_project_resolver_diagnostics() {
    use futures::StreamExt;
    use std::fs;
    use tower::{Service, ServiceExt};
    use tower_lsp_server::jsonrpc::Request as RpcRequest;
    use tower_lsp_server::LspService;

    // Temp project with a plugin dependency cycle: a.x -> a.dep -> a.x.
    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute_lsp_cycle");
    for (id, dep) in [("a.x", "a.dep"), ("a.dep", "a.x")] {
        let pdir = root.join("plugins").join(id);
        fs::create_dir_all(&pdir).unwrap();
        fs::write(
            pdir.join("plugin.yaml"),
            format!(
                "id: {id}\nversion: 0.1.0\nkind: capability\ndepends: [ {{ id: {dep}, range: \"^0.1.0\" }} ]\nexports: {{}}\n"
            ),
        )
        .unwrap();
    }
    fs::write(
        root.join("lute.project.yaml"),
        "pluginsDir: plugins/\ndefaultProfile: s\nprofiles:\n  s:\n    plugins: { a.x: true, a.dep: true }\n",
    )
    .unwrap();
    let scene_path = root.join("scene.lute");
    let uri_str = format!("file://{}", scene_path.display());

    let (mut service, mut socket) = LspService::new(Backend::new);
    let init = RpcRequest::build("initialize")
        .params(serde_json::json!({ "capabilities": {} }))
        .id(1)
        .finish();
    service.ready().await.unwrap().call(init).await.unwrap();

    let open = RpcRequest::build("textDocument/didOpen")
        .params(serde_json::json!({
            "textDocument": {
                "uri": uri_str, "languageId": "lute", "version": 1, "text": "## Shot 1.\n"
            }
        }))
        .finish();
    service.ready().await.unwrap().call(open).await.unwrap();
    let opened = socket.next().await.expect("didOpen should publish");
    assert_eq!(opened.method(), "textDocument/publishDiagnostics");
    let diags = opened
        .params()
        .and_then(|p| p.get("diagnostics").cloned())
        .and_then(|d| d.as_array().cloned())
        .expect("publish carries a diagnostics array");
    // Keyed on the stable `E-DEPENDS-CYCLE` code, not message text: the
    // resolver's `ResolveError::Display` now renders prose ("plugin `a.x`
    // is part of a `depends` cycle"), not the `Debug` struct name this
    // lookup used to grep for (`crate::resolve::ResolveError`'s `{e:?}` →
    // `{e}` fix, mirroring `LoadError`'s identical 0.10.1 fix).
    let resolver = diags
        .iter()
        .find(|d| d.get("code").and_then(|c| c.as_str()) == Some("E-DEPENDS-CYCLE"));
    let resolver = resolver.unwrap_or_else(|| {
        panic!("resolver DependsCycle diagnostic must be published, got {diags:?}")
    });
    assert_eq!(
        resolver.get("source").and_then(|s| s.as_str()),
        Some("lute"),
        "resolver diagnostic must be sourced \"lute\""
    );
    assert_eq!(
        resolver.get("severity").and_then(serde_json::Value::as_u64),
        Some(1),
        "resolver diagnostic must be Error severity"
    );
    assert_eq!(
        resolver.get("code").and_then(|c| c.as_str()),
        Some("E-DEPENDS-CYCLE"),
        "resolver diagnostic must carry the stable E-DEPENDS-CYCLE code"
    );
    let start = resolver
        .get("range")
        .and_then(|r| r.get("start"))
        .expect("range.start present");
    assert_eq!(
        start.get("line").and_then(serde_json::Value::as_u64),
        Some(0)
    );
    assert_eq!(
        start.get("character").and_then(serde_json::Value::as_u64),
        Some(0)
    );
}

/// dsl 0.49.0 §7.1 (#175): the LSP publishes `W-PROJECT-CHECK-SKIPPED` as
/// information at the first read of a quest the document and its imports do
/// not declare, once per id.
#[tokio::test(flavor = "current_thread")]
async fn analyze_names_the_quest_references_it_cannot_judge() {
    use futures::StreamExt;
    use std::fs;
    use tower::{Service, ServiceExt};
    use tower_lsp_server::jsonrpc::Request as RpcRequest;
    use tower_lsp_server::LspService;

    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute_lsp_175");
    fs::create_dir_all(root.join("quests")).unwrap();
    fs::write(
        root.join("lute.project.yaml"),
        "defaultProfile: s\nprofiles:\n  s:\n    plugins: {}\n",
    )
    .unwrap();
    let text = "---\nkind: quest\nid: acme.quests\n---\n\n<quest id=\"q\" tier=\"run\" title=\"Q\" start=\"true\">\n  <objective id=\"c1\" title=\"Do it\" done=\"quest.gone.state == 'complete' && quest.gone.state != 'failed' && quest.q.state == 'active'\"/>\n</quest>\n";
    let path = root.join("quests/q.lute");
    fs::write(&path, text).unwrap();

    let (mut service, mut socket) = LspService::new(Backend::new);
    let init = RpcRequest::build("initialize")
        .params(serde_json::json!({ "capabilities": {} }))
        .id(1)
        .finish();
    service.ready().await.unwrap().call(init).await.unwrap();
    let open = RpcRequest::build("textDocument/didOpen")
        .params(serde_json::json!({
            "textDocument": {
                "uri": format!("file://{}", path.display()), "languageId": "lute",
                "version": 1, "text": text
            }
        }))
        .finish();
    service.ready().await.unwrap().call(open).await.unwrap();
    let opened = socket.next().await.expect("didOpen should publish");
    let diags = opened
        .params()
        .and_then(|p| p.get("diagnostics").cloned())
        .and_then(|d| d.as_array().cloned())
        .expect("publish carries a diagnostics array");
    let skipped: Vec<_> = diags
        .iter()
        .filter(|d| d.get("code").and_then(|c| c.as_str()) == Some("W-PROJECT-CHECK-SKIPPED"))
        .collect();
    assert_eq!(skipped.len(), 1, "{diags:?}");
    assert_eq!(
        skipped[0]
            .get("severity")
            .and_then(serde_json::Value::as_u64),
        Some(3),
        "information severity: {diags:?}"
    );
    assert!(
        skipped[0]
            .get("message")
            .and_then(|m| m.as_str())
            .is_some_and(|m| m.starts_with("`quest.gone.state` names quest `gone`")),
        "{diags:?}"
    );
}

/// F5-R1 remainder: a quest read in a reference interpolation's arguments
/// (`{{@ready(quest.gone.state == 'complete')}}`) is named too, at the
/// interpolation.
#[tokio::test(flavor = "current_thread")]
async fn analyze_names_a_quest_read_in_a_reference_interpolation_argument() {
    use futures::StreamExt;
    use std::fs;
    use tower::{Service, ServiceExt};
    use tower_lsp_server::jsonrpc::Request as RpcRequest;
    use tower_lsp_server::LspService;

    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute_lsp_175_ref_args");
    fs::create_dir_all(root.join("scenes")).unwrap();
    fs::write(
        root.join("lute.project.yaml"),
        "defaultProfile: s\nprofiles:\n  s:\n    plugins: {}\n",
    )
    .unwrap();
    let text = "---\nkind: scene\nid: s\ndefs:\n  ready: { type: bool, params: { p: bool }, cel: \"true\" }\n---\n\n## A {#a}\n\n@narrator: {{@ready(quest.gone.state == 'complete')}}\n";
    let path = root.join("scenes/s.lute");
    fs::write(&path, text).unwrap();

    let (mut service, mut socket) = LspService::new(Backend::new);
    let init = RpcRequest::build("initialize")
        .params(serde_json::json!({ "capabilities": {} }))
        .id(1)
        .finish();
    service.ready().await.unwrap().call(init).await.unwrap();
    let open = RpcRequest::build("textDocument/didOpen")
        .params(serde_json::json!({
            "textDocument": {
                "uri": format!("file://{}", path.display()), "languageId": "lute",
                "version": 1, "text": text
            }
        }))
        .finish();
    service.ready().await.unwrap().call(open).await.unwrap();
    let opened = socket.next().await.expect("didOpen should publish");
    let diags = opened
        .params()
        .and_then(|p| p.get("diagnostics").cloned())
        .and_then(|d| d.as_array().cloned())
        .expect("publish carries a diagnostics array");
    let skipped: Vec<_> = diags
        .iter()
        .filter(|d| d.get("code").and_then(|c| c.as_str()) == Some("W-PROJECT-CHECK-SKIPPED"))
        .collect();
    assert_eq!(skipped.len(), 1, "{diags:?}");
    assert!(
        skipped[0]
            .get("message")
            .and_then(|m| m.as_str())
            .is_some_and(|m| m.starts_with("`quest.gone.state` names quest `gone`")),
        "{diags:?}"
    );
    let start = &skipped[0]["range"]["start"];
    assert_eq!(start["line"], 9, "{diags:?}");
    assert_eq!(start["character"], 11, "at the interpolation: {diags:?}");
}

/// `(code, severity)` of each diagnostic `service` publishes on opening
/// `path` with `text`.
async fn published_on_open(
    service: &mut tower_lsp_server::LspService<Backend>,
    socket: &mut tower_lsp_server::ClientSocket,
    path: &std::path::Path,
    text: &str,
) -> Vec<(String, u64)> {
    use futures::StreamExt;
    use tower::{Service, ServiceExt};
    use tower_lsp_server::jsonrpc::Request as RpcRequest;
    let open = RpcRequest::build("textDocument/didOpen")
        .params(serde_json::json!({
            "textDocument": {
                "uri": format!("file://{}", path.display()),
                "languageId": "lute", "version": 1, "text": text
            }
        }))
        .finish();
    service.ready().await.unwrap().call(open).await.unwrap();
    let note = socket.next().await.expect("didOpen should publish");
    assert_eq!(note.method(), "textDocument/publishDiagnostics");
    note.params()
        .and_then(|p| p.get("diagnostics").cloned())
        .and_then(|d| d.as_array().cloned())
        .expect("publish carries a diagnostics array")
        .iter()
        .map(|d| {
            (
                d["code"].as_str().unwrap_or_default().to_string(),
                d["severity"].as_u64().unwrap_or_default(),
            )
        })
        .collect()
}

/// dsl 0.50.0 §6.2: the LSP publishes with the project's `diagnostics:`
/// levels — a code `off` under `paths` is not published there and is
/// published elsewhere, a re-levelled one is published at its level — and
/// an open `lute.project.yaml` publishes its `E-DIAGNOSTICS-CONFIG` faults.
#[tokio::test(flavor = "current_thread")]
async fn analyze_publishes_with_the_project_diagnostic_levels() {
    use std::fs;
    use tower::{Service, ServiceExt};
    use tower_lsp_server::jsonrpc::Request as RpcRequest;
    use tower_lsp_server::LspService;

    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute_lsp_levels");
    fs::create_dir_all(root.join("scenes/imported")).unwrap();
    let manifest = root.join("lute.project.yaml");
    let manifest_text = "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n\
                         diagnostics:\n  \
                         W-STAGE-ABSENT: { level: off, paths: [\"scenes/imported/**\"] }\n  \
                         W-TEXT-GLUE: info\n  W-WIP: silent\n";
    fs::write(&manifest, manifest_text).unwrap();
    let scene = "---\nkind: scene\nid: s\nenums:\n  action:\n    members: [show, hide]\n    \
                 exits: [hide]\n  anchor:\n    members: [left, center, right]\n    default: \
                 center\n---\n\n## Shot 1.\n\n::actor{character=\"vesna\" action=\"show\"}\n\
                 ::actor{character=\"vesna\" action=\"hide\"}\n@vesna: Gone <> now.\n";
    let imported = root.join("scenes/imported/b.lute");
    let elsewhere = root.join("scenes/a.lute");
    fs::write(&imported, scene).unwrap();
    fs::write(&elsewhere, scene).unwrap();

    let (mut service, mut socket) = LspService::new(Backend::new);
    let init = RpcRequest::build("initialize")
        .params(serde_json::json!({ "capabilities": {} }))
        .id(1)
        .finish();
    service.ready().await.unwrap().call(init).await.unwrap();

    // LSP severity: 1 error, 2 warning, 3 information.
    let got = published_on_open(&mut service, &mut socket, &imported, scene).await;
    assert_eq!(got, [("W-TEXT-GLUE".to_string(), 3)], "{got:?}");
    let mut got = published_on_open(&mut service, &mut socket, &elsewhere, scene).await;
    got.sort();
    assert_eq!(
        got,
        [
            ("W-STAGE-ABSENT".to_string(), 2),
            ("W-TEXT-GLUE".to_string(), 3)
        ],
        "{got:?}"
    );
    let got = published_on_open(&mut service, &mut socket, &manifest, manifest_text).await;
    assert_eq!(got, [("E-DIAGNOSTICS-CONFIG".to_string(), 1)], "{got:?}");
}

/// dsl 0.50.0 §8.1: the LSP evaluates `node` rules on the open buffer —
/// `node.attrs` is read from the buffer text, not from the file on disk.
#[tokio::test(flavor = "current_thread")]
async fn analyze_runs_node_lints_over_the_buffer_text() {
    use std::fs;
    use tower::{Service, ServiceExt};
    use tower_lsp_server::jsonrpc::Request as RpcRequest;
    use tower_lsp_server::LspService;

    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute_lsp_node_lints");
    fs::create_dir_all(root.join("scenes")).unwrap();
    fs::write(
        root.join("lute.project.yaml"),
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n",
    )
    .unwrap();
    fs::write(
        root.join("lute.lint.yaml"),
        "lsp: true\ncustom:\n  - id: move-mode-known\n    target: node\n    \
         when: 'node.tag == \"move\" && \"mode\" in node.attrs && \
         !(node.attrs[\"mode\"] in options.modes)'\n    level: error\n    \
         message: \"unknown move mode {node.attrs.mode}\"\n    \
         options: { modes: [walk, run] }\n",
    )
    .unwrap();
    let scene = root.join("scenes/a.lute");
    let on_disk = "---\nkind: scene\nid: a\n---\n\n## Shot 1.\n\n::move{mode=\"walk\"}\n";
    fs::write(&scene, on_disk).unwrap();
    let buffer = on_disk.replace("walk", "swim");

    let (mut service, mut socket) = LspService::new(Backend::new);
    let init = RpcRequest::build("initialize")
        .params(serde_json::json!({ "capabilities": {} }))
        .id(1)
        .finish();
    service.ready().await.unwrap().call(init).await.unwrap();

    let got = published_on_open(&mut service, &mut socket, &scene, &buffer).await;
    assert!(
        got.contains(&("L-MOVE-MODE-KNOWN".to_string(), 1)),
        "the buffer's `swim` is unknown: {got:?}"
    );
}

/// dsl 0.51.0 §6.2: a `pair` lint's related open row is published as
/// `relatedInformation` in the same document, located in the buffer (the
/// file on disk is shorter), and is not mirrored as a foreign diagnostic.
#[tokio::test(flavor = "current_thread")]
async fn analyze_relates_a_pair_lint_to_its_open_row_in_the_buffer() {
    use futures::StreamExt;
    use std::fs;
    use tower::{Service, ServiceExt};
    use tower_lsp_server::jsonrpc::Request as RpcRequest;
    use tower_lsp_server::LspService;

    let root_scratch = lute_scratch::ScratchDir::new();
    let root = root_scratch.join("lute_lsp_pair_lints");
    fs::create_dir_all(root.join("scenes")).unwrap();
    fs::write(
        root.join("lute.project.yaml"),
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n",
    )
    .unwrap();
    fs::write(
        root.join("lute.lint.yaml"),
        "lsp: true\ncustom:\n  - id: group-balanced\n    target: pair\n    \
         open: 'node.tag == \"group\" && \"mode\" in node.attrs && node.attrs[\"mode\"] == \"begin\"'\n    \
         close: 'node.tag == \"group\" && \"mode\" in node.attrs && node.attrs[\"mode\"] == \"end\"'\n    \
         inside: 'node.kind == \"line\"'\n    level: error\n    message: \"::group begin/end\"\n",
    )
    .unwrap();
    let scene = root.join("scenes/a.lute");
    fs::write(&scene, "---\nkind: scene\nid: a\n---\n").unwrap();
    let buffer = "---\nkind: scene\nid: a\n---\n\n## Shot 1.\n\n::group{mode=\"begin\"}\n\
                  @mira: Stay.\n::bg{id=\"hall\"}\n::group{mode=\"end\"}\n";

    let (mut service, mut socket) = LspService::new(Backend::new);
    let init = RpcRequest::build("initialize")
        .params(serde_json::json!({ "capabilities": {} }))
        .id(1)
        .finish();
    service.ready().await.unwrap().call(init).await.unwrap();
    let uri = format!("file://{}", scene.display());
    let open = RpcRequest::build("textDocument/didOpen")
        .params(serde_json::json!({
            "textDocument": { "uri": uri, "languageId": "lute", "version": 1, "text": buffer }
        }))
        .finish();
    service.ready().await.unwrap().call(open).await.unwrap();
    let note = socket.next().await.expect("didOpen should publish");
    let params = note.params().expect("publish params");
    assert_eq!(
        params["uri"], uri,
        "the document's own publish, no mirror first"
    );
    let diags = params["diagnostics"].as_array().expect("diagnostics");
    let pair: Vec<&serde_json::Value> = diags
        .iter()
        .filter(|d| d["code"] == "L-GROUP-BALANCED")
        .collect();
    assert_eq!(pair.len(), 1, "{diags:?}");
    assert_eq!(pair[0]["range"]["start"]["line"], 9, "the ::bg row");
    assert_eq!(
        pair[0]["message"],
        "::group begin/end — not allowed inside the pair opened at line 8"
    );
    let related = pair[0]["relatedInformation"]
        .as_array()
        .expect("the open row is related");
    assert_eq!(related.len(), 1, "{related:?}");
    assert_eq!(related[0]["location"]["range"]["start"]["line"], 7);
    assert_eq!(related[0]["message"], "the pair opened here");
}

/// `files` (relative path, text) written into a fresh directory.
fn scratch_project(files: &[(&str, &str)]) -> (lute_scratch::ScratchDir, std::path::PathBuf) {
    let scratch = lute_scratch::ScratchDir::new();
    let root = scratch.join("project");
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (scratch, root)
}

/// A server that has opened one document, for requests on it.
struct Opened {
    service: tower_lsp_server::LspService<Backend>,
    /// Held so the server's notifications keep a reader.
    _socket: tower_lsp_server::ClientSocket,
    uri: String,
    text: String,
}

impl Opened {
    async fn new(path: &std::path::Path) -> Self {
        use tower::{Service, ServiceExt};
        use tower_lsp_server::jsonrpc::Request as RpcRequest;
        let text = std::fs::read_to_string(path).unwrap();
        let (mut service, mut socket) = tower_lsp_server::LspService::new(Backend::new);
        let init = RpcRequest::build("initialize")
            .params(serde_json::json!({ "capabilities": {} }))
            .id(1)
            .finish();
        service.ready().await.unwrap().call(init).await.unwrap();
        published_on_open(&mut service, &mut socket, path, &text).await;
        Self {
            service,
            _socket: socket,
            uri: format!("file://{}", path.display()),
            text,
        }
    }

    /// The `result` of `method` with the cursor right after `before`.
    async fn ask(&mut self, method: &'static str, before: &str) -> serde_json::Value {
        use tower::{Service, ServiceExt};
        use tower_lsp_server::jsonrpc::Request as RpcRequest;
        let found = self.text.find(before);
        let off = found.unwrap_or_else(|| panic!("no `{before}`")) + before.len();
        let at = TextIndex::new(&self.text).position(off);
        let mut params = serde_json::json!({
            "textDocument": { "uri": self.uri },
            "position": { "line": at.line - 1, "character": at.utf16_col }
        });
        if method == "textDocument/references" {
            params["context"] = serde_json::json!({ "includeDeclaration": true });
        }
        let request = RpcRequest::build(method).params(params).id(2).finish();
        let ready = self.service.ready().await.unwrap();
        let response = ready.call(request).await.unwrap();
        response
            .and_then(|r| r.result().cloned())
            .unwrap_or_else(|| panic!("{method} answered no result"))
    }

    /// The labels offered; the server answers `null` when it offers none.
    async fn completions(&mut self, before: &str) -> Vec<String> {
        self.ask("textDocument/completion", before)
            .await
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| item["label"].as_str().unwrap().to_string())
            .collect()
    }
}

#[tokio::test(flavor = "current_thread")]
async fn hover_shows_the_docs_a_plugin_ships_for_its_directive() {
    let (_scratch, root) = scratch_project(&[
        (
            "lute.project.yaml",
            "pluginsDir: plugins/\ndefaultProfile: kit\nprofiles:\n  global:\n    \
             plugins: { lute.core: true }\n  kit:\n    extends: global\n    \
             plugins: { acme.kit: true }\n",
        ),
        (
            "plugins/acme.kit/plugin.yaml",
            "id: acme.kit\nversion: 0.1.0\nkind: capability\n\
             depends: [ { id: lute.core, range: \"^0.0.1\" } ]\n\
             exports:\n  directives: directives/\n  docs: docs/\n",
        ),
        (
            "plugins/acme.kit/directives/d.yaml",
            "directives:\n  - name: banner\n    attrs:\n      \
             - { name: title, required: true, type: string }\n",
        ),
        ("plugins/acme.kit/docs/banner.md", "Shows a banner.\n"),
        (
            "scenes/s.lute",
            "---\nkind: scene\nid: intro\n---\n\n## Start\n\n::banner{title=\"Hi\"}\n",
        ),
    ]);
    let mut scene = Opened::new(&root.join("scenes/s.lute")).await;
    let hover = scene.ask("textDocument/hover", "::ban").await;
    let shown = hover["contents"]["value"].as_str().expect("markdown hover");
    assert!(shown.contains("Shows a banner."), "{shown}");
}

#[tokio::test(flavor = "current_thread")]
async fn completion_offers_unused_line_attributes_anywhere_in_the_braces() {
    let (_scratch, root) = scratch_project(&[(
        "shop.lute",
        "---\nkind: scene\nid: shop\n---\n\n## Start\n\n@mira{}: A\n@mira{code=\"0020\" }: B\n",
    )]);
    let mut scene = Opened::new(&root.join("shop.lute")).await;

    let got = scene.completions("@mira{").await;
    assert!(got.iter().any(|l| l == "code"), "{got:?}");
    assert!(got.iter().any(|l| l == "emotion"), "{got:?}");

    let got = scene.completions("code=\"0020\" ").await;
    assert!(got.iter().any(|l| l == "emotion"), "{got:?}");
    assert!(!got.iter().any(|l| l == "code"), "already used: {got:?}");

    let got = scene.completions("@mira{}: A").await;
    assert!(!got.iter().any(|l| l == "emotion"), "in the text: {got:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn completion_inside_a_construct_value_offers_values_and_no_attribute_names() {
    let (_scratch, root) = scratch_project(&[
        (
            "quests/q.lute",
            "---\nkind: quest\nid: errands\nstate:\n  \
             run.bread: { type: bool, default: false }\n---\n\n\
             <quest id=\"bread\" title=\"Bread\" tier=\"run\" rearm=\"run.bread\">\n  \
             <objective id=\"buy\" >\n  </objective>\n</quest>\n",
        ),
        (
            "lore/notes.lute",
            "---\nkind: lore\nid: notes\n---\n\n<entry id=\"one\" once=\"run\">\n  \
             @narrator: A note.\n</entry>\n",
        ),
    ]);
    let names = ["id", "title", "tier", "rearm", "once", "target"];
    let mut quest = Opened::new(&root.join("quests/q.lute")).await;
    let mut lore = Opened::new(&root.join("lore/notes.lute")).await;

    let tier = quest.completions("tier=\"ru").await;
    let rearm = quest.completions("rearm=\"run.").await;
    let once = lore.completions("once=\"ru").await;
    for (got, value) in [(&tier, "user"), (&rearm, "run.bread"), (&once, "false")] {
        assert!(got.iter().any(|l| l == value), "no {value}: {got:?}");
        assert!(!got.iter().any(|l| names.contains(&l.as_str())), "{got:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_objective_without_done_completes_attribute_names() {
    let (_scratch, root) = scratch_project(&[(
        "q.lute",
        "---\nkind: quest\nid: errands\nstate:\n  \
         run.bread: { type: bool, default: false }\n---\n\n\
         <quest id=\"bread\">\n  <objective id=\"buy\" >\n  </objective>\n</quest>\n",
    )]);
    let mut quest = Opened::new(&root.join("q.lute")).await;
    let got = quest.completions("<objective id=\"buy\" ").await;
    assert!(got.iter().any(|l| l == "done"), "{got:?}");
    assert!(!got.iter().any(|l| l == "run.bread"), "{got:?}");
}

/// The file a `Location` names (canonical) and the text its one-line range
/// covers there; the file is ASCII.
fn located(location: &serde_json::Value) -> (std::path::PathBuf, String) {
    use std::str::FromStr;
    let uri = Uri::from_str(location["uri"].as_str().expect("a location")).unwrap();
    let path = uri_to_path(&uri).expect("a file URI");
    let text = std::fs::read_to_string(&path).unwrap();
    let (start, end) = (&location["range"]["start"], &location["range"]["end"]);
    assert_eq!(start["line"], end["line"], "{location}");
    let at = |v: &serde_json::Value| usize::try_from(v.as_u64().unwrap()).unwrap();
    let line = text.lines().nth(at(&start["line"])).unwrap();
    let covered = line[at(&start["character"])..at(&end["character"])].to_string();
    (std::fs::canonicalize(path).unwrap(), covered)
}

/// A scene whose defs, state and component live in other files, with one
/// `per:` family of its own.
fn split_project() -> (lute_scratch::ScratchDir, std::path::PathBuf) {
    scratch_project(&[
        (
            "world.schema.yaml",
            "entities:\n  site: { members: [lab-b2, atrium] }\nstate:\n  \
             run.gold: { type: int, default: 0 }\n  \
             run.visits: { type: int, per: site, default: 0 }\ndefs:\n  \
             rich: { type: bool, cel: \"run.gold > 10\" }\n",
        ),
        (
            "components/greet.lute",
            "---\ncomponent: greet\n---\n\n## Hi\n\n@mira: Welcome.\n",
        ),
        (
            "scenes/shop.lute",
            "---\nkind: scene\nid: shop\nuses: ../world.schema.yaml\ncomponents:\n  \
             - ../components/greet.lute\nstate:\n  \
             run.seen: { type: int, per: site, default: 0 }\n---\n\n## Start\n\n\
             ::set{run.gold += 1}\n::set{run.seen[\"lab-b2\"] = 2}\n<match>\n  \
             <when test=\"@rich\">\n    ::use{component=\"greet\" instance=\"a\"}\n  \
             </when>\n  <when test=\"run.visits[\\\"lab-b2\\\"] > 0\">\n    \
             @mira: Back.\n  </when>\n  <otherwise>\n    \
             ::use{component=\"nobody\" instance=\"b\"}\n    ::set{run.ghost = 1}\n  \
             </otherwise>\n</match>\n",
        ),
    ])
}

#[tokio::test(flavor = "current_thread")]
async fn definition_reaches_declarations_in_imported_files() {
    let (_scratch, root) = split_project();
    let mut scene = Opened::new(&root.join("scenes/shop.lute")).await;
    let schema = std::fs::canonicalize(root.join("world.schema.yaml")).unwrap();
    let component = std::fs::canonicalize(root.join("components/greet.lute")).unwrap();
    for (before, file, symbol) in [
        ("test=\"@r", &schema, "rich"),
        ("::set{run.g", &schema, "run.gold"),
        ("test=\"run.v", &schema, "run.visits"),
        ("component=\"gr", &component, "greet"),
    ] {
        let got = scene.ask("textDocument/definition", before).await;
        assert_eq!(
            located(&got),
            (file.clone(), symbol.to_string()),
            "{before}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn references_of_a_component_include_its_declaration() {
    let (_scratch, root) = split_project();
    let mut scene = Opened::new(&root.join("scenes/shop.lute")).await;
    let got = scene.ask("textDocument/references", "component=\"gr").await;
    let got: Vec<_> = got
        .as_array()
        .expect("locations")
        .iter()
        .map(located)
        .collect();
    let here = std::fs::canonicalize(root.join("scenes/shop.lute")).unwrap();
    let there = std::fs::canonicalize(root.join("components/greet.lute")).unwrap();
    assert_eq!(
        got,
        [(here, "greet".to_string()), (there, "greet".to_string())]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn definition_of_a_per_member_is_its_family_key_in_this_file() {
    let (_scratch, root) = split_project();
    let mut scene = Opened::new(&root.join("scenes/shop.lute")).await;
    let got = scene.ask("textDocument/definition", "::set{run.se").await;
    let here = std::fs::canonicalize(root.join("scenes/shop.lute")).unwrap();
    assert_eq!(located(&got), (here, "run.seen".to_string()));
}

#[tokio::test(flavor = "current_thread")]
async fn an_unknown_symbol_has_no_definition() {
    let (_scratch, root) = split_project();
    let mut scene = Opened::new(&root.join("scenes/shop.lute")).await;
    for before in ["component=\"nob", "::set{run.gh"] {
        let got = scene.ask("textDocument/definition", before).await;
        assert!(got.is_null(), "{before}: {got}");
    }
}
