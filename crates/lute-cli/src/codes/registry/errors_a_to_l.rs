//! Error codes `E-A…` to `E-L…`.

use crate::codes::Code;

pub(crate) const CODES: &[Code] = &[
    Code {
        code: "E-ACCEPT-TARGET",
        summary: r#"An `::accept` directive names no quest, gives `quest` a value that is not a quoted quest id, gives `at` a value other than `"nextRun"`, or targets a quest declared `accept="external"` that already activates with its parent (making the acceptance a no-op). Whole-project `check` also judges each quest an `::accept` or a reward kind's `effects.accepts` names: it must be declared in the project (did-you-mean) and accept-driven (not a quest with `start`, nor a subquest child that activates with its parent); a reward's is reported at its `target=` (or `kind=`) and names the reward."#,
        spec: &[
            "dsl 0.21.0 §7a.3",
            "dsl 0.24.0 §2",
            "dsl 0.25.0 §5",
            "dsl 0.50.0 §5.2",
        ],
    },
    Code {
        code: "E-ADVANCE-CASCADE",
        summary: "A repeatable beat answers the clock raise that presents it and advances into the next position, creating a repeating nested `advances:` cascade.",
        spec: &["dsl 0.31.0 §1"],
    },
    Code {
        code: "E-AGE-GATE",
        summary: r#"An age-gated `<match subject="app.rating">` covers neither a `teen` arm nor an `<otherwise>`, so a release build could hit no matching case."#,
        spec: &["dsl §11.2"],
    },
    Code {
        code: "E-APP-READONLY",
        summary: "A `::set` directive writes to the `app.*` namespace, which content may never write because the engine or settings layer owns it exclusively.",
        spec: &["dsl §9.5"],
    },
    Code {
        code: "E-ARM-DEAD",
        summary: "A gated content line, `<match>` arm, `<choice when>`, or `::jump{when}` carries a `when` guard that is provably always false, so it can never be shown or taken.",
        spec: &["dsl 0.4.0 §5.2", "dsl 0.4.0 §7.2", "dsl 0.20.0 §5"],
    },
    Code {
        code: "E-AS-REMOVED",
        summary: "A choice uses the removed `as` attribute; `into` names the run fact a choice records.",
        spec: &["dsl 0.10.0 §4"],
    },
    Code {
        code: "E-ASSET-DECOMPOSE",
        summary: "An asset id string has the wrong number of `/`- or `.`-separated segments for its declared kind, or a fixed (`const`) segment does not match the value the kind requires.",
        spec: &["dsl §7.2"],
    },
    Code {
        code: "E-ASSET-SEGMENT",
        summary: "A segment of an asset id is not a member of its declared enum, is not a number where one is required, or is not a known id in its provider's catalog.",
        spec: &["dsl §7.2"],
    },
    Code {
        code: "E-ASSET-UNKNOWN-ID",
        summary: "A pure-query asset kind's id string is not a known id in its declared provider's catalog.",
        spec: &["dsl §7.2"],
    },
    Code {
        code: "E-AT-CONTEXT",
        summary: "A directive (plain `::directive` or `::use`) carries the timeline-position attribute `at` outside a `<track>` clip, where `at` is not valid.",
        spec: &["dsl §7.5"],
    },
    Code {
        code: "E-ATTR-DEF-DYNAMIC",
        summary: "A `@def` used as a directive attribute value, or as a `::use` argument landing in a component-body attribute, does not fold to a compile-time constant because it depends on state.",
        spec: &["dsl §5.1"],
    },
    Code {
        code: "E-ATTR-QUOTE",
        summary: r#"An attribute value is delimited with a single quote or a curly (word-processor) quote instead of the required straight double quote `"`."#,
        spec: &["dsl §4.4", "dsl §4.5"],
    },
    Code {
        code: "E-ATTR-TYPE",
        summary: "An attribute's value does not match its declared type: for example, a non-numeric `duration`/`zoom`/`shake`, a non-boolean flag, a bare identifier where a quoted string is required, or a value naming no member of its provider, domain, or entity kind. A `text` attribute (or the `code` beside one) is a quoted string: an `@ref` value is refused, since a `@def` has no translation of its own.",
        spec: &["dsl 0.51.0 §5.2"],
    },
    Code {
        code: "E-AUTHOR-CASE",
        summary: "An authoring attribute, tag attribute or frontmatter key is not lowerCamelCase (it contains `_`); the message names its lowerCamelCase spelling.",
        spec: &["dsl 0.37.0 §2.1"],
    },
    Code {
        code: "E-BAD-ENUM",
        summary: "A value is not a member of the closed enum, domain, or entity kind it must belong to: for example, a content line's `emotion=` outside the speaker's declared `emotions:`, or an entity id outside its kind.",
        spec: &["dsl 0.24.0 §4"],
    },
    Code {
        code: "E-BEAT-ATTR",
        summary: "A beat's `on`, `target`, `priority`, or `once` attribute is malformed: an `on` that is not a name, a `target` on an occasion not declared `target: true`, a non-integer `priority`, a `once` outside `run`/`user`/`false`, a beat key with no `on`, a `when` reading the scene's own not-yet-existing `scene.*` state, or a `spentBy` beside `once: false` or a `share` key.",
        spec: &["dsl 0.21.0 §3", "dsl 0.21.0 §5", "dsl 0.28.0 §6"],
    },
    Code {
        code: "E-BEAT-ID-DUP",
        summary: "Two declarations of one lore document share an id: a bundle `<beat>` id repeated, or an `<entry>` whose id is a `<beat>`'s. The beat's canonical id `<document id>.<id>` is also the entry's alias, so `visited()` or a play's `expect.winner` would name both.",
        spec: &["dsl 0.28.0 §7"],
    },
    Code {
        code: "E-BEAT-UNREACHABLE",
        summary: "A scene beat's `when` guard is provably always false, so the beat can never be selected.",
        spec: &["dsl 0.21.0 §5"],
    },
    Code {
        code: "E-BINDING-EFFECT",
        summary: "A player binding names an unknown effect or supplies a parameter that the named effect does not accept.",
        spec: &["dsl 0.40.0 §5", "dsl 0.40.0 §7.4"],
    },
    Code {
        code: "E-BINDING-FILE",
        summary: "A player binding references a file that does not exist relative to `assetsBase` (a `ui` reference uses an `assets:` key first).",
        spec: &["dsl 0.40.0 §5", "dsl 0.46.0 §3.1"],
    },
    Code {
        code: "E-BINDING-KEY",
        summary: "A player binding key is not a declared domain member, cast id, occasion, target, compiled staging value, or closed-domain ending screen member.",
        spec: &["dsl 0.40.0 §5", "dsl 0.46.0 §3.2"],
    },
    Code {
        code: "E-BINDING-SHAPE",
        summary: "The player bindings YAML is malformed or contains an unknown key, or a written `ui.title` binds none of `text`, `background`, `music` or has an empty `text`.",
        spec: &["dsl 0.40.0 §5", "dsl 0.46.0 §3.2", "dsl 0.47.0 §4.1"],
    },
    Code {
        code: "E-BINDINGS-VERSION",
        summary: "A player bindings section is newer than the file's declared `bindingsVersion` line (`vfx` `effect: custom` 0.41, `volumes` 0.42, `ui.ended` 0.46, `ui.title.text` 0.47); raise `bindingsVersion` to the line the section needs.",
        spec: &["dsl 0.47.0 §4.2"],
    },
    Code {
        code: "E-BRANCH-ALL-GUARDED",
        summary: "A non-empty `<branch>` has every `<choice>` guarded by a `when`, so every guard could be false at once and present an empty menu; at least one unguarded choice is required.",
        spec: &["dsl §11.1"],
    },
    Code {
        code: "E-BRANCH-DEFAULT",
        summary: "A timed `<branch>` has no valid always-eligible direct option named by `default=`.",
        spec: &["dsl 0.40.0 §2.1"],
    },
    Code {
        code: "E-BRANCH-EMPTY",
        summary: "A `<branch>` or `<hub>` contains no `<choice>` at all, which would flatten to an unroutable choice.",
        spec: &["dsl §7.3"],
    },
    Code {
        code: "E-BRANCH-PROMPT",
        summary: "A `<branch prompt>` or `<hub prompt>` value is missing or an empty string, but the prompt must be the non-empty sentence the UI shows; its `{{…}}` markers are rendered like a choice label's.",
        spec: &["dsl 0.11.1 §4", "dsl 0.23.0 §4", "dsl 0.52.0 §6.1"],
    },
    Code {
        code: "E-BRANCH-TIMEOUT",
        summary: "A `<branch timeout>` value does not parse as a positive whole number of seconds.",
        spec: &["dsl 0.11.1 §4"],
    },
    Code {
        code: "E-BRIDGE-NO-RESULT-WRITE",
        summary: "A plugin directive declares `layer: bridge` and `bridgeCall` semantics, but no `effects.writes` entry reads a bridge result (`fromBridgeResult`), so the call would compile as a record nothing waits for; add a `fromBridgeResult` write or remove `layer: bridge`.",
        spec: &["dsl 0.41.1 §3.5"],
    },
    Code {
        code: "E-CAMERA-EMPTY",
        summary: "A `::camera` directive names none of `focus`, `framing`, `move` or `transition`, so it has nothing to do.",
        spec: &["dsl 0.37.0 §3.3"],
    },
    Code {
        code: "E-CAMERA-REMOVED",
        summary: "A `::camera` directive uses a removed numeric or legacy attribute (`zoom`, `moveX`, `moveY`, `shake`, `reset`, `easing`); camera values are now project-declared `framing`, `cameraMove` or `transition` members, so the attribute must be migrated by hand.",
        spec: &["dsl 0.37.0 §3.3", "dsl 0.37.0 §4"],
    },
    Code {
        code: "E-CAPABILITY-MISMATCH",
        summary: "Two documents in the same project resolve different capability snapshots, so the project has no single `capabilityVersion` to index.",
        spec: &["dsl §13"],
    },
    Code {
        code: "E-CAST-UNKNOWN",
        summary: "A content line's speaker, or a `::actor{character}`/`::camera{focus}` literal, names an id outside the project's declared cast.",
        spec: &["dsl 0.23.0 §7", "dsl 0.24.0 §4"],
    },
    Code {
        code: "E-CEL-PARSE",
        summary: "A CEL expression in a condition slot, def body, or `present:`/beat `when` does not parse as valid CEL syntax.",
        spec: &["dsl 0.4.0 §8.1"],
    },
    Code {
        code: "E-CEL-PROFILE",
        summary: "A CEL expression uses a construct outside the restricted Lute-CEL profile: a disallowed function call, a comprehension macro, a map/struct literal, a bare identifier that is not a state path or def, a reserved internal token, or `visited(…)` used outside a condition slot. A `{{…}}` interpolation that is not a state path, a def `@ref`, or a declared host token (the message lists them; an undeclared bare name is told to declare it in a plugin's `hostTokens:` export).",
        spec: &["dsl §8.4", "dsl 0.21.0 §7a.1", "dsl 0.50.0 §4.2"],
    },
    Code {
        code: "E-CEL-TYPE",
        summary: "A condition's types cannot mean what is written: a comparison between a bool, a number and a string (`visited('x') > 2`, `run.oil == true`, `run.day == 'monday'`), an ordering of anything but numbers (`run.hour >= 'h03'`), a non-bool operand of `&&` / `||` / `!` / `?:` or condition, arithmetic that cannot be computed, or an operand of the integer modulo operator `%` that is not an integer.",
        spec: &["dsl 0.24.0 §1", "dsl 0.28.0 §1"],
    },
    Code {
        code: "E-CG-LAYOUT",
        summary: "A `::cg` directive uses the removed `full` attribute; only a project-declared `cgLayout` member written as `layout=` can replace it, so it must be migrated by hand.",
        spec: &["dsl 0.37.0 §3.3", "dsl 0.37.0 §4"],
    },
    Code {
        code: "E-CHAPTERS",
        summary: "The project's `chapters:` is malformed: not a list of `{ on, scenes }` chains, a key that is neither (a chain names its occasion with `on:`, not `occasion:`), an entry that is no scene id, a scene listed twice, or two chains on one occasion. The code is also raised when the manifest still uses the retired `sequence:` key, or when a chain names an occasion no plugin declares (or, shape-only, a near-miss of one other beats answer), lists an id no scene declares (a bundle beat, lore entry or document is named as such), lists a scene whose own `on:` answers another occasion, or, on an occasion raised for a target, lists a scene with no `target:` (it would play for every target). A malformed chain is not applied; the other chains are. Reported at the manifest line (a missing `target:` at the scene's `id:`), and the documents are still checked.",
        spec: &["dsl 0.28.0 §4"],
    },
    Code {
        code: "E-CHECK-ENGINE-SEMANTICS",
        summary: "A construct requires a semantic capability the selected engine does not support.",
        spec: &["dsl 0.33.0 §4"],
    },
    Code {
        code: "E-CHOICE-DUP",
        summary: "A `<branch>` or `<hub>` declares two `<choice>` elements with the same `id`, but choice ids must be unique within their branch or hub; or a branch or hub with `prompt=` has a `<choice id=\"prompt\">`, whose lineId would be the prompt's (`{prefix}.{branchOrHubId}.prompt`). Rename the choice.",
        spec: &["dsl §11.1", "dsl 0.47.0 §3.1"],
    },
    Code {
        code: "E-CHOICELOG-READ",
        summary: "A guard or condition reads a reserved choice-log path, which may not be read from a guard or condition.",
        spec: &["dsl §9.6"],
    },
    Code {
        code: "E-CLIP-OVERLAP",
        summary: "Two clips in the same `<track>` have overlapping `[at, at+duration)` intervals.",
        spec: &["dsl §11.4"],
    },
    Code {
        code: "E-CLIP-TIMING",
        summary: "A single `<track>` clip carries both `at` (an absolute timeline position) and `delay` (a relative nudge), which are mutually exclusive on one clip.",
        spec: &["dsl §7.5", "dsl §11.4"],
    },
    Code {
        code: "E-CLOCK-DECL",
        summary: "A `clock:` declaration is malformed (a missing field, a `last.slot` not in `slots`, `days: 0`, both `last` and `days`), or a project declares more than one `clock:`.",
        spec: &["dsl 0.24.0 §1"],
    },
    Code {
        code: "E-CLOCK-END",
        summary: "A `lute play`/`lute test` `advance:` step runs while a finite clock has ended, or starts past its last position. The clock already raised its last `dayEnd` and stopped, so play a `newRun` or end the script.",
        spec: &["dsl 0.27.0 §4"],
    },
    Code {
        code: "E-COMMENT-UNTERMINATED",
        summary: "A `/* … */` block comment ran to the end of the file without a closing `*/`.",
        spec: &["dsl §4.2"],
    },
    Code {
        code: "E-COMPILE-COMPONENT",
        summary: "A `::use` invocation reaches compilation still unresolved: used inside a `<timeline>` clip (not allowed), naming no resolvable component, or with args that do not match the component's params. The check gate should already have caught such a case.",
        spec: &[],
    },
    Code {
        code: "E-COMPILE-EXPAND",
        summary: "A CEL slot or beat `when` fails to expand at compile time: an expansion cycle, an unknown def, or an arity mismatch.",
        spec: &[],
    },
    Code {
        code: "E-COMPILE-INTERNAL",
        summary: "The compiler reached a state it cannot recover from; this is a Lute bug, so please report it with the document that triggers it.",
        spec: &[],
    },
    Code {
        code: "E-COMPONENT-ARG",
        summary: "A `::use` invocation's arguments do not match the named component's declared params: an unknown argument, a missing required param, a value of the wrong type, an incompatible default, or (for a `speaker` param) an argument that is not a literal cast id.",
        spec: &["dsl §13", "dsl 0.24.0 §3", "dsl 0.26.0 §3.3"],
    },
    Code {
        code: "E-COMPONENT-BODY",
        summary: "A component body contains a construct that is not presentational: a `::set`, `<branch>`, `<hub>`, `<timeline>`, `<objective>`, `<on>`, `::assert`, or `::retract` that writes or affects state, or a `::use` of an effectful inner component without declaring `effects: true` itself.",
        spec: &["dsl 0.4.0 §6.2", "dsl 0.24.0 §4"],
    },
    Code {
        code: "E-COMPONENT-CYCLE",
        summary: "A chain of `::use` invocations expands into a cycle across components.",
        spec: &["dsl §13"],
    },
    Code {
        code: "E-COMPONENT-DUP",
        summary: "Two different component files declare the same `component:` name.",
        spec: &[],
    },
    Code {
        code: "E-COMPONENT-INSTANCE-DUPLICATE",
        summary: "The same component and instance key occur twice in one immediate expansion owner.",
        spec: &["dsl 0.36.0 §2.3"],
    },
    Code {
        code: "E-COMPONENT-INSTANCE-INVALID",
        summary: "`instance` is empty, exceeds 64 characters, uses a non-ASCII token, or appears more than once as an identity attribute on one `::use`.",
        spec: &["dsl 0.36.0 §2.3"],
    },
    Code {
        code: "E-COMPONENT-PARSE",
        summary: "A component file cannot be read, resolved, or parsed cleanly: an unresolvable `components:` import path, a missing `component:` name, or a malformed `params:` entry.",
        spec: &[],
    },
    Code {
        code: "E-COMPONENT-STATE",
        summary: "A component body reads or writes ambient state directly (a CEL reference to a state path, a fact query, or a directive that declares state/bridge-result writes) instead of binding it through a param.",
        spec: &["dsl 0.4.0 §6.1", "dsl 0.4.0 §6.2", "dsl 0.24.0 §4"],
    },
    Code {
        code: "E-COMPONENT-TEXT-DIRECTIVE",
        summary: "`lute tag` on a component whose users' capability snapshots disagree on whether a directive it calls has `text` attributes: one user activates the plugin that declares them, another does not. A call has one localization identity, so `lute tag` gives it no `code` and leaves the component untouched; reported at the call, with a use of each kind related.",
        spec: &["dsl 0.51.0 §5.3"],
    },
    Code {
        code: "E-COMPONENT-UNDECLARED",
        summary: "A `::use`'s `component` attribute names a component absent from the resolved `components:` table.",
        spec: &["dsl §13"],
    },
    Code {
        code: "E-CONN-CYCLE",
        summary: "The project's `after` prerequisite graph contains a cycle, so no evaluation order can satisfy every `after` clause simultaneously.",
        spec: &["dsl §4.1"],
    },
    Code {
        code: "E-CONN-EPISODE-ID-DUP",
        summary: "Two documents (or a document and a derived key) share the same document id in the project's shared id namespace.",
        spec: &["dsl 0.15.0 §2", "dsl 0.19.0 §2.1"],
    },
    Code {
        code: "E-CONN-FORMULA-TOO-COMPLEX",
        summary: "An `after` prerequisite formula's atom count exceeds the defensive cap, a pattern typical of a pathological or machine-generated formula rather than one an author types by hand.",
        spec: &["dsl §4.1"],
    },
    Code {
        code: "E-CONN-PROFILE",
        summary: "An `after` prerequisite formula uses a construct outside the restricted prerequisite profile: anything other than `visited(…)`/`completed(…)`/`active(…)` atoms combined with `&&`/`||` and parentheses.",
        spec: &["dsl §4.1"],
    },
    Code {
        code: "E-CONN-UNKNOWN-NODE",
        summary: "An `after` prerequisite formula's `visited(K)`/`completed(Q)`/`active(Q)` atom names a node that does not exist anywhere in the project.",
        spec: &["dsl §2.3", "dsl §4.1"],
    },
    Code {
        code: "E-CONN-UNREACHABLE",
        summary: "A scene, quest, or beat is provably unreachable: no evaluation order can ever satisfy its `after` prerequisite.",
        spec: &["dsl §4.1", "dsl §4.2"],
    },
    Code {
        code: "E-CONSTRAINT-DECL",
        summary: "A project constraint declaration is malformed: it has an unknown key or kind, misses a required field, names a bad node, or repeats an id.",
        spec: &["dsl 0.34.0 §5.1"],
    },
    Code {
        code: "E-CONSTRAINT-VIOLATED",
        summary: "A project constraint is violated; the diagnostic carries the verdict's evidence, bounded scope when applicable, and causal spans.",
        spec: &["dsl 0.34.0 §5.2"],
    },
    Code {
        code: "E-CONTENT-LINE-BRACKET",
        summary: "A content line's attributes are written with `[…]` instead of the required `{…}` (the same delimiter `::directive{…}` uses).",
        spec: &["dsl §2.1"],
    },
    Code {
        code: "E-CONTENT-OUTSIDE-SECTION",
        summary: "A content-shaped line (`@speaker…`, `::directive`, a `<tag>`) appears before the document's first `## ` section heading, since content only belongs inside a section body.",
        spec: &["dsl 0.5.0 §2.1", "dsl 0.6.0 §3.3"],
    },
    Code {
        code: "E-CONTEXT-POSITION",
        summary: "A context position query has an invalid coordinate or falls outside the source file.",
        spec: &["dsl 0.36.0 §3.3", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-CONTEXT-TARGET",
        summary: "A context target key is unknown or ambiguous in the project graph.",
        spec: &["dsl 0.36.0 §3.1", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-DATALOG-FUNCTION",
        summary: "An `::assert`/`::retract` payload, a `facts:` entry, or a `rules:` term uses a compound/function term such as `f(g(x))`, but facts and rule terms admit only ground identifiers/booleans.",
        spec: &["dsl 0.3.0 §7.1"],
    },
    Code {
        code: "E-DATALOG-GUARD-FACT",
        summary: "A rule-body CEL guard reads the fact store or narrative time via `holds`, `count`, `validAt`, or `now`, which a guard is not allowed to depend on.",
        spec: &["dsl 0.3.0 §7.2", "dsl 0.3.0 §7.3"],
    },
    Code {
        code: "E-DATALOG-PARSE",
        summary: "A `facts:`/`rules:` entry is not a quoted string, or a quoted `facts:`/`rules:` string fails to parse as a well-formed ground fact or rule.",
        spec: &["dsl 0.3.0 §4", "dsl 0.3.0 §5"],
    },
    Code {
        code: "E-DATALOG-UNSAFE",
        summary: "A rule's negated atom, `!=` comparison, or CEL guard reads a variable that no positive body atom binds first, so the rule cannot be safely evaluated.",
        spec: &["dsl 0.27.0 §3", "dsl 0.24.0 §3"],
    },
    Code {
        code: "E-DATALOG-UNSTRATIFIED",
        summary: "A rule's negation edge closes a cycle in the predicate-dependency graph (including `p :- not p`), so the ruleset cannot be stratified.",
        spec: &["dsl §7.2"],
    },
    Code {
        code: "E-DEF-DECL",
        summary: "A `defs:` entry is malformed: not a CEL string or a `{ type?, params?, cel }` mapping, an unknown key, a missing `cel:`, or a `type:` that is neither inferable from the body nor consistent with it.",
        spec: &["dsl 0.21.0 §7b"],
    },
    Code {
        code: "E-DEFAULTS-KEY",
        summary: "A manifest's `defaults:` block names a key outside the closed defaultable-frontmatter set, or gives a defaultable key a value of the wrong shape.",
        spec: &["dsl 0.10.0 §6.1"],
    },
    Code {
        code: "E-DELIVERY-CONFLICT",
        summary: "A content line sets more than one of the mutually exclusive delivery flags `mono`, `os`, `vo`.",
        spec: &["dsl 0.2.2 D7"],
    },
    Code {
        code: "E-DELIVERY-FLAG-VALUE",
        summary: "A delivery flag (`mono`/`os`/`vo`) is given a value, but a delivery flag is bare and takes none.",
        spec: &["dsl 0.2.2 D7"],
    },
    Code {
        code: "E-DELIVERY-NARRATOR",
        summary: "A `narrator` content line carries a delivery attribute, but narration takes no delivery.",
        spec: &["dsl 0.1.0 §12.1"],
    },
    Code {
        code: "E-DEPENDS-CYCLE",
        summary: "Two or more plugins' `depends` declarations form a cycle, so their activation order cannot be resolved.",
        spec: &[],
    },
    Code {
        code: "E-DEPENDS-UNRESOLVED",
        summary: "A plugin's `depends` names another plugin id that is not installed in the project.",
        spec: &[],
    },
    Code {
        code: "E-DEPENDS-VERSION",
        summary: "A plugin's `depends` names an installed plugin whose version does not satisfy the declared version range.",
        spec: &[],
    },
    Code {
        code: "E-DERIVE-TIER",
        summary: "A relation is declared `derive: true` but also declares a write `tier:`, though a derived relation has no write tier of its own.",
        spec: &["dsl 0.3.0 §4", "dsl 0.3.0 §7.1"],
    },
    Code {
        code: "E-DERIVE-UNDECLARED",
        summary: "A `rules:` entry's head names a relation that is not declared `derive: true` (a base relation, a reserved relation, or an entity-kind name), though only a derived relation may be a rule head.",
        spec: &["dsl 0.3.0 §7.1", "dsl 0.3.0 §3.1"],
    },
    Code {
        code: "E-DERIVED-WRITE",
        summary: "Content asserts or retracts a relation declared `derive: true`, though a derived relation is computed by `rules:` and must not be written directly.",
        spec: &["dsl 0.3.0 §5"],
    },
    Code {
        code: "E-DIAGNOSTICS-CONFIG",
        summary: "A `lute.project.yaml` `diagnostics:` entry cannot apply: its key is an error code (an error is never re-levelled), a lint rule (set in `lute.lint.yaml` `rules:`) or no diagnostic code at all, its level is not one of `off`, `info`, `warn`, `error`, or its `paths` is not a non-empty list of project-relative globs. The entry is dropped and the manifest is invalid.",
        spec: &["dsl 0.50.0 §6.1"],
    },
    Code {
        code: "E-DIFF-INPUT",
        summary: "A diff side cannot be read, safely materialized, or built into a complete project model.",
        spec: &["dsl 0.36.0 §4", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-DIFF-MODEL",
        summary: "A semantic diff cannot produce a complete project model for one side.",
        spec: &["dsl 0.36.0 §4", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-DOLLAR-OUTSIDE-MATCH",
        summary: "`$` (the match subject) is used outside a `<match>` block, where it is not valid.",
        spec: &["dsl §8.2"],
    },
    Code {
        code: "E-DOMAIN-DUP",
        summary: "A project's own `enums:`/`entities:` declaration (inline or reached through `uses:`/`extends:`) names a domain that a plugin or the core already declares, though a domain name must have exactly one source.",
        spec: &["dsl 0.3.0 §3", "dsl 0.9.0 D-D"],
    },
    Code {
        code: "E-DOMAIN-NAME-CLASH",
        summary: "One name is declared both as an `enums:` domain and as an entity kind, in one document or across the schemas a document merges. Enums and entity kinds share one domain namespace, so the kind's members would silently replace the enum's wherever the name types a value.",
        spec: &[],
    },
    Code {
        code: "E-DOMAIN-UNKNOWN",
        summary: "A content-line `emotion`/`action` slot, an entity attribute, or an implicit `anchor` read names a domain that no `enums:`/`entities:` declaration defines.",
        spec: &["dsl 0.9.0 D-C", "dsl 0.9.0 D-D"],
    },
    Code {
        code: "E-DUP-BRANCH",
        summary: "A `<branch id>` or `<hub id>` repeats an id already used by another branch or hub in the same episode, since branch and hub ids share one uniqueness domain.",
        spec: &["dsl §11.1", "dsl §7.3.2"],
    },
    Code {
        code: "E-DUP-LINE-CODE",
        summary: "Two content lines from the same speaker share the same `:line` `code=`, though a (speaker, code) pair must be unique. It is the voice-key/i18n identity join key. Likewise two calls of one directive with `text` attributes in one identity scope sharing `code=`: a (directive, code) pair is the localization identity of its `text` attributes.",
        spec: &["dsl §12", "dsl 0.51.0 §5.3"],
    },
    Code {
        code: "E-DUP-TRACK",
        summary: "Two `<track>`s in a `<timeline>` share the same track key.",
        spec: &[],
    },
    Code {
        code: "E-DUP-VOICEKEY",
        summary: "Two lines whose plain text (inline modifier markup removed) differs compile to the same `voiceKey`, so one recording would voice both. This usually happens because the `voiceKey` template lacks `{prefix}` and collides across documents.",
        spec: &["dsl 0.37.0 §3.6"],
    },
    Code {
        code: "E-ENGINE-IR-VERSION",
        summary: "The engine matrix and execution artifact are outside the accepted IR version line.",
        spec: &["dsl 0.33.0 §4", "dsl 0.33.0 §5"],
    },
    Code {
        code: "E-ENGINE-MATRIX",
        summary: "The engine capability matrix is unreadable or malformed.",
        spec: &["dsl 0.33.0 §4"],
    },
    Code {
        code: "E-ENGINE-OWNED-WRITE",
        summary: "An `::set` writes a state path declared `owner: engine`, though the engine writes such a path and content may only read it.",
        spec: &["dsl 0.22.0 §1.2"],
    },
    Code {
        code: "E-ENGINE-SEMANTICS",
        summary: "The selected engine does not support a semantic capability required by the artifact.",
        spec: &["dsl 0.33.0 §4"],
    },
    Code {
        code: "E-ENTITY-KIND-CLASH",
        summary: "An id is listed as a member of two different entity kinds' `members:`, though an id must belong to exactly one kind unless one kind is declared a `subsetOf:` the other.",
        spec: &["dsl 0.3.0 §3.1", "dsl 0.24.0 §3"],
    },
    Code {
        code: "E-ENTITY-KIND-SHAPE",
        summary: "An entity kind declaration is malformed: it declares neither or both of `members:`/`open:`, has an unknown key, lists a member more than once, or a `labels:`/`add:` entry names a member the kind doesn't have or targets an `open:`/unknown kind; a YAML list must be rewritten as `{ members: [...] }`.",
        spec: &[
            "dsl 0.3.0 §3.1",
            "dsl 0.26.0 §2.3",
            "dsl 0.27.0 §2",
            "dsl 0.46.0 §2.2",
        ],
    },
    Code {
        code: "E-ENTRY-ATTR",
        summary: "A `<entry>` attribute has a malformed shape: a non-quoted-string value, a missing or invalid `id`, or a `series=`/`order=` authored under a document-level `series:`.",
        spec: &["dsl 0.19.0 §3", "dsl 0.19.0 §2.1"],
    },
    Code {
        code: "E-ENTRY-ID-DUP",
        summary: "Two `<entry>` elements share the same `id`, though entry ids must be unique across the document (and project-wide under whole-project `check`).",
        spec: &["dsl 0.19.0 §3"],
    },
    Code {
        code: "E-ENTRY-SERIES-ORDER",
        summary: "Two `<entry>` elements resolve to the same `(series, order)` position, though each position in a series must name exactly one entry.",
        spec: &["dsl 0.19.0 §2.1", "dsl 0.19.0 §3"],
    },
    Code {
        code: "E-ENTRY-UNREACHABLE",
        summary: "A lore entry's `when` eligibility guard provably never holds, so the entry can never be presented.",
        spec: &["dsl 0.20.0 §5"],
    },
    Code {
        code: "E-ENUM-DEFAULT-NOT-MEMBER",
        summary: "A domain's `default:` value is not one of its own declared members.",
        spec: &["dsl 0.9.0 D-D"],
    },
    Code {
        code: "E-ENUM-EXITS-NOT-MEMBER",
        summary: "A domain's `exits:` list names a value that is not one of its own declared members.",
        spec: &["dsl 0.9.0 D-D"],
    },
    Code {
        code: "E-ENUM-LABEL-NOT-MEMBER",
        summary: "A domain's `labels:` key names a value that is not one of its own declared members.",
        spec: &["dsl 0.24.0 §1"],
    },
    Code {
        code: "E-ENUM-MISSING-SEMANTICS",
        summary: "A domain occupies a slot (such as `anchor`) that requires `default:` or `exits:` semantics, but the domain (or an `entities:` kind standing in for it) declares neither.",
        spec: &["dsl 0.9.0 D-D"],
    },
    Code {
        code: "E-ENUM-STOPS-NOT-MEMBER",
        summary: "A `musicPlayback` domain's `stops:` list names a value that is not one of its own declared members.",
        spec: &["dsl 0.40.0 §2.2"],
    },
    Code {
        code: "E-ENUM-UNEXPECTED-SEMANTICS",
        summary: "A domain declares `default:` or `exits:`, but the slot it fills has no meaning for that semantics.",
        spec: &["dsl 0.9.0 D-D"],
    },
    Code {
        code: "E-EXTENDS-RELATION-SIG",
        summary: "An `extends`-base entity kind, relation, or enum is re-declared by a child schema with a members/open shape flip, a missing base member, or a decl that otherwise differs from the base, though a re-declaration must be a legal superset refinement.",
        spec: &["dsl 0.3.0 §4.1"],
    },
    Code {
        code: "E-EXTENDS-STATE-TYPE",
        summary: "An imported schema's state path is re-declared by a deeper `extends` base or the scene's inline `state:` with a different `type`, though persisted state must keep a stable type.",
        spec: &["dsl §9.2"],
    },
    Code {
        code: "E-FACT-DOMAIN",
        summary: "A rule guard, indexed query, or content query compares/binds a relation argument against a variable that ranges over no closed kind, or over a kind that shares no members with the argument's declared domain.",
        spec: &["dsl 0.27.0 §3", "dsl 0.3.0 §3.1"],
    },
    Code {
        code: "E-FACT-EXCLUSIVE",
        summary: "An `::assert{A(x)}` targets arguments where a fact of a mutually exclusive relation already holds, though the two relations are declared exclusive on those arguments.",
        spec: &["dsl 0.25.0 §1"],
    },
    Code {
        code: "E-FACT-KEY-CONFLICT",
        summary: "Two `facts:` seeds of a relation with `key:` agree on the key arguments and differ in another, though the relation holds one fact per key.",
        spec: &["dsl 0.3.0 §5"],
    },
    Code {
        code: "E-FACT-QUERY",
        summary: "A fact-query call (`holds`, `count`, `countDistinct`, or `validAt`) does not use the required 0.32 list form `name('relation', ['arg', …])`.",
        spec: &["dsl 0.32.0 §2"],
    },
    Code {
        code: "E-FACT-TIER-WRITE",
        summary: "Content asserts or retracts an `app`-tier base relation, which is engine-owned/read-only to content like `app.*` scalar state; or a `quest`-tier relation is written outside a quest body or seeded by `facts:`, so no quest would ever clear the fact.",
        spec: &["dsl 0.3.0 §5", "dsl 0.3.0 §9.5", "dsl 0.55.0 §4"],
    },
    Code {
        code: "E-FLAG-VALUE",
        summary: "A flag attribute (`<choice once>`/`exit`, `<objective optional>`, `<beat also>`) is given a value other than `true`/`false`; a flag is written bare, and a beat/entry `once` period on a choice is refused.",
        spec: &["dsl 0.28.0 §1"],
    },
    Code {
        code: "E-FMT",
        summary: "The formatter cannot parse or preserve the requested file.",
        spec: &["dsl 0.36.0 §1", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-FMT-CHECK",
        summary: "A formatter check found noncanonical bytes in the requested file.",
        spec: &["dsl 0.36.0 §1", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-FRONTMATTER-SCHEMA",
        summary: "A document's frontmatter key, declared by an active plugin, holds a value whose shape does not match the plugin's declared type for that key.",
        spec: &[],
    },
    Code {
        code: "E-GRAMMAR-NOT-ADMITTED",
        summary: "A document uses a construct its document kind's grammar forbids in that context, such as a `<quest>` in a scene, anything but `<on>`/`<objective>` at a quest's top level (a quest runs only its handlers and objective bodies), `<hub>`/`<timeline>` anywhere in a quest, or staging/choices in a lore `<entry>`.",
        spec: &[
            "dsl 0.2.0 §3.3",
            "dsl 0.2.0 §6.7",
            "dsl 0.19.0 §4",
            "dsl 0.52.0 §4",
        ],
    },
    Code {
        code: "E-HUB-NO-EXIT",
        summary: "A `<hub>` can never exit: it lacks both an unguarded (`when`-less) `exit` choice and the guarantee that every choice is `once` so the eligible set provably empties.",
        spec: &["dsl §7.3.2", "dsl §11.1.3"],
    },
    Code {
        code: "E-IDENTITY-TEMPLATE",
        summary: "A project's `identity.lineId`/`identity.voiceKey` template names an unknown `{token}`, or resolves to an empty string, or the `lineId` template's literal text contains `~`, which is reserved for directive text identities (`{prefix}~{tag}~{code}~{attr}`).",
        spec: &["dsl 0.8.0 §9", "dsl 0.51.0 §5.3"],
    },
    Code {
        code: "E-INERT-TITLE",
        summary: "A body `# ` heading: it is no document title. Put the value in frontmatter `title:`, the only document title.",
        spec: &["dsl 0.37.0 §3.1"],
    },
    Code {
        code: "E-INTERP-BRACE",
        summary: "A `{{…}}` marker in line text directly follows an odd run of literal `{`, which compiled text cannot tell apart from the marker. The code is also raised when a marker in line text or a label opens on a literal brace run (`{{{run.a}}`: its expression begins with `{`), or when a `::use` argument ending in a plain `{{` is spliced right before one and swallows it. Put a character between the braces and the marker, or show each brace from a string state path; in an argument write a literal `{{` as `\\\\{{`.",
        spec: &["dsl 0.52.0 §3.1", "dsl 0.53.0 §8"],
    },
    Code {
        code: "E-INTERP-DEF",
        summary: "A `{{@def}}` interpolation cannot inline into one standalone expression: its body has an expansion cycle, reads `$`, or fails to parse.",
        spec: &[],
    },
    Code {
        code: "E-INTERP-UNTERMINATED",
        summary: "A `{{…}}` interpolation is not closed before the end of the line.",
        spec: &["dsl §7.6"],
    },
    Code {
        code: "E-INTO-TARGET",
        summary: "A `<choice>`'s `into=` attribute is missing, is not a `run.<path>` string literal, or names a bare `run` or non-`run.*` path. To record a `user.*` value from a choice, write `::set{user.x = …}` in the arm.",
        spec: &["dsl 0.6.0 §2.2"],
    },
    Code {
        code: "E-INTO-UNDECLARED",
        summary: r#"A `<choice>`'s `into="run.<path>"` names a path that is not declared in the run schema, so it cannot silently create a field."#,
        spec: &["dsl 0.6.0 §2.2"],
    },
    Code {
        code: "E-INTO-VALUE",
        summary: "A `<choice>`'s `into=` run-record sugar has a `value` attribute that is missing, not a `true`/`false` literal for a bool path, or incompatible with the target path's declared type.",
        spec: &["dsl 0.6.0 §2.2"],
    },
    Code {
        code: "E-IR-REMOVED-FIELD",
        summary: "`lute run` received an execution IR that still carries a field 0.37 removed or renamed (such as `addr`, `capabilityVersion`, `recordKey`, `shots`, a flattened `wait`/`duration`/`delay`/`at`/`timeline` stamp, `provenance.injected`, a per-kind field such as camera `zoom`, `cg.full`, `cg`/`video`/`music` `action`, `music.track` or `sfx.name`, an option `label`, or an old line role such as `monologue`), or a command with no `position`. The message names the 0.37 replacement. Recompile the source with the current toolchain.",
        spec: &["dsl 0.37.0 §4", "dsl 0.37.0 §5.3"],
    },
    Code {
        code: "E-JUMP-BACKWARD",
        summary: "A `::jump{to}` without `max` names a label that is not forward of the `::jump` in document order. A jump goes forward unless it carries `max`: `::jump{to=\"again\" max=\"3\"}` jumps back at most 3 times; to offer choices again, use a `<hub>`.",
        spec: &["dsl 0.12.0", "dsl 0.51.0 §3.1"],
    },
    Code {
        code: "E-JUMP-INTO-BODY",
        summary: "A `::jump` targets a label in a body that runs as its own range (a `<hub>` option or `<return>` body, an `<on>` or `<objective>` body, an entry or a beat) from outside that body. A jump stays in its own body or leaves `<hub>` option and `<return>` bodies for a label in a body around them (after the hub); `<choice>` bodies of a `<branch>` and `<match>` arms are part of the body around them, and a scene's sections are one body.",
        spec: &["dsl 0.52.0 §5.1"],
    },
    Code {
        code: "E-JUMP-INTO-LOOP",
        summary: "A forward `::jump` from outside a loop (a `::label` and a later `::jump{to max}` back to it) lands on a label inside the loop after its head; a loop is entered only at its head label. When the jump ends one `<choice>` body and no other jump targets the label, the message suggests moving the block into that option's body.",
        spec: &["dsl 0.51.0 §3.2", "dsl 0.53.0 §9.4"],
    },
    Code {
        code: "E-JUMP-LOOP-CROSS",
        summary: "Two loops overlap without nesting: the later loop's head label lies inside the earlier loop, after its head, but the later loop ends after the earlier one. Loops nest or stay apart; close the inner loop before the outer one jumps back.",
        spec: &["dsl 0.51.0 §3.2"],
    },
    Code {
        code: "E-JUMP-LOOP-SCOPE",
        summary: "A bounded `::jump{to max}` loops back to a label outside the body it runs in: a loop may pass only through `<choice>` bodies of a `<branch>` and `<match>` arms, never out of a `<hub>` option or `<return>` body, an `<on>` or `<objective>` body, a quest, an entry or a beat. A document's `##` sections are one loop scope.",
        spec: &["dsl 0.51.0 §3.2", "dsl 0.53.0 §9.2"],
    },
    Code {
        code: "E-JUMP-MAX",
        summary: "The `max` of a `::jump` is not a literal integer from 1 to 99 (a loop bound is static, so an `@ref` is refused too), or it sits on a forward jump, where it means nothing. A value that is not an integer at all is `E-ATTR-TYPE`.",
        spec: &["dsl 0.51.0 §3.1"],
    },
    Code {
        code: "E-JUMP-UNDEFINED",
        summary: "A `::jump{to}` names a label that no `::label` anywhere in the document declares.",
        spec: &["dsl 0.12.0"],
    },
    Code {
        code: "E-KIND-MISSING",
        summary: "A root document declares no `kind:` frontmatter key and the manifest's `defaults:` also names none, so the document's kind cannot be resolved.",
        spec: &["dsl 0.2.0 §3.1", "dsl 0.19.0 §2", "dsl 0.10.0 §6.3"],
    },
    Code {
        code: "E-KIND-NAME-CLASH",
        summary: "An `entities:` block declares the same entity kind name twice, two schemas declare one kind differently, or a name is declared as both an entity kind and a relation.",
        spec: &["dsl 0.3.0 §4"],
    },
    Code {
        code: "E-L10N-MARKERS",
        summary: "A translated text (a line, an option label, a prompt or a directive `text` attribute) does not show its source's `{{…}}` markers: a marker does not parse (a marker opened on a literal brace, `{{{run.a}}`; at `lute loc import` also a line's `{{` with no `}}`, which `compile` reports as `E-L10N-MODIFIERS`), or the markers are not the source's, each as often (any order; the spaces at a marker's edges do not count, a space inside it or a format hint does). The runtime would show such a marker verbatim, so the translation is not merged; `lute loc import` refuses a marker that does not parse.",
        spec: &["dsl 0.53.0 §8.1"],
    },
    Code {
        code: "E-L10N-MODIFIERS",
        summary: "A line translation's inline modifiers (names, span/leaf form, and attributes) differ from its source line's, or its markup does not parse, so the translation is not merged.",
        spec: &["dsl 0.37.0 §6"],
    },
    Code {
        code: "E-LABEL-DUP",
        summary: "A label name (a `::label{name}`) is declared more than once anywhere in the document; every label shares one document-wide namespace.",
        spec: &["dsl 0.12.0"],
    },
    Code {
        code: "E-LEGACY-CONTENT-SIGIL",
        summary: "A content line uses the old `:` speaker sigil, which `@` replaced. Write `@speaker{…}: text` instead.",
        spec: &["dsl §7.1"],
    },
    Code {
        code: "E-LINE-CODE-RESERVED",
        summary: "A `code=` on a content line or on a directive with `text` attributes contains `~`, the separator of a directive text identity (`{prefix}~{tag}~{code}~{attr}`); `lute tag` never writes one.",
        spec: &["dsl 0.51.0 §5.3"],
    },
    Code {
        code: "E-LINE-ID-DUP",
        summary: "Two localization units of the project (lines, choice and hub options, prompts, directive texts) compile to one final `lineId` (reported at the later unit, the first one related), as a `lineId` template without `{prefix}` can produce across documents. A `lineId` keys one translation, so `lute loc import` and `--locale-bundle` could not tell them apart. Whole-project `check` and `compile --project`.",
        spec: &["dsl 0.51.0 §5.3"],
    },
    Code {
        code: "E-LINT-CONFIG",
        summary: "`lute.lint.yaml` is malformed: a wrong-typed or unknown top-level key, a bad rule override, or a custom rule id that collides with a core rule id. Since 0.49.0 it also covers an `asset-exists` `options.providers` key that is none of the selector shapes (`<tag>`, `<tag>.<attr>`, `@<attr>`). A `rules:` id that is a checker code is named as one: a warning's level is set in `lute.project.yaml` `diagnostics:`, and an error cannot be re-levelled. Since 0.51.0 it also covers a custom rule whose keys do not fit its target: `when` on `target: pair`, a `pair` rule without `open` or `close`, or `open`, `close`, `inside` or `scope` on any other target.",
        spec: &["dsl 0.49.0 §7.3", "dsl 0.50.0 §6.4", "dsl 0.51.0 §6.1"],
    },
    Code {
        code: "E-LINT-EXPR",
        summary: "A lint rule's predicate (`when`, or a `pair` rule's `open`, `close` or `inside`, named in the message) fails to parse or resolve, or is mistyped, so that rule is skipped for the document.",
        spec: &["dsl 0.51.0 §6.1"],
    },
    Code {
        code: "E-LINT-RULE",
        summary: "A plugin or custom lint rule declaration is malformed, such as reusing a core rule's id.",
        spec: &[],
    },
    Code {
        code: "E-LOCALE-BUNDLE",
        summary: "`lute compile --locale-bundle` failed to merge a locale import file: bad syntax, a row with an empty `locale`, or a duplicate `lineId` for the same locale.",
        spec: &[],
    },
    Code {
        code: "E-LOGIC-CONTENT",
        summary: "A logic block holds a child it does not admit (a `<branch>` or `<hub>` takes only `<choice>`s, a `<match>` only `<when>` and `<otherwise>`), a `<choice>`, `<when>`, `<otherwise>`, `<track>` or `<reward>` stands outside the block it belongs in, or a `<reward>` is not self-closing.",
        spec: &["dsl §7.3", "dsl §7.3.2", "dsl 0.16.0 §2"],
    },
    Code {
        code: "E-LOWER-RECORD-FIELD",
        summary: "A directive's declarative `lower: { record, fields }` mapping names a target field the record does not have, or maps a field it cannot legally write.",
        spec: &[],
    },
    Code {
        code: "E-LOWER-RECORD-UNKNOWN",
        summary: "A directive's `lower: { record: … }` names something outside the closed set of staging record kinds declarative lowering supports.",
        spec: &[],
    },
];
