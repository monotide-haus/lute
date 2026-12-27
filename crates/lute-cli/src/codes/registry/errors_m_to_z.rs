//! Error codes `E-M…` to `E-Z…`.

use crate::codes::Code;

pub(crate) const CODES: &[Code] = &[
    Code {
        code: "E-MANIFEST",
        summary: "`lute.project.yaml` cannot be read as a manifest: it does not parse, is not a mapping, lacks `defaultProfile:`, or a value has the wrong shape.",
        spec: &["dsl 0.28.0 §1"],
    },
    Code {
        code: "E-MANIFEST-KEY",
        summary: "`lute.project.yaml` has a key it does not define — at the top level, in a profile, or in `identity:` — or a key another layer owns (a schema key such as `terminal:`, a document key that belongs under `defaults:`).",
        spec: &["dsl 0.28.0 §1"],
    },
    Code {
        code: "E-MATCH-DUP-OTHERWISE",
        summary: "A `<match>` contains more than one `<otherwise>` arm, though at most one is allowed.",
        spec: &["dsl §11.2"],
    },
    Code {
        code: "E-MATCH-NO-SUBJECT",
        summary: "A `<when is=…>` arm sits in a `<match>` with no `subject=`, so its literal has no subject to be compared against; add `subject=` to the `<match>`, or write the arm as `test=`.",
        spec: &[],
    },
    Code {
        code: "E-MATCH-RELATION-SUBJECT",
        summary: "A `<match subject>` subject, directly or via an `@def` it expands to, is a fact query (`holds`/`count`/`validAt`), which match subjects may not be.",
        spec: &["dsl 0.27.0 §2", "dsl 0.3.0 §8"],
    },
    Code {
        code: "E-MAYBE-UNSET",
        summary: "A state path is read where it may not yet be set — no default, no dominating `::set`, and no guard proves it is set.",
        spec: &["dsl §9.4"],
    },
    Code {
        code: "E-META-ID",
        summary: "A document's `id:` frontmatter value is not a dotted id: names (letters, digits, `_` or `-`, not starting with `-`) joined by `.`.",
        spec: &["dsl 0.30.0 §1"],
    },
    Code {
        code: "E-META-MISSING",
        summary: "A required frontmatter key — such as `character`/`season`/`episode`, or an `id:` — is missing from a document that must declare scene identity.",
        spec: &["dsl 0.15.0 §2", "dsl 0.15.0 §4"],
    },
    Code {
        code: "E-META-PARSE",
        summary: "A document's frontmatter is not valid YAML, or parses as YAML but is not a mapping.",
        spec: &[],
    },
    Code {
        code: "E-META-UNKNOWN-KEY",
        summary: "A document declares a top-level meta key that is neither a core key nor owned by an active plugin, or one reserved for another document kind.",
        spec: &[],
    },
    Code {
        code: "E-META-VALUE",
        summary: "A frontmatter value has the wrong shape — a malformed `extra:` mapping or key, a `series:` that is not a name, a malformed `cast:`/`enums:`/`terminal:` entry (in `terminal:`'s long form, a key other than `when`/`persists` or a `persists` that is not `true`/`false`), `persists: true` on a `terminal:` that reads only run state (its ending cannot outlive the run), or a bad `effects:` flag.",
        spec: &[
            "dsl 0.15.0 §3",
            "dsl 0.19.0 §2.1",
            "dsl 0.23.0 §7",
            "dsl 0.29.0 §5",
        ],
    },
    Code {
        code: "E-MISSING-ATTR",
        summary: "A directive is missing an attribute its declared schema requires, a `<reward>` does not author an attribute its reward kind declares `required: true`, or a directive, content line, `<branch>`, `<hub>` or `<choice>` does not author a plugin stamp declared `required: true` on its surface (`on:`); a stamp is never injected and a reward attribute's `default:` does not satisfy `required`, so neither counts as authored.",
        spec: &["dsl 0.50.0 §3.4", "dsl 0.52.0 §7.2"],
    },
    Code {
        code: "E-MOCK-SUBJECT",
        summary: "A `--mock`/`mocks/*.yaml` entry declares no `file:`, names a `file:` path that does not exist or is not a `.lute` document, or disagrees with the document named on the command line.",
        spec: &["dsl 0.10.0 §8"],
    },
    Code {
        code: "E-MONO-NO-POV",
        summary: "A `{mono}` line's document resolves no point of view (no frontmatter `pov:` and no project `defaults.pov`) and its speaker is not in `monoSpeakers:`. A component line is judged at each `::use` site, in the caller's context.",
        spec: &["dsl 0.37.0 §3.4"],
    },
    Code {
        code: "E-MONO-POV",
        summary: "A `{mono}` line's speaker is neither the document's effective point of view (`pov:`, else the project's `defaults.pov`) nor in its effective `monoSpeakers:` list. A component line is judged at each `::use` site, in the caller's context.",
        spec: &["dsl 0.37.0 §3.4"],
    },
    Code {
        code: "E-NESTING-DEPTH",
        summary: "Something nests more than 100 levels deep: block elements open at once (`<branch>`, `<choice>`, `<match>`, `<when>`, `<quest>` and the rest, plus each `::use` and the blocks of its component), inline modifier spans in one line, or brackets, `? :` and chained operators (`1+1+…`) in one CEL expression; a chain of `&&` or `||` does not nest. What lies past the limit is not read.",
        spec: &["dsl §7.3"],
    },
    Code {
        code: "E-NONEXHAUSTIVE",
        summary: "A `<match>` has no `<otherwise>` and its subject's domain is not fully covered by the `<when>` arms — the message names the missing values or the first uncovered gap.",
        spec: &["dsl 0.18.0 §4", "dsl §11.2"],
    },
    Code {
        code: "E-OBJECTIVE-CONTRADICTION",
        summary: "Two required `<objective>`s of one `<quest>` name `done` predicates over the same state path whose solution sets can never both hold.",
        spec: &["dsl 0.10.0 §5.2"],
    },
    Code {
        code: "E-OBJECTIVE-ID-DUP",
        summary: "An `<objective id>` is declared more than once within the same `<quest>`.",
        spec: &[],
    },
    Code {
        code: "E-OBJECTIVE-ID-MISSING",
        summary: "An `<objective>` within a `<quest>` has no `id`.",
        spec: &[],
    },
    Code {
        code: "E-OBJECTIVE-MISSING-DONE",
        summary: "An `<objective>` has an empty `done` completion predicate and no `quest=` reference to delegate its completion.",
        spec: &[],
    },
    Code {
        code: "E-OBJECTIVE-QUEST-DONE",
        summary: "An `<objective>` carries both a `quest=` subquest reference and a non-empty `done=` predicate, which are mutually exclusive.",
        spec: &[],
    },
    Code {
        code: "E-OBJECTIVE-TITLE-INTERP",
        summary: "An `<objective title>` holds `{{` — a marker, escaped or not — but a quest UI shows the title as written, so it takes no `{{…}}`. Write the title as plain text and show a value that changes in a line.",
        spec: &["dsl 0.52.0 §6.7"],
    },
    Code {
        code: "E-OBJECTIVE-UNSATISFIABLE",
        summary: r#"A required `<objective>`'s `done` predicate can never decide true, or its `<objective quest="…">` references a subquest that is itself unreachable."#,
        spec: &["dsl 0.4.0 §5.3"],
    },
    Code {
        code: "E-OCCASION-GATE",
        summary: "A `lute play` step raises an occasion while its `raisedWhen` gate is false, or after the schema's `terminal:` condition already holds, so the engine would not actually raise it.",
        spec: &["dsl 0.27.0 §4"],
    },
    Code {
        code: "E-OCCASION-UNKNOWN",
        summary: "A beat's or entry's `on=` names an occasion that no resolved plugin declares.",
        spec: &["dsl 0.21.0 §2"],
    },
    Code {
        code: "E-ON-NO-EVENT",
        summary: "An `<on>` has no `event` attribute — every `<on>` must be anchored to a discrete event.",
        spec: &["dsl 0.2.0 §4.1"],
    },
    Code {
        code: "E-PATCH-CHECK",
        summary: "A staged patch introduces a new check or project error.",
        spec: &["dsl 0.36.0 §5.2", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-PATCH-EDIT",
        summary: "A patch edit is malformed, outside its target, overlaps another edit, or fails its escape-hatch span assertion.",
        spec: &["dsl 0.36.0 §5.1", "dsl 0.36.0 §5.2", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-PATCH-FORMAT",
        summary: "A patch would leave a `.lute` file it region-formatted non-canonical: a file that was `lute fmt --check` clean would not be, or formatting the touched lines again would change them. Nothing is written; the message names the file.",
        spec: &["dsl 0.47.0 §5.1"],
    },
    Code {
        code: "E-PATCH-PRESERVE",
        summary: "A patch violates a requested preserve claim, including an ambiguous reward or component match.",
        spec: &["dsl 0.36.0 §5.3", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-PATCH-STALE",
        summary: "A patch base project or asserted file revision differs from the current revision.",
        spec: &["dsl 0.36.0 §5.2", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-PATCH-TARGET",
        summary: "A patch target is unknown, ambiguous, or has no editable source anchor.",
        spec: &["dsl 0.36.0 §5.1", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-PATH-IDENT",
        summary: "A name has a character outside the name rule (letters, digits, `_` or `-`, not starting with `-`): a state path segment; a quest, objective, entry, branch, hub, choice or mark id; a relation, enum or entity kind; an enum or entity member. A def or def param is not an identifier (a letter or `_`, then letters, digits or `_`): it is read bare, as `@name` or in the def's body. Or a condition writes a name that is not an identifier after a `.` (`quest.zero-coke-001.state`), which CEL reads as a subtraction; the message names the bracket spelling (`quest[\"zero-coke-001\"].state`).",
        spec: &["dsl 0.30.0 §1", "dsl 0.30.0 §2", "dsl §8.4"],
    },
    Code {
        code: "E-PERMISSION-BRIDGE",
        summary: "A directive invokes a bridge service/operation the effective `bridges` permission ceiling forbids.",
        spec: &[],
    },
    Code {
        code: "E-PERMISSION-DIRECTIVE",
        summary: "A `::set`/`::assert`/`::retract` or plugin directive is forbidden by the effective `directives` permission ceiling.",
        spec: &[],
    },
    Code {
        code: "E-PERMISSION-FACT",
        summary: "A fact write — `::assert`/`::retract`, a plugin effect, or a seed fact — targets a relation the effective `factWrites` permission ceiling forbids.",
        spec: &[],
    },
    Code {
        code: "E-PERMISSION-PROFILE",
        summary: "`--permission-profile <name>` was passed without a loaded `lute.project.yaml` from `--project <DIR>` to resolve the profile against.",
        spec: &[],
    },
    Code {
        code: "E-PERMISSION-QUEST",
        summary: "A `<quest>` is declared where the effective `quests` permission ceiling forbids quest declarations.",
        spec: &[],
    },
    Code {
        code: "E-PERMISSION-REWARD",
        summary: "A `<reward>` is declared where the effective `rewards` permission ceiling forbids reward declarations.",
        spec: &[],
    },
    Code {
        code: "E-PERMISSION-STATE",
        summary: "A state write — a `::set`, a choice `into=`, a state/plugin default initialization, or an unresolved plugin write path — targets a path the effective `stateWrites` permission ceiling forbids.",
        spec: &[],
    },
    Code {
        code: "E-PERSIST-REMOVED",
        summary: "A directive uses the removed `persist` attribute — `into=` alone records the run fact.",
        spec: &["dsl 0.6.0 §2.2"],
    },
    Code {
        code: "E-PLUGIN-ASSET-SEGMENT-TYPE",
        summary: "A plugin's `assetKinds` export declares a segment type outside the four a segment position admits — `enum`, `number`, `string`, or `providerRef`.",
        spec: &[],
    },
    Code {
        code: "E-PLUGIN-BRIDGE-BINDING",
        summary: "A plugin directive's `bridge:` names an operation no active plugin's bridge capability declares, or an `effects.writes` entry reads a `fromBridgeResult` field the capability does not list in `result:`, or writes it to a slot of another type; reported at the directive's declaration.",
        spec: &["plugin §8"],
    },
    Code {
        code: "E-PLUGIN-DUP-ACROSS",
        summary: "Two active plugins declare the same directive, event, reward kind, occasion, cast id, or bridge operation, or `stampAttrs` entries of one name on overlapping surfaces (an entry without `on:` overlaps every entry; the message names the shared surfaces), or a plugin declares a host token another plugin or `lute.core` (`userName`) declares; the first declaration is used.",
        spec: &["dsl 0.50.0 §3.2", "dsl 0.50.0 §4.1"],
    },
    Code {
        code: "E-PLUGIN-DUP-ID",
        summary: "A plugin package declares the same id more than once within one export kind, or two `stampAttrs` entries of one name whose `on:` surfaces overlap (an entry without `on:` overlaps every entry; the message names the shared surfaces); the first declaration is used and the rest of the project is still checked.",
        spec: &["dsl 0.50.0 §3.2"],
    },
    Code {
        code: "E-PLUGIN-INVALID-DIRECTIVE",
        summary: "A plugin directive declaration uses a `semantics:` flag outside the closed vocabulary, declares the same attribute name more than once, or declares an attribute `default:` that is not a value of the attribute's `type` (an integer defaulting a `double` is one); or a directive attribute or `stampAttrs` entry is typed `list`, `map` or `record`, which no authored attribute value can satisfy (structured values are not supported yet: give each field its own attribute, use a `text` attribute for player-visible text in several languages, or write a list of options as `<choice>` elements); or a `stampAttrs` entry is typed `text`; or a directive whose `lower:` builds a staging record or runs a builtin hook declares `effects.raises`, which no such lowering carries to the host (only a `plugin` record does) — the raises are dropped.",
        spec: &[
            "dsl 0.49.0 §3.2",
            "dsl 0.51.0 §4.2",
            "dsl 0.51.0 §5.1",
            "dsl 0.51.0 §7",
        ],
    },
    Code {
        code: "E-PLUGIN-IO",
        summary: "A plugin export file or directory could not be read due to an I/O or encoding failure.",
        spec: &[],
    },
    Code {
        code: "E-PLUGIN-KEY",
        summary: "A key in a plugin's `plugin.yaml` or one of its export files is not one that file takes (with the key meant, e.g. `dependencies` → `depends`), or `plugin.yaml` declares a `kind:` other than `capability`. A reward kind's `effects.writes` adds that a reward's state write is `credits:`.",
        spec: &["dsl 0.28.0 §1", "dsl 0.50.0 §5.1"],
    },
    Code {
        code: "E-PLUGIN-MANIFEST",
        summary: "A plugin package's `plugin.yaml` manifest is missing, is not valid YAML, or names no `id`/`version`/`kind`/`exports`.",
        spec: &[],
    },
    Code {
        code: "E-PLUGIN-MISSING-ACTIVE",
        summary: "A profile activates a plugin `id` that is not installed under the plugins directory, or whose package failed to load.",
        spec: &["dsl §11"],
    },
    Code {
        code: "E-PLUGIN-MISSING-EXPORT",
        summary: "A plugin manifest's `exports:` entry names a path that does not exist on disk.",
        spec: &["dsl §4", "dsl §11"],
    },
    Code {
        code: "E-PLUGIN-OPTION-TYPE",
        summary: "A plugin activation's option value does not match the type its manifest declares for that option.",
        spec: &["plugin Appendix C1"],
    },
    Code {
        code: "E-PLUGIN-OPTION-UNKNOWN",
        summary: "A plugin activation sets an option name the plugin's manifest never declares.",
        spec: &["plugin Appendix C1"],
    },
    Code {
        code: "E-PLUGIN-PARSE",
        summary: "A plugin export file is not valid YAML or holds a value of the wrong shape (named with its line and the shape the key takes), or a directive's `effects.writes`/`effects.asserts`/`effects.retracts` entry names an attr the directive never declares (or an assert uses `_`), or a `stampAttrs` entry's `on:` is empty, not a list of surface names, or lists a surface twice, or the entry is `required: true` without `on:`, or a reward kind's `attrs:` entry reuses a name `<reward>` already has (`id`, `kind`, `target`, `amount`, `when`, `outcome`), repeats a name, declares a `default:` not of its type or a `list`, `map` or `record` type, or a reward kind's `effects:` declares no effect (none of `asserts:`, `retracts:`, `accepts:` or `raises:`), a fact effect reads an `@attr` that is neither `@target` nor an attribute the kind declares, or asserts `_`, an `accepts` entry is neither `@target` nor a quest id, a raise targets an `@attr` that is neither `@target` nor an attribute the kind declares, or a kind with `target: { forbidden: true }` reads `@target` (a raise for `@target` included), or an `effects.raises` list is empty, an entry is not a mapping of `occasion` and optional `target`, its `target` is neither `@<attr>` nor a dotted target, or (on a directive) its `@<attr>` names no attribute of the directive, or an occasion's `raisedBy` is not `declared`, or a `hostTokens` name is not an identifier (letters, digits and `_`, not starting with a digit) or its `type` is not `string`, `int` or `{ enum: [...] }`, or a `type: text` sits anywhere but a directive attribute (a plugin option, an occasion payload, a reward-kind attribute, a bridge result, a state shape, a nested `{ list: text }`), or a directive's `text` attribute is on a directive with `lower:` or `bridge:` (no localized text would reach the host), declares a `default:` (which has no translation), or sits beside a declared attribute named `code` (the identity attribute of a directive with `text` attributes), or a `lints/` rule's keys do not fit its target (`when` on `target: pair`, a `pair` rule without `open` or `close`, or `open`, `close`, `inside` or `scope` on any other target).",
        spec: &[
            "dsl 0.27.0 §2",
            "dsl 0.27.0 §4",
            "dsl 0.28.0 §7",
            "dsl 0.50.0 §3.2",
            "dsl 0.50.0 §4.1",
            "dsl 0.50.0 §5.1",
            "dsl 0.51.0 §4.1",
            "dsl 0.51.0 §4.2",
            "dsl 0.51.0 §5.1",
            "dsl 0.51.0 §6.1",
            "dsl 0.52.0 §7.1",
            "dsl 0.52.0 §7.3",
        ],
    },
    Code {
        code: "E-PLUGIN-RAISES",
        summary: "A directive's or reward kind's `effects.raises` entry names an occasion no active plugin declares (with a did-you-mean, or the installed but inactive plugin to declare in `depends:`), gives a `target` to an occasion raised for none or none to one raised for a target, targets an `@attr` of a domain occasion whose type is not `{ entity: <the domain's kind> }` (on a reward kind: whose `target:` contract is not), or names a literal target outside the occasion's `<prefix>.<member>` shape or `members:`. Judged at plugin assembly, where every active plugin's occasions are known; the entry is dropped and its siblings land.",
        spec: &["dsl 0.51.0 §4.2"],
    },
    Code {
        code: "E-PLUGIN-RESERVED-NAME",
        summary: "A plugin declares a name the core language owns: a directive named like a core statement (`set`, `assert`, `retract`, `accept`, `use`, `body`, `cut`), a core block tag (`scene`, `on`, `quest`, `objective`, `match`, `branch`, `hub`, `choice`, `when`, `otherwise`, `entry`, `beat`, `timeline`, `track`, `reward`, `return`) or a `lute.core` directive (`end`, `mark`, `bg`, …); an event or occasion named like an engine lifecycle event (`questComplete`, …) or a play step key; a cast id `narrator`; a host token named like a state root or a CEL literal (`{{run}}` would read as a state root). Reported at the declaration's file and line.",
        spec: &["dsl §10", "dsl 0.28.0 §1", "dsl 0.50.0 §4.1"],
    },
    Code {
        code: "E-PLUGIN-RESERVED-STAMP-ATTR",
        summary: "A non-core plugin's `stampAttrs` export or a directive's `attrs` declares an attribute name (`at`/`duration`/`delay`/`wait`/`timeline`/`timing`/`provenance`/`source`) that the core stamp already owns. Plugin stamps compile under the record's nested `stamps` object, but these names stay reserved: they would read as the core stamp. Also a `stampAttrs` entry scoped with `on:` to a surface that owns an attribute of the same name (`prompt` on `branch`, `text` on `choice`, `code` on `line`, a directive's own attribute, `code` on a directive with a `text` attribute), so the stamp could never be read there.",
        spec: &["plugin §14", "dsl 0.50.0 §3.2", "dsl 0.51.0 §5.1"],
    },
    Code {
        code: "E-PLUGIN-STAMP-SURFACE",
        summary: "A `stampAttrs` entry's `on:` names a surface that is not `line`, `branch`, `hub`, `choice` or a directive of the resolved profile (with a did-you-mean, or the installed but inactive plugin to declare in `depends:`), or a directive with no stamp carrier (`jump`, `label`, `clear`). The entry is dropped; its siblings still load.",
        spec: &["dsl 0.50.0 §3.2"],
    },
    Code {
        code: "E-PLUGIN-UNKNOWN-ASSETKIND",
        summary: "A directive binds an attribute to an asset kind that no active plugin declares.",
        spec: &["plugin §7"],
    },
    Code {
        code: "E-PLUGIN-UNKNOWN-EXPORT",
        summary: "A plugin manifest's `exports:` key is not one of the export kinds (with a did-you-mean); the old spellings `rewardkinds`/`assetkinds`/`stampattrs` name `rewardKinds`/`assetKinds`/`stampAttrs`.",
        spec: &["plugin §4", "dsl 0.28.0 §6"],
    },
    Code {
        code: "E-PLUGIN-UNKNOWN-REWARD-TARGET",
        summary: "A `rewardKinds:` entry pins `target: { provider: <name> }` to a provider no active plugin declares.",
        spec: &["dsl 0.16.0 §4"],
    },
    Code {
        code: "E-PLUGIN-UNKNOWN-SHAPE",
        summary: "A plugin's `stateTemplates` entry names a `shape` that no active plugin declares, so it opens no state slot.",
        spec: &["plugin §6.3"],
    },
    Code {
        code: "E-PLURAL-FORM",
        summary: "A `{{n:plural(…)}}` hint whose forms are not a bare singular and a bare plural separated by `|` — quoted forms, a `,` separator, a missing or empty form.",
        spec: &["dsl 0.27.0 §7", "dsl 0.28.0 §5"],
    },
    Code {
        code: "E-PROFILE-EXTENDS-CYCLE",
        summary: "A profile's `extends` chain loops back to itself.",
        spec: &["dsl §11"],
    },
    Code {
        code: "E-PROFILE-PLUGIN-VALUE",
        summary: "A `plugins:` entry of a profile or a scene is neither `true` nor a map of option values (`false`, `null`, a string, a number or a list); it activates nothing and there is no way to switch a plugin off, so remove the entry to leave the plugin out.",
        spec: &["plugin §11"],
    },
    Code {
        code: "E-PROFILE-UNKNOWN",
        summary: "The project selects a profile name that `lute.project.yaml` never declares.",
        spec: &["dsl §11"],
    },
    Code {
        code: "E-PROJECT-CONFIG",
        summary: "The editor could not load the document's `lute.project.yaml` (a malformed or unreadable project manifest).",
        spec: &[],
    },
    Code {
        code: "E-PROVIDER-ID-SHAPE",
        summary: "A catalog lists an id that does not have the `idShape` its provider declares.",
        spec: &["plugin §6.4"],
    },
    Code {
        code: "E-QUEST-ID-DUP",
        summary: "A `<quest id=…>` repeats an id already used in this document, across its import graph, or project-wide.",
        spec: &["dsl 0.2.0 §6.3"],
    },
    Code {
        code: "E-QUEST-ID-MISSING",
        summary: "A `<quest>` has no `id` attribute.",
        spec: &["dsl 0.2.0 §6.3"],
    },
    Code {
        code: "E-QUEST-MULTI-PARENT",
        summary: "A subquest is referenced as a child by `<objective quest=…>` from two different parent quests, but a quest may have at most one parent.",
        spec: &[],
    },
    Code {
        code: "E-QUEST-REF-UNKNOWN",
        summary: "An `<objective quest=…>` names a child quest id that no quest in the project defines.",
        spec: &[],
    },
    Code {
        code: "E-QUEST-RESERVED-DECL",
        summary: "A `state:` declaration's path collides with an implicitly-declared reserved quest field (`quest.<id>.*` / `objectives.<oid>.done`).",
        spec: &["dsl 0.2.0 §5.2"],
    },
    Code {
        code: "E-QUEST-RESERVED-WRITE",
        summary: "An `::set` writes a reserved, engine-populated path — `quest.<id>.state`, `objectives.<oid>.done`, an `entry.*` path, `prev.run.*`, `prev.season.*`, or `clock.*`.",
        spec: &["dsl 0.2.0 §5.4", "dsl 0.19.0 §5"],
    },
    Code {
        code: "E-QUEST-START-CYCLE",
        summary: "Quests' `start` conditions and in-script accepts (`::accept`, a reward's `accepts`) wait on each other around a cycle that no source outside it enters, so none of them can ever start; the path names each edge kind, and the error is at the least quest's `start`, or its `id` when it has none. Start one of them from something outside the cycle, or let the host grant one with `accept=\"external\"`.",
        spec: &["dsl 0.49.0 §6.1", "dsl 0.53.0 §7.3"],
    },
    Code {
        code: "E-QUEST-START-SELF",
        summary: "A quest's `start` reads the quest's own state (`quest.<id>.*`), which has no value before the quest starts; a quest only the host grants is written `accept=\"external\"` without a `start`, and a condition the host waits for is written `follows=\"…\"` (host policy: Lute carries it, analysis reads it).",
        spec: &["dsl 0.49.0 §6.2", "dsl 0.53.0 §7.4"],
    },
    Code {
        code: "E-QUEST-TIER-MIX",
        summary: "A subquest's effective `tier` differs from its parent quest's tier.",
        spec: &["dsl 0.23.0 §6"],
    },
    Code {
        code: "E-QUEST-TREE-CYCLE",
        summary: "The parent-child edges induced by `<objective quest=…>` close a cycle, including a quest naming itself as its own child.",
        spec: &[],
    },
    Code {
        code: "E-QUEST-UNREACHABLE",
        summary: "A `<quest>` can provably never complete because its `start` guard always decides false or its `fail` guard always decides true.",
        spec: &["dsl 0.4.0 §5.3"],
    },
    Code {
        code: "E-RAISES-TARGET",
        summary: "A declared raise's resolved target — the call's attribute value (an `@def` folded to its constant) or its declared `default:`, a reward's `target=`, or a literal — lies outside its occasion's `members:` (a literal: outside its entity kind), or no scene or beat answers the occasion for it (with a did-you-mean). A target that reads `occasion.target` is bound by the runtime and not judged; an attribute with no value and no `default:` raises nothing. A call in a component body is judged at each `::use`. Whole-project `check` only.",
        spec: &["dsl 0.51.0 §4.3"],
    },
    Code {
        code: "E-REF-ARG-TYPE",
        summary: "A `@name(args)` call to a def passes an argument whose static type does not match the def's declared parameter type.",
        spec: &["dsl §8.1"],
    },
    Code {
        code: "E-REF-ARITY",
        summary: "A `@name(args)` call supplies a different number of arguments than the def declares parameters.",
        spec: &["dsl §8.1"],
    },
    Code {
        code: "E-REF-TYPE",
        summary: "A `@ref` produces a type incompatible with the CEL slot, component-arg, or `{{…}}` interpolation position it fills — including a non-renderable produced type or a `:number` format hint on a non-number.",
        spec: &["dsl §8", "dsl §7.6", "dsl 0.24.0 §4"],
    },
    Code {
        code: "E-RELATION-ARITY",
        summary: "A fact atom (a seed `facts:` entry, a rule body/head atom, an `::assert`/`::retract`, or a CEL fact query) supplies a different number of arguments than the relation declares.",
        spec: &["dsl 0.3.0 §4", "dsl 0.3.0 §5"],
    },
    Code {
        code: "E-RELATION-DECL",
        summary: "A relation declares `changedOn:` while not `reserved: true`, `changedOn:` names an occasion no schema declares, or an `excludes:` entry names a relation of incompatible argument kinds or fails its symmetry contract.",
        spec: &["dsl 0.25.0 §1", "dsl 0.25.0 §6"],
    },
    Code {
        code: "E-RELATION-DOMAIN",
        summary: "A relation declares a field the schema does not recognize, an unknown `tier`, an out-of-range/duplicate `key:` index, or an argument domain that names no declared entity kind, enum, or domain.",
        spec: &["dsl 0.3.0 §4"],
    },
    Code {
        code: "E-RELATION-DUP",
        summary: "A relation name is declared more than once in a `relations:` block.",
        spec: &["dsl 0.3.0 §4"],
    },
    Code {
        code: "E-RELATION-EMPTY",
        summary: "A relation declares no `args:`.",
        spec: &["dsl 0.3.0 §4"],
    },
    Code {
        code: "E-RELATION-RESERVED-WRITE",
        summary: "A relation is declared both `derive: true` and `reserved: true`, giving it two conflicting write owners.",
        spec: &["dsl 0.3.0 §4", "dsl 0.3.0 §5"],
    },
    Code {
        code: "E-RELATION-UNKNOWN",
        summary: "A fact atom (a seed, rule, `::assert`/`::retract`, or CEL fact query) names a relation no schema declares.",
        spec: &["dsl 0.3.0 §4"],
    },
    Code {
        code: "E-REMOVED-ATTR",
        summary: "A directive uses a removed attribute with no lossless rewrite (`::music{track}`, `::sfx{name}`); the message names the replacement, and the migration is by hand.",
        spec: &["dsl 0.37.0 §3.3", "dsl 0.37.0 §4"],
    },
    Code {
        code: "E-REMOVED-PROJECT-KEY",
        summary: "`lute.project.yaml` still writes the removed `sequence:` key. It is never read and has no replacement key; every chain is declared in `chapters:`.",
        spec: &["dsl 0.37.0 §2.2"],
    },
    Code {
        code: "E-REMOVED-TAG",
        summary: "A document uses the removed `<scene>` tag. A document's sections are `## ` headings, and its scene is the document itself.",
        spec: &["dsl 0.37.0 §2.2"],
    },
    Code {
        code: "E-RENAME-LEDGER",
        summary: "A rename entry is malformed, has an unknown kind/key, duplicates a source or destination, or is not a canonical key mapping.",
        spec: &["dsl 0.36.0 §3"],
    },
    Code {
        code: "E-RENAME-LEDGER-CYCLE",
        summary: "Rename entries form a chain, self-loop, or cycle.",
        spec: &["dsl 0.36.0 §3"],
    },
    Code {
        code: "E-RENAME-LEDGER-STALE",
        summary: "A ledger source key is still present, or its destination key is absent after project resolution.",
        spec: &["dsl 0.36.0 §3"],
    },
    Code {
        code: "E-RENAMED-ATTR",
        summary: "A directive or content line uses an attribute's old spelling (`::music{action}`, `::video{action}`, `::cg{action}`, `::label{id}`, a content line's `id=`); the message names the new spelling, and `lute fix` rewrites it.",
        spec: &["dsl 0.37.0 §2.2", "dsl 0.37.0 §4"],
    },
    Code {
        code: "E-RENAMED-DIRECTIVE",
        summary: "A directive uses its old tag (`::auto`, `::cut`, `::next`, `::mark`); the message names the new tag (`::actor`, `::cg`, `::jump`, `::label`), and `lute fix` rewrites it.",
        spec: &["dsl 0.37.0 §2.2", "dsl 0.37.0 §4"],
    },
    Code {
        code: "E-RENAMED-TAG-ATTR",
        summary: "A `<choice>` or `<match>` uses an attribute's old spelling (`label=`, `on=`); the message names `text=` or `subject=`, and `lute fix` rewrites it.",
        spec: &["dsl 0.37.0 §3.5", "dsl 0.37.0 §4"],
    },
    Code {
        code: "E-RESERVED-NAME",
        summary: "A declared name is one the language keeps for itself — a state root naming an entity member, def or season, `unset`/`true`/`false`/`null`/`_` naming a member, `none` or a CEL literal naming an id, a CEL keyword in a state path or id that becomes one, a CEL call or rule word naming a relation, `narrator` in `cast:`, or a number in a member list — so the name would be read as that word where it is used. The message names a replacement; `lute --explain E-RESERVED-NAME` lists every reserved name.",
        spec: &["dsl 0.28.0 §1"],
    },
    Code {
        code: "E-RETRACT-WILDCARD-ASSERT",
        summary: "A relation argument is `_` in a context other than a `::retract` pattern, which alone may contain wildcards.",
        spec: &["dsl 0.3.0 §5"],
    },
    Code {
        code: "E-REWARD-ATTR",
        summary: r#"A `<reward>` element is malformed: an empty/missing `kind`, an `amount=` that is not a signed integer or a valid `N..M` range, an `outcome=` used on an objective-level reward or with a value other than `"failed"`, a `target=` that is not a quoted id (an `@ref` or a bare `target`, which the IR cannot carry), or an attribute its reward kind declares written as an `@ref` (a reward's attributes are static data the engine grants against: write a quoted value)."#,
        spec: &[
            "dsl 0.16.0 §2",
            "dsl 0.16.0 §6",
            "dsl 0.49.0 §3.3",
            "dsl 0.52.0 §7.2",
        ],
    },
    Code {
        code: "E-REWARD-DUP",
        summary: "Two `<reward>`s of one quest (its own and its objectives') carry the same `id=`; a reward id is unique within its quest.",
        spec: &["dsl 0.37.0 §3.5"],
    },
    Code {
        code: "E-REWARD-KIND",
        summary: "A `<reward kind=…>` value names no reward kind declared in the resolved capability snapshot's `rewardKinds` vocabulary.",
        spec: &["dsl 0.16.0 §4", "dsl 0.16.0 §6"],
    },
    Code {
        code: "E-REWARD-TARGET",
        summary: "A `<reward>`'s `target=` violates its reward kind's target contract: required but missing, present although the kind declares `target: { forbidden: true }`, or naming neither a declared entity-kind member nor a provider catalog id.",
        spec: &["dsl 0.26.0 §2.5", "dsl 0.49.0 §3.3"],
    },
    Code {
        code: "E-RULE-AGGREGATE-CYCLE",
        summary: "A rule's `count(...)`/`countDistinct(...)` aggregate reads a relation that depends on the rule's own head, but an aggregate may only read a relation outside its head's own cycle.",
        spec: &["dsl §9"],
    },
    Code {
        code: "E-RULE-EXCLUSIVE",
        summary: "A rule derives its head relation only where a positive body relation holds on the same arguments, but the two relations are declared mutually exclusive, so every derivation would violate that exclusion.",
        spec: &["dsl 0.25.0 §1"],
    },
    Code {
        code: "E-RULE-GUARD-DEF",
        summary: r#"A rule's `cel("...")` guard cannot expand its `@def`/`@def(args)` references — the def is undeclared, its arity is wrong, or it is otherwise not usable in a guard."#,
        spec: &[],
    },
    Code {
        code: "E-RUN-OWNED-WRITE",
        summary: "`lute run` received an execution IR whose content `set` / `assert` / `retract` records write an engine-owned state path or a reserved relation; a directive's declared effects are the engine's own writes and are applied.",
        spec: &["dsl 0.32.0 §5"],
    },
    Code {
        code: "E-RUNTIME-BRIDGE-SHAPE",
        summary: "A runtime bridge result omits a field read by the pending bridge call or gives that field a value of the wrong type.",
        spec: &["dsl 0.38.0 §5.3"],
    },
    Code {
        code: "E-RUNTIME-BUSY",
        summary: "A runtime input is not accepted while another input is suspended, or an answer is supplied without a matching await.",
        spec: &["dsl 0.38.0 §5.3"],
    },
    Code {
        code: "E-RUNTIME-EVAL",
        summary: "A runtime condition query (`evaluate` of an IR expression or `def` of a project def) evaluates to an error, such as division by zero or `int()` of a non-number.",
        spec: &["dsl 0.41.0 §5.1"],
    },
    Code {
        code: "E-RUNTIME-HALTED",
        summary: "An input was supplied after the runtime state entered a halted lineage.",
        spec: &["dsl 0.38.0 §5.3"],
    },
    Code {
        code: "E-RUNTIME-INPUT",
        summary: "A runtime seed or input names an unknown project item or contains a value that cannot resolve to its declared type.",
        spec: &["dsl 0.38.0 §5.3"],
    },
    Code {
        code: "E-RUNTIME-IR-VERSION",
        summary: "A runtime bundle declares an execution IR major or minor version the runtime does not support.",
        spec: &["dsl 0.38.0 §4.1"],
    },
    Code {
        code: "E-RUNTIME-OPTION",
        summary: "A runtime choice names an option absent from the pending menu or an option whose verdict is not open.",
        spec: &["dsl 0.38.0 §5.3"],
    },
    Code {
        code: "E-RUNTIME-REQUEST",
        summary: "A runtime choice or bridge result carries a request id different from the pending await.",
        spec: &["dsl 0.38.0 §5.3"],
    },
    Code {
        code: "E-RUNTIME-SNAPSHOT-PROJECT",
        summary: "A runtime snapshot belongs to a different project bundle.",
        spec: &["dsl 0.38.0 §7.2"],
    },
    Code {
        code: "E-RUNTIME-SNAPSHOT-VERSION",
        summary: "A runtime snapshot major or minor version is incompatible.",
        spec: &["dsl 0.38.0 §7.2"],
    },
    Code {
        code: "E-RUNTIME-TIMEOUT",
        summary: "A timeout input was supplied while the pending await is not a timed choice.",
        spec: &["dsl 0.40.0 §4.3"],
    },
    Code {
        code: "E-SEASON-DECL",
        summary: r#"A `seasons:` declaration is malformed (an entry that is not a map, a missing or empty `live`, an unknown key, a bad season name), two schemas declare one season differently, or a `season.<name>.*` path, `once: season:<name>` or `tier="season:<name>"` names an undeclared season, or a scene's legacy `season:` key (the episode number) holds a declared season's name; a write to `prev.season.*` is `E-QUEST-RESERVED-WRITE` instead."#,
        spec: &["dsl 0.27.0 §5"],
    },
    Code {
        code: "E-SECTION-DUP",
        summary: "Two sections of one document carry the same `{#id}`; a section id is unique within its document.",
        spec: &["dsl 0.37.0 §3.1"],
    },
    Code {
        code: "E-SECTION-SUFFIX",
        summary: "A section heading has a malformed trailing `{#id}` identity suffix.",
        spec: &["dsl §3.1"],
    },
    Code {
        code: "E-SEMANTICS-UNKNOWN",
        summary: "An execution artifact or engine matrix names an unknown semantic id.",
        spec: &["dsl 0.33.0 §4"],
    },
    Code {
        code: "E-SET-OP-TYPE",
        summary: "An `::set`'s compound operator (`+=`/`-=`/`*=`) targets a path whose declared type is not `number`.",
        spec: &["dsl §7.3.4"],
    },
    Code {
        code: "E-SET-SHAPE",
        summary: "An `::set` is malformed: it has no valid assignment operator (`=`/`+=`/`-=`/`*=`) after the path, uses `==` where `=` was meant, or indexes a state-family path with a param instead of a concrete key.",
        spec: &["dsl 0.27.0 §2"],
    },
    Code {
        code: "E-SET-TYPE",
        summary: "An `::set`'s right-hand expression's decidable type does not match the type declared for the path it writes.",
        spec: &["dsl 0.10.0 §3"],
    },
    Code {
        code: "E-STATE-COLLECTION",
        summary: "A `state:` declaration gives a path a collection type (`list`/`record`/`map`), but author state must be scalar.",
        spec: &["dsl 0.3.0 §3"],
    },
    Code {
        code: "E-STATE-DECL",
        summary: "A `state:` declaration is malformed: a non-string key, an unknown or incomplete `type:` (including an `enum` not nested under `type:`), a `type: text` (the type of a plugin directive attribute only), a bad `default:`/`per:` shape, or `state:` itself is not a map.",
        spec: &["dsl 0.8.0 §4", "dsl 0.51.0 §5.1"],
    },
    Code {
        code: "E-STATE-DECL-CONFLICT",
        summary: "Two `state:` declarations of the same path disagree on `type`, `default`, `per`, or `owner`, and neither refines the other via `extends:`.",
        spec: &["dsl §2"],
    },
    Code {
        code: "E-STATE-MAYBE-UNAVAILABLE",
        summary: r#"A read of a state path is not guaranteed set by any declared `after:` route reaching this node (error grade), or is set on only some of those routes (warning grade). A new run clears `run.*` while `visited()` stays true, so an `after:` route keeps no `run.*` write: the read of a `run.*` path some route writes stays `E-MAYBE-UNSET` instead, unless `completed()` of a `tier="run"` quest guarantees it."#,
        spec: &["dsl §4.3"],
    },
    Code {
        code: "E-STATE-NAMESPACE",
        summary: "A `state:` path does not begin with one of the recognized namespace roots `scene.`, `run.`, `user.`, `app.`, or `season.`.",
        spec: &[],
    },
    Code {
        code: "E-STATE-REDECLARE",
        summary: "A scene's inline `state:` declares or overrides a state path that an imported (`uses:`) schema already declares, which a scene must never redeclare.",
        spec: &["dsl §9.2"],
    },
    Code {
        code: "E-STATE-SHAPE-CYCLE",
        summary: "A `state:` shape refers to itself, directly or through another shape, forming a cycle.",
        spec: &[],
    },
    Code {
        code: "E-STREAM-BODY",
        summary: "A streaming continuation ends mid-construct at the end of input, or its body carries frontmatter or a heading, which a continuation body cannot contain.",
        spec: &[],
    },
    Code {
        code: "E-STREAM-CLOSED",
        summary: "A streaming continuation is submitted after the continuation compiler has already closed.",
        spec: &[],
    },
    Code {
        code: "E-STREAM-PREFIX-CHANGED",
        summary: "Appended source in a streaming continuation would change commands or state that were already emitted for an earlier prefix of the input.",
        spec: &[],
    },
    Code {
        code: "E-STREAM-TEMPLATE",
        summary: "A streaming continuation's template is not a scene with at least one section.",
        spec: &[],
    },
    Code {
        code: "E-STRING-ESCAPE",
        summary: r#"A quoted attribute value uses a backslash escape other than the four defined ones (`\"`, `\\`, `\n`, `\t`), or `\{{` (a literal `{{`) in a value that does not take the label grammar — only a `<choice text>`, a `prompt` and a plugin `text` attribute do."#,
        spec: &["dsl §4.4", "dsl 0.52.0 §3.2"],
    },
    Code {
        code: "E-SUBQUEST-REARM",
        summary: "A quest that an `<objective quest=…>` names as a subquest declares `rearm=`; a subquest activates with its parent, so once the parent has ended a rearmed child stays `unset`.",
        spec: &["dsl 0.27.0 §5", "dsl 0.28.0 §5"],
    },
    Code {
        code: "E-TAG-INLINE-BODY",
        summary: "A block's body, and often its close, is written on the opener's own line; the opener, each body line and the `</tag>` close each need a line of their own.",
        spec: &["dsl §2.3"],
    },
    Code {
        code: "E-TAG-NOT-ONE-LINE",
        summary: "A `<tag …>` opener's attributes wrap past its own physical line instead of staying on one line as the grammar requires.",
        spec: &["dsl §2.3"],
    },
    Code {
        code: "E-TASK-TRAP",
        summary: "An edit-task suite trap did not refuse or flag the patch as expected.",
        spec: &["dsl 0.36.0 §6", "dsl 0.36.0 §8"],
    },
    Code {
        code: "E-TEMPLATE",
        summary: "A beat template is misused: `<beat use=>` names no component or one without a `beat:` header, a template `beat:` header is malformed or gives a header param a value it cannot take, a component declares a param named like a key of its use (`component`, `when`, `at`, or `instance`, or for a beat template a `<beat>` header key such as `title`, `once` or `id`) that no use could ever pass, or `::body` appears outside a template's top level.",
        spec: &["dsl 0.27.0 §6", "dsl 0.28.0 §1", "dsl 0.46.0 §2.1"],
    },
    Code {
        code: "E-TEMPORAL-ARG",
        summary: "A narrative-time value (`now()` etc.) is used somewhere other than an ordering comparison against another narrative-time value or `validAt`'s second argument — as a bare value, in arithmetic, indexing, field access, a list literal, or with `!=`.",
        spec: &["dsl 0.3.0 §6"],
    },
    Code {
        code: "E-TEST-FILE",
        summary: "A `*.test.yaml`'s `file:` names a document that does not exist.",
        spec: &[],
    },
    Code {
        code: "E-TEST-KEY",
        summary: "A `*.test.yaml` has an unrecognized top-level or `expect:`-level key, or a key that is not a string.",
        spec: &[],
    },
    Code {
        code: "E-TEST-LORE",
        summary: "A test's `file:` names a lore document, which is looked up rather than played, so the test must instead name what to present (`entry:`/`entries:`, `beat:`) or judge it with `expect:`.",
        spec: &["dsl 0.22.0 §5"],
    },
    Code {
        code: "E-TEST-NEEDLE",
        summary: "A `*.test.yaml`'s `transcriptContains`/`transcriptLacks` needle names a speaker outside the project's cast, an attribute no transcript line shows, or a value outside its domain, so it could never match a presented line.",
        spec: &[],
    },
    Code {
        code: "E-TEST-NO-EXPECT",
        summary: "A `*.test.yaml` declares no recognized `expect:` key, so the test asserts nothing and cannot pass.",
        spec: &[],
    },
    Code {
        code: "E-TEXT-ESCAPE",
        summary: "An inline text modifier uses a backslash escape that is not one of the defined punctuation escapes.",
        spec: &["dsl §3.6"],
    },
    Code {
        code: "E-TEXT-MODIFIER",
        summary: "An inline text modifier has malformed nesting or an unterminated span or attribute body.",
        spec: &["dsl §3.6"],
    },
    Code {
        code: "E-TIME-RESOLUTION",
        summary: "An authored time value (a clip `at`, `duration`, `delay`, or `<timeline duration>`) carries more fractional precision than a millisecond.",
        spec: &["dsl 0.10.0 §10.1"],
    },
    Code {
        code: "E-TIMELINE-CONTENT",
        summary: "A `<timeline>` or `<track>` body contains non-staging content instead of only clip/staging elements.",
        spec: &["dsl §7.4"],
    },
    Code {
        code: "E-TIMELINE-DURATION",
        summary: "A `<timeline duration>` is explicitly set below the maximum resolved end of its clips, which would truncate the timeline's own content.",
        spec: &["dsl §11.4"],
    },
    Code {
        code: "E-TRACE-ACCEPT",
        summary: "A `--accepted-quest`/`accept:` entry names an unknown quest id, a quest that carries a `start` predicate (which activates declaratively, needing no accept), or a quest referenced by a parent's `<objective quest=…>` (a no-start child that activates via its parent).",
        spec: &["dsl 0.4.0 §4.3", "dsl 0.4.0 §4.4"],
    },
    Code {
        code: "E-TRACE-BEAT",
        summary: "`lute trace --beat <id>` targets a document that is not `kind: lore`, or names an id no `<beat>` in the document declares.",
        spec: &["dsl 0.23.0 §4"],
    },
    Code {
        code: "E-TRACE-CHOICE",
        summary: "A `--choice` entry names an unknown branch/hub id or an unknown choice id for that branch/hub, either before the walk starts or because the choice's guard decides false when reached.",
        spec: &["dsl 0.4.0 §4.3", "dsl 0.4.0 §4.4"],
    },
    Code {
        code: "E-TRACE-ENTRY",
        summary: "`lute trace --entry <id>` targets a document that is not `kind: lore`, or names an id no `<entry>` in the document declares.",
        spec: &["dsl 0.19.0 §8"],
    },
    Code {
        code: "E-TRACE-EVENT",
        summary: "A `--event`/`events:` entry names a built-in lifecycle event (`questActive`, `questComplete`, `questFailed`), which is engine-derived and can never be user-fired.",
        spec: &["dsl 0.4.0 §4.3", "dsl 0.4.0 §4.4"],
    },
    Code {
        code: "E-TRACE-MOCK-FACT",
        summary: "A `--fact`/`facts:` entry, or a test's `expect.facts`/`expect.notFacts` atom, does not parse as a ground fact pattern, or names an unknown relation, wrong arity, or a foreign argument.",
        spec: &["dsl 0.4.0 §4.3"],
    },
    Code {
        code: "E-TRACE-MOCK-PARSE",
        summary: "A `--mock`/`mocks/*.yaml` file is malformed — invalid YAML, not a mapping, an unrecognized top-level key, or a `state:`/`facts:`/`choose:`/`events:`/`quests:` section with the wrong shape.",
        spec: &["dsl 0.4.0 §4.3", "dsl 0.10.0 §8"],
    },
    Code {
        code: "E-TRACE-MOCK-TYPE",
        summary: "A mock or test seed's literal (`--state <path>=<literal>`, `state:`, `quests:`) or a test's `expect.state` value is not compatible with the path's reserved domain or declared type — for a `{ domain: K }`, `{ entity: K }` or enum path, not one of its members — or an answered bridge result lacks a field that content reads.",
        spec: &["dsl 0.4.0 §4.3", "dsl 0.24.0 §5", "dsl 0.27.0 §2"],
    },
    Code {
        code: "E-TRACE-MOCK-UNDECLARED",
        summary: "A `--state <path>=…` seed names a path the clock derives (not seedable), a path not declared in the resolved schema, a path nothing in the document reads, or a bridge answer naming a call/field no directive reads or writes.",
        spec: &["dsl 0.4.0 §4.3", "dsl 0.24.0 §1", "dsl 0.24.0 §5"],
    },
    Code {
        code: "E-TRACK-KEY",
        summary: "A `<track>` declares neither `subject`, `channel`, nor a `subject`+`property` pair, so it has no identifying key.",
        spec: &["dsl §7.4"],
    },
    Code {
        code: "E-TYPE-NUMBER",
        summary: "A declaration is typed `number`, which is no longer a numeric type — a state row, a def or its parameter, a component parameter, a directive attribute, a bridge result, an occasion payload or a plugin state-shape field must choose `int` or `double`.",
        spec: &["dsl 0.41.0 §3.2"],
    },
    Code {
        code: "E-UNCLASSIFIED",
        summary: "A body line is no Lute construct — not a content line, directive, `::set` or known block, or a directive with text other than a comment after it — or a block stands where it cannot, such as a `<quest>` inside a section.",
        spec: &["dsl 0.5.0 §2.1"],
    },
    Code {
        code: "E-UNCLOSED-BRACE",
        summary: "A `{` has no closing `}` on its line — the attribute list of a directive or content line, or the body of a `::set`, `::assert` or `::retract`, or an `@name(` in such a list has no `)` and so takes the `}` — and it cannot continue on the next line, so nothing else is reported for that line.",
        spec: &["dsl §2.3"],
    },
    Code {
        code: "E-UNCLOSED-QUOTE",
        summary: "A quoted value is never closed on its line — in a `{…}` attribute list, in a `::set`, `::assert` or `::retract`, or in a `<tag …>` whose final `>` it swallows — and it cannot continue on the next line, so nothing else is reported for that line.",
        spec: &["dsl §2.3"],
    },
    Code {
        code: "E-UNCLOSED-TAG",
        summary: "A block is never closed — its body reaches the end of the file, a `## ` heading, or the close of an enclosing block before its own `</tag>` — or a `</tag>` closes no open block.",
        spec: &["dsl §5", "dsl §7.3"],
    },
    Code {
        code: "E-UNDECLARED",
        summary: "A CEL slot, `::set` target, or rule guard reads or writes a state path that no schema declares.",
        spec: &["dsl §7.3.4", "dsl §9.4"],
    },
    Code {
        code: "E-UNDECLARED-REF",
        summary: "A `@name` interpolation or guard reference names a `def` that no schema declares.",
        spec: &["dsl §8.1"],
    },
    Code {
        code: "E-UNKNOWN-ATTR",
        summary: "A content line, directive or logic element carries an attribute key that the content-line grammar, the directive's own declaration or the element's fixed attribute table does not recognize, or a timing key (`wait`/`duration`/`delay`) or plugin stamp on a directive with no stamp carrier (`::jump`, `::label`, `::clear`), which would drop it. A plugin stamp scoped with `on:` to other surfaces is named with the surfaces it applies to; on `<branch>`, `<hub>` and `<choice>` the message also lists the stamps scoped to that element, and on a `<reward>` the attributes its reward kind declares (which it admits). `code=` on a directive without a `text` attribute names why: `code` is the localization identity of a directive with one.",
        spec: &[
            "dsl 0.1.0 §7.1",
            "dsl 0.49.0 §4.1",
            "dsl 0.50.0 §3.4",
            "dsl 0.51.0 §5.2",
            "dsl 0.52.0 §7.2",
        ],
    },
    Code {
        code: "E-UNKNOWN-DIRECTIVE",
        summary: "A `::directive` names a tag no core or active plugin declares.",
        spec: &[],
    },
    Code {
        code: "E-UNKNOWN-EVENT",
        summary: r#"An `<on event="…">` names an event that resolves to neither a built-in lifecycle event nor a capability-declared world event."#,
        spec: &["dsl 0.2.0 §4.5"],
    },
    Code {
        code: "E-UNKNOWN-ID",
        summary: "An attribute or plugin frontmatter key referencing a `providerRef` id names an id absent from the pinned provider catalog.",
        spec: &["dsl 0.49.0 §4.3"],
    },
    Code {
        code: "E-UNKNOWN-KIND",
        summary: "A document's `kind:` frontmatter key has a value other than `scene`, `quest`, or `lore`.",
        spec: &["dsl 0.2.0 §3.1", "dsl 0.19.0 §2"],
    },
    Code {
        code: "E-UNSET-LITERAL",
        summary: "A CEL guard slot compares a maybe-unset finite-domain subject to the foreign string literal `'unset'`, the most common misspelling of the DSL's actual unset sentinel.",
        spec: &["dsl 0.5.2 §2"],
    },
    Code {
        code: "E-UNSET-UNCOVERED",
        summary: "A `<match>` subject that may be unset (a `run.`/`user.`/`app.` path with no schema `default`; a `scene.*` path, including a branch's `scene.choices.*` record, is judged per path as `E-MAYBE-UNSET`) is not covered by an `unset`-matching arm or an `<otherwise>`.",
        spec: &["dsl §11.2"],
    },
    Code {
        code: "E-USES-CYCLE",
        summary: "A document's `uses:`/`extends:` imports form a directed cycle.",
        spec: &[],
    },
    Code {
        code: "E-USES-DUP-DEF",
        summary: "Two peer imports at the same import depth declare the same `def` name differently.",
        spec: &[],
    },
    Code {
        code: "E-USES-DUP-RELATION",
        summary: "Two peer imports at the same import depth declare the same relation or enum name differently.",
        spec: &[],
    },
    Code {
        code: "E-USES-DUP-STATE",
        summary: "Two peer imports at the same import depth declare the same state path differently.",
        spec: &[],
    },
    Code {
        code: "E-USES-NOT-FOUND",
        summary: "A `uses:`/`extends:` import names a path that cannot be resolved or read.",
        spec: &[],
    },
    Code {
        code: "E-USES-PARSE",
        summary: "A `uses:`/`extends:` import's target document has parse or frontmatter errors of its own.",
        spec: &[],
    },
    Code {
        code: "E-VALIDAT-DERIVED",
        summary: "`validAt` is used over a derived relation, whose rule closure carries a CEL guard and so keeps no single well-defined timestamp.",
        spec: &["dsl §8"],
    },
    Code {
        code: "E-WHEN-LITERAL-DOMAIN",
        summary: r#"A `<when is="…">` literal falls outside the subject's decided finite domain — a foreign enum member (a typo), a number/bool literal against a mismatched domain, or `unset` on a subject that is never unset."#,
        spec: &["dsl 0.4.0 §5.2", "dsl §6.3"],
    },
    Code {
        code: "E-WHEN-PATTERN",
        summary: "A `<when>` arm carries neither an `is` literal pattern nor a `test` guard, but one of the two is required.",
        spec: &["dsl §7.3.1"],
    },
    Code {
        code: "E-WHEN-RANGE",
        summary: r#"A `<when is="…">` alternative contains `..` but is a malformed or empty range literal (for example `..`, `a..b`, `1...2`, or `3..1`)."#,
        spec: &["dsl 0.18.0 §2"],
    },
    Code {
        code: "E-WHEN-UNSET-SUBJECT",
        summary: r#"A `<when is="unset">` arm needs its `<match>` subject to be a plain state path, and this subject is an expression."#,
        spec: &["dsl §7.3.1"],
    },
    Code {
        code: "E-WRITE-CONFLICT",
        summary: "Two `<clip>`s on different `<track>`s of a `<timeline>` write overlapping state targets at overlapping times.",
        spec: &["dsl §11.4"],
    },
];
