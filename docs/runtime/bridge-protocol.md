# Bridge protocol

A **bridge** is a typed call from the narrative into a host-provided service —
a minigame, a save operation, a store transaction, anything the engine
implements natively. Lute never performs the call (design decision D1); it
compiles a plugin directive that *references* a bridge into a `plugin` command
carrying the fully-resolved call and its result bindings. The engine makes the
call and applies the effects.

Grounding: `ir.rs::{PluginCmd, Effect, EffectSource}` (the compiled form),
`crates/lute-compile/src/lower.rs::resolve_effect` (the resolution), and
`crates/lute-manifest/src/schema.rs::{DirectiveDecl, BridgeRef,
BridgeCapability, DirectiveEffects, WriteDecl, WriteValue}` (the plugin
declaration).

## The compiled form

A plugin directive with a bridge lowers to a `Command::Plugin`, serialized as
`kind: "plugin"`, `family: "plugin"`. The `::minigame` call in
`docs/examples/arcia-project/date-minigame.lute` compiles to:

```json
{
  "kind": "plugin",
  "family": "plugin",
  "position": "001-0700",
  "tag": "minigame",
  "plugin": "arcia.minigame",
  "fields": { "id": "marina_service_01", "kind": "rhythm",
              "resultKey": "service01", "sync": true },
  "effects": [
    { "path": "scene.minigame.service01.score",    "from": { "bridgeResult": "score" } },
    { "path": "scene.minigame.service01.rank",     "from": { "bridgeResult": "rank" } },
    { "path": "scene.minigame.service01.cleared",  "from": { "bridgeResult": "cleared" } },
    { "path": "scene.minigame.service01.attempts", "from": { "op": "increment", "by": 1 } }
  ]
}
```

- `tag` — the authored plugin directive tag (`PluginCmd.tag`).
- `plugin` — the resolved owning plugin id (`PluginCmd.plugin`), allowing host
  dispatch by `(plugin, tag)`. Omitted when ownership is core or unresolved;
  never taken from an authored attribute.
- `fields` — the resolved directive attrs, typed via the manifest `AttrDecl`s
  (`PluginCmd.fields`, a string→JSON map): every authored attr (an `@ref`
  folded to its constant) plus every omitted attr at its declared `default`
  (0.41.0 §5.5). Plugin-owned call options such as `sync` live here. The
  stamp's attrs do not: the core timing attrs `wait`, `duration` and `delay`
  belong to the record's `timing` object, and a plugin cross-cutting
  `stampAttrs` attr the directive does not declare itself is an entry of the
  record's nested `stamps` object (0.49; below).
- `stamps` — optional object of the plugin `stampAttrs` values authored on the
  call, `{ "<attr>": <value> }`, typed by the declaring plugin's `AttrDecl`.
  Omitted when empty. It is separate from `fields` and never merged into it, so
  a stamp can no longer collide with a record key. The core `timing`,
  `provenance` and `source` stay flattened; `at`/`duration`/`delay`/`wait`/
  `timeline`/`timing`/`provenance`/`source` remain reserved attribute names
  (`E-PLUGIN-RESERVED-STAMP-ATTR`).
- `effects` — the resolved state-write bindings (`PluginCmd.effects`); **absent**
  when the directive declares none.
- `retracts` / `asserts` — the facts the call retracts and then asserts,
  applied after `effects`; each absent when empty.

The **which** service/operation this `tag` invokes is a property of the plugin
manifest the artifact was compiled against, not of the record itself: a
directive declares `bridge: { service, operation }` (`BridgeRef`), and the
engine's plugin implementation is keyed on `(service, operation)`
(`BridgeCapability`). The `capabilitySnapshot` envelope stamp pins the
snapshot so the engine can refuse a mismatched plugin set.

## Typed calls and returns

A `BridgeCapability` (manifest) declares:

- `service`, `operation` — the call identity, unique across installed plugins;
- `result: Field[]` — the **typed return shape**: the named, typed fields the
  bridge's result object carries;
- `replay` — an optional replay policy string.

So a bridge call is typed on both sides: the directive's `fields` are the typed
arguments, and `result` is the typed return. The engine implements the
operation, receives the arguments in `fields`, and returns a result object whose
keys match the declared `result` fields.

### Blocking — `wait`

The core `wait` member of `timing` records authored wait intent; a plugin MUST
NOT redeclare that reserved attribute in its manifest. A plugin may declare a
distinct host-owned option such as `sync`, as the bundled minigame example
does. The host implementation must define and honor its blocking contract:
suspend the parent walk until the operation completes, apply its declared
effects, then continue with the next ordinary command. Lute does not read
`sync`: for a call that writes a bridge result, the language's own blocking key
is `wait`. Since 0.49 the checker treats the result writes of an unguarded call
whose effective `wait` is not `false` as **definitely assigned after the call**;
with `wait="false"` a following read keeps `E-MAYBE-UNSET`. A host option that
means fire-and-continue (`sync="false"`) MUST therefore be written
`wait="false"` too. Fire-and-continue
scheduling is host policy, not a second language control-flow implementation
inside the compiler. Do not assume that every plugin blocks merely because it
has a bridge binding.

## State effects

After the call returns, the engine applies each `Effect` in order — a resolved
binding of *where a value lands* to *where it comes from* (IR A12). The
`fromAttr` path templates were already substituted at compile time (e.g.
`resultKey="service01"` produced `scene.minigame.service01.*`), so the runtime
needs **no manifest lookup and no per-plugin knowledge** to apply them.

`Effect.from` is one of (`EffectSource`, untagged):

| shape | meaning |
| ----- | ------- |
| `{ "bridgeResult": "<key>" }` | read the named key off the bridge's returned result object and write it to `Effect.path`. |
| `{ "op": "<op>", "by": <int|double>}` | a state mutation op (e.g. `"increment"`) applied to `Effect.path` — no bridge value read. |
| `<literal>` (bare bool / int / double / string) | write this literal value to `Effect.path`. |

`Effect.path` is a fully-resolved dotted state path (scope + segments), so it
lands in one of the state tiers described in
[state-lifecycle.md](./state-lifecycle.md). A bridge that declares no effects
(`effects` absent) is a pure call with no state landing site.

## Contract summary

1. Match the record's `tag` (via its manifest `bridge` ref) to your
   `(service, operation)` implementation; refuse if `capabilitySnapshot` does
   not match your plugin snapshot.
2. Invoke the operation with the typed `fields` as arguments; if
   `timing.wait` is true, suspend the walk until it returns.
3. On return, apply each `Effect`: `bridgeResult` reads a key off the result,
   `op`/`by` mutates, a literal writes a constant — each to its resolved
   `path`.
4. Ignore unknown fields on the record (forward compatibility, per the
   [execution model](./execution-model.md) version policy).

### Through the runtime (Event 0.41)

A call whose `bridgeResult` effects land on paths content reads suspends the
walk with `awaitBridge`: `attrs` is the record's `fields` as executed
(`occasion.target` bound to the raise's member, `{}` when none) and
`results` maps each result field content reads to its declared type (index
`bridgeResults`), and `stamps` is the record's plugin stamp object (omitted when
empty, separate from `attrs`, never merged into it; the bridge request and the
suspended snapshot carry it the same way). The host answers with `bridgeResult { request, fields,
writes? }`; `fields` are validated against `results`
(`E-RUNTIME-BRIDGE-SHAPE`), and the optional `writes` — `hostWrite`'s
`state` / `facts` / `retract` / `accept` — resolve when the answer arrives
(an unresolved write, or one to the clock's `day` / `slot` path, is
`E-RUNTIME-INPUT`) and apply at the call after its declared effects, each
recorded with `effectOf: <tag>` and `by: "host"`, so later lines of the same
presentation read them. A replay re-applies them; a suspended snapshot
carries them in `continuation.answers[*].writes`.

A plugin call that does not block (no result content reads) is write-free:
its `plugin` record (with `attrs`, and `stamps` when the call was stamped —
normal and halted event records alike) is data for the host, which writes with
`hostWrite` at the next `idle`. A host action whose effect later lines must
see is declared as a bridge.

## Interactive services and return to a script

A host service may keep a conversation, minigame, or other interaction active
until it produces its final typed result. For this use case, the existing
blocking bridge and result effects are sufficient to pause the parent script
and return to its next command. A subsequent ordinary `match` can branch on the
result. A separate core continuation command is not required merely because
the service is interactive or its duration is not known at compile time.

The service may ask the host's existing narrative dispatcher to present checked
generated artifacts while the parent walk is suspended. This is host
integration, **not a child-program protocol guaranteed by the current IR**.
The host must define nested program state, presentation-state restoration,
validation, cancellation, persistence, and return behavior before using it.
The streaming compiler produces checked artifacts; it does not install them
into a running bridge or manage a runtime execution stack.

A portable language-level child-program call stack or non-fallthrough return
target would be a separate core design with its own static and runtime
semantics. Such a feature must be justified independently rather than inferred
from the need to call an interactive host service.

The reference runner never invokes a host service. Compiling the bundled bridge
example proves its IR and result bindings, not live host-service execution.

## Answering bridges in the reference tools (dsl 0.24.0 §5)

Authoring tools stand in for the service with **bridge answers**:
`bridges: { <tag>: [ {<field>: value}, … ] }`, where `<tag>` is the `plugin`
record's `tag`, each list item answers ONE call of that tag in call order, and
its fields are `bridgeResult` keys that call's effects read. Each value must
fit the declared type (`bool`/`int`/`double`/`string`/enum member) of the
result slot it lands on; an unknown tag, a field no effect reads, or a misfit
value is a usage error.

A field **content reads** — its result slot is read by a condition, a `::set`
value, a `<match>` or a `{{…}}` at some call of the tag — MUST be given in
every answer to the tag; leaving it out is a usage error (`E-TRACE-MOCK-TYPE`
in a mock). A field no content reads MAY be left out (dsl 0.25.0 §7): its
result slot stays unresolved. Every hint lists only the fields content reads.
`lute play` reads the whole project's content, `lute run` the artifact's, and
`lute trace` / `lute test` / a checked `mocks/*.yaml` the traced document's
(its `@def`s included).

- **`lute run --mock`**: the mock's `bridges:` answers the calls. An answered
  call writes its values and its transcript record carries
  `"answered": [{"field", "value"}, …]`. A call with no answer keeps the
  pre-0.24 record — `unresolvedEffects` lists its result paths — and the walk
  goes on (the result slots keep whatever value they had).
- **`lute play`**: top-level `bridges:` is consumed in order across the whole
  play; a step's own `bridges:` is consumed first for the calls of that step,
  and any of its answers left unconsumed fail the step (exit 1). A call with
  a `bridgeResult` effect and no answer halts the play AT the call when
  content reads one of its result slots (exit 1, incomplete; the record
  carries `"unanswered": [<fields content reads>]`) — nothing after
  it, a default `<match>` arm included, is walked. Answers land in `scene.*`
  result slots even though a `state:` seed of `scene.*` is refused.
- **`lute trace` / `lute test`**: mocks and `*.test.yaml` carry the same
  `bridges:` key (`E-TRACE-MOCK-UNDECLARED` for an unknown tag or a stray
  field, `E-TRACE-MOCK-TYPE` for a missing read field or a misfit value, each at
  the offending key's line:column in the mock). An unanswered call leaves its
  result slots UNKNOWN — never the state-shape default — so a guard reading
  one halts the trace incomplete (exit 1), hinting the whole missing answer
typed placeholders: `bridges: { check: [ { passed: <bool>, margin:
  <int|double> } ] }` (`lute play`'s halt spells it the same way).
