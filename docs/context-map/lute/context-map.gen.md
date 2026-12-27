<!-- Generated from context-map.json by `pack-docs render`. Do not edit by hand. -->

# Lute context map

## Contexts

| context | name | class | purpose | what it owns | code paths | layers in `.agent-packs.yaml` | published contracts |
| --- | --- | --- | --- | --- | --- | --- | --- |
| <a id="context-kernel"></a>kernel | Contract kernel | core | The shared kernel every other context builds on, and the published language engines read: source spans, the typed model of a project's manifests and plugins, and the wire types of the compiled execution IR. | spans, the manifest model, the execution-IR wire types | crates/lute-core-span<br>crates/lute-manifest<br>crates/lute-ir | foundation | schemas/lute-ir-*.schema.json<br>schemas/lute-player-bindings-*.schema.json<br>schemas/lute.project.json<br>schemas/lute.schema.json<br>schemas/lute.plugin.json |
| <a id="context-language"></a>language | Scenario language | core | The scenario language and its static semantics: lexing and parsing of .lute documents, CEL conditions, name and cursor resolution, source discovery, the checker and its diagnostics, advisory lints, lowering to the execution IR, and the authoritative project model. | parsing, checking, diagnostics, lowering to IR, the project model | crates/lute-syntax<br>crates/lute-cel<br>crates/lute-semantic<br>crates/lute-check<br>crates/lute-resolve<br>crates/lute-load<br>crates/lute-compile<br>crates/lute-lint<br>crates/lute-model<br>crates/lute-test-vocab<br>crates/lute-scratch | language | docs/proposals/scenario-dsl<br>packages/website/src/content/docs/reference/diagnostics.md |
| <a id="context-runtime"></a>runtime | Execution runtime | core | Executes a compiled bundle and returns effects as data: the pure step function, events, snapshots and queries (Rust), the TypeScript runtime for hosts, the tree's one expression evaluator behind play, trace and test, and the conformance suite an engine is checked against. | the pure step function, events, snapshots, the trace evaluator, the TypeScript runtime, conformance | crates/lute-runtime<br>crates/lute-trace<br>packages/runtime<br>conformance | runtime<br>trace | schemas/lute-events-*.schema.json<br>schemas/lute-snapshot-*.schema.json<br>conformance |
| <a id="context-player"></a>player | Visual-novel player | supporting | The renderer-free player core (progression statechart, cue scheduler, saves, read history, backlog, rollback) over the TypeScript runtime, and the PixiJS web player on top of it. | the renderer-free player core and the web player | packages/player<br>packages/player-web | — | packages/player<br>packages/player-web |
| <a id="context-tooling"></a>tooling | Tooling and hosts | supporting | Everything an author or an integrator runs: the lute CLI and its npm launchers, the language server, the benchmark harness, the WASM bindings, the editor clients and the tree-sitter grammar. | the CLI and its launchers, the language server, WASM bindings, editors, benchmarks | crates/lute-runtime-wasm<br>crates/lute-wasm<br>crates/lute-cli<br>crates/lute-lsp<br>crates/lute-bench<br>packages/cli<br>packages/core-darwin-arm64<br>packages/core-linux-x64<br>packages/core-win32-x64<br>editors<br>tree-sitter-lute | bindings<br>server<br>apps | schemas/lute-check-report-*.schema.json<br>docs/design/cli-grammar.md |

## Contexts outside the repository

| context | name | purpose |
| --- | --- | --- |
| <a id="external-engine-hosts"></a>engine-hosts | Game engines and hosts | Anything outside this repository that loads a compiled bundle and runs it: a game engine, a custom player, a verification server. It is not Lute; it implements the runtime contract. |
| <a id="external-game-projects"></a>game-projects | Game projects | The projects that write .lute documents, lute.project.yaml and schema files with Lute. Their content is theirs; Lute owns the language they write in. |
| <a id="external-plugin-packs"></a>plugin-packs | Plugin packs | Plugins written by projects or third parties that extend a project's vocabulary and capability surface through plugin.yaml. |

## Relationships

| relationship | upstream | downstream | pattern | contract kind | contract | translation rule |
| --- | --- | --- | --- | --- | --- | --- |
| <a id="relationship-kernel-to-language"></a>kernel-to-language | kernel | language | shared-kernel | shared-package | crates/lute-core-span, crates/lute-manifest, crates/lute-ir | No translation: the language uses the kernel's span, manifest and IR types as they are. The direction is the `language` layer's mayImport in .agent-packs.yaml. |
| <a id="relationship-kernel-to-runtime"></a>kernel-to-runtime | kernel | runtime | shared-kernel | shared-package | crates/lute-ir, crates/lute-manifest | No translation: the runtime reads the IR and manifest types directly. The `runtime` layer imports only `foundation`. |
| <a id="relationship-language-to-runtime"></a>language-to-runtime | language | runtime | conformist | shared-package | crates/lute-trace (imports lute-check and lute-compile) | No translation: `lute-trace` executes a document by calling the checker and compiler and then the runtime. Only the `trace` layer may import `language`; `lute-runtime` itself never does (its one dev-dependency on lute-compile is test-only). |
| <a id="relationship-kernel-to-tooling"></a>kernel-to-tooling | kernel | tooling | conformist | shared-package | crates/lute-core-span, crates/lute-manifest, crates/lute-ir | No translation: the CLI, LSP and bindings use the kernel types as they are. The `bindings`, `server` and `apps` layers may import `foundation`. |
| <a id="relationship-language-to-tooling"></a>language-to-tooling | language | tooling | conformist | shared-package | crates/lute-check, crates/lute-compile, crates/lute-model, crates/lute-resolve, crates/lute-load, crates/lute-lint | No translation: command output is a rendering of the language's own diagnostics and models. The `bindings`, `server` and `apps` layers may import `language`. |
| <a id="relationship-runtime-to-tooling"></a>runtime-to-tooling | runtime | tooling | conformist | shared-package | crates/lute-runtime, crates/lute-trace | No translation: `lute play`, `trace` and `test` run the compiled IR on the same runtime. The `bindings` and `apps` layers may import `runtime` and `trace`; `server` may import `runtime` only. |
| <a id="relationship-runtime-to-player"></a>runtime-to-player | runtime | player | conformist | shared-package | packages/runtime (@lute-lang/runtime) | No translation: the player decodes the runtime's generated Contract types and sends inputs; it never decides an outcome. |
| <a id="relationship-kernel-to-player"></a>kernel-to-player | kernel | player | published-language | json-schema | schemas/lute-player-bindings-*.schema.json | The player's binding types (packages/player/src/bindings/schema.ts) are generated from the schema and decode with excess properties refused. |
| <a id="relationship-kernel-to-engine-hosts"></a>kernel-to-engine-hosts | kernel | engine-hosts | published-language | json-schema | schemas/lute-ir-*.schema.json | An engine gates on the artifact's irVersion (exact major.minor before 1.0) and refuses before playback; conformance/ is the executable check. The engine keeps its own model. |
| <a id="relationship-runtime-to-engine-hosts"></a>runtime-to-engine-hosts | runtime | engine-hosts | published-language | json-schema | schemas/lute-events-*.schema.json, schemas/lute-snapshot-*.schema.json | A host decodes the runtime's events and snapshots with the schemas and answers with inputs; its rendering, pacing and bridge calls stay its own. |
| <a id="relationship-kernel-to-game-projects"></a>kernel-to-game-projects | kernel | game-projects | published-language | json-schema | schemas/lute.project.json, schemas/lute.schema.json | Projects write lute.project.yaml and schema YAML against the published schemas. A renamed spelling is refused with an error that names the new one (clean cutover). |
| <a id="relationship-tooling-to-game-projects"></a>tooling-to-game-projects | tooling | game-projects | published-language | json-schema | schemas/lute-check-report-*.schema.json | Projects, editors and CI read the `data` of `lute check --json` through the check-report schema. |
| <a id="relationship-kernel-to-plugin-packs"></a>kernel-to-plugin-packs | kernel | plugin-packs | open-host-service | json-schema | schemas/lute.plugin.json | A plugin declares typed exports in plugin.yaml; the manifest loader validates every export and refuses reserved names. A plugin never changes the grammar or the compiler. |

## Owned terms: kernel

| term | Korean | meaning |
| --- | --- | --- |
| <a id="ownedTerms-execution-ir"></a>execution IR | 실행 IR | The compiled JSON artifact (command records plus the project index) that `lute compile` writes and an engine reads. Its wire types live in lute-ir; its shape is the schema in schemas/lute-ir-<release line>.schema.json. |
| <a id="ownedTerms-ir-version"></a>irVersion | IR 버전 | The version stamped on every compiled artifact. Before 1.0 an engine accepts exactly its own major.minor line (docs/versioning.md). |
| <a id="ownedTerms-manifest"></a>manifest | 매니페스트 | The typed model of lute.project.yaml and its schema, provider and plugin files (lute-manifest): the vocabulary slots, capabilities and bindings that the checker, compiler and runtime read. |
| <a id="ownedTerms-plugin"></a>plugin | 플러그인 | A plugin.yaml pack that extends the vocabulary and capability surface of a project without touching the grammar or the compiler; every declaration is validated, never trusted. |
| <a id="ownedTerms-span"></a>span | 스팬 | A source range that every syntax node and every diagnostic carries (lute-core-span). |

## Owned terms: language

| term | Korean | meaning |
| --- | --- | --- |
| <a id="ownedTerms-scene"></a>scene | 씬 | The document kind that is played: staging lines, dialogue, choices and logic, sequenced with `after:`. |
| <a id="ownedTerms-quest"></a>quest | 퀘스트 | The goal-machine document kind: objectives, derived completion, run, user or season tiers, and `rearm` conditions. |
| <a id="ownedTerms-lore-entry"></a>lore entry | 로어 엔트리 | An `<entry>` declaration of the lore document kind: content the engine looks up instead of plays (item text, notes, inscriptions, codex pages, barks). |
| <a id="ownedTerms-beat"></a>beat | 비트 | A scene, lore entry or bundled `<beat>` block that answers an engine occasion; the engine picks the winner among eligible beats. |
| <a id="ownedTerms-occasion"></a>occasion | 계기 | An engine moment at which a story beat may be chosen (a hub visit, entering a room); declared by the project, raised by the engine. |
| <a id="ownedTerms-directive"></a>directive | 디렉티브 | A `::name{attrs}` leaf of a document. lute.core owns thirteen; plugins add typed ones. |
| <a id="ownedTerms-frontmatter"></a>frontmatter | 프런트매터 | The YAML block that opens every .lute document: its kind, id, imports and the profile and plugin selectors. |
| <a id="ownedTerms-content-vocabulary"></a>content vocabulary | 콘텐츠 어휘 | The closed slots the compiler declares (emotions, anchors, camera framings, transitions, ...) with no members; each project declares its own members. |
| <a id="ownedTerms-diagnostic"></a>diagnostic | 진단 | A checker finding with a stable code (`E-*`, `W-*`), a severity, a layer and a span. |
| <a id="ownedTerms-lint"></a>lint | 린트 | An advisory editorial finding (`L-*` codes) configured in lute.lint.yaml; it never changes a check verdict. |

## Owned terms: runtime

| term | Korean | meaning |
| --- | --- | --- |
| <a id="ownedTerms-host"></a>host | 호스트 | The game, player or verification server that owns rendering, pacing, bridge calls and grant settlement; the runtime never calls those services itself. |
| <a id="ownedTerms-seed"></a>seed | 시드 | What a host passes to `begin` to start a run: it is not an input. |
| <a id="ownedTerms-input-point"></a>input point | 입력 지점 | The point at which a step stops and waits for the host's next input; one step collects every event up to it. |
| <a id="ownedTerms-event"></a>event | 이벤트 | One effect-as-data record in the batch a step returns (`eventVersion` stamps the contract). |
| <a id="ownedTerms-snapshot"></a>snapshot | 스냅샷 | The serialized runtime state that `restore` rebuilds a run from. |

## Owned terms: player

| term | Korean | meaning |
| --- | --- | --- |
| <a id="ownedTerms-director"></a>director | 디렉터 | The Effect service that owns the player's state-machine actor, timers and fibers and runs its commands through the ports. |
| <a id="ownedTerms-cue"></a>cue | 큐 | An immutable command built from a runtime record; the scheduler only knows how to execute and complete it. |
| <a id="ownedTerms-backlog"></a>backlog | 백로그 | The lines already shown, kept so the player can scroll back through them. |
| <a id="ownedTerms-rollback"></a>rollback | 롤백 | Returning the session to an earlier state by restoring a cloned predecessor. |
| <a id="ownedTerms-player-bindings"></a>player bindings | 플레이어 바인딩 | The player.bindings.yaml project file that binds staging vocabulary to the presentation effects the player runs. |

## Owned terms: tooling

| term | Korean | meaning |
| --- | --- | --- |
| <a id="ownedTerms-reference-player"></a>reference player | 참조 플레이어 | `lute play`: walks a scripted playthrough and stands in for the engine; `lute test` runs the same scripts as assertions. |
| <a id="ownedTerms-check-report"></a>check report | 검사 보고서 | The report `lute check --json` answers with, in document or project mode: the `data` of the answer. |
| <a id="ownedTerms-language-server"></a>language server | 언어 서버 | lute-lsp: the Lute language server, serving diagnostics and cursor queries over the checker and the project model. |
| <a id="ownedTerms-playground"></a>playground | 플레이그라운드 | The browser surface over the core compiled to WASM (lute-wasm). |

## Sources

| path | note |
| --- | --- |
| .agent-packs.yaml | codePaths of crates are the paths of the rust pack's `layers:` verbatim: foundation is the kernel; runtime and trace are the runtime; language is the language; bindings and apps are the tooling. One layer belongs to one context, and the allowed direction between contexts is the layers' mayImport. The TypeScript packages and conformance/ have no layers declared yet, so their boundaries are checked by the package graph only. |
| docs/design/modules.md | The domain modules of the language (core, narrative, staging, timeline, quest, time) are inside the language context, not contexts of their own. |
| docs/runtime/event-contract.md | The runtime and host terms, and the rule that the runtime returns effects as data. |
| docs/player/architecture.md | The player's module boundaries: the machine owns interaction state, the director owns time and effects. |
| docs/versioning.md | Outside every context on purpose: packages/website (the documentation site), docs/, examples/ and scripts/ carry no domain model of their own. No vendor webhook or SDK payload enters any context, so the map has no anticorruption layer. |

## Context graph (upstream to downstream)

```mermaid
flowchart LR
  kernel["Contract kernel"]
  language["Scenario language"]
  runtime["Execution runtime"]
  player["Visual-novel player"]
  tooling["Tooling and hosts"]
  n_engine_2d_hosts["Game engines and hosts"]
  n_game_2d_projects["Game projects"]
  n_plugin_2d_packs["Plugin packs"]
  kernel --> language
  kernel --> runtime
  language --> runtime
  kernel --> tooling
  language --> tooling
  runtime --> tooling
  runtime --> player
  kernel --> player
  kernel --> n_engine_2d_hosts
  runtime --> n_engine_2d_hosts
  kernel --> n_game_2d_projects
  tooling --> n_game_2d_projects
  kernel --> n_plugin_2d_packs
```
