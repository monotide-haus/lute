<!-- Generated from linting-rules.json by scripts/render-docs-tables.py. Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->

# Lute linting reference data

## Top-level keys

| key | type | default | meaning |
| --- | --- | --- | --- |
| <a id="top-key-lsp"></a>`lsp` | boolean | `false` | Publishes lint findings for open documents in the LSP only when this config file exists and sets it to `true`. Linting is otherwise absent from the LSP, even if rules are configured. LSP evaluates `line`, `section`, `scene`, `speaker`, `group`, `node` and `pair` targets; `project` rules are CLI-only in v1. |
| <a id="top-key-ignore"></a>`ignore` | list of project-root-relative globs | `[]` | Documents excluded from linting. |
| <a id="top-key-rules"></a>`rules` | map | `{}` | Per-rule level and option overrides for core and active plugin rules. |
| <a id="top-key-custom"></a>`custom` | list of rules | `[]` | Project-local declarative CEL rules. |

## Custom rule shape

| key | required | meaning |
| --- | --- | --- |
| <a id="custom-key-id"></a>`id` | yes | Project-local bare rule id. |
| <a id="custom-key-target"></a>`target` | yes | `line`, `section`, `scene`, `speaker`, `group`, `project`, `node`, or `pair`. |
| <a id="custom-key-when"></a>`when` | yes, except on `pair` | A CEL assertion over the target row and `options`; it fires when `true`. Refused on `pair`. |
| <a id="custom-key-open-close"></a>`open`, `close` | on `pair` only, both required | CEL predicates over the `node` row: where a pair begins and where it ends ([Pair rules](../linting.md#pair-rules)). |
| <a id="custom-key-inside"></a>`inside` | no; `pair` only | A CEL predicate every row between an open and its close must satisfy. |
| <a id="custom-key-scope"></a>`scope` | no; `pair` only | `body` (the default), `section` or `document`. |
| <a id="custom-key-level"></a>`level` | no | `off`, `hint`, `info`, `warn`, or `error`. |
| <a id="custom-key-message"></a>`message` | yes | Finding text. `{path.to.field}` interpolates a metric or option path. `{expr:%}` renders shares as percentages. |
| <a id="custom-key-options"></a>`options` | no | Defaults exposed to the predicates and the message. |

## Metric tables

| target | row | fields |
| --- | --- | --- |
| <a id="metric-target-line"></a>`line` | each content `Line` | `words`, `chars`, `speaker` (`""` for narration), `attrs` (string map; `BoolTrue` is `"true"`) |
| <a id="metric-target-section"></a>`section` | each `##` section | `index` (1-based), `title`, `dialogueLines`, `words`, `firstStagingTag` (or `""`), `kind` |
| <a id="metric-target-scene"></a>`scene` | each document | `kind`, `dialogueLines`, `words`, `bodyNodes` (nested included), `directives`, `sets`, `choices`, `sections`, `maxLineWords`, `avgLineWords`, `dialogueRatio` |
| <a id="metric-target-speaker"></a>`speaker` | each document/speaker with dialogue | `lines`, `words`, `axis`, `attrShare` |
| <a id="metric-target-group"></a>`group` | each document/attribute/value for configured `groupBy` | `attr`, `key`, `count`, `speakers` |
| <a id="metric-target-project"></a>`project` | project root | `scenes`, `sceneWords`, `spreadRatio` |
| <a id="metric-target-node"></a>`node` | each body node | `kind`, `tag`, `speaker`, `attrs`, `index`, `first`, `last`, `depth`, `prev`, `next`, `parent`, `preceding`, `section` (see [Node rows](../linting.md#node-rows)) |

## Node row fields

| field | meaning |
| --- | --- |
| <a id="node-field-kind"></a>`kind` | `line` for a content line; `directive` for every `::tag{…}`, including `::set`, `::assert`, `::retract`, `::accept`, `::use`, `::label`, `::jump`, `::clear` and `::end`; otherwise the element name (`branch`, `hub`, `choice`, `return`, `match`, `when`, `otherwise`, `timeline`, `quest`, `objective`, `on`, `reward`, `entry`, `beat`). |
| <a id="node-field-tag"></a>`tag` | The directive tag or element name; `""` for a line. |
| <a id="node-field-speaker"></a>`speaker` | A line's speaker; `""` otherwise. |
| <a id="node-field-attrs"></a>`attrs` | A string map of every attribute **as written**: a key is present only when the author wrote it, and its value is the written text without quotes (escapes are not decoded). Attributes the parser lifts into fields (`<branch id>`, `<reward kind target amount>`, `::jump{to}`, `when=`) and plugin stamps are included. A bare flag is `"true"`, and an `@ref` value is its source text (`@name`). `<reward kind="COINS" amount="+005"/>` has `amount` `"+005"`, and a reward without `amount` has no `amount` key even though it is compiled with a default. `::set`, `::assert` and `::retract` have `{}`. |
| <a id="node-field-index-first-last"></a>`index`, `first`, `last` | 0-based position in its body; whether it is the body's first or last node. |
| <a id="node-field-depth"></a>`depth` | `0` for a section's (or the document's) top-level node, plus one per enclosing element. |
| <a id="node-field-prev-next"></a>`prev`, `next` | `{ kind, tag, attrs }` of the sibling before or after it in the same body; every field is empty at a body edge. |
| <a id="node-field-parent"></a>`parent` | `{ kind, tag, attrs }` of the enclosing element. At a section's top level `kind` is `"section"`; at a quest or lore document's top level it is `"document"`. |
| <a id="node-field-preceding"></a>`preceding` | A map from tag to `{ attrs }`: for each tag, the nearest node with that tag among the earlier siblings of this node and of each of its ancestors, and the ancestors themselves. It does not look inside an earlier sibling's body, so a marker in another branch arm is not seen. It starts empty at each section and each top-level declaration. Lines are not keyed. |
| <a id="node-field-section"></a>`section` | `{ index, title, id }` of the enclosing section; `{ 0, "", "" }` outside sections. |

## Pair rule fault phrases

| fault | phrase |
| --- | --- |
| <a id="pair-fault-unclosed-open"></a>unclosed open | `— opened here, with no close in this body` (`section` scope: `in this section`; `document` scope: `in this document`) |
| <a id="pair-fault-close-with-no-open-pair"></a>close with no open pair | `— a close with no open pair in this body` (`section` scope: `in this section`; `document` scope: `in this document`) |
| <a id="pair-fault-nested-open"></a>nested open | `— opened again while the pair from line N is still open` |
| <a id="pair-fault-inside-fault"></a>inside fault | `— not allowed inside the pair opened at line N` |

## Core rules

| rule | target | default | trigger and defaults |
| --- | --- | --- | --- |
| <a id="core-rule-dialogue-length"></a>`dialogue-length` | line | warn | `line.words > maxWords`; `maxWords: 40`. Keeps individual lines readable and performable. |
| <a id="core-rule-dialogue-ratio"></a>`dialogue-ratio` | scene | warn | `scene.kind == "scene"`, `bodyNodes >= minNodes`, and `dialogueRatio < min`; `minNodes: 10`, `min: 0.35`. Flags linear scenes with too little dialogue relative to their authored body. |
| <a id="core-rule-scene-length-spread"></a>`scene-length-spread` | project | warn | `scenes >= 2` and `spreadRatio > maxRatio`, over linear scenes only; `maxRatio: 3.0`. Finds an unusually uneven scene-length mix. |
| <a id="core-rule-section-starts-with-background"></a>`section-starts-with-background` | section | warn | `section.kind == "scene"` and `firstStagingTag != "bg"`, including a section with no staging directive. Encourages each section of a linear scene to establish its background first; a beat, component, quest, or lore entry is presented into staging someone else set. |
| <a id="core-rule-emotion-distribution"></a>`emotion-distribution` | speaker | warn | Checks the selected axis once a speaker has at least `minLines: 10`: `domain: emotion`, optional `pairWith`, `runMax: 3`, `streakAvgMin: 1.5`, `maxShare: 0.4`. It applies the upstream lineage's hard cap of three identical emotion streaks, thrash floor of 1.5 average streak length, and 40% dominance cap; when `pairWith` is set it also checks the paired axis. One finding per failing speaker joins all reasons. |
| <a id="core-rule-variant-composition"></a>`variant-composition` | speaker and group | warn | `attr: variant`, optional `groupBy`, `minPerGroup: 2`, `minShare: 0.0`, `minLines: 10`. With `groupBy`, groups below `minPerGroup` fire. With `minShare > 0`, speakers meeting its own `minLines` whose `attrShare[attr]` is below the threshold fire. |
| <a id="core-rule-asset-exists"></a>`asset-exists` | line/directive | error | `providers: {}` (inert), `sentinels: [clear, empty, false, none, null, stop]`. For each mapped directive tag, checks `assetId` against the pinned provider snapshot. Absent assets fire; stale catalog data downgrades the finding to warn. Sentinel values are case-insensitively exempt. |

## Rule codes

| rule | code |
| --- | --- |
| <a id="rule-code-dialogue-length"></a>`dialogue-length` | `L-DIALOGUE-LENGTH` |
| <a id="rule-code-dialogue-ratio"></a>`dialogue-ratio` | `L-DIALOGUE-RATIO` |
| <a id="rule-code-scene-length-spread"></a>`scene-length-spread` | `L-SCENE-LENGTH-SPREAD` |
| <a id="rule-code-section-starts-with-background"></a>`section-starts-with-background` | `L-SECTION-STARTS-WITH-BACKGROUND` |
| <a id="rule-code-emotion-distribution"></a>`emotion-distribution` | `L-EMOTION-DISTRIBUTION` |
| <a id="rule-code-variant-composition"></a>`variant-composition` | `L-VARIANT-COMPOSITION` |
| <a id="rule-code-asset-exists"></a>`asset-exists` | `L-ASSET-EXISTS` |

## Exit codes

| exit | meaning |
| --- | --- |
| <a id="exit-code-exit-code-0"></a>`0` | Clean, or only findings below error severity. |
| <a id="exit-code-exit-code-1"></a>`1` | At least one error-severity lint finding (native or denial-promoted), a semantic config error, or a plugin of the default profile that does not load. |
| <a id="exit-code-exit-code-2"></a>`2` | I/O error, malformed YAML, or CLI usage error. |
