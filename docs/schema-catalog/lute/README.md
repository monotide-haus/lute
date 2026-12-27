# Lute schema catalog

Every schema this repository publishes or persists, with its canonical source.

- Source data: [`schema-catalog.json`](schema-catalog.json) (shape: [`schema-catalog.schema.json`](../../../schemas/docs/schema-catalog.schema.json), cross-checks: [`schema-catalog.invariants.json`](../../../schemas/docs/schema-catalog.invariants.json) and [`schema-catalog.repo-invariants.json`](../../../schemas/docs/schema-catalog.repo-invariants.json))
- Generated tables: [`schema-catalog.gen.md`](schema-catalog.gen.md); regenerate with `python3 scripts/render-docs-tables.py --ci <monotide-haus/ci checkout>`.

## Canonical source

- **Dialect**: JSON Schema 2020-12 only. No second schema tool (no zod, no `.proto`).
- **Runtime contracts owned by this repository** (events, snapshot, player bindings): the Rust types are canonical and `schemars` generates the files in `schemas/` with `lute-contract-schema`. The Rust job fails when the committed files differ from a fresh run. The TypeScript types (`packages/runtime/src/generated`, `packages/player/src/bindings/schema.ts`) are generated from those files and checked by `bun run contract:check`. Nothing generated is edited by hand.
- **Contracts several stacks implement or read** (the execution IR, the check report, the project, state and plugin files): the `.schema.json` file is canonical. The IR file takes its project-index definitions from the Rust types through the same generator; the rest is hand-written. `tree-sitter-lute/test/json_schema.test.js` validates real output and documents against the files.
- **Copies of other repositories' schemas**: none. The repository vendors no schema, so there is no pin file.

## Identity and version

- `$id` is the repository path of the file, `https://github.com/monotide-haus/lute/schemas/<file>`; it is an identifier and is never fetched. Every file declares `$schema` 2020-12 and refers only to its own `#/$defs`. `json_schema.test.js` checks all of this for every file in `schemas/`, and that every file is in this catalog.
- Schemas that follow the release line carry it in the file name (`lute-ir-0.55.schema.json`). Before 1.0 a release line is the contract's major: an engine accepts exactly its own line, and a new line is a new file, never an edit that breaks the old one ([versioning](../../versioning.md)). Inside a line a file only gains optional properties.
- The check report and the project, state and plugin schemas have their own versions: the report names the report version in its file name, the others are unversioned.
