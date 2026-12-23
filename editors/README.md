# Editor support

Editor clients for the Lute scenario DSL (`.lute`). All three clients associate
`.lute` with the `lute` language and drive the same `lute-lsp` stdio language
server, so you get identical language intelligence everywhere.

## Prerequisite: install `lute-lsp`

Every client launches the `lute-lsp` binary from your `PATH`. Install it once:

```sh
cargo install --path crates/lute-lsp     # -> ~/.cargo/bin/lute-lsp
cargo install --path crates/lute-cli     # optional: the `lute` CLI checker
```

Or, for a dev checkout, `cargo build -p lute-lsp` and add `target/debug` to your
`PATH`. Confirm it resolves:

```sh
command -v lute-lsp
```

## Clients

See [Editor clients](../docs/editors/editors.gen.md#editor-vs-code) in [`editors.gen.md`](../docs/editors/editors.gen.md) (source: [`editors.json`](../docs/editors/editors.json)).

## Language features (from `lute-lsp`)

Once the server is running you get:

- **Diagnostics** — the full checker (project / plugin / `uses` / `extends` /
  components-aware), pushed as you type.
- **Hover** — types and docs for directives, refs, state paths, and attributes.
- **Completion** — directives, attributes, `@ref`s, state paths, choice ids.
- **Go-to-definition / references** — defs, components, schema declarations.
- **Folding & document symbols** — sections, timelines, branches, matches.
- **Semantic tokens** — layer-aware highlighting (content / staging / logic).

## Highlighting model

Highlighting is two layers that combine:

1. A **static grammar** per editor for an instant baseline — a **TextMate**
   grammar in VS Code, the **tree-sitter** grammar (`tree-sitter-lute/`) in
   Neovim.
2. **LSP semantic tokens** from `lute-lsp`, which refine the static grammar with
   project/plugin/schema knowledge the static grammar cannot see.

> **Note:** the tree-sitter grammar ([`../tree-sitter-lute/`](../tree-sitter-lute)) is the
> Neovim highlighting and folding baseline: `##` section headings, `@speaker{attrs}: text`
> content lines with `{{…}}` interpolation and inline modifiers, `::` directives,
> `::set`/`::assert`/`::retract`, every `<tag>` block and both comment forms. The queries
> under [`nvim/queries/lute/`](nvim/queries/lute) are copies of its queries. The VS Code
> TextMate grammar scopes the same tags and comment forms with less structure. Neither
> static grammar knows the project, its plugins or its schemas; `lute-lsp` semantic tokens
> add that.

Root markers used to locate a project: `lute.project.yaml`, then `.git`.
