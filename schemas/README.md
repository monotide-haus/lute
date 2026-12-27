# schemas

Published JSON Schemas (2020-12). Which file is canonical, how it is generated and how it is versioned is in the [schema catalog](../docs/schema-catalog/lute/README.md). Do not edit `lute-events-*`, `lute-snapshot-*` or `lute-player-bindings-*` by hand: run `cargo run -p lute-runtime --features json-schema --bin lute-contract-schema`.

`docs/` holds the schemas, table layouts and cross-checks of the data files under [`../docs`](../docs). They are not published contracts.
