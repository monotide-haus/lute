//! The README every template writes.

/// The generated project README with next-step commands.
///
/// **No command here names a concrete document** (#31, T10.4, D-E): a command
/// that names a scaffolded file rots the moment the author renames it — the
/// first thing an author does. A `<placeholder>` cannot be pasted and cannot
/// lie; every command WITHOUT one must run green in the fresh project (pinned
/// by `init_readme_names_no_document_that_can_rot`). §8's `mocks/*.yaml` pass
/// cannot reach a README, so the README must be unable to rot rather than
/// checked for rot.
pub(crate) fn readme(template: &str) -> String {
    // `investigation` is built on the `beats` skeleton, so it shares its
    // commands; only `minimal` still previews through trace mocks.
    let commands = if template != "minimal" {
        "\
# Validate the whole project (recursively):
lute check --project .

# Run every scenario test (and every play script that carries `expect:`):
lute test --project .

# Play the project through a script of raised occasions:
lute play --project . --script plays/<your-play>.play.yaml

# Everything you can write against a document — occasions, state, defs, ids:
lute context scenes/<your-scene>.lute --project .

# Check the toolchain and the project setup:
lute doctor --project .

# Add more documents (a beat answers an occasion; a targeted one needs
# `--target <prefix>.<member>`). The file is named after the id; `/` in a
# name nests it (`talk/<name>` lands in scenes/talk/); `--project` names the
# PROJECT, never a subfolder:
lute new scene <name> --occasion <occasion> --target <target>
lute new scene <name>
lute new quest <name>
lute new lore <name>
"
    } else {
        "\
# Validate the whole project (recursively):
lute check --project .

# Run every scenario test under tests/ (a test's `file:` is relative to the
# test file, so tests/ names scenes as ../scenes/<name>.lute):
lute test --project .

# Check one document:
lute check scenes/<your-scene>.lute

# Preview a scene against a trace mock. Keep the mock's own `file:` pointed at
# the scene you pass here — `lute check --project .` reports a mock whose subject
# does not exist, and `lute trace` refuses a mock that names a different one:
lute trace scenes/<your-scene>.lute --mock mocks/<your-mock>.yaml

# Report the scene graph / reachability:
lute scenario graph --project .

# If your editor and the terminal disagree, the terminal is right; this names
# a stale editor server or a mismatched toolchain:
lute doctor --project .

# Chain scenes into a story you can play with `lute play`:
#   https://lute-lang.vercel.app/getting-started/connect-scenes/

# Add more documents:
lute new scene <name>
lute new quest <name>
lute new lore <name>
lute new schema <name>
"
    };
    format!(
        "\
# Lute project (`{template}` template)

Scaffolded by `lute init --template {template}`. Every file already passes the
checker.

## Next steps

Where a command below names a document it uses a `<placeholder>` — substitute
the one you mean. The scaffolded starting documents are yours to rename or
replace freely; these instructions stay true.

```sh
{commands}```
"
    )
}
