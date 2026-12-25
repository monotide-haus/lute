<!-- Generated from schema-catalog.json by scripts/render-docs-tables.py. Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->

# Lute schema catalog

## Schemas

| schema | file | origin | stability | compatibility | surface | note |
| --- | --- | --- | --- | --- | --- | --- |
| <a id="schema-execution-ir"></a>execution-ir | schemas/lute-ir-0.55.schema.json | canonical-json-schema | beta | backward-transitive | persisted-record | Current IR release line. A multi-stack contract (the Rust compiler writes it, engines and the TypeScript runtime read it), so the file is canonical. Its project-index definitions (projectIndex, indexDocument, indexEntry, indexBeat, indexOccasion, indexStateDomain, indexDef, fieldType) are spliced in from the Rust types of lute-ir by the generator; every other key is hand-written. A release line is a major: it changes the contract, so it is a new file, and inside a line the file only gains optional properties. |
| <a id="schema-execution-ir-0.37"></a>execution-ir-0.37 | schemas/lute-ir-0.37.schema.json | canonical-json-schema | beta | backward-transitive | persisted-record | An earlier IR release line kept beside the current one. |
| <a id="schema-execution-ir-0.30"></a>execution-ir-0.30 | schemas/lute-ir-0.30.schema.json | canonical-json-schema | beta | backward-transitive | persisted-record | An earlier IR release line kept beside the current one. |
| <a id="schema-execution-ir-0.9"></a>execution-ir-0.9 | schemas/lute-ir-0.9.schema.json | canonical-json-schema | beta | backward-transitive | persisted-record | An earlier IR release line kept beside the current one for engines still on it (see the 0.10 notes in docs/versioning.md). |
| <a id="schema-runtime-events"></a>runtime-events | schemas/lute-events-0.55.schema.json | derived-schemars | beta | backward-transitive | event-payload | Generated from the Rust contract types in crates/lute-runtime (Input, Seed, Output, Event, Await, Rejected, StreamLine and the query results). TypeScript copy: packages/runtime/src/generated/Contract.ts. |
| <a id="schema-runtime-snapshot"></a>runtime-snapshot | schemas/lute-snapshot-0.55.schema.json | derived-schemars | beta | backward-transitive | persisted-record | Generated from the Rust Snapshot type in crates/lute-runtime. A save is a snapshot plus player data, so a snapshot outlives a process. TypeScript copy: packages/runtime/src/generated/Contract.ts. |
| <a id="schema-player-bindings"></a>player-bindings | schemas/lute-player-bindings-0.55.schema.json | derived-schemars | beta | backward-transitive | persisted-record | Generated from the Rust Bindings type in crates/lute-manifest (the player.bindings.yaml project file). TypeScript copy: packages/player/src/bindings/schema.ts. |
| <a id="schema-check-report"></a>check-report | schemas/lute-check-report-1.0.schema.json | canonical-json-schema | beta | full | cli-mcp-wire | The `data` of a `lute check --json` answer, document and project mode; the file name carries its `meta.schemaVersion`. Hand-written; tree-sitter-lute/test/json_schema.test.js validates real CLI output against it. |
| <a id="schema-project-config"></a>project-config | schemas/lute.project.json | canonical-json-schema | beta | backward-transitive | persisted-record | lute.project.yaml. Hand-written for editors and other tools; tree-sitter-lute/test/json_schema.test.js keeps it in step with the deserializers in crates/lute-manifest. |
| <a id="schema-state-schema"></a>state-schema | schemas/lute.schema.json | canonical-json-schema | beta | backward-transitive | persisted-record | The state, defs, enums and entities declaration document (*.schema.yaml). Hand-written; kept in step with the deserializers in crates/lute-manifest by tree-sitter-lute/test/json_schema.test.js. |
| <a id="schema-plugin-manifest"></a>plugin-manifest | schemas/lute.plugin.json | canonical-json-schema | beta | backward-transitive | persisted-record | plugin.yaml and its export files. Hand-written; kept in step with the deserializers in crates/lute-manifest by tree-sitter-lute/test/json_schema.test.js. |

## Derived copies in other stacks

| copy | generated from | generate | drift check |
| --- | --- | --- | --- |
| packages/runtime/src/generated/Contract.ts | schemas/lute-events-0.55.schema.json<br>schemas/lute-snapshot-0.55.schema.json | bun run contract:gen | bun run contract:check |
| packages/runtime/src/generated/Ir.ts | schemas/lute-ir-0.55.schema.json | bun run contract:gen | bun run contract:check |
| packages/player/src/bindings/schema.ts | schemas/lute-player-bindings-0.55.schema.json | bun run contract:gen | bun run contract:check |

## Sources

| path | note |
| --- | --- |
| crates/lute-runtime/src/bin/lute-contract-schema.rs | The generator: writes the events, snapshot and player-bindings schemas and splices the project-index definitions into the current IR schema. |
| .github/workflows/test.yml | The drift gates: the generator run followed by `git diff --exit-code schemas/` in the Rust job, and `bun run contract:check` for the TypeScript copies. |
| docs/versioning.md | The release-line rule: a schema file is stamped with its release line, an engine gates on the exact line before 1.0, and a new line is a new file. |
