//! `lute new schema`.

use std::process::ExitCode;

use super::create::{create, created};
use super::destination::Destination;

/// `lute new schema <name>` — a `<name>.schema.yaml` skeleton at the project
/// root. Schema files are declaration maps (no `.lute` body), imported via
/// `uses:` (or the manifest's `defaults: uses:`); they are not `lute
/// check`-able on their own.
pub(crate) fn new_schema(name: &str, dest: &Destination) -> ExitCode {
    let path = dest.root.join(format!("{name}.schema.yaml"));
    let content = format!(
        "\
# {name} schema. A pure declaration map — no `---`/body. Import it
# from a document with `uses:`, or list it in lute.project.yaml's
# `defaults: uses:`. Every path should carry a `default:` so reads are
# definitely assigned.
state:
  run.example: {{ type: int, default: 0 }}

# Relational vocabulary — uncomment and extend as needed:
# entities:
#   thing: {{ members: [a, b] }}
# relations:
#   rel: {{ args: [thing], tier: run }}
# facts:
#   - \"rel(a)\"
# rules:
#   - \"derived(X) :- rel(X)\"
"
    );
    if let Err(code) = create(&path, &content) {
        return code;
    }
    let hint = if dest.defaults.get("uses").is_some() {
        format!("import it by adding `{name}.schema.yaml` to lute.project.yaml's `defaults: uses:`")
    } else {
        format!("import it with: uses: ./{name}.schema.yaml")
    };
    created("schema", name, &path, &hint, None)
}
