//! Warning codes (`W-…`).

use crate::codes::Code;

pub(crate) const CODES: &[Code] = &[
    Code {
        code: "W-ASSET-PLACEHOLDER",
        summary: "An asset id looks like a placeholder that should be resolved before release.",
        spec: &[],
    },
    Code {
        code: "W-BEAT-ONCE-RUN-USER",
        summary: "A scene beat's `once` defaults to `run`, but its `when` reads only user-tier state, so it may replay on every run unless `once` is authored explicitly.",
        spec: &["dsl 0.22.0 §13", "dsl 0.23.1"],
    },
    Code {
        code: "W-BEAT-PRIORITY-TIE",
        summary: "Two or more beats on one `select: first` occasion share the same `priority` and can be eligible at the same time, so which one wins falls to file order.",
        spec: &["dsl 0.27.0 §11", "dsl 0.22.0 §13"],
    },
    Code {
        code: "W-BEAT-SHADOWED",
        summary: "A `select: first` beat can never win its occasion because an earlier-ordered, always-eligible, never-spent beat with the same or absent target always wins first.",
        spec: &["dsl 0.21.0 §5"],
    },
    Code {
        code: "W-BEAT-SPENT-AT-START",
        summary: "A beat's `spentBy` already holds at the start of play (every state path at its default, only the seed facts, each quest `unset` until its `start` holds, while a `start=\"true\"` quest is already `active`), so the beat is spent before it can play: a `spentBy` beat stays spent once its condition has held. Often `spentBy` was read as \"repeat while\", or an inverted `!holds(…)` was copied from an old `when`. The message names the rewrite: `when: \"!(…)\"` (with `once: false` to repeat) for a beat that plays while the condition does not hold.",
        spec: &["dsl 0.27.0 §5", "dsl 0.28.0 §6"],
    },
    Code {
        code: "W-BEAT-UNRAISED",
        summary: "A beat answers an occasion the clock's `raise:` map raises, and its `when` can hold only where the clock does not raise it (a `dayEnd` beat for a slot other than the day's last, a `dayStart` beat for a later slot of the day the run starts), or only at the last `dayEnd`, which the advance that ends the clock raises after `clock.ended` turns true, when a `terminal:` that holds with `clock.ended` has already ended the game. So it never plays. Answer an occasion raised where it holds, or change its `when`; for the last `dayEnd`, raise it before the clock ends or write `terminal:` so it holds only once the beat has played. A beat whose `when` holds where the run starts (the slot occasion or `dayStart` there, which the clock does not raise because no `advance:` stops there) is warned too, but it plays if the engine raises the occasion when a run starts: then declare `raiseAtStart: true` on the clock, which silences it; otherwise answer an occasion raised where it holds. A beat some declared raise reaches (a directive's or reward kind's `effects.raises` of its occasion, for its target or for any when it declares no `target:`) may be raised at any position, so it is not reported.",
        spec: &["dsl 0.28.0", "dsl 0.51.0 §4.4"],
    },
    Code {
        code: "W-BINDING-MISSING",
        summary: "A declared or used project staging value, cast member, asset, or flow reference has no player binding.",
        spec: &["dsl 0.40.0 §5"],
    },
    Code {
        code: "W-BINDING-UNUSED",
        summary: "A player binding key is not used by any compiled project document.",
        spec: &["dsl 0.40.0 §5"],
    },
    Code {
        code: "W-BINDINGS-VERSION-STALE",
        summary: "The player bindings' `bindingsVersion` is not the toolchain line (the toolchain version's `MAJOR.MINOR`). If it is older, update it to the line (`lute fix` does it). If it is newer, upgrade the toolchain, do not downgrade the stamp. If it is not `MAJOR.MINOR`, restamp it.",
        spec: &["dsl 0.47.0 §4.2"],
    },
    Code {
        code: "W-BRANCH-ID-SHARED",
        summary: "Two documents of one project each declare a `<branch>` or `<hub>` with the same id, and a play or test script under the root names that id as a `choose:` key. Ids need only be unique within a document, but `choose:` names a menu by its id alone, so the key answers both menus (and a list of decisions is consumed across both). An id no script names is not warned.",
        spec: &["dsl 0.28.0 §7", "dsl 0.49.0 §7.2"],
    },
    Code {
        code: "W-BRIDGE-STALE-READ",
        summary: "A bridge result is read after a `wait=\"false\"` call, which does not block, so the read sees the slot's default or earlier value instead of the call's outcome.",
        spec: &["plugin §9"],
    },
    Code {
        code: "W-CAST-ABSENT",
        summary: "A content line's speaker has a cast entry declaring a `present:` condition, but the line's enclosing guards do not imply that condition holds.",
        spec: &["dsl 0.24.0 §4"],
    },
    Code {
        code: "W-CATALOG-STALE",
        summary: "A `providerRef` id is not found in the pinned provider catalog, which may mean the snapshot is stale or offline rather than the id being wrong.",
        spec: &["dsl §7.2"],
    },
    Code {
        code: "W-CHAPTER-ORDER",
        summary: "On a `select: sequence` occasion, where a chain of the project's `chapters:` is the order within one raise, a listed scene writes its own `priority:`, which places it out of the order the chain lists. Remove the scene's `priority:`, or move it in the chain's `scenes:`.",
        spec: &["dsl 0.28.0 §4"],
    },
    Code {
        code: "W-CHAPTER-STALL",
        summary: "A scene listed in a chain of the project's `chapters:` has its own `when:` that can stay false for good, and the next listed scene's `after:` (the one the chain writes, or one it wrote itself) waits on it, so the chapters can stop there. That condition reads state the story may never set, or a window of the clock that closes: a `when` no raise of the chain's occasion meets (a `dayStart` chain whose scene needs the day the run starts, unless the clock declares `raiseAtStart: true` because the engine raises it there), or one that no later raise meets once the scene before it has played late (a slot of the last day of a clock that ends). A clock condition that a later raise still meets only delays the chain, and a condition over other `owner: engine` state is the engine's to make true; neither is reported. Only a chain stalls: a hand-written `after:` on a scene outside `chapters:` is itself the statement \"wait for that scene\" and never warns. If the scene may be skipped, let the next one follow the scene before it (`after: visited(\"<previous>\")`; the skipped one still plays first while eligible, as it ranks higher); if it must play, make sure the story makes its condition true, or let its `when` hold at a later raise. A scene some declared raise reaches (`effects.raises`) may be raised at any position: a `when` that only the clock's schedule never meets is not reported, but one that has already expired by every position after the scene before it still is.",
        spec: &["dsl 0.28.0 §4", "dsl 0.29.0 §3", "dsl 0.51.0 §4.4"],
    },
    Code {
        code: "W-CODE-AFTER-END",
        summary: "Content follows an `::end` directive in the same straight-line body, but the walk already terminated there so nothing after it can run.",
        spec: &["dsl 0.8.0"],
    },
    Code {
        code: "W-CODE-AFTER-JUMP",
        summary: "Content follows an unguarded `::jump` directive without `max` in the same straight-line body, but the jump leaves that body so nothing after it can run. A bounded `::jump{to max}` does not end the body: once its takes are used up, control falls through to what follows.",
        spec: &["dsl 0.12.0", "dsl 0.51.0 §3.4"],
    },
    Code {
        code: "W-COMPONENT-INSTANCE-UNTAGGED",
        summary: "With `identity.requireStable`, a `::use` has no explicit `instance` and is using the positional fallback; run `lute tag` to write one.",
        spec: &["dsl 0.36.0 §2.2"],
    },
    Code {
        code: "W-COMPONENT-UNVERIFIED",
        summary: "A standalone component check has no caller in scope (either no project was resolved, or the resolved project has no document that `::use`s the component), so the verdict covers only the component's own frontmatter and body.",
        spec: &["dsl 0.10.0 §9"],
    },
    Code {
        code: "W-DEADLINE-BEFORE-DONE",
        summary: "An `on=` objective's `by=` deadline (with no `until=`) provably implies before its `done` predicate can ever be judged, so the deadline fails the objective before it can complete.",
        spec: &["dsl 0.24.0 §2.1"],
    },
    Code {
        code: "W-DEADLINE-BEFORE-WINDOW",
        summary: "An objective's `done` can only hold at clock positions where its `by=` deadline already holds, so the deadline fails the objective before it can be done. Typically this is a `visited` beat whose `when` opens after the deadline.",
        spec: &["dsl 0.28.0"],
    },
    Code {
        code: "W-DEADLINE-NEVER",
        summary: "An objective's `by=` deadline can never hold, so it never fails the objective. Typically it is a moment past the end of a clock that ends.",
        spec: &["dsl 0.24.0 §2.1"],
    },
    Code {
        code: "W-DEF-UNUSED",
        summary: "A declared `@def` is never referenced by an `@name` use anywhere in the project's content, other defs, or rule guards, and is not declared `host: true`.",
        spec: &["dsl 0.24.0"],
    },
    Code {
        code: "W-DEPENDS-ON-INVALID",
        summary: "A use of a declaration that is invalid (or of a plugin that failed to load) is not checked until that declaration is fixed; one note per invalid declaration, at its first dependant, counts the rest.",
        spec: &["dsl 0.41.0 §3.2"],
    },
    Code {
        code: "W-DERIVE-NO-RULES",
        summary: "A relation declared `derive: true` has no rules that produce it, so it is legal but permanently empty. This is almost always a typo'd rule head.",
        spec: &["dsl 0.3.0 §7.1"],
    },
    Code {
        code: "W-DISPLAY-NAME-DUP",
        summary: "Two different speakers show the same dialogue display name (from a cast entry's `name:` or a component `::use{name=}`), so the player cannot tell them apart.",
        spec: &["dsl 0.26.0 §2.8"],
    },
    Code {
        code: "W-DOMAIN-UNREAD",
        summary: "A declared domain is not read by any active construct. No directive attribute, content-line slot, plugin frontmatter key, state path, `relations:` argument, `per:`/`subsetOf:` family, or rule/condition query names it, so it enforces nothing.",
        spec: &["dsl 0.10.0 §11.1", "dsl 0.53.0 §6.2"],
    },
    Code {
        code: "W-ENTRY-REF-UNKNOWN",
        summary: "An `entry.<id>.read` reference names an entry id no lore document in the project declares.",
        spec: &["dsl 0.19.0 §5"],
    },
    Code {
        code: "W-ENTRY-WRITE-REREAD",
        summary: "An entry that can be read again in a run (a lookup entry, an entry beat without `once`, a `once` shorter than the run, a `spentBy` entry, a `for=` entry without `once: run|user`) writes state, but an entry's writes apply on its first read in a run only; the message names the remedy for its shape (a `<beat>` with the same attributes, `once=\"run\"`, or a `when=\"!entry.<id>.read\"` guard, which also silences it).",
        spec: &["dsl 0.26.0 §8", "dsl 0.19.0 §6"],
    },
    Code {
        code: "W-EXIT-INERT",
        summary: "A content line's `action` names a declared exit member of the `action` domain, but on a content line it has no staging effect: the character stays on stage.",
        spec: &["dsl 0.10.0 §11.2"],
    },
    Code {
        code: "W-FACT-GUARANTEED",
        summary: "A guard's relational query (`holds`/`count`) is guaranteed true on every route that reaches it, making the condition redundant.",
        spec: &["dsl 0.20.0 §5"],
    },
    Code {
        code: "W-INTO-SET-DUP",
        summary: "A `<choice>` arm both `::set`s a path and records the same path via `into=`, recording it twice.",
        spec: &["dsl 0.6.0 §2.2"],
    },
    Code {
        code: "W-L10N-MISSING",
        summary: "A compiled line record is missing text for a locale its localization bundle declares.",
        spec: &["dsl 0.8.0 §7"],
    },
    Code {
        code: "W-L10N-STALE",
        summary: "A merged translation was made from a different source text than the record's current one: the line, option label or prompt changed after the `lute loc export` the translator worked from (its stored `sourceHash` differs). The translation is still merged; re-export and update it.",
        spec: &["dsl 0.47.0 §3.2"],
    },
    Code {
        code: "W-LINE-CODE-UNTAGGED",
        summary: "With `identity.requireStable`, a content line (or a call of a directive with `text` attributes) has no explicit `code` and compiler allocation is being used; run `lute tag` to write one.",
        spec: &["dsl 0.36.0 §2.2", "dsl 0.51.0 §5.3"],
    },
    Code {
        code: "W-LUTE-VERSION-STALE",
        summary: "A document's `luteVersion` frontmatter stamp is present but differs from the toolchain's current DSL version, suggesting it was copied from an older example.",
        spec: &["dsl 0.6.1 §3"],
    },
    Code {
        code: "W-META-LEGACY",
        summary: "A frontmatter document authors a legacy scene-identity key (such as `character`, `season`, or `episode`) alongside `id:`, but `id:` now carries scene identity so the legacy key should be removed.",
        spec: &["dsl 0.15.0 §4"],
    },
    Code {
        code: "W-OBJECTIVE-HIDDEN",
        summary: "A required (`!optional`) objective's `visibleWhen` visibility gate provably never holds, so it can never be visible or tracked even though it still gates quest completion.",
        spec: &["dsl 0.4.0 §5.3"],
    },
    Code {
        code: "W-OBJECTIVE-STRANDED",
        summary: "Only beats with closing clock windows can complete a required objective that has no `until=`/`by=`, so missing them leaves the quest stuck. Not reported for a quest that re-arms (run or season tier, `rearm=`), nor when something else can complete the objective: a write of a path its `done` reads outside those beats, an engine-owned path, a relational query or a visit of a node that is no beat. No path search is performed.",
        spec: &["dsl 0.31.0 §3", "dsl 0.41.0 §3.4"],
    },
    Code {
        code: "W-OCCASION-NEVER-RAISED",
        summary: "A scene, entry or bundle beat answers an occasion declared `raisedBy: declared` (the host raises it only through a directive's or reward kind's `effects.raises`), but no declared raise in the project reaches it (none raises the occasion for its `target:`, for `occasion.target`, or, when it declares no `target:`, for any target), so it never plays. Add a `raises` entry to the directive or reward kind that leads there, or drop `raisedBy: declared` if the host raises the occasion on its own. An occasion the project clock's `raise:` map raises is raised outside any declared raise and is not reported; a `lute play`/`lute test` step that raises the occasion is no raise (a test proves a test, not the game). Whole-project `check` only.",
        spec: &["dsl 0.51.0 §4.5"],
    },
    Code {
        code: "W-OTHERWISE-DEAD",
        summary: "A `<match>`'s `<otherwise>` arm is provably unreachable because earlier unguarded `is` arms already cover the subject's whole domain.",
        spec: &["dsl 0.4.0 §5.2"],
    },
    Code {
        code: "W-OVERLAP-ARMS",
        summary: "Two `<when>` arms provably match the same value, so the later arm is unreachable under first-match-wins ordering.",
        spec: &["dsl §11.2", "dsl 0.18.0 §4"],
    },
    Code {
        code: "W-PROJECT-CHECK-SKIPPED",
        summary: "Info from a single-file `check` (and the LSP): the document reads `quest.<id>.*` for a quest it and its imports do not declare. Quest references are resolved only by whole-project `lute check`, so this check did not judge the read. Never raised by whole-project check, compile or wasm.",
        spec: &["dsl 0.49.0 §7.1"],
    },
    Code {
        code: "W-PROJECT-INERT",
        summary: "A manifest does not govern under the forced `--project` root and would have resolved differently, so its settings are not applied to any document.",
        spec: &[],
    },
    Code {
        code: "W-QUEST-HANDLER-DEAD",
        summary: r#"A quest's `<on event="questFailed">` handler never runs because the quest can never fail: no `fail` condition, no required objective with a `by=` deadline, no failing required subquest, and no parent quest that could cascade-fail it."#,
        spec: &["dsl 0.22.0 §7"],
    },
    Code {
        code: "W-QUEST-NEVER-ACCEPTED",
        summary: r#"An accept-driven quest is never named by any `::accept{quest=…}` or reward kind `effects.accepts` and is not `accept="external"`, so nothing in the project ever accepts it."#,
        spec: &["dsl 0.24.0 §2", "dsl 0.25.0 §5", "dsl 0.50.0 §5.4"],
    },
    Code {
        code: "W-QUEST-REARM-CONSTANT",
        summary: "A quest's `rearm=` condition is constant (`\"true\"`, `\"false\"`, or a def or comparison that folds to one), so it never turns from false to true and the quest never rearms.",
        spec: &["dsl 0.27.0 §5", "dsl 0.28.0 §5"],
    },
    Code {
        code: "W-QUEST-REF-UNKNOWN",
        summary: "A reserved `quest.<id>.state` / `quest.<id>.objectives.<oid>.done` reference (or similar) names a quest id or objective id no quest document in the project defines.",
        spec: &["dsl 0.5.1 §1.4"],
    },
    Code {
        code: "W-QUEST-STATE-HAS",
        summary: "A `has(quest.<id>.state)` guard is always true, since a quest's state is always assigned (`unset` until activation, then a real state), so the check tests nothing.",
        spec: &[],
    },
    Code {
        code: "W-QUEST-TIER-IMPLICIT",
        summary: "A quest with no `tier=` (so it defaults to user-tier, persisting across runs) reads only run-tier state in its conditions (`run.*`, `clock.*` over a `run.*` day, run-tier facts, or subquests that are run-tier or flagged too, but not `visited()`, which a new run keeps). This suggests it (and its quest tree) was meant to reset each run.",
        spec: &[],
    },
    Code {
        code: "W-RELATION-TIER-IMPLICIT",
        summary: "A stored (not `derive: true`) relation declares no `tier:`, so it is run-tier: its facts start over at every new run, from its `facts:` seed if any (an engine-owned `reserved: true` relation's facts are forgotten). Write `tier: run` to keep that, or `user`, `app` or `season:<name>` for facts that outlive the run.",
        spec: &["dsl 0.28.0 §5"],
    },
    Code {
        code: "W-RELATION-UNREAD",
        summary: "A declared, non-reserved relation is written (asserted, seeded, or derived) but never read by any condition, rule body, or def. The facts it records change nothing.",
        spec: &["dsl 0.24.0"],
    },
    Code {
        code: "W-REWARD-DOUBLE-CREDIT",
        summary: r#"A quest handler's `::set` writes the same path a `<reward kind="…" credits=…>` already credits when granted, so the reward pays twice."#,
        spec: &["dsl 0.23.0 §8"],
    },
    Code {
        code: "W-SEASON-UNGATED",
        summary: "A beat with `once: season:<name>` (or a `tier=\"season:<name>\"` quest with a `start`) whose `when` (or `start`) does not imply the season's `live` condition: `once` only sets how long the beat stays spent, so it plays even while the season has never opened. Add the season's `live` condition (or a def that reads it) to the `when`.",
        spec: &["dsl 0.28.0 §7"],
    },
    Code {
        code: "W-SLOT-CONTENTION",
        summary: "Within the declared clock windows, two required objectives may contend for the same single clock position; no path search is performed.",
        spec: &["dsl 0.31.0 §4"],
    },
    Code {
        code: "W-SPENT-BY-REVERSIBLE",
        summary: "A beat's `spentBy` can turn false again after it has held: it reads a fact some `::retract` / `::assert` or a directive's declared effect can undo, a season's state, facts or quest (reset each time the season opens), or a quest `rearm` returns to `unset`. But with no `once` written the beat stays spent for the rest of the run, unlike a condition judged afresh at each raise. The message names the rewrite: `once: false` with `when: \"!(…)\"` to judge it afresh, `once: season:<name>` for a season, or `once: run` to keep it spent on purpose (a written `once` silences the warning).",
        spec: &["dsl 0.28.0 §6"],
    },
    Code {
        code: "W-STAGE-ABSENT",
        summary: "A content line or `::actor` targets a character who already left the stage (via a declared exit, a `::bg` scene change, or `::clear`) and was never re-shown, so the staging is impossible. A line's message names both ways to show them again: an `::actor`, or a plugin directive lowered to the `actor` record (`lower: { record: actor, fields: { character: { fromAttr: character } } }`), which stages like `::actor`.",
        spec: &["dsl 0.22.0 §12", "dsl 0.50.0 §7"],
    },
    Code {
        code: "W-TEMPLATE-DOT-PARAM",
        summary: "A beat template's `when:` or `spentBy:` header reads a member as a path segment spelled with a param (`user.bond.@who`). It works in a header, but a component body refuses that spelling; write `user.bond[@who]`, which both accept.",
        spec: &["dsl 0.28.0 §3"],
    },
    Code {
        code: "W-TEMPLATE-OVERRIDE",
        summary: "A `<beat use=…>` writes its own `when=`, which replaces the template's `when:` whole, so the template's condition no longer gates the beat (and an argument only that condition read is unused). Write both conditions in the use's `when=`, or give the template a param to conjoin (`when: \"<condition> && (@only)\"`) and pass it instead.",
        spec: &["dsl 0.28.0 §3"],
    },
    Code {
        code: "W-TERMINAL-PERSISTENT",
        summary: "The schema's `terminal:` reads state a new run keeps (`visited(…)`, `user.*`, `app.*`, `entry.<id>.everRead`, a user-tier quest or relation), so once it holds no new run can play on. An ending that outlives runs on purpose (a roguelike's permanent ending) says so with `terminal: { when: \"<condition>\", persists: true }`, which silences the warning.",
        spec: &["dsl 0.28.0 §2", "dsl 0.29.0 §5"],
    },
    Code {
        code: "W-TEXT-BRACKET-LABEL",
        summary: r#"A `<choice>` label is wholly wrapped in `[…]`, Ink's bracket suppression. Lute shows a label exactly as written, so the brackets appear on the button; write the label without them. A leading tag followed by more text (`[Persuasion] Step closer`) is not warned."#,
        spec: &["dsl 0.28.0 §2"],
    },
    Code {
        code: "W-TEXT-COMMENT-LIKE",
        summary: "Line text or a choice label holds a ` // …` comment or ends in an Ink `#tag`. Text after `: ` is literal, so the player sees it; a comment is `// …` on a line of its own, and Lute has no line tags.",
        spec: &["dsl 0.28.0 §2"],
    },
    Code {
        code: "W-TEXT-GLUE",
        summary: "Line text or a choice label holds Ink glue `<>`. Lute joins no lines and text after `: ` is literal, so the player sees `<>`; write the whole sentence on one line.",
        spec: &["dsl 0.28.0 §2"],
    },
    Code {
        code: "W-TEXT-LOOKS-LIKE-REF",
        summary: r#"A content line's whole text is exactly `@<name>` for a declared def or component param, which ships as the literal string `"@<name>"` instead of being resolved."#,
        spec: &["dsl §7.6"],
    },
    Code {
        code: "W-TEXT-SINGLE-BRACE",
        summary: "Line text or a choice label holds a single-brace group that reads as another language's markup: a state path or def (`{run.oil}`), a Yarn `{$var}` or `{0}` placeholder, Ink conditional text (`{cond: text}`) or alternatives (`{~a|b}`). Single braces are always literal and a backslash does not escape them (`\\{run.oil\\}` ships its backslashes too), so braces meant to show are written as they are; interpolation is `{{run.oil}}`, and conditional text is a guarded line or a `<match>`.",
        spec: &["dsl 0.28.0 §2"],
    },
    Code {
        code: "W-TIMELINE-CLIPS",
        summary: "A `<timeline>` track has more than 12 clips, which the checker suggests splitting.",
        spec: &["dsl §11.4"],
    },
    Code {
        code: "W-TIMELINE-TOTAL",
        summary: "A `<timeline>` has more than 40 clips across all its tracks combined, which the checker suggests splitting.",
        spec: &["dsl §11.4"],
    },
    Code {
        code: "W-TIMELINE-TRACKS",
        summary: "A `<timeline>` has more than 8 tracks, which the checker suggests splitting.",
        spec: &["dsl §11.4"],
    },
    Code {
        code: "W-TRACE-MOCK-UNPRODUCIBLE",
        summary: "A supplied `--fact`/mock-YAML fact's relation is judged not producible by any authored producer, so a walk seeded with it proves nothing about reachable play.",
        spec: &["dsl 0.6.1 §4"],
    },
    Code {
        code: "W-WHEN-TEST-LITERAL",
        summary: r#"A `<when test="…">` arm is written as a CEL literal comparison that the `is=` pattern form would say more clearly and that the checker can reason about directly."#,
        spec: &["dsl 0.18.0 §3", "dsl §7.3.1"],
    },
    Code {
        code: "W-WIP",
        summary: "Under whole-project `check --wip`, a guard or objective is dead only because a relation it needs has no producer written yet (no seed, `::assert`, rule, or reserved declaration, or only a component `::assert` with an unbound `@param`); the message names the error code it is without `--wip`: `E-ARM-DEAD`, `E-BEAT-UNREACHABLE`, `E-ENTRY-UNREACHABLE`, or `E-OBJECTIVE-UNSATISFIABLE`.",
        spec: &["dsl 0.23.0 §10", "dsl 0.26.0 §2.6"],
    },
];
