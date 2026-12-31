# Lute repository vocabulary

The glossary of this repository: the words it defines, the closed lists its code enforces, and the spellings it has retired.

- Source data: [`vocabulary.json`](vocabulary.json) (shape: [`vocabulary.schema.json`](../../../schemas/docs/vocabulary.schema.json), cross-checks: [`vocabulary.invariants.json`](../../../schemas/docs/vocabulary.invariants.json) and [`vocabulary.repo-invariants.json`](../../../schemas/docs/vocabulary.repo-invariants.json))
- Generated tables: [`vocabulary.gen.md`](vocabulary.gen.md); regenerate with `python3 scripts/render-docs-tables.py --ci <monotide-haus/ci checkout>`. The `Packs` workflow checks it.

## What is in it

- **Glossary**: one concept per idea, one English name per concept (`english-label-unique`), an optional Korean term as the documentation site writes it, a definition and the context that owns the word. `ownerContext` names a context of the repository's context map.
- **Closed lists**: the enums the code enforces (diagnostic severity, layer, evidence, document kind, version axes), each with the file that defines it.
- **Retired spellings**: the language spellings that clean-cutover renames removed. Each has its replacement, the release that retired it and the diagnostic that refuses it, so the same concept is never written two ways. These are records of the checker's own rename tables; the language keywords themselves are not renamed here.

## Related lists that already exist

- [`docs/cli-vocabulary/cli-vocabulary.jsonl`](../../cli-vocabulary/cli-vocabulary.jsonl) is the one list of CLI option names with a concept for each; a row no command uses fails a test.
- The reserved names a project may not declare are in the [reserved names reference](../../../packages/website/src/content/docs/reference/reserved-names.md).
- A project's own content vocabulary (emotions, anchors, transitions, ...) is a language feature and lives in each project, not here.

## Changing it

Add or change a concept in `vocabulary.json`, keep concepts sorted by id, and regenerate. When a rename removes a spelling, add it to the retired spellings in the same change as the rename.
