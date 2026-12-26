# Lute linting

`lute lint [PATH]` reviews project content for configurable editorial and
composition concerns. It collects documents by their nearest `lute.project.yaml`,
computes the same metric tables for every enabled rule, and reports findings in
text or, with `--json`, as one JSON answer.

Linting complements, rather than replaces, `lute check`:

- **`lute check`** validates language and project semantics. Its contract,
  including existing `W-TIMELINE-*` thresholds, is unchanged.
- **`lute lint`** evaluates advisory content rules. Levels and thresholds are
  project policy, so lint rules do not participate in the capability snapshot or
  `capabilitySnapshot` and never change artifact identity.

Run `lute lint` with no configuration to use the built-in rule defaults. The
optional `--config PATH` selects a different config file; otherwise the command
uses `<project root>/lute.lint.yaml`. With `--json` the findings are
`data.diagnostics` and the config errors `data.configDiagnostics` of the
[answer](proposals/scenario-dsl/0.54.0.md#2-the-answer).

## `lute.lint.yaml`

Place this file next to `lute.project.yaml`:

```yaml
lsp: true
ignore: ["drafts/**"]

rules:
  dialogue-length:      { level: warn, options: { maxWords: 40 } }
  dialogue-ratio:       { level: error, options: { min: 0.35 } }
  emotion-distribution: { level: warn, options: { pairWith: variant } }
  asset-exists:         { level: error, options: { providers: { bg: bg-catalog } } }
  my-plugin/variant-coverage: off
custom:
  - id: too-many-choices
    target: scene
    when: "scene.choices > options.max"
    level: warn
    message: "scene has {scene.choices} choices (budget {options.max})"
    options: { max: 6 }
```

### Top-level keys

See [Top-level keys](linting-rules/linting-rules.gen.md#top-key-lsp) in [`linting-rules.gen.md`](linting-rules/linting-rules.gen.md) (source: [`linting-rules.json`](linting-rules/linting-rules.json)).

A `rules` map entry may be either a level shorthand, for example,
`my-plugin/variant-coverage: off`, or `{ level, options }`. Levels are `off`,
`hint`, `info`, `warn`, and `error`, mapping to diagnostic severities Hint, Info,
Warning, and Error. `off` disables the rule. An omitted level retains that rule's
default. Options deep-merge over the rule's declared defaults; scalar values
override.

Core rule ids are bare kebab-case. Plugin rule ids are
`<plugin-id>/<rule-id>`. A custom rule id is bare and MUST NOT collide with a
core rule id. Malformed YAML is an exit-code-2 error. Unknown rules or option
keys, wrong option types, and colliding custom ids are `E-LINT-CONFIG` findings;
the bad entry is skipped, remaining rules run, and the command exits 1.

### Custom rule shape

Every custom entry shares the plugin rule shape. See [Custom rule shape](linting-rules/linting-rules.gen.md#custom-key-id) in [`linting-rules.gen.md`](linting-rules/linting-rules.gen.md) (source: [`linting-rules.json`](linting-rules/linting-rules.json)).

A key that does not fit the target: `when` on `pair`, or `open`, `close`,
`inside` or `scope` on any other target, or a `pair` rule without `open` or
`close`, is `E-LINT-CONFIG` here and `E-PLUGIN-PARSE` in a plugin's `lints/`.

The lint CEL fragment is ground-only: no `@ref` or `$` DSL tokens, state paths,
or macros (`filter`, `map`, `exists`). It supports the shared ground-operation
semantics, metric-path selection and map indexing, `size()` for strings,
lists, and maps, and the string members `s.startsWith(t)`, `s.endsWith(t)` and
`s.contains(t)` (member-call form only; both operands must be strings). There
are no regular expressions. An unresolved field (an absent map key included), a
type mismatch, or a non-boolean predicate result is `E-LINT-EXPR`, reported once at
the rule declaration, and skips that rule for that document: it is never a
silent pass. `&&` and `||` short-circuit, so a rule guards each key it indexes
(`"x" in node.attrs && node.attrs["x"] == "y"`).

## Metric tables

Rules inspect facts calculated once per run. Word counts split the line text on
whitespace (each interpolation counts as one token); character counts are Unicode
scalar counts.

See [Metric tables](linting-rules/linting-rules.gen.md#metric-target-line) in [`linting-rules.gen.md`](linting-rules/linting-rules.gen.md) (source: [`linting-rules.json`](linting-rules/linting-rules.json)).

`scene.kind` classifies the document (dsl 0.22.0): `scene` for a linear scene,
`beat` for a scene with `on:`, `component` for a document declaring
`component:`, and otherwise its authored `kind:` (`quest`, `lore`, …);
`section.kind` repeats its document's value. `scene.directives` and
`section.firstStagingTag` count staging directives only: `::accept`, `::use`,
`::end`, `::label`, and `::jump` are skipped.

`scene.dialogueRatio` is `dialogueLines / bodyNodes`, or `0.0` when there are no
body nodes. `project.scenes` counts linear scenes only (`scene.kind == "scene"`),
and `project.sceneWords` is `{ min, max, mean, stddev }` over their word counts;
`spreadRatio` is `max / min`, or `0.0` when `min == 0` or fewer than two scenes
exist. Numbers interpolated into a message are rounded to at most two decimals.

`speaker.axis` is observed from the speaker's line attributes, not preconfigured:
it has an entry for every observed domain slot and for every observed
slot-plus-stamp-attribute pair (for example, `emotion+variant`). Missing values
bucket as `""`. An axis entry exposes `run`, `runValue`, `streaks`, `streakAvg`,
`distinct`, and `top { value, count, share }`. `run` is the longest same-value
streak; `streakAvg` is lines divided by streaks; `top.share` is top-bucket count
divided by lines. `speaker.attrShare` maps each attribute name to the share of the
speaker's lines carrying it.

### Node rows

A `node` rule sees one row per node, in document order, in every body the
checker walks: section bodies; `<quest>` declarations and their bodies
(objectives and `<on>` handlers), with each `<reward>` placed at its source
position among its owner's children; top-level `<entry>` and `<beat>`
declarations and their bodies; `<branch>` and `<hub>` choices and choice
bodies, and a hub's `<return>` body; `<match>` arms (`<when>`, `<otherwise>`)
and their bodies; and `<timeline>` as one row (its track clips are not rows).
A `node` rule binds `node`, `scene` (the document row above) and `options`.

See [Node row fields](linting-rules/linting-rules.gen.md#node-field-kind) in [`linting-rules.gen.md`](linting-rules/linting-rules.gen.md) (source: [`linting-rules.json`](linting-rules/linting-rules.json)).

A finding is anchored at the node: the line, the directive, or the whole
element. Messages interpolate row paths such as `{node.attrs.value}`.

Reading `node.preceding["t"]`, testing `"t" in node.preceding` or taking
`size(node.preceding)` costs a map lookup; the scope is never copied per row.
Reading the whole map otherwise (interpolating or comparing it) copies it for
each row that reads it, so prefer keyed lookups.

### Node rule recipes

Every index a rule takes must be guarded, because a missing key is
`E-LINT-EXPR`. A rule whose legal values depend on another attribute (a
discriminator) excludes a discriminator it has no case for, and a separate
`*-known` rule reports the unknown discriminator itself, so each mistake is
reported once, by the rule that names it.

```yaml
lints:
  - id: signal-needs-menu
    target: node
    when: 'node.tag == "signal" && "value" in node.attrs && node.attrs["value"] == "puzzle" && node.next.kind != "branch"'
    level: warn
    message: "a puzzle ::signal must be followed by a <branch>"
  - id: section-opens-with-bg
    target: node
    when: 'node.first && node.parent.kind == "section" && node.tag != "bg"'
    level: warn
    message: "section {node.section.title} opens with {node.tag}"
  - id: beat-label-prefix
    target: node
    when: 'node.tag == "label" && scene.kind == "beat" && "name" in node.attrs && !node.attrs["name"].startsWith("b_")'
    level: error
    message: "a beat's labels start with b_"
  # Same element: `mode` selects the legal `speed`s.
  - id: move-mode-known
    target: node
    when: 'node.tag == "move" && "mode" in node.attrs && !(node.attrs["mode"] in options.speeds)'
    level: error
    message: "unknown move mode {node.attrs.mode}"
    options: { speeds: { walk: [slow, normal], run: [normal, fast] } }
  - id: speed-fits-mode
    target: node
    when: >-
      node.tag == "move" && "speed" in node.attrs && "mode" in node.attrs &&
      node.attrs["mode"] in options.speeds &&
      !(node.attrs["speed"] in options.speeds[node.attrs["mode"]])
    level: error
    message: "speed {node.attrs.speed} is not legal in mode {node.attrs.mode}"
    options: { speeds: { walk: [slow, normal], run: [normal, fast] } }
  # A marker directive before the branch decides the legal option values.
  - id: interaction-kind-known
    target: node
    when: 'node.tag == "interaction" && (!("kind" in node.attrs) || !(node.attrs["kind"] in options.cases))'
    level: error
    message: "::interaction needs a known kind"
    options: { cases: { greet: [wave, bow], gift: [accept, decline] } }
  - id: option-fits-interaction
    target: node
    when: >-
      node.tag == "option" && "value" in node.attrs &&
      "interaction" in node.preceding && "kind" in node.preceding["interaction"].attrs &&
      node.preceding["interaction"].attrs["kind"] in options.cases &&
      !(node.attrs["value"] in options.cases[node.preceding["interaction"].attrs["kind"]])
    level: error
    message: "option {node.attrs.value} does not belong to this interaction"
    options: { cases: { greet: [wave, bow], gift: [accept, decline] } }
  # A plugin stamp on the parent <branch> carries the discriminator.
  - id: menu-type-known
    target: node
    when: 'node.kind == "branch" && "menuType" in node.attrs && !(node.attrs["menuType"] in options.keys)'
    level: error
    message: "unknown menu type {node.attrs.menuType}"
    options: { keys: { plain: [L1, R1], timed: [T1] } }
  - id: choice-fits-menu
    target: node
    when: >-
      node.kind == "choice" && "optionKey" in node.attrs &&
      "menuType" in node.parent.attrs && node.parent.attrs["menuType"] in options.keys &&
      !(node.attrs["optionKey"] in options.keys[node.parent.attrs["menuType"]])
    level: error
    message: "option key {node.attrs.optionKey} is not a {node.parent.attrs.menuType} key"
    options: { keys: { plain: [L1, R1], timed: [T1] } }
```

These rules are shown as a plugin's `lints/*.yaml`; the same entries work under
`custom:` in `lute.lint.yaml`.

### Pair rules

A `pair` rule checks that an opening node has a matching closing node. It
states three predicates over the `node` row above: `open` (a row that begins a
pair), `close` (a row that ends it) and the optional `inside` (every row
strictly between them must satisfy it). `scope` picks the rows one pass
balances:

- `body` (the default): each body's direct children, in order. A pair opened
  in a `<choice>` must close in that choice, and with `inside` only the
  siblings between the two are checked, not their descendants.
- `section`: every row of one section or top-level declaration in document
  order, at every depth. It is document order, not paths: an open before a
  `<branch>` and a close inside one of its choices pair up, and so do an open
  in one `<choice>` and a close in its sibling; a close in each of two sibling
  choices leaves the second without an open pair.
- `document`: every row of the whole document, every section and top-level
  declaration, in document order: the `section` pass without the reset at
  each section. A pair may open in one section and close in a later one, as
  a skippable stretch that begins in one shot and ends in the next:

  ```lute
  ## Arrival {#arrival}
  ::group{mode="begin"}
  @mira: The walk takes a while.

  ## Gate {#gate}
  ::group{mode="end"}
  ```

Each pass holds one open pair at a time. At each row, while a pair is open, a
row for which `close` holds closes it; otherwise a row for which `open` holds is
a nested open (the outer pair stays open), and otherwise, with `inside`, a row
for which `inside` is false is an inside fault. With no pair open, `open` opens
one and `close` is a close with no open pair. A row that satisfies both
predicates is therefore a close while a pair is open and an open otherwise. An
open still unclosed when its body, section or document ends is reported at
the open.

A finding carries the rule's code and level, is anchored at the offending row,
and appends one fixed phrase to the rendered message. See [Pair rule fault phrases](linting-rules/linting-rules.gen.md#pair-fault-unclosed-open) in [`linting-rules.gen.md`](linting-rules/linting-rules.gen.md) (source: [`linting-rules.json`](linting-rules/linting-rules.json)).

A nested open and an inside fault also name the open row as a related
location. As for `node` rules, every index a predicate takes must be guarded.

```yaml
lints:
  - id: group-balanced
    target: pair
    open:   'node.tag == "group" && "mode" in node.attrs && node.attrs["mode"] == "begin"'
    close:  'node.tag == "group" && "mode" in node.attrs && node.attrs["mode"] == "end"'
    inside: 'node.kind == "line" || node.tag in ["actor", "sfx"]'
    scope: body
    level: error
    message: "::group begin/end"
  # An open before a branch, its close inside a choice.
  - id: letterbox-balanced
    target: pair
    open:  'node.tag == "letterbox" && "on" in node.attrs'
    close: 'node.tag == "letterbox" && "off" in node.attrs'
    scope: section
    level: warn
    message: "::letterbox on/off"
```

With `group-balanced`, a `::bg` between `::group{mode="begin"}` and
`::group{mode="end"}` in one body is reported as
`::group begin/end — not allowed inside the pair opened at line N`,
where N is the begin's line; a line or
an `::sfx` there is not. A `<branch>` between them is itself a sibling and is
reported, but the rows inside it are not checked. With `letterbox-balanced`,
`::letterbox{on}` before a `<branch>` and `::letterbox{off}` in its one
`<choice>` balance; as a `body` rule the same document would report both.

## Core rules

All seven core rules are enabled by default. `asset-exists` is inert without a
provider mapping, and `variant-composition` is inert until a line carries its
configured attribute; a bare project therefore has no false noise from either.
Set any rule to `level: error` to make it release-blocking for that project.

See [Core rules](linting-rules/linting-rules.gen.md#core-rule-dialogue-length) in [`linting-rules.gen.md`](linting-rules/linting-rules.gen.md) (source: [`linting-rules.json`](linting-rules/linting-rules.json)).

## Plugin rule authoring

A plugin lists `lints: lints/` under `exports:` in its `plugin.yaml` and ships
`lints/*.yaml` files, each a top-level `lints:` list of the same rule shape used by
`custom`:

```yaml
lints:
  - id: variant-coverage
    target: speaker
    when: 'speaker.lines >= 10 && speaker.attrShare["variant"] < options.minShare'
    level: warn
    message: "speaker has {speaker.lines} dialogue lines"
    options: { minShare: 0.5 }
```

The loader keeps `id` raw. When a plugin id is `my-plugin`, the active rule id is
`my-plugin/variant-coverage`, which is the name users put under `rules:` and the
basis for its diagnostic code. A malformed plugin entry is `E-PLUGIN-PARSE` at
load time (reported by `lute check`), and the plugin does not load. Plugin rules
come from the project's **default profile** activation: one rule set per
project root, applied to every document (per-document profile activation is a
future refinement).

A plugin of the default profile that does not load, or a profile that does not
resolve, leaves plugin rules out of the run: `lute lint` runs the others, prints
one line that points at `lute check`, naming the plugins left out when they can
be told, and exits `1`.

A plugin rule is data only: it asserts over the core-computed rows above.
Structural predicates (what follows, precedes or encloses a node, and which
attribute values another attribute allows) are `node` rules. A rule that needs
another metric or evaluation primitive is a core change, not a YAML extension.
Balanced pairs (an opener that needs a matching closer) are `pair` rules. Plugin
lint declarations are advisory and are excluded from both the capability
snapshot and `capabilitySnapshot`.

## Codes, denial, and exit status

A lint finding code is `L-` plus the uppercased rule id, replacing `/` and every
non-alphanumeric character with `-`: `dialogue-length` becomes
`L-DIALOGUE-LENGTH`; `my-plugin/variant-coverage` becomes
`L-MY-PLUGIN-VARIANT-COVERAGE`.

For the built-in rule codes, see [Rule codes](linting-rules/linting-rules.gen.md#rule-code-dialogue-length) in [`linting-rules.gen.md`](linting-rules/linting-rules.gen.md) (source: [`linting-rules.json`](linting-rules/linting-rules.json)).

Use `--deny CODE` repeatedly to promote particular lint codes to errors without
changing their other semantics. `--deny-warnings` promotes warnings as well. These
promotions affect the exit status.

See [Exit codes](linting-rules/linting-rules.gen.md#exit-code-exit-code-0) in [`linting-rules.gen.md`](linting-rules/linting-rules.gen.md) (source: [`linting-rules.json`](linting-rules/linting-rules.json)).
