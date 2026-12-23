<!-- Generated from vocabulary.json by scripts/render-docs-tables.py. Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->

# Lute repository vocabulary

## Glossary

| concept | English | Korean | definition | owner context |
| --- | --- | --- | --- | --- |
| <a id="concept-actor"></a>actor | ::actor |  | A lute.core staging directive for a character on stage. | language |
| <a id="concept-backlog"></a>backlog | backlog | 백로그 | The lines already shown, kept so the player can scroll back through them. | player |
| <a id="concept-beat"></a>beat | beat | 비트 | A scene, lore entry or bundled `<beat>` block that answers an engine occasion; the engine picks the winner among eligible beats. | language |
| <a id="concept-cg"></a>cg | ::cg |  | A lute.core staging directive that shows a CG; its layouts come from the project's `cgLayout` members. | language |
| <a id="concept-chapters"></a>chapters | chapters |  | The manifest key `chapters:`: a list of `{ on, scenes }` chains, one per occasion. | language |
| <a id="concept-check-report"></a>check-report | check report | 검사 보고서 | The report `lute check --json` answers with, in document or project mode: the `data` of the answer. | tooling |
| <a id="concept-choice"></a>choice | choice | 선택지 | An option of a player-driven `<branch>` menu or a `<hub>`; the shown text is its `text=` attribute. | language |
| <a id="concept-content-vocabulary"></a>content-vocabulary | content vocabulary | 콘텐츠 어휘 | The closed slots the compiler declares (emotions, anchors, camera framings, transitions, ...) with no members; each project declares its own members. | language |
| <a id="concept-cue"></a>cue | cue | 큐 | An immutable command built from a runtime record; the scheduler only knows how to execute and complete it. | player |
| <a id="concept-diagnostic"></a>diagnostic | diagnostic | 진단 | A checker finding with a stable code (`E-*`, `W-*`), a severity, a layer and a span. | language |
| <a id="concept-directive"></a>directive | directive | 디렉티브 | A `::name{attrs}` leaf of a document. lute.core owns thirteen; plugins add typed ones. | language |
| <a id="concept-director"></a>director | director | 디렉터 | The Effect service that owns the player's state-machine actor, timers and fibers and runs its commands through the ports. | player |
| <a id="concept-engine"></a>engine | engine | 엔진 | The game engine that loads a compiled bundle and implements the runtime contract; the process that embeds the runtime is its host. | runtime |
| <a id="concept-event"></a>event | event | 이벤트 | One effect-as-data record in the batch a step returns (`eventVersion` stamps the contract). | runtime |
| <a id="concept-execution-ir"></a>execution-ir | execution IR | 실행 IR | The compiled JSON artifact (command records plus the project index) that `lute compile` writes and an engine reads. Its wire types live in lute-ir; its shape is the schema in schemas/lute-ir-<release line>.schema.json. | kernel |
| <a id="concept-frontmatter"></a>frontmatter | frontmatter | 프런트매터 | The YAML block that opens every .lute document: its kind, id, imports and the profile and plugin selectors. | language |
| <a id="concept-host"></a>host | host | 호스트 | The game, player or verification server that owns rendering, pacing, bridge calls and grant settlement; the runtime never calls those services itself. | runtime |
| <a id="concept-input-point"></a>input-point | input point | 입력 지점 | The point at which a step stops and waits for the host's next input; one step collects every event up to it. | runtime |
| <a id="concept-ir-version"></a>ir-version | irVersion | IR 버전 | The version stamped on every compiled artifact. Before 1.0 an engine accepts exactly its own major.minor line (docs/versioning.md). | kernel |
| <a id="concept-jump"></a>jump | ::jump |  | A lute.core directive that transfers to a `::label` of the same document, forward or backward up to a bound (`max`). | language |
| <a id="concept-label"></a>label | ::label |  | A lute.core directive that names the target of a `::jump` (`::label{name=...}`). | language |
| <a id="concept-language-server"></a>language-server | language server | 언어 서버 | lute-lsp: the Lute language server, serving diagnostics and cursor queries over the checker and the project model. | tooling |
| <a id="concept-lint"></a>lint | lint | 린트 | An advisory editorial finding (`L-*` codes) configured in lute.lint.yaml; it never changes a check verdict. | language |
| <a id="concept-lore-entry"></a>lore-entry | lore entry | 로어 엔트리 | An `<entry>` declaration of the lore document kind: content the engine looks up instead of plays (item text, notes, inscriptions, codex pages, barks). | language |
| <a id="concept-manifest"></a>manifest | manifest | 매니페스트 | The typed model of lute.project.yaml and its schema, provider and plugin files (lute-manifest): the vocabulary slots, capabilities and bindings that the checker, compiler and runtime read. | kernel |
| <a id="concept-match"></a>match | match |  | A state-driven `<match subject=...>` block whose `<when>` arms are judged first-match-wins. | language |
| <a id="concept-objective"></a>objective | objective | 목표 | An `<objective>` of a quest; `visibleWhen=` only hides it, `done=` gates it. | language |
| <a id="concept-occasion"></a>occasion | occasion | 계기 | An engine moment at which a story beat may be chosen (a hub visit, entering a room); declared by the project, raised by the engine. | language |
| <a id="concept-player-bindings"></a>player-bindings | player bindings | 플레이어 바인딩 | The player.bindings.yaml project file that binds staging vocabulary to the presentation effects the player runs. | player |
| <a id="concept-playground"></a>playground | playground | 플레이그라운드 | The browser surface over the core compiled to WASM (lute-wasm). | tooling |
| <a id="concept-plugin"></a>plugin | plugin | 플러그인 | A plugin.yaml pack that extends the vocabulary and capability surface of a project without touching the grammar or the compiler; every declaration is validated, never trusted. | kernel |
| <a id="concept-quest"></a>quest | quest | 퀘스트 | The goal-machine document kind: objectives, derived completion, run, user or season tiers, and `rearm` conditions. | language |
| <a id="concept-reference-player"></a>reference-player | reference player | 참조 플레이어 | `lute play`: walks a scripted playthrough and stands in for the engine; `lute test` runs the same scripts as assertions. | tooling |
| <a id="concept-reward"></a>reward | reward |  | A `<reward>` of a quest: granted on complete, or when the quest fails with `outcome="failed"`. | language |
| <a id="concept-rollback"></a>rollback | rollback | 롤백 | Returning the session to an earlier state by restoring a cloned predecessor. | player |
| <a id="concept-scene"></a>scene | scene | 씬 | The document kind that is played: staging lines, dialogue, choices and logic, sequenced with `after:`. | language |
| <a id="concept-seed"></a>seed | seed | 시드 | What a host passes to `begin` to start a run: it is not an input. | runtime |
| <a id="concept-snapshot"></a>snapshot | snapshot | 스냅샷 | The serialized runtime state that `restore` rebuilds a run from. | runtime |
| <a id="concept-span"></a>span | span | 스팬 | A source range that every syntax node and every diagnostic carries (lute-core-span). | kernel |
| <a id="concept-website"></a>website | documentation site |  | The public documentation site; its canonical domain is lute-lang.vercel.app. | tooling |

## Closed lists

| list | title | members | defined in |
| --- | --- | --- | --- |
| <a id="enum-severity"></a>severity | Diagnostic severity | error<br>warning<br>info<br>hint | crates/lute-core-span/src/lib.rs |
| <a id="enum-diagnostic-layer"></a>diagnostic-layer | Diagnostic layer | content<br>staging<br>logic<br>cel | crates/lute-core-span/src/lib.rs |
| <a id="enum-evidence"></a>evidence | Evidence behind a finding | proven<br>witnessed<br>bounded<br>heuristic<br>unknown | crates/lute-core-span/src/lib.rs |
| <a id="enum-document-kind"></a>document-kind | Document kind (`kind:` frontmatter) | scene<br>quest<br>lore | docs/architecture.md |
| <a id="enum-version-axis"></a>version-axis | Version axis | toolchain<br>language<br>ir<br>event<br>capability<br>plugin<br>player-packages | docs/versioning/versioning.json |

## Retired spellings (do not use)

| entry | retired | use | where | since | enforced by |
| --- | --- | --- | --- | --- | --- |
| <a id="banned-banned-1"></a>banned-1 | ::auto | ::actor | directive tag | 0.37.0 | E-RENAMED-DIRECTIVE |
| <a id="banned-banned-2"></a>banned-2 | ::cut | ::cg | directive tag | 0.37.0 | E-RENAMED-DIRECTIVE |
| <a id="banned-banned-3"></a>banned-3 | ::next | ::jump | directive tag | 0.37.0 | E-RENAMED-DIRECTIVE |
| <a id="banned-banned-4"></a>banned-4 | ::mark | ::label | directive tag | 0.37.0 | E-RENAMED-DIRECTIVE |
| <a id="banned-banned-5"></a>banned-5 | <choice label=> | text= | attribute of <choice> | 0.37.0 | E-RENAMED-TAG-ATTR |
| <a id="banned-banned-6"></a>banned-6 | <match on=> | subject= | attribute of <match> | 0.37.0 | E-RENAMED-TAG-ATTR |
| <a id="banned-banned-7"></a>banned-7 | ::music{action} | playback | attribute of ::music | 0.37.0 | E-RENAMED-ATTR |
| <a id="banned-banned-8"></a>banned-8 | ::video{action}, ::cg{action} | display | attribute of ::video and ::cg | 0.37.0 | E-RENAMED-ATTR |
| <a id="banned-banned-9"></a>banned-9 | ::label{id} | name | attribute of ::label | 0.37.0 | E-RENAMED-ATTR |
| <a id="banned-banned-10"></a>banned-10 | musicAction | musicPlayback | content vocabulary domain | 0.37.0 | E-DOMAIN-UNKNOWN (rename hint); `lute fix` rewrites it |
| <a id="banned-banned-11"></a>banned-11 | <quest after=> | follows= | attribute of <quest> | 0.28.0 | E-UNKNOWN-ATTR |
| <a id="banned-banned-12"></a>banned-12 | <reward on=> | outcome= | attribute of <reward> | 0.28.0 | E-UNKNOWN-ATTR |
| <a id="banned-banned-13"></a>banned-13 | <objective when=> | visibleWhen= | attribute of <objective> | 0.28.0 | E-UNKNOWN-ATTR |
| <a id="banned-banned-14"></a>banned-14 | sequence: | chapters: | manifest key | 0.28.0 | dsl 0.28.0 section 6 (old spelling is an error naming the new) |
| <a id="banned-banned-15"></a>banned-15 | expect.offered | expect.options | play and test script key | 0.28.0 | dsl 0.28.0 section 6 (old spelling is an error naming the new) |
| <a id="banned-banned-16"></a>banned-16 | rewardkinds, assetkinds, stampattrs | rewardKinds, assetKinds, stampAttrs | plugin manifest exports key | 0.28.0 | plugin manifest check (diagnostics reference) |
| <a id="banned-banned-17"></a>banned-17 | move-x, move-y | moveX, moveY | attribute of ::camera | 0.28.0 | dsl 0.28.0 section 6 (old spelling is an error naming the new) |
| <a id="banned-banned-18"></a>banned-18 | lute new --on | --occasion | CLI option | 0.28.0 | dsl 0.28.0 section 6 (old spelling is an error naming the new) |

## Sources

| path | note |
| --- | --- |
| docs/design/cli-vocabulary.tsv | The one list of CLI option names with a concept for each; a row no command uses fails crates/lute-cli/tests/cli_grammar.rs. |
| crates/lute-check/src/renames.rs | The renamed directive tables the checker and `lute fix` both read. |
| crates/lute-check/src/logic_attrs.rs | The renamed attribute and domain tables. |
| docs/proposals/scenario-dsl/0.28.0.md | The renames of the 0.28 cleanup (section 6). |
| packages/website/src/content/docs/reference/reserved-names.md | The names the language keeps for itself and where each is refused. |
| packages/website/src/content/docs/language/vocabulary.md | The content vocabulary of a project, which is a language feature and not this glossary. |
| scripts/check-docs-consistency.py | Refuses the retired host name of the documentation site; the canonical host is named under the documentation site concept. |
