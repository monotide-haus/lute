<!-- Generated from versioning.json by scripts/render-docs-tables.py. Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->

# Lute version axes

## Version axes

| Axis | Where it lives | Current | What a bump means |
| --- | --- | --- | --- |
| <a id="axis-toolchain"></a>Toolchain | Cargo workspace version (`CARGO_PKG_VERSION`); `lute version` | `0.54.0` | A release of the CLI, checker, compiler, and LSP shipping together, and the npm launcher that distributes them. Tracked in [`CHANGELOG.md`](../../CHANGELOG.md). |
| <a id="axis-language"></a>Language | [`lute_check::LUTE_LANG_VERSION`](../../crates/lute-check/src/lib.rs); `luteVersion:` frontmatter | `0.54.0` | A change to the grammar or static semantics the checker enforces. History is the versioned spec stack under [`docs/proposals/scenario-dsl/`](../proposals/scenario-dsl/). |
| <a id="axis-ir"></a>IR | `irVersion` field of every compiled artifact ([`lute_compile::LUTE_IR_VERSION`](../../crates/lute-compile/src/lib.rs)) | `0.54.0` | A change to the compiled JSON artifact schema ([`schemas/lute-ir-0.54.schema.json`](../../schemas/lute-ir-0.54.schema.json)). Before 1.0, consuming engines gate on exact major.minor; from 1.0, they gate on MAJOR only. |
| <a id="axis-event"></a>Event | `eventVersion` in runtime outputs; `snapshotVersion` in snapshots | `0.54.0` | A change to the runtime input, output, or snapshot JSON ([event contract](../runtime/event-contract.md), [`schemas/lute-events-0.54.schema.json`](../../schemas/lute-events-0.54.schema.json), [`schemas/lute-snapshot-0.54.schema.json`](../../schemas/lute-snapshot-0.54.schema.json)). Before 1.0, hosts gate on exact major.minor. |
| <a id="axis-capability"></a>Capability | `capabilityVersion` in resolved provider/plugin snapshots | — | A change to the built-in `lute.core` capability surface (directives, state shapes, providers, bridge signatures) a document resolves against. |
| <a id="axis-plugin"></a>Plugin | Each plugin manifest's own version | — | A change to a specific plugin's declared capabilities, independent of core. |
| <a id="axis-player-packages"></a>Player packages | [`packages/player`](../../packages/player) and [`packages/player-web`](../../packages/player-web) | `0.54.0` | Renderer-free core and browser player released in lockstep with the toolchain; their public contracts are documented under [`packages/website/src/content/docs/player/`](../../packages/website/src/content/docs/player/). |
