# Lute context map

The bounded contexts of this repository, the contexts outside it that touch Lute, and the relationships between them.

- Source data: [`context-map.json`](context-map.json) (shape: [`context-map.schema.json`](context-map.schema.json), cross-checks: [`context-map.invariants.json`](context-map.invariants.json))
- Generated tables and graph: [`context-map.gen.md`](context-map.gen.md)

Regenerate and verify with `python3 scripts/render-docs-tables.py` and `python3 scripts/render-docs-tables.py --check`; the `Docs` workflow runs the check.

## Boundaries

Lute has five contexts. Each crate or package belongs to one of them.

| context | what it owns | layers in `.agent-packs.yaml` |
| --- | --- | --- |
| `kernel` | spans, the manifest model, the execution-IR wire types | `foundation` |
| `language` | parsing, checking, diagnostics, lowering to IR, the project model | `language` |
| `runtime` | the pure step function, events, snapshots, the trace evaluator, the TypeScript runtime, conformance | `runtime`, `trace` |
| `player` | the renderer-free player core and the web player | none yet |
| `tooling` | the CLI and its launchers, the language server, WASM bindings, editors, benchmarks | `bindings`, `server`, `apps` |

The `codePaths` of every crate are the paths of the rust pack's `layers:` verbatim, and one layer belongs to one context, so the direction allowed between contexts is the layers' `mayImport`. The `crate-paths-are-layer-paths` invariant fails when `.agent-packs.yaml` and the map disagree. The TypeScript packages have no layers yet; their boundary is the package graph (`@lute-lang/player` imports `@lute-lang/runtime`, never the reverse).

## Outside Lute

Three contexts are not part of this repository and carry no code paths: game engines and hosts that run a compiled bundle, game projects that write `.lute` documents, and plugin packs. They meet Lute only through published schemas (`schemas/`) and the conformance suite (`conformance/`). Tools that read a project's own game data are not Lute and are not on this map.

## Relationship patterns

- Inside the Rust workspace the relationships are `shared-kernel` (the kernel) or `conformist` (a downstream that uses upstream types untranslated) over crate dependencies (`shared-package`).
- Toward engines, players, projects and plugin packs the pattern is `published-language` or `open-host-service` over a JSON Schema. The stack standard's contract kinds have no JSON Schema kind, so the schema adds `json-schema` to the list.
- No vendor webhook or SDK payload enters any context, so the map has no `anticorruption-layer`.

## Terms

`ownedTerms` names the terms whose meaning a context owns, with the Korean term the documentation site uses and the English identifier. A Korean term has one owner (`single-owner-per-korean-term`).

## Changing the map

Add a crate to a layer in `.agent-packs.yaml` and to the context's `codePaths` in the same change. A new context needs its own layer or layers.
