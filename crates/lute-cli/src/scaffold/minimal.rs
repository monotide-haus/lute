//! The `minimal` template.

use super::File;
use super::readme::readme;
use super::vocabulary::vocabulary_schema;

/// The `lute.project.yaml` of the `minimal` template — a
/// core-only profile (no plugins), so each document resolves against the
/// built-in `lute.core` snapshot. The default `voiceKey` already carries
/// `{prefix}` (dsl 0.22.0 §11), so no `identity:` block is needed.
fn project_manifest() -> String {
    "\
# Lute project manifest — core-only profile (no plugins). Every document under
# this directory resolves against the built-in `lute.core` capability snapshot.
defaultProfile: core
profiles:
  core:
    plugins: {}
"
    .to_string()
}

/// The `minimal` template: one entry scene over a tiny scalar schema, with
/// `id:` identity (the shape `lute new scene` writes, so a fresh project never
/// mixes identity conventions) and one passing scenario test in `tests/`.
pub(crate) fn minimal_files() -> Vec<File> {
    vec![
        File {
            rel: "lute.project.yaml",
            content: project_manifest(),
        },
        File {
            rel: "world.schema.yaml",
            content: "\
# Minimal shared world schema. Imported by scenes via
# `uses: ../world.schema.yaml`. Every path carries a `default:` so each read is
# definitely assigned even in a standalone single-file `lute check`.
state:
  run.greeted: { type: bool, default: false }
"
            .replace("{lang}", lute_check::LUTE_LANG_VERSION),
        },
        File {
            rel: "vocabulary.schema.yaml",
            content: vocabulary_schema(),
        },
        File {
            rel: "scenes/opening.lute",
            content: "\
---
kind: scene
luteVersion: \"{lang}\"
id: opening
title: Opening
uses:
  - ../world.schema.yaml
  - ../vocabulary.schema.yaml
---

## Opening

@narrator{emotion=\"delighted\"}: Welcome to your new Lute project.
::set{ run.greeted = true }
@narrator{when=\"run.greeted\"}: Edit this scene, then run `lute check --project .`.
"
            .replace("{lang}", lute_check::LUTE_LANG_VERSION),
        },
        File {
            rel: "mocks/playthrough.yaml",
            content: "\
# Trace mock. `file:` names the document this mock previews,
# resolved against this file. Preview with:
#   lute trace scenes/opening.lute --mock mocks/playthrough.yaml
file: ../scenes/opening.lute
state:
  run.greeted: false
"
            .replace("{lang}", lute_check::LUTE_LANG_VERSION),
        },
        File {
            rel: "tests/opening.test.yaml",
            content: "\
# Scenario test. Run every test in the project with:
#   lute test --project .
# `file:` is resolved against THIS file, so a test in tests/ names its scene
# as ../scenes/<name>.lute.
file: ../scenes/opening.lute
expect:
  transcriptContains: [\"@narrator: Welcome to your new Lute project.\"]
  state: { run.greeted: true }
  end: complete
"
            .to_string(),
        },
        File {
            rel: "README.md",
            content: readme("minimal"),
        },
    ]
}
