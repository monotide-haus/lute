---
title: "AI harness surface — 0.55.0"
status: Implemented
---
# AI harness surface

This page is the thin adapter contract for 0.55.0. The current language is
0.55.0; with `--json` every command answers in one JSON envelope. The
CLI is the boundary, not a chat app, session manager, MCP server, or
Lute-specific agent protocol
(`docs/design/architecture-direction.md:225-241`).

## Sequence

1. **Inspect:** `lute context <file> --project <dir> --node <kind:key> --json` (or
   `lute context <file> --at <file>:<line>:<col> --json`).
2. **Plan:** construct a patch with the returned `projectRevision`, target
   keys, edits, and explicit `preserve` items.
3. **Patch:** `lute patch patch.json --project <dir> --dry-run --json`.
4. **Check/review:** inspect the semantic diff and diagnostics; apply the same
   patch without `--dry-run` only when the result is intended.
5. **Replay:** use the project's existing play/test/trace surface as the
   reference executor; a patch does not claim runtime success merely because
   static checks pass.

## Reading an answer

With `--json` a command prints one compact line on stdout,
`{ok, data | error, meta}`, and nothing on stderr. The CLI conforms to
`ATIP 2.0 CLI L1`; the base envelope contract is
[0.54.0](../proposals/scenario-dsl/0.54.0.md). Every operation also accepts
`--input <JSON|FILE|->` (inline JSON object, UTF-8 file path, or `-` for stdin)
and merges it with disjoint CLI flags (`INPUT_CONFLICT` on overlap).

| Exit | Answer | What to do |
|---|---|---|
| `0` | `ok: true`, the result in `data` | Read `data`. |
| `1` | `ok: false`, `error.refused: false`, the report in `data` when there is one | The command ran and the answer is negative or incomplete. Read `data`, then `error.code`. |
| `2` | `ok: false`, `error.refused: true`, no `data` | Nothing changed. Correct what `error.field`, `error.expected` or `error["x-lute"]` names. |

Branch on `error.code`, never on `error.message`. `meta.operation` names the
command (`scenario.reach`), `meta.output` the output of a command that has
several, and `meta.schemaVersion` the version of the shape `data` follows.
`meta.warnings` holds the notes text mode prints on stderr. `lute schema
--json` serves the ATIP 2.0 CLI L1 catalog (operations, collections, derived
input/output JSON Schemas, effect/idempotency metadata, and error/warning
registries).

`compile --stream` and `play --events` are streams with line protocols of
their own. They are outside the claim and are refused together with `--json`.

`lute check --json` answers with one report in both modes (documents,
or the whole project with `--project <dir>`): `files[]` holds one entry per
document checked, and `project_diagnostics` is present exactly when the whole
project ran. Spread over lines for reading:

```json
{
  "ok": true,
  "data": {
    "files": [
      {"path": "scenes/a.lute", "ok": true, "diagnostics": [], "resolved": {"commands_preview": [], "injections": [], "timeline_tables": []}}
    ],
    "project_diagnostics": []
  },
  "meta": {
    "contract": "atip/2",
    "contractVersion": "2.0",
    "operation": "check",
    "schemaVersion": "1.0",
    "tool": "lute",
    "toolVersion": "0.55.0"
  }
}
```

The sections below name fields inside `data` unless they say otherwise.

## Revision contract

`file` revisions are SHA-256 of exact bytes. `projectRevision` is SHA-256 over
sorted, length-delimited `(root-relative-path, fileRevision)` pairs for every
input read by the model. Context, patch, and diff return revisions. A patch
with a stale project or asserted file revision is refused with `PATCH_STALE`
(exit 2) and writes nothing.

## Context JSON

The context result contains `projectRevision`, `files`,
`target`, `declared`, `references.in`/`out`, `affected`, `tests`, `plays`,
`vocabulary`, and `notIncluded`. The authoring-surface form
(`lute context <file> --json`) reports the `capabilitySnapshot` its vocabulary
was resolved under, the same value as the compiled IR envelope.
Static tests/plays are only scripts whose
steps or expectations name the target (scene/beat/entry/quest ID or lineId).
`witnessed` is reserved for scripts actually executed with `--scripts` or `--all-scripts`; all other
scripts are listed in `notIncluded` with a count and reason. The result is
deterministic and bounded by `--max-items`; every truncation names the
collection and gives available and omitted counts. Dynamic/retrieval-only
relations and engine boundaries are explicitly listed in `notIncluded`, never
silently treated as absent.

The position query returns `expectedType`, `visibleSymbols`, resolved cursor
kind, and source span. Its resolver is the same `crates/lute-resolve` library
used by LSP features; the CLI does not implement a second symbol/type resolver.

## Patch JSON

```json
{
  "base": {
    "project": "sha256:…",
    "files": {"relative/file.lute": "sha256:…"}
  },
  "targets": ["kind:key"],
  "edits": [
    {"op":"replaceNode", "node":"kind:key", "text":"…"}
  ],
  "preserve": [
    {"ids": ["kind:key"]},
    {"lineIds": ["…"]},
    {"voiceKeys": ["…"]},
    {"choiceEffects": ["kind:key"]},
    {"rewards": ["kind:key"]},
    {"conditions": ["kind:key"]},
    {"reachability": ["kind:key"]},
    {"hostContracts": true},
    {"constraints": true}
  ]
}
```

`lute schema patch --json` describes this request under `data.inputs`
(`{argument: "FILE", kind: "request", format: "json", fields, ops, preserve,
nodeKinds}`), read from the same table as the request parser
(`crates/lute-model/src/patch/request.rs`); the website's AI harness guide
("The patch request") documents every field, op, preserve key and node-key
kind with an example. Node keys come from `lute context --json`
(`affected[].key`, or `target.kind`:`target.key` for the target itself;
`target.key` alone is the bare key); a `replaceText` `span` has the shape of
`affected[].reasons[].sourceSpan`.

Operations are `replaceNode`, `insertBefore`, `insertAfter`, `replaceAttr`,
`removeNode`, `createFile`, `moveFile`, and exact-revision `replaceText`.
Targets must be span-bearing source nodes. Project/dependency-only nodes with
no source anchor are refused with `PATCH_TARGET_INVALID`; schema state declarations
expose YAML spans and are editable via `replaceText`. `replaceAttr` changes an
attribute of the node's own tag or line head; a match inside its body is not one.
The patch stages all
edits, formats touched regions, rebuilds/checks the model, computes semantic
diff, enforces preserve, then writes all files or none. Every edit of a file is
resolved against the original text and the file's touched regions are mapped
through all of its edits, so several edits in one file do not shift each other
(0.47). Before `accepted`, each region-formatted `.lute` file must satisfy: a
file that was `lute fmt --check` clean is still clean; in any other file,
formatting the touched lines again changes nothing. A violation refuses the
patch with `PATCH_FORMAT_INVALID`, the file in `error["x-lute"].path`.

An accepted patch exits 0 when it changes no meaning. When it does, it exits 1
with `PATCH_FAILED` and the full report in `data`: review the reported diff.
A refused patch exits 2 with its detail in `error["x-lute"]`:

| `error.code` | `error["x-lute"]` |
|---|---|
| `PATCH_STALE` | `expected`, `actual` |
| `PATCH_TARGET_INVALID` | `target`, `reason` |
| `PATCH_EDIT_INVALID` | `index`, `reason` |
| `PATCH_RESULT_INVALID` | `diagnostics` |
| `PATCH_PRESERVE_CONFLICT` | `changes` |
| `PATCH_FORMAT_INVALID` | `path` |
| `DOCUMENT_INVALID` | `diagnostic` (`E-DIFF-INPUT`: a manifest does not load), `diagnostics` |

An unreadable project or patch file is a `PATH_*` refusal, and a result that
cannot be written is `OUTPUT_FAILED` (exit 1).
`--dry-run` performs every stage except writing.

## Diff JSON

`lute diff <before> <after> --json` accepts directories or `git:<rev>` sides.
Git materialization admits only regular files/directories, refuses symlinks,
absolute paths, and `..` archive entries, and deletes its private temporary
directory afterward. When the other side is a directory inside the current
work tree, the git side is archived from that subtree only (`git -C <toplevel>
archive <rev> -- <path>`) and rooted there, so special files elsewhere in the
repository do not matter (the path is literal; a directory missing at that
revision is refused with a message naming both); otherwise (the other side outside the repository, or
both sides `git:`) the current directory's tree is archived (0.47). The result includes both revisions and a sorted `changes`
array. Changes match by NodeKey and report added, removed, moved, or per-node
semantic fields; formatting-only changes produce an empty array. Guards compare
as exact-profile canonical CEL ASTs (literal kind preserved); unparsable
conditions produce `conditionUnparsable` and fail relevant preserve checks.
Scheduling inputs and authored-content reward identity are compared as
specified by the proposal. Spans and build-local command `position` do not make a
semantic change. A changed, added or removed directive is a `directives` change
of the node whose body holds it; a choice reports `guard`, `choiceEffects` and
`choiceText` separately. A side whose manifest or documents do not parse
(`E-DIFF-INPUT`), or that does not compile (`E-DIFF-MODEL`), is refused with
exit 2 and `DOCUMENT_INVALID`.

Consumers MUST check the major of `meta.schemaVersion`, treat refusal as a
failure rather than retrying with a new base, and retain the diff/diagnostics
for human review. A consumer ignores fields it does not know and never infers
from them that a check passed.

## Complete worked loop

First snapshot the source (and do this before composing any edit):

```console
$ lute tag /tmp/drowned-crown
$ lute context /tmp/drowned-crown/quests/library.lute --project /tmp/drowned-crown --node quest:libraryKey --max-items 20 --json > context.json
```

`lute tag` is an editing prerequisite when a line has no explicit `lineId`.
It writes stable positional line IDs (the position is part of the identity);
do not invent IDs in a patch or renumber existing lines.

Inspect `context.json`, then plan a request whose `base.project` is its
`data.projectRevision` and whose `base.files` are copied exactly from its
`data.files`. Preview it without writing:

```console
$ lute patch planned-patch.json --project /tmp/drowned-crown --dry-run --json
```

The `data` of an accepted patch has `accepted: true`, `before`, `after`, `diff`
and `writes`. A patch with semantic changes answers `ok: false` with
`PATCH_FAILED` and exits 1, and `data.accepted` is still `true`; a
formatting-only patch answers `ok: true`. `diff.changes` is the semantic review
surface; formatting-only edits have no changes. Apply the identical request
only after review:

```console
$ lute patch planned-patch.json --project /tmp/drowned-crown --json
$ lute check --project /tmp/drowned-crown
```

Replay with the project's own `lute test`, `lute play`, or trace scripts; static
checking is not runtime proof. Finally compare the resulting revision and
semantic diff:

```console
$ lute diff /tmp/drowned-crown-before /tmp/drowned-crown --json
```

For cursor-oriented inspection use `lute context <file> --project <dir> --at <file>:<line>:<column>
--json`; the result is the complete completion set at the cursor. `--max-items`, `--scripts` and
`--all-scripts` belong to the `--node` report. There `--scripts` takes a script file or a directory of
scripts (`--all-scripts` runs every script of the project); its
executed scripts are reported as `witnessed`, while omitted scripts are
explicitly reported in `notIncluded`.
