//! `lute fix` migration codemod (dsl §7.1, §7.3). Byte-exact,
//! comment-preserving span rewrites over one `.lute` document:
//!
//!   1. **`:line[speaker]{…}: text` → `@speaker{…}: text`** — the removed 0.0.1
//!      bracket content-line form. The parser REJECTS `:line[` with an
//!      `E-UNCLASSIFIED` diagnostic and recovers by DROPPING the line node, so
//!      there is no AST node to drive the rewrite from. Instead the parser
//!      attaches a `migrate`-kind `Fixit` (a `TextEdit` replacing the
//!      `:line[speaker]` span with `@speaker` — the CURRENT 0.2.2 sigil,
//!      foundation C1) to that diagnostic; phase 1 applies those fix-its.
//!   2. **`<choice>`/`<hub>`-choice `as="…"` → `into="…"`** — the persist-target
//!      attr rename. `as="…"` on a choice PARSES cleanly (a generic attr; its
//!      persist meaning is a CHECK-stage concern), so once phase 1 has removed
//!      the `:line[` parse errors the document parses clean and phase 2 walks the
//!      AST's `<choice>`/`<hub>` choices for an `as` key and rewrites it to
//!      `into`. **`as` on a CONTENT LINE stays** — it is a display-label override
//!      (dsl §7.1), never a persist target, so `Line.attrs` are never touched.
//!   3. **any OTHER content-line leading `:` sigil → `@`** (dsl 0.2.2 §7.1,
//!      Task C3 foundation, now that the 0.3.0 grammar break — C1 — has
//!      landed and `@` is the only legal content-line sigil) — the parser
//!      attaches the SAME kind of single-byte `migrate` `Fixit` as rule 1 to
//!      every `:`-led content line's `E-UNCLASSIFIED` diagnostic (regardless
//!      of what follows: missing second `:`, malformed attrs, …), so PHASE 1
//!      now migrates every sigil in one pass, same as rule 1. The phase-2
//!      AST walk below (over `Line` nodes with a leading `:` byte) is kept as
//!      a defensive no-op — by construction phase 1 already rewrote every
//!      `:`-led line, so phase 2's re-parse never sees one — rather than
//!      deleted, since it costs nothing and guards against a future gap in
//!      the parser's fix-it coverage.
//!   4. **`<choice>`/`<hub>`-choice `persist="run"` → deleted** (dsl 0.6.0
//!      §2.3) when the choice ALSO carries `into=` (or the `as=` rule 2
//!      renames to it in the same pass). Under 0.6.0 `into=` alone
//!      records the run fact, so deleting a `persist="run"` from an
//!      `into=`-carrying choice is meaning-preserving in BOTH directions (the
//!      pair recorded before; the bare `into=` records now) — clearing the D16
//!      bar for an automatic, unprompted `"migrate"` codemod, unlike 0.4.0's
//!      retired `"refactor"` remedies. A `persist=` with any other value, or
//!      without `into=`, was already an error and stays MANUAL (the checker's
//!      `E-PERSIST-REMOVED` still offers the deletion; `lute fix` applies it
//!      only in this provable shape). Runs in phase 2's AST walk beside the
//!      `as`→`into` rule; comment-preserving and idempotent (the deletion
//!      removes the only `persist=` key, so a re-run never re-fires).
//!   5. **shot-heading `## Shot N.`/`## Scene N.` prefix strip** (dsl 0.6.0
//!      §3.4) — the pre-0.6.0 `## Shot|Scene <int>.` heading grammar is gone
//!      (§3.1: a heading is free text now), so a legacy `## Shot 3. The Alley`
//!      would otherwise leak the grammar prefix into the free-text title. When
//!      a title FOLLOWS the `Shot|Scene <int>.` prefix, strip the prefix (and
//!      its separating whitespace) → `## The Alley`. A BARE `## Shot 3.` /
//!      `## Scene 3.` (no trailing title) is LEFT UNTOUCHED — stripping would
//!      leave an empty heading, and the bare form is itself a valid free
//!      title. Byte-exact, comment-preserving, idempotent (a stripped title no
//!      longer matches the prefix shape).
//!   6. **`<when test="$ == 'gold'">` → `<when is="gold">`** (dsl 0.18.0 §3)
//!      — a `<match>` arm without `is=` whose `test` only compares `$` to
//!      literals (`$ == L`, `$ in […]`, `$ >= N`, `$ <= N`, `$ >= A && $ <=
//!      B`, see [`crate::when_test_literal`]) rewrites its whole `test="…"`
//!      attribute to the equivalent `is="…"` pattern. Meaning-preserving (the
//!      arm lowers to the identical guard) and only emitted when the pattern
//!      classifies back to exactly the tested literals, so it runs
//!      unprompted. Reads the SAME [`crate::when_test_literal`] rewrite list
//!      the checker's `W-WHEN-TEST-LITERAL` fixit does, so the two are
//!      byte-identical. Idempotent: a rewritten arm carries `is=`, which the
//!      rule never touches.
//!   7. **renamed directive tags** (dsl 0.37.0 §7.1): `::auto` → `::actor`,
//!      `::cut` → `::cg`, `::next` → `::jump`, `::mark` → `::label`.
//!   8. **renamed directive attributes** (§7.1–2): `::label{id}` → `name`,
//!      `::music{action}` → `playback`, `::video{action}`/`::cg{action}` →
//!      `display` — also under a directive's old tag in the same pass —
//!      only where [`crate::renames::renamed_attr`] says the key is the old
//!      spelling: a key the document's snapshot admits on the directive (a
//!      stamp of the active profile) is kept, and with no resolved snapshot
//!      every such site is kept ([`FixResult::kept`], spec 0.53.0 §4.2).
//!   9. **renamed tag attributes** (§7.3): `<choice label>` → `text`,
//!      `<match on>` → `subject`.
//!  10. **content-line `id="x"`** (§7.4) → a `::label{name="x"}` line
//!      inserted immediately before the line, and the attribute removed.
//!  11. **`snake_case` author keys** (§7 item 6) → lowerCamelCase, on
//!      attribute and tag-attribute keys and top-level frontmatter keys, the
//!      keys `E-AUTHOR-CASE` names. Only when no other key of the same head
//!      (or of the frontmatter) spells the same target. A component `::use`
//!      is left alone: its keys are the component's parameter names. So is a
//!      key the document's snapshot declares, and every key when no snapshot
//!      resolved: the declaration has to change first.
//!
//!   Rules 7–10 read [`crate::renames`]' tables, the same ones the checker's
//!   `E-RENAMED-*` diagnostics use. Lossy forms — camera numerics, `::cg{full}`,
//!   `::music{track}`, `::sfx{name}` — are diagnosed, never guessed.
//!
//! [`FixRule`] names every migration `lute fix` applies, these and the CLI's
//! text migrations, with the edits per rule in [`FixResult::rules`]:
//! `line-sigil` (rules 1, 3), `choice-into` (2), `choice-persist` (4),
//! `shot-heading` (5), `when-is` (6), `delivery`, `renamed-tag` (7),
//! `renamed-attr` (8), `renamed-tag-attr` (9), `line-id-label` (10),
//! `author-case` (11), and the CLI's `cel-0.32`, `domain-rename`, `lute-version`, `bindings-version` and
//! `volume`.
//!
//! Mirrors `tag.rs`'s splice discipline: collect target `(start, end,
//! replacement)` spans, then splice back-to-front (descending `byte_start`) so
//! earlier offsets stay valid. Spans are ORIGINAL-source offsets and
//! comment-blanking is length-preserving (parser SPAN-FIDELITY contract), so a
//! byte offset maps 1:1 onto the original text.

use lute_core_span::Severity;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_syntax::ast::{Arm, AttrValue, Choice, ClipNode, Directive, Document, Line, Match, Node};
use lute_syntax::parse;

/// One migration `lute fix` applies (spec 0.53.0 §4.3). The variants are in
/// report order: [`fix_document`]'s `.lute` rules, then the CLI's text
/// migrations (`lute_cli::rewrite`), which count their edits here too so one
/// enum lists every migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FixRule {
    /// Rules 1 and 3: `:line[speaker]` and every `:`-led content line → `@`.
    LineSigil,
    /// Rule 2: `<choice as>` → `into`.
    ChoiceInto,
    /// Rule 4: `persist="run"` deleted beside `into`.
    ChoicePersist,
    /// Rule 5: the `## Shot N.` / `## Scene N.` heading prefix.
    ShotHeading,
    /// Rule 6: `<when test="$ == L">` → `is`.
    WhenIs,
    /// The content-line `delivery=` attribute → a flag.
    Delivery,
    /// Rule 7: the 0.37 directive tags.
    RenamedTag,
    /// Rule 8: the 0.37 directive attributes.
    RenamedAttr,
    /// Rule 9: `<choice label>` → `text`, `<match on>` → `subject`.
    RenamedTagAttr,
    /// Rule 10: a content line's `id=` → a preceding `::label{name}`.
    LineIdLabel,
    /// Rule 11: a `snake_case` author key → lowerCamelCase.
    AuthorCase,
    /// The 0.31 fact-query and presence calls → standard CEL 0.32.
    Cel032,
    /// The 0.41 domain renames in project, schema and plugin YAML.
    DomainRename,
    /// `luteVersion` stamps older than the toolchain.
    LuteVersion,
    /// A `player.bindings.yaml` `bindingsVersion` older than the toolchain.
    BindingsVersion,
    /// The 0.42 `volume` members `down`/`up` → `quiet`/`loud`.
    Volume,
}

impl FixRule {
    /// Every rule, in report order.
    pub const ALL: [FixRule; 16] = [
        FixRule::LineSigil,
        FixRule::ChoiceInto,
        FixRule::ChoicePersist,
        FixRule::ShotHeading,
        FixRule::WhenIs,
        FixRule::Delivery,
        FixRule::RenamedTag,
        FixRule::RenamedAttr,
        FixRule::RenamedTagAttr,
        FixRule::LineIdLabel,
        FixRule::AuthorCase,
        FixRule::Cel032,
        FixRule::DomainRename,
        FixRule::LuteVersion,
        FixRule::BindingsVersion,
        FixRule::Volume,
    ];

    /// The stable kebab-case id the report prints.
    pub fn id(self) -> &'static str {
        match self {
            FixRule::LineSigil => "line-sigil",
            FixRule::ChoiceInto => "choice-into",
            FixRule::ChoicePersist => "choice-persist",
            FixRule::ShotHeading => "shot-heading",
            FixRule::WhenIs => "when-is",
            FixRule::Delivery => "delivery",
            FixRule::RenamedTag => "renamed-tag",
            FixRule::RenamedAttr => "renamed-attr",
            FixRule::RenamedTagAttr => "renamed-tag-attr",
            FixRule::LineIdLabel => "line-id-label",
            FixRule::AuthorCase => "author-case",
            FixRule::Cel032 => "cel-0.32",
            FixRule::DomainRename => "domain-rename",
            FixRule::LuteVersion => "lute-version",
            FixRule::BindingsVersion => "bindings-version",
            FixRule::Volume => "volume",
        }
    }

    /// One line saying what the rule rewrites (`lute fix --help`).
    pub fn describe(self) -> &'static str {
        match self {
            FixRule::LineSigil => {
                "`:line[speaker]` and every `:`-led content line become `@speaker` (0.2.2)"
            }
            FixRule::ChoiceInto => "`<choice as=\"…\">` becomes `into=\"…\"` (0.1.0)",
            FixRule::ChoicePersist => {
                "`persist=\"run\"` on a `<choice>` that also has `into=` (or `as=`) is deleted (0.6.0)"
            }
            FixRule::ShotHeading => {
                "a `## Shot N.` / `## Scene N.` prefix before a heading title is stripped (0.6.0)"
            }
            FixRule::WhenIs => {
                "`<when test=\"$ == …\">` comparing `$` to literals becomes `is=\"…\"` (0.18.0)"
            }
            FixRule::Delivery => {
                "content-line `delivery=\"thought|voiceover|spoken\"` becomes `mono`, `vo` or \
                 nothing (0.2.2)"
            }
            FixRule::RenamedTag => {
                "directive tags `::auto`, `::cut`, `::next`, `::mark` become `::actor`, `::cg`, \
                 `::jump`, `::label` (0.37.0)"
            }
            FixRule::RenamedAttr => {
                "directive attributes `::music{action}` → `playback`, `::cg{action}` and \
                 `::video{action}` → `display`, `::label{id}` → `name` (0.37.0), unless the \
                 active profile declares the key as a stamp of that directive"
            }
            FixRule::RenamedTagAttr => {
                "`<choice label>` becomes `text`, `<match on>` becomes `subject` (0.37.0)"
            }
            FixRule::LineIdLabel => {
                "a content line's `id=\"x\"` moves to a `::label{name=\"x\"}` line before it \
                 (0.37.0)"
            }
            FixRule::AuthorCase => {
                "a `snake_case` attribute or frontmatter key becomes lowerCamelCase when no \
                 other key spells that name and no plugin declares the key (0.37.0)"
            }
            FixRule::Cel032 => {
                "0.31 fact-query and presence calls (`holds`, `count`, `countDistinct`, \
                 `validAt`, `isSet`) become their standard-CEL forms (0.32.0)"
            }
            FixRule::DomainRename => "renamed domains in project, schema and plugin YAML (0.41.0)",
            FixRule::LuteVersion => {
                "an existing `luteVersion` stamp older than the toolchain is raised to it \
                 (0.41.1)"
            }
            FixRule::BindingsVersion => {
                "a `player.bindings.yaml` `bindingsVersion` older than the toolchain line is \
                 raised to it (0.47.0)"
            }
            FixRule::Volume => {
                "when the project's `volume` domain is exactly `[silent, down, normal, up, \
                 full]`, `down`/`up` become `quiet`/`loud` (0.42.0)"
            }
        }
    }
}

/// How many edits each [`FixRule`] applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuleCounts([usize; FixRule::ALL.len()]);

impl RuleCounts {
    /// Count `n` more edits of `rule`.
    pub fn add(&mut self, rule: FixRule, n: usize) {
        self.0[rule as usize] += n;
    }

    /// The edits `rule` applied.
    pub fn get(&self, rule: FixRule) -> usize {
        self.0[rule as usize]
    }

    /// Every edit.
    pub fn total(&self) -> usize {
        self.0.iter().sum()
    }

    /// The rules that applied an edit, with their counts, in report order.
    pub fn applied(&self) -> impl Iterator<Item = (FixRule, usize)> + '_ {
        FixRule::ALL
            .into_iter()
            .map(|rule| (rule, self.get(rule)))
            .filter(|(_, n)| *n > 0)
    }
}

/// Why `lute fix` kept a site a rule would otherwise rewrite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptReason {
    /// The document's snapshot admits the key on the directive: a stamp of
    /// the active profile, not the 0.37 spelling.
    Stamp,
    /// The document's capability snapshot did not resolve, so a stamp cannot
    /// be told from the 0.37 spelling.
    Unresolved,
}

impl KeptReason {
    /// The report's spelling: `stamp` or `unresolved`.
    pub fn id(self) -> &'static str {
        match self {
            KeptReason::Stamp => "stamp",
            KeptReason::Unresolved => "unresolved",
        }
    }
}

/// A site rule `renamed-attr` did not rewrite because of the snapshot
/// (spec 0.53.0 §4.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixKept {
    /// 1-based line of the attribute key.
    pub line: u32,
    /// 1-based character column of the attribute key.
    pub column: u32,
    pub rule: FixRule,
    pub reason: KeptReason,
    /// The directive's current tag (the new one under an old tag).
    pub tag: String,
    /// The key as written.
    pub key: String,
    /// The key's 0.37 name.
    pub renamed: &'static str,
}

impl FixKept {
    /// The kept line `lute fix` prints after `<path>:`: `9:31: kept
    /// `action` on `::cg` — …`.
    pub fn message(&self) -> String {
        let why = match self.reason {
            KeptReason::Stamp => format!(
                "the active profile declares it as a stamp attribute; the 0.37 rename to `{}` \
                 does not apply",
                self.renamed
            ),
            KeptReason::Unresolved => "the document's capability snapshot did not resolve, so \
                                       `lute fix` cannot tell a stamp from the 0.37 spelling; \
                                       run `lute check` and fix the project first"
                .to_string(),
        };
        format!(
            "{}:{}: kept `{}` on `::{}` — {why}",
            self.line, self.column, self.key, self.tag
        )
    }
}

/// The result of a migration pass: the (possibly rewritten) document text,
/// how many span edits were applied across both phases, per rule, and the
/// sites kept because of the snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct FixResult {
    pub text: String,
    /// Every edit: `rules.total()`.
    pub changed: usize,
    pub rules: RuleCounts,
    pub kept: Vec<FixKept>,
}

/// The phase-2 edits and their rules.
#[derive(Default)]
struct Edits {
    spans: Vec<(usize, usize, String)>,
    rules: RuleCounts,
}

impl Edits {
    fn push(&mut self, rule: FixRule, edit: (usize, usize, String)) {
        self.spans.push(edit);
        self.rules.add(rule, 1);
    }

    fn extend(&mut self, rule: FixRule, edits: Vec<(usize, usize, String)>) {
        self.rules.add(rule, edits.len());
        self.spans.extend(edits);
    }
}

/// Migrate a 0.0.1-shaped document toward 0.2.2-readiness in place (see
/// module docs). Idempotent, deterministic, total: an already-migrated
/// document (or one whose phase-1 output still fails to parse) is returned
/// with `changed: 0` / phase-1-only.
///
/// `snapshot` is the document's resolved capability snapshot, `None` when it
/// did not resolve: rule 8 renames only where [`crate::renames::renamed_attr`]
/// says so, and with `None` renames nothing — every site it would rewrite is
/// [`FixResult::kept`] (spec 0.53.0 §4.2). Rule 11 renames no key it declares,
/// and with `None` renames nothing. Every other rule ignores it.
pub fn fix_document(text: &str, snapshot: Option<&CapabilitySnapshot>) -> FixResult {
    // -- phase 1: apply the parser's `migrate` fix-its (back-to-front) — the
    // `:line[speaker]` bracket form (rule 1) AND any other `:`-led content
    // line's sigil (rule 3) both attach one here, so phase 1 migrates every
    // sigil in the document, not just the legacy bracket form --
    let (_doc, diags) = parse(text);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for d in &diags {
        for fx in &d.fixits {
            if fx.kind == "migrate" {
                for te in &fx.edit {
                    edits.push((te.span.byte_start, te.span.byte_end, te.new_text.clone()));
                }
            }
        }
    }
    let mut rules = RuleCounts::default();
    rules.add(FixRule::LineSigil, edits.len());
    let text1 = splice(text, edits);

    // -- phase 2: re-parse; if clean, rewrite choice/hub `as` keys to `into`.
    // The leading-`:` sigil walk below (rule 3) is a defensive no-op here —
    // phase 1 already rewrote every `:`-led line via its own `migrate`
    // fix-it (see module docs) — kept in case a future parser change adds a
    // `:`-led shape phase 1 doesn't cover.
    let (doc2, diags2) = parse(&text1);
    // A remaining parse error means phase 1 didn't fully migrate (or the doc had
    // an unrelated structural error): skip phase 2, return the phase-1 text.
    if diags2.iter().any(|d| d.severity == Severity::Error) {
        return FixResult {
            text: text1,
            changed: rules.total(),
            rules,
            kept: Vec::new(),
        };
    }

    let mut choices: Vec<&Choice> = Vec::new();
    for shot in &doc2.sections {
        collect_choices(&shot.body, &mut choices);
    }
    // Quest bodies (dsl 0.2.0 §6.7) can nest `<branch>`/`<choice as=>` too —
    // migrate them like scene bodies (mirrors the doc.quests traversal every
    // other 0.2.0 walker uses).
    for quest in &doc2.quests {
        collect_choices(&quest.body, &mut choices);
    }
    // Entry bodies (dsl 0.19.0 §4) take the same migrations — a `<choice>`
    // there is an admission error, but its sigil/`as` rewrite still applies.
    for entry in &doc2.entries {
        collect_choices(&entry.body, &mut choices);
    }
    // Lore `<beat>` bundle bodies (dsl 0.23.0 §4) are scene shot bodies and
    // take every scene-body migration.
    for beat in &doc2.beats {
        collect_choices(&beat.body, &mut choices);
    }
    let mut lines: Vec<&Line> = Vec::new();
    for shot in &doc2.sections {
        collect_lines(&shot.body, &mut lines);
    }
    for quest in &doc2.quests {
        collect_lines(&quest.body, &mut lines);
    }
    for entry in &doc2.entries {
        collect_lines(&entry.body, &mut lines);
    }
    for beat in &doc2.beats {
        collect_lines(&beat.body, &mut lines);
    }

    let mut edits2 = Edits::default();
    for c in &choices {
        if let Some(a) = c.attrs.iter().find(|a| a.key == "as") {
            // Rewrite only the KEY span (`as`), preserving the value. `Attr.span`
            // starts at the key's first byte (`scan_attrs` builds it as
            // `span(key_start, ..)`), so the key occupies `[byte_start,
            // byte_start + key.len())`.
            let start = a.span.byte_start;
            edits2.push(
                FixRule::ChoiceInto,
                (start, start + a.key.len(), "into".to_string()),
            );
        }
    }
    let bytes1 = text1.as_bytes();
    for l in &lines {
        // `Line.span.byte_start` is the offset of the leading sigil
        // (`parse_line` sets `span = self.span(cstart, line_end)` where
        // `cstart` is the sigil byte itself, dsl §7.1) — a single-byte
        // replace. Always a no-op in practice (see the phase-2 comment
        // above): phase 1's `migrate` fix-its already rewrote every `:`-led
        // line, so every `Line` reaching here already starts `@`.
        let start = l.span.byte_start;
        if bytes1.get(start) == Some(&b':') {
            edits2.push(FixRule::LineSigil, (start, start + 1, "@".to_string()));
        }
    }

    // -- `<choice>`/`<hub>`-choice `persist="run"` → deleted (dsl 0.6.0 §2.3),
    // when the choice ALSO carries `into=`. Under 0.6.0 `into=` alone records,
    // so deleting a `persist="run"` from an `into=`-carrying choice is
    // meaning-preserving in BOTH directions — it clears the D16 bar for an
    // automatic `"migrate"` codemod (unlike 0.4.0's retired `"refactor"`
    // remedies). A `persist=` with any other value, or without `into=`, was
    // already an error and stays MANUAL (E-PERSIST-REMOVED offers the deletion;
    // `lute fix` applies it only in this provable shape). Reuses
    // `widen_removed_attr` so the LSP fixit and `lute fix` agree byte-for-byte.
    // Idempotent: the deletion removes the only `persist=` key, so a re-run
    // never re-fires.
    for c in &choices {
        // `as=` counts: rule 2 makes it `into=` in this same pass.
        if !c.attrs.iter().any(|a| a.key == "into" || a.key == "as") {
            continue;
        }
        if let Some(p) = c.attrs.iter().find(|a| a.key == "persist") {
            if matches!(&p.value, AttrValue::Str(s) if s == "run") {
                let (start, end) = widen_removed_attr(bytes1, p.span.byte_start, p.span.byte_end);
                edits2.push(FixRule::ChoicePersist, (start, end, String::new()));
            }
        }
    }

    // -- shot-heading `Shot N.`/`Scene N.` prefix strip (dsl 0.6.0 §3.4): the
    // pre-0.6.0 `## Shot|Scene <int>.` grammar is gone (§3.1 — a heading is
    // free text now), so a legacy `## Shot 3. The Alley` leaks the grammar
    // prefix into the free-text title. Strip `Shot|Scene <int>. ` when a title
    // FOLLOWS it, leaving `## The Alley`; a BARE `## Shot 3.`/`## Scene 3.` (no
    // trailing title) is LEFT UNTOUCHED — stripping would empty the heading,
    // and the bare form is a valid free title. `Shot.span.byte_start` is the
    // heading line's leading `#`. Byte-exact, comment-preserving, idempotent
    // (a stripped title no longer matches the prefix shape).
    for shot in &doc2.sections {
        if let Some((start, end)) = shot_prefix_delete(bytes1, shot.span.byte_start) {
            edits2.push(FixRule::ShotHeading, (start, end, String::new()));
        }
    }

    // -- `delivery="…"` → bare flag (dsl 0.2.2 §7.1, Task D3 foundation):
    // runs in this SAME edits2/text1 pass as the sigil + `as`→`into` rules
    // above. `delivery="thought"`/`"voiceover"` rewrite to the bare
    // `{mono}`/`{vo}` flags; `delivery="spoken"` is dropped outright (spoken
    // is the 0.2.2 default, no flag needed) — if it was the line's only
    // attr the now-empty `{…}` is dropped too (a brace-less
    // `@speaker: text` line parses fine per `parse_line` above), otherwise
    // just the attr plus one adjacent whitespace separator is removed so
    // the remaining attrs stay single-space-clean. Idempotent: a bare
    // `{mono}`/`{vo}` flag has no `delivery` key, so it never matches. A
    // `delivery=` attr span sits strictly inside `{…}`, well past the
    // leading sigil byte the rule above targets, so the two rules never
    // overlap.
    for l in &lines {
        for a in &l.attrs {
            if a.key != "delivery" {
                continue;
            }
            let AttrValue::Str(v) = &a.value else {
                continue;
            };
            let start = a.span.byte_start;
            let end = a.span.byte_end;
            match v.as_str() {
                "thought" => edits2.push(FixRule::Delivery, (start, end, "mono".to_string())),
                "voiceover" => edits2.push(FixRule::Delivery, (start, end, "vo".to_string())),
                "spoken" => {
                    if l.attrs.len() == 1 {
                        match find_enclosing_braces(
                            bytes1,
                            l.span.byte_start,
                            l.text_span.byte_start,
                            start,
                            end,
                        ) {
                            Some((bs, be)) => {
                                edits2.push(FixRule::Delivery, (bs, be, String::new()));
                            }
                            None => edits2.push(FixRule::Delivery, (start, end, String::new())),
                        }
                    } else {
                        let (ws, we) = widen_removed_attr(bytes1, start, end);
                        edits2.push(FixRule::Delivery, (ws, we, String::new()));
                    }
                }
                _ => {}
            }
        }
    }

    // -- `<when test="$ == L">` → `<when is="L">` (dsl 0.18.0 §3, rule 6):
    // every match arm (scene + quest bodies, nested anywhere) whose `test` is a
    // pure literal comparison of `$`. The `test="…"` attribute sits inside a
    // `<when …>` open tag, disjoint from every choice/line/heading span above.
    for rw in crate::when_test_literal::when_test_rewrites(&doc2, &text1) {
        let new_text = rw.new_text();
        edits2.push(FixRule::WhenIs, (rw.start, rw.end, new_text));
    }

    // -- dsl 0.37.0 §7 renames (rules 7–10): directive tags and attrs, the
    // `<choice label>`/`<match on>` keys, and a content line's `id=` moved
    // to a preceding `::label{name}`. Each rewrites only a KEY or TAG span
    // (or inserts a whole line), so values and comments stay byte-exact; a
    // rewritten construct no longer carries the old spelling, so a re-run
    // never re-fires.
    let bodies: Vec<&[Node]> = doc2
        .sections
        .iter()
        .map(|s| s.body.as_slice())
        .chain(doc2.quests.iter().map(|q| q.body.as_slice()))
        .chain(doc2.entries.iter().map(|e| e.body.as_slice()))
        .chain(doc2.beats.iter().map(|b| b.body.as_slice()))
        .collect();
    let mut directives: Vec<&Directive> = Vec::new();
    let mut matches: Vec<&Match> = Vec::new();
    for body in &bodies {
        collect_directives(body, &mut directives, &mut matches);
    }
    let mut kept = Vec::new();
    for d in &directives {
        directive_renames(bytes1, d, snapshot, &mut edits2, &mut kept);
    }
    for c in &choices {
        if let Some(edit) = rename_key(&c.attrs, "label", "text") {
            edits2.push(FixRule::RenamedTagAttr, edit);
        }
    }
    for m in &matches {
        if let Some(edit) = rename_key(&m.attrs, "on", "subject") {
            edits2.push(FixRule::RenamedTagAttr, edit);
        }
    }
    for l in &lines {
        edits2.extend(FixRule::LineIdLabel, line_id_to_label(bytes1, l));
    }
    if let Some(snapshot) = snapshot {
        edits2.extend(
            FixRule::AuthorCase,
            author_case_edits(&text1, &doc2, snapshot),
        );
    }
    for rule in FixRule::ALL {
        rules.add(rule, edits2.rules.get(rule));
    }
    let text2 = splice(&text1, edits2.spans);

    FixResult {
        text: text2,
        changed: rules.total(),
        rules,
        kept,
    }
}

/// Apply `(start, end, replacement)` span edits to `text`, splicing back-to-front
/// (descending `start`) so earlier offsets remain valid. Empty `edits` returns
/// `text` verbatim (byte-identical, no allocation churn beyond the owned copy).
fn splice(text: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    if edits.is_empty() {
        return text.to_string();
    }
    edits.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    let mut out = text.to_string();
    for (start, end, replacement) in &edits {
        out.replace_range(*start..*end, replacement);
    }
    out
}

/// Collect every `<choice>` (branch choices + hub choices) in document order,
/// recursing into choice bodies and match-arm bodies (mirrors
/// `tag.rs::collect_lines`, but collects CHOICES). Never descends into
/// `Line`/`Directive`/`Set`/`Timeline` — a choice never nests there.
fn collect_choices<'a>(nodes: &'a [Node], out: &mut Vec<&'a Choice>) {
    for node in nodes {
        match node {
            Node::Branch(b) => {
                for choice in &b.choices {
                    out.push(choice);
                    collect_choices(&choice.body, out);
                }
            }
            Node::Hub(h) => {
                for choice in &h.choices {
                    out.push(choice);
                    collect_choices(&choice.body, out);
                }
                if let Some(r) = &h.on_return {
                    collect_choices(&r.body, out);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            collect_choices(body, out);
                        }
                    }
                }
            }
            Node::On(o) => collect_choices(&o.body, out),
            Node::Objective(o) => collect_choices(&o.body, out),
            Node::Line(_) | Node::Directive(_) | Node::Set(_) | Node::Timeline(_) => {}
            Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// Rule 7–8 (dsl 0.37.0 §7.1–2): a renamed directive tag (`::auto` →
/// `::actor`, …) and its renamed attribute keys (`::music{action}` →
/// `playback`, `::cut{action}` → `::cg{display}`, `::mark{id}` →
/// `::label{name}`), read from the checker's own [`crate::renames`] tables.
/// A key is rewritten only when the new key is not already written, so the
/// result never carries a duplicate attribute, and only where
/// [`crate::renames::renamed_attr`] judges it the old spelling on the
/// (new) tag's surface; a site the snapshot keeps is pushed to `kept`.
fn directive_renames(
    bytes: &[u8],
    d: &Directive,
    snapshot: Option<&CapabilitySnapshot>,
    edits: &mut Edits,
    kept: &mut Vec<FixKept>,
) {
    let new_tag = crate::renames::renamed_directive(&d.tag);
    if let Some(new_tag) = new_tag {
        let sigil = format!("::{}", d.tag);
        let start = d.span.byte_start;
        if bytes[start..].starts_with(sigil.as_bytes()) {
            edits.push(
                FixRule::RenamedTag,
                (start + 2, start + sigil.len(), new_tag.to_string()),
            );
        }
    }
    let tag = new_tag.unwrap_or(&d.tag);
    for a in &d.attrs {
        let Some(renamed) = crate::renames::renamed_key(tag, &a.key) else {
            continue;
        };
        let Some(edit) = rename_key(&d.attrs, &a.key, renamed) else {
            continue;
        };
        let reason = match snapshot {
            None => KeptReason::Unresolved,
            Some(snapshot) if crate::renames::renamed_attr(tag, &a.key, snapshot).is_some() => {
                edits.push(FixRule::RenamedAttr, edit);
                continue;
            }
            Some(_) => KeptReason::Stamp,
        };
        kept.push(FixKept {
            line: a.span.line,
            column: a.span.column,
            rule: FixRule::RenamedAttr,
            reason,
            tag: tag.to_string(),
            key: a.key.clone(),
            renamed,
        });
    }
}

/// The key-span edit renaming attribute `old` to `new` in `attrs`, unless
/// `new` is already written (rule 9: `<choice label>` → `text`,
/// `<match on>` → `subject`). `Attr.span` starts at the key's first byte.
fn rename_key(
    attrs: &[lute_syntax::ast::Attr],
    old: &str,
    new: &str,
) -> Option<(usize, usize, String)> {
    if attrs.iter().any(|a| a.key == new) {
        return None;
    }
    let a = attrs.iter().find(|a| a.key == old)?;
    let start = a.span.byte_start;
    Some((start, start + old.len(), new.to_string()))
}

/// Rule 11 (dsl 0.37.0 §7 item 6): each `snake_case` author key of `doc`
/// whose lowerCamelCase spelling no other key of its head, or of the
/// frontmatter, also reaches. A key `snapshot` declares as written stays: the
/// new spelling would name nothing.
fn author_case_edits(
    text: &str,
    doc: &Document,
    snapshot: &CapabilitySnapshot,
) -> Vec<(usize, usize, String)> {
    let mut edits = Vec::new();
    crate::check::for_each_head(doc, &mut |span, attrs, _| {
        if !attrs.iter().any(|a| a.key.contains('_'))
            || text[span.byte_start..].starts_with("::use{")
        {
            return;
        }
        // Every key as written, the ones the parser lifted into typed
        // fields included.
        let written = lute_syntax::authored_attrs(text, span);
        // A template `<beat use>`'s keys are its parameter names.
        if written.iter().any(|a| a.key == "use") {
            return;
        }
        let own = text[span.byte_start..]
            .strip_prefix("::")
            .and_then(|head| head.split(|c: char| c == '{' || c.is_whitespace()).next())
            .and_then(|tag| {
                snapshot.directive(crate::renames::renamed_directive(tag).unwrap_or(tag))
            });
        let reward = written
            .iter()
            .find(|a| a.key == "kind" && text[span.byte_start..].starts_with("<reward"))
            .and_then(|kind| snapshot.reward_kinds.get(kind.raw_value.trim()));
        for a in &written {
            if snapshot.stamp_attrs.contains(a.key)
                || own.is_some_and(|decl| decl.attrs.iter().any(|attr| attr.name == a.key))
                || reward.is_some_and(|decl| decl.attrs.iter().any(|attr| attr.name == a.key))
            {
                continue;
            }
            if let Some(target) = camel_target(a.key, written.iter().map(|other| other.key)) {
                edits.push((a.key_span.start, a.key_span.end, target));
            }
        }
    });
    if let Ok(yaml_serde::Value::Mapping(map)) = yaml_serde::from_str::<yaml_serde::Value>(
        crate::chapters::authored_yaml(&doc.meta.raw_yaml),
    ) {
        let keys: Vec<&str> = map.keys().filter_map(yaml_serde::Value::as_str).collect();
        let frontmatter = &text[doc.meta.span.byte_start..doc.meta.span.byte_end];
        for key in keys
            .iter()
            .filter(|key| !snapshot.frontmatter.contains_key(**key))
        {
            let Some(target) = camel_target(key, keys.iter().copied()) else {
                continue;
            };
            if let Some(at) = top_level_key(frontmatter, key) {
                let start = doc.meta.span.byte_start + at;
                edits.push((start, start + key.len(), target));
            }
        }
    }
    edits
}

/// The lowerCamelCase spelling of the `snake_case` `key`, when `keys` (which
/// holds `key` itself) reaches it exactly once.
fn camel_target<'a>(key: &str, keys: impl Iterator<Item = &'a str>) -> Option<String> {
    if !key.contains('_') {
        return None;
    }
    let target = crate::check::lower_camel(key);
    (!target.is_empty()
        && keys
            .filter(|other| crate::check::lower_camel(other) == target)
            .count()
            == 1)
        .then_some(target)
}

/// The byte offset in `block` of the unindented mapping key `key`, plain or
/// quoted.
fn top_level_key(block: &str, key: &str) -> Option<usize> {
    let mut offset = 0;
    for line in block.split_inclusive('\n') {
        let quote = line.chars().next().filter(|c| matches!(c, '"' | '\''));
        let skip = usize::from(quote.is_some());
        if let Some(rest) = line[skip..].strip_prefix(key) {
            let rest = quote.map_or(Some(rest), |q| rest.strip_prefix(q));
            if rest.is_some_and(|r| r.trim_start().starts_with(':')) {
                return Some(offset + skip);
            }
        }
        offset += line.len();
    }
    None
}

/// Rule 10 (dsl 0.37.0 §7.4): a content line's `id="x"` becomes a
/// `::label{name="x"}` on its own line immediately before the line (same
/// indentation), and the attribute is removed — with its `{…}` when it was
/// the only one written. A non-literal `id=` is left for the checker.
fn line_id_to_label(bytes: &[u8], l: &Line) -> Vec<(usize, usize, String)> {
    let Some(a) = l.attrs.iter().find(|a| a.key == "id") else {
        return Vec::new();
    };
    let AttrValue::Str(name) = &a.value else {
        return Vec::new();
    };
    let line_start = bytes[..l.span.byte_start]
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |i| i + 1);
    let indent = &bytes[line_start..l.span.byte_start];
    if !indent.iter().all(|b| *b == b' ' || *b == b'\t') {
        return Vec::new();
    }
    let indent = String::from_utf8_lossy(indent);
    let (start, end) = (a.span.byte_start, a.span.byte_end);
    let removal = if l.attrs.len() == 1 && l.when.is_none() {
        find_enclosing_braces(bytes, l.span.byte_start, l.text_span.byte_start, start, end)
            .unwrap_or_else(|| widen_removed_attr(bytes, start, end))
    } else {
        widen_removed_attr(bytes, start, end)
    };
    vec![
        (
            line_start,
            line_start,
            format!(
                "{indent}::{}{{{}=\"{name}\"}}\n",
                lute_manifest::core::LABEL_DIRECTIVE,
                lute_manifest::core::LABEL_NAME_ATTR
            ),
        ),
        (removal.0, removal.1, String::new()),
    ]
}

/// Every directive (timeline clips included) and every `<match>` in
/// document order, at any depth.
fn collect_directives<'a>(
    nodes: &'a [Node],
    out: &mut Vec<&'a Directive>,
    matches: &mut Vec<&'a Match>,
) {
    for node in nodes {
        match node {
            Node::Directive(d) => out.push(d),
            Node::Timeline(t) => {
                for clip in t.tracks.iter().flat_map(|tr| &tr.clips) {
                    if let ClipNode::Directive(d) = &clip.node {
                        out.push(d);
                    }
                }
            }
            Node::Branch(b) => {
                for c in &b.choices {
                    collect_directives(&c.body, out, matches);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies() {
                    collect_directives(b, out, matches);
                }
            }
            Node::Match(m) => {
                matches.push(m);
                for arm in &m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    collect_directives(body, out, matches);
                }
            }
            Node::On(o) => collect_directives(&o.body, out, matches),
            Node::Objective(o) => collect_directives(&o.body, out, matches),
            Node::Line(_) | Node::Set(_) | Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// Collect every content `Line` in document order, recursing into branch
/// choices' bodies, hub choices' bodies, match-arm bodies, and on/objective
/// bodies (mirrors `collect_choices` above; dsl 0.2.2 §7.1, Task C3
/// foundation — a `Line` never nests inside a `Directive`/`Set`/`Timeline`).
fn collect_lines<'a>(nodes: &'a [Node], out: &mut Vec<&'a Line>) {
    for node in nodes {
        match node {
            Node::Line(l) => out.push(l),
            Node::Branch(b) => {
                for choice in &b.choices {
                    collect_lines(&choice.body, out);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies() {
                    collect_lines(b, out);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            collect_lines(body, out);
                        }
                    }
                }
            }
            Node::On(o) => collect_lines(&o.body, out),
            Node::Objective(o) => collect_lines(&o.body, out),
            Node::Directive(_) | Node::Set(_) | Node::Timeline(_) => {}
            Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// Given a `delivery=` [`Attr`](lute_syntax::ast::Attr) span `[attr_start,
/// attr_end)` that is a content line's ONLY attr, locate the enclosing
/// `{`/`}` byte pair so the codemod can drop the whole now-empty `{…}`
/// (Task D3) rather than leave stray braces behind. Only whitespace may sit
/// between the brace and the attr (that's how `scan_attrs` reaches it as the
/// sole entry), so a non-whitespace, non-brace byte aborts the scan.
/// `[scan_start, scan_end)` bounds the search to the line's own
/// speaker/attrs prefix (`Line.span.byte_start` .. `Line.text_span.byte_start`)
/// so it can never wander into the line's text or a neighboring line.
fn find_enclosing_braces(
    bytes: &[u8],
    scan_start: usize,
    scan_end: usize,
    attr_start: usize,
    attr_end: usize,
) -> Option<(usize, usize)> {
    let mut open = None;
    let mut i = attr_start;
    while i > scan_start {
        i -= 1;
        match bytes[i] {
            b'{' => {
                open = Some(i);
                break;
            }
            b' ' | b'\t' => continue,
            _ => break,
        }
    }
    let open = open?;
    let mut close = None;
    let mut j = attr_end;
    while j < scan_end {
        match bytes[j] {
            b'}' => {
                close = Some(j);
                break;
            }
            b' ' | b'\t' => j += 1,
            _ => break,
        }
    }
    let close = close?;
    Some((open, close + 1))
}

/// Widen a to-be-deleted attr's `[start, end)` span to also swallow ONE
/// adjacent whitespace separator, so dropping a first/middle attr among
/// siblings doesn't leave a stray double space and dropping the LAST attr
/// doesn't leave a stray leading space before `}` (dsl §4.5 attrs are
/// whitespace-separated). Prefers the TRAILING separator; falls back to the
/// LEADING one only when there's no trailing whitespace to take (i.e. the
/// attr was last, immediately followed by `}`/line end).
fn widen_removed_attr(bytes: &[u8], start: usize, end: usize) -> (usize, usize) {
    let mut new_end = end;
    while new_end < bytes.len() && matches!(bytes[new_end], b' ' | b'\t') {
        new_end += 1;
    }
    if new_end > end {
        return (start, new_end);
    }
    let mut new_start = start;
    while new_start > 0 && matches!(bytes[new_start - 1], b' ' | b'\t') {
        new_start -= 1;
    }
    (new_start, end)
}

/// dsl 0.6.0 §3.4: the byte range of a legacy `Shot|Scene <int>. ` grammar
/// prefix to DELETE from a free-text shot heading, when a title FOLLOWS it —
/// `## Shot 3. The Alley` → `## The Alley`. `line_start` is the heading line's
/// first byte (the leading `#`, i.e. `Shot.span.byte_start`). Returns `None`
/// for a BARE `## Shot 3.`/`## Scene 3.` (no trailing title: stripping would
/// empty the heading, and the bare form is a valid free title now) and for any
/// heading that isn't the legacy `Shot|Scene <int>.` shape. The deleted range
/// runs from the keyword's first byte through the whitespace separating the
/// period from the title, so the surviving title keeps its exact bytes.
fn shot_prefix_delete(bytes: &[u8], line_start: usize) -> Option<(usize, usize)> {
    if bytes.get(line_start..line_start + 3) != Some(b"## ".as_slice()) {
        return None;
    }
    let byte = |k: usize| bytes.get(k).copied();
    // Skip any extra whitespace between `## ` and the keyword.
    let mut i = line_start + 3;
    while matches!(byte(i), Some(b' ' | b'\t')) {
        i += 1;
    }
    let kw_start = i;
    let kw_len = if bytes.get(kw_start..kw_start + 4) == Some(b"Shot".as_slice()) {
        4
    } else if bytes.get(kw_start..kw_start + 5) == Some(b"Scene".as_slice()) {
        5
    } else {
        return None;
    };
    i = kw_start + kw_len;
    // One or more spaces, then a 1+ digit integer, then a literal `.`.
    let ws0 = i;
    while matches!(byte(i), Some(b' ' | b'\t')) {
        i += 1;
    }
    if i == ws0 {
        return None;
    }
    let dig0 = i;
    while matches!(byte(i), Some(b'0'..=b'9')) {
        i += 1;
    }
    if i == dig0 || byte(i) != Some(b'.') {
        return None;
    }
    i += 1; // consume `.`
    // Separating whitespace, then a non-empty title up to end of line.
    let ws1 = i;
    while matches!(byte(i), Some(b' ' | b'\t')) {
        i += 1;
    }
    if i == ws1 {
        return None; // bare `## Shot 3.` (no space+title after the period)
    }
    let rest_start = i;
    let mut j = rest_start;
    while !matches!(byte(j), None | Some(b'\n' | b'\r')) {
        j += 1;
    }
    let mut end = j;
    while end > rest_start && matches!(byte(end - 1), Some(b' ' | b'\t')) {
        end -= 1;
    }
    if end == rest_start {
        return None; // only trailing whitespace after the period
    }
    Some((kw_start, rest_start))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FM: &str = "---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n";

    fn wrap(body: &str) -> String {
        format!("{FM}{body}")
    }

    #[test]
    fn migrates_line_bracket_with_attrs() {
        let out = fix_document(&wrap(":line[marina]{emotion=\"x\"}: hi\n"), None);
        assert!(out.changed >= 1, "changed: {}", out.changed);
        assert!(
            out.text.contains("@marina{emotion=\"x\"}: hi"),
            "got:\n{}",
            out.text
        );
        assert!(
            !out.text.contains(":line["),
            "`:line[` must be gone:\n{}",
            out.text
        );
    }

    #[test]
    fn migrates_line_bracket_no_attrs() {
        let out = fix_document(&wrap(":line[narrator]: plain\n"), None);
        assert!(out.changed >= 1, "changed: {}", out.changed);
        assert!(out.text.contains("@narrator: plain"), "got:\n{}", out.text);
        assert!(!out.text.contains(":line["), "got:\n{}", out.text);
    }

    #[test]
    fn migrates_branch_choice_as_to_into() {
        let out = fix_document(
            &wrap(
                "<branch id=\"b\">\n<choice id=\"c\" text=\"L\" as=\"run.flag\">\n:marina: hi\n</choice>\n</branch>\n",
            ),
            None,
        );
        assert_eq!(out.changed, 2, "got:\n{}", out.text);
        assert!(
            out.text
                .contains("<choice id=\"c\" text=\"L\" into=\"run.flag\">"),
            "got:\n{}",
            out.text
        );
        assert!(
            out.text.contains("@marina: hi"),
            "nested content-line sigil not migrated, got:\n{}",
            out.text
        );
    }

    #[test]
    fn migrates_hub_choice_as_to_into() {
        let out = fix_document(
            &wrap(
                "<hub id=\"h\">\n<choice id=\"c\" text=\"L\" as=\"run.flag\">\n:marina: hi\n</choice>\n</hub>\n",
            ),
            None,
        );
        assert_eq!(out.changed, 2, "got:\n{}", out.text);
        assert!(
            out.text
                .contains("<choice id=\"c\" text=\"L\" into=\"run.flag\">"),
            "got:\n{}",
            out.text
        );
        assert!(
            out.text.contains("@marina: hi"),
            "nested content-line sigil not migrated, got:\n{}",
            out.text
        );
    }

    #[test]
    fn lute_fix_never_touches_bare_into() {
        // D16 / 0.6.0 §2.3: `lute fix`'s persist-removal rule fires ONLY on a
        // `persist="run"` + `into=` pair. A bare `into=` (no `persist=`) records
        // on its own under 0.6.0 — nothing to migrate, and no `as` attr to
        // rewrite either, so `lute fix` leaves it byte-identical (changed == 0).
        // The content line already uses the current `@` sigil.
        let src = wrap(
            "<branch id=\"b\">\n<choice id=\"help\" text=\"Help\" into=\"run.metHelpfully\">\n@marina: hi\n</choice>\n</branch>\n",
        );
        let out = fix_document(&src, None);
        assert_eq!(out.changed, 0, "got:\n{}", out.text);
        assert_eq!(
            out.text, src,
            "lute fix must leave a bare `into=` byte-identical (D16)"
        );
    }

    #[test]
    fn content_line_as_label_override_is_untouched() {
        // `:marina{as="???"}: hi` is a display-label override (dsl §7.1), NOT a
        // persist target — the `as` attr itself must survive untouched, even
        // though the line's leading sigil still migrates to `@` (dsl 0.2.2
        // §7.1, Task C3).
        let src = wrap(":marina{as=\"curt\"}: hi\n");
        let out = fix_document(&src, None);
        assert_eq!(out.changed, 1, "only the sigil migrates: {}", out.changed);
        assert!(
            out.text.contains("@marina{as=\"curt\"}: hi"),
            "label-override `as` must survive untouched, got:\n{}",
            out.text
        );
    }

    #[test]
    fn already_010_choice_only_sigil_migrates() {
        // A doc already migrated to 0.1.0 (`into=`, no `:line[`) has nothing
        // left for the `as`→`into` rule to fire on; only the new sigil
        // rewrite fires (dsl 0.2.2 §7.1, Task C3).
        let src = wrap(
            "<branch id=\"b\">\n<choice id=\"c\" text=\"L\" into=\"run.flag\">\n:speaker: hi\n</choice>\n</branch>\n",
        );
        let out = fix_document(&src, None);
        assert_eq!(out.changed, 1, "got:\n{}", out.text);
        assert!(out.text.contains("@speaker: hi"), "got:\n{}", out.text);
        assert!(
            out.text.contains("into=\"run.flag\""),
            "already-migrated choice attr must stay untouched, got:\n{}",
            out.text
        );
    }

    #[test]
    fn migrates_both_line_and_choice_as() {
        let src = wrap(
            ":line[marina]{emotion=\"x\"}: hi\n<branch id=\"b\">\n<choice id=\"c\" text=\"L\" as=\"run.flag\">\n:fixer: yo\n</choice>\n</branch>\n",
        );
        let out = fix_document(&src, None);
        // phase1 (`:line[` removal + both lines' `:`→`@`) + phase2 (`as`→`into`).
        assert_eq!(out.changed, 3, "all rules fire; got:\n{}", out.text);
        assert!(
            out.text.contains("@marina{emotion=\"x\"}: hi"),
            "got:\n{}",
            out.text
        );
        assert!(
            out.text
                .contains("<choice id=\"c\" text=\"L\" into=\"run.flag\">"),
            "got:\n{}",
            out.text
        );
        assert!(out.text.contains("@fixer: yo"), "got:\n{}", out.text);
        // Idempotent: re-running the migrated doc changes nothing.
        let again = fix_document(&out.text, None);
        assert_eq!(again.changed, 0, "second pass is a no-op");
        assert_eq!(again.text, out.text);
    }

    #[test]
    fn migrates_choice_as_inside_quest_on_and_objective_bodies() {
        // 0.2.0 merge fix: `fix_document` phase 2 must also seed from
        // `doc.quests` (not just `doc.shots`) and `collect_choices` must
        // recurse `Node::On`/`Node::Objective` bodies, so a `<branch>`/
        // `<choice as=>` nested inside EITHER a quest's `<on>` body or an
        // `<objective>` body gets migrated — pre-merge, `fix_document` only
        // walked `doc.shots`, so this quest doc would parse clean but yield
        // `changed: 0` and leave both `as=` keys untouched.
        let src = "---\nkind: quest\n---\n<quest id=\"q\">\n<on event=\"questComplete\">\n<branch id=\"b\">\n<choice id=\"c\" text=\"L\" as=\"run.x\">\n:narrator: hi\n</choice>\n</branch>\n</on>\n<objective id=\"o\" done=\"run.d\">\n<branch id=\"b2\">\n<choice id=\"c2\" text=\"M\" as=\"run.y\">\n:narrator: yo\n</choice>\n</branch>\n</objective>\n</quest>\n";
        let out = fix_document(src, None);
        assert_eq!(out.changed, 4, "got:\n{}", out.text);
        assert!(
            out.text
                .contains("<choice id=\"c\" text=\"L\" into=\"run.x\">"),
            "on-nested choice not migrated, got:\n{}",
            out.text
        );
        assert!(
            out.text
                .contains("<choice id=\"c2\" text=\"M\" into=\"run.y\">"),
            "objective-nested choice not migrated, got:\n{}",
            out.text
        );
        assert!(!out.text.contains("as=\"run.x\""), "got:\n{}", out.text);
        assert!(!out.text.contains("as=\"run.y\""), "got:\n{}", out.text);
        assert!(
            out.text.contains("@narrator: hi"),
            "on-nested line sigil not migrated, got:\n{}",
            out.text
        );
        assert!(
            out.text.contains("@narrator: yo"),
            "objective-nested line sigil not migrated, got:\n{}",
            out.text
        );
    }

    #[test]
    fn migrates_speaker_colon_to_at() {
        let out = fix_document(
            "## Shot 1.\n:marina{code=\"0010\"}: hi\n:narrator: x\n",
            None,
        );
        assert!(out.text.contains("@marina{code=\"0010\"}: hi"));
        assert!(out.text.contains("@narrator: x"));
        // idempotent
        assert_eq!(fix_document(&out.text, None).text, out.text);
    }

    #[test]
    fn migrates_delivery_attr_to_flag() {
        let out = fix_document(
            "## Shot 1.\n@x{delivery=\"thought\"}: a\n@y{delivery=\"voiceover\"}: b\n",
            None,
        );
        assert!(
            out.text.contains("{mono}") && out.text.contains("{vo}"),
            "got:\n{}",
            out.text
        );
        assert!(!out.text.contains("delivery="), "got:\n{}", out.text);
    }

    #[test]
    fn migrates_delivery_spoken_is_removed() {
        // `delivery="spoken"` is the 0.2.2 default — removed outright, no
        // flag substituted, and (being the line's only attr) the now-empty
        // `{…}` drops too so the line reads as a bare `@speaker: text`
        // (confirmed the parser accepts a brace-less content line).
        let out = fix_document("## Shot 1.\n@z{delivery=\"spoken\"}: c\n", None);
        assert!(!out.text.contains("delivery="), "got:\n{}", out.text);
        assert!(
            !out.text.contains('{') && !out.text.contains('}'),
            "empty braces must be dropped too, got:\n{}",
            out.text
        );
        assert!(out.text.contains("@z: c"), "got:\n{}", out.text);
        // still parses clean.
        let (_doc, diags) = parse(&out.text);
        assert!(
            !diags.iter().any(|d| d.severity == Severity::Error),
            "migrated output must still parse: {diags:?}"
        );
    }

    #[test]
    fn migrates_delivery_spoken_among_other_attrs_keeps_braces() {
        // `spoken` removal among sibling attrs must not orphan them or leave
        // a stray double space — only the `delivery=` attr (plus exactly one
        // adjacent separator) is dropped, whichever side it sits on.
        let out = fix_document(
            "## Shot 1.\n@z{emotion=\"x\" delivery=\"spoken\"}: c\n@w{delivery=\"spoken\" emotion=\"x\"}: d\n",
            None,
        );
        assert!(!out.text.contains("delivery="), "got:\n{}", out.text);
        assert!(
            out.text.contains("@z{emotion=\"x\"}: c"),
            "got:\n{}",
            out.text
        );
        assert!(
            out.text.contains("@w{emotion=\"x\"}: d"),
            "got:\n{}",
            out.text
        );
    }

    #[test]
    fn delivery_flag_migration_is_idempotent() {
        // Already-bare `{mono}`/`{vo}` flags (no `delivery=` key) must emit
        // no edits — the rule only ever fires on a `delivery=` attr key.
        let src = "## Shot 1.\n@x{mono}: a\n@y{vo}: b\n@z: c\n";
        let out = fix_document(src, None);
        assert_eq!(
            out.changed, 0,
            "already-bare flags must not be touched: {}",
            out.text
        );
        assert_eq!(out.text, src);
    }

    /// dsl 0.23.0 §4: a lore `<beat>` bundle body is a scene shot body, so
    /// its lines and choices take the same migrations as a shot's.
    #[test]
    fn migrates_bundle_beat_body() {
        let out = fix_document(
            "---\nid: ship.records\nkind: lore\n---\n<beat id=\"b\" on=\"talk\">\n\
         @x{delivery=\"thought\"}: a\n<branch id=\"k\">\n<choice id=\"c\" text=\"L\" as=\"run.x\">\n\
         @y: b\n</choice>\n</branch>\n</beat>\n",
            None,
        );
        assert_eq!(out.changed, 2, "{}", out.text);
        assert!(out.text.contains("@x{mono}: a"), "{}", out.text);
        assert!(out.text.contains("into=\"run.x\""), "{}", out.text);
    }

    #[test]
    fn migrates_choice_persist_run_with_into_deletes_persist() {
        // dsl 0.6.0 §2.3: a `persist="run"` on an `into=`-carrying choice is
        // meaning-preserving to delete (the pair recorded before; `into=`
        // records now) — `lute fix` applies the `"migrate"` deletion.
        let out = fix_document(
            &wrap(
                "<branch id=\"b\">\n<choice id=\"c\" text=\"L\" persist=\"run\" into=\"run.x\">\n@marina: hi\n</choice>\n</branch>\n",
            ),
            None,
        );
        assert_eq!(
            out.changed, 1,
            "only the persist attr is deleted; got:\n{}",
            out.text
        );
        assert!(
            out.text
                .contains("<choice id=\"c\" text=\"L\" into=\"run.x\">"),
            "persist= must splice away leaving one clean space, got:\n{}",
            out.text
        );
        assert!(!out.text.contains("persist="), "got:\n{}", out.text);
        // still parses clean, and re-running is a no-op (idempotent).
        let (_doc, diags) = parse(&out.text);
        assert!(
            !diags.iter().any(|d| d.severity == Severity::Error),
            "{diags:?}"
        );
        let again = fix_document(&out.text, None);
        assert_eq!(again.changed, 0, "second pass is a no-op");
        assert_eq!(again.text, out.text);
    }

    #[test]
    fn migrates_hub_choice_persist_run_with_into_deletes_persist() {
        let out = fix_document(
            &wrap(
                "<hub id=\"h\">\n<choice id=\"c\" text=\"L\" persist=\"run\" into=\"run.x\" exit>\n@marina: hi\n</choice>\n</hub>\n",
            ),
            None,
        );
        assert_eq!(out.changed, 1, "got:\n{}", out.text);
        assert!(
            out.text
                .contains("<choice id=\"c\" text=\"L\" into=\"run.x\" exit>"),
            "got:\n{}",
            out.text
        );
        assert!(!out.text.contains("persist="), "got:\n{}", out.text);
    }

    #[test]
    fn lute_fix_leaves_persist_without_into_manual() {
        // dsl 0.6.0 §2.3: a `persist=` with NO `into=` was already an error and
        // stays MANUAL — `lute fix` can't prove the deletion is meaning-
        // preserving, so the doc is byte-identical (the checker's
        // E-PERSIST-REMOVED still offers the fixit for a human to apply).
        let src = wrap(
            "<branch id=\"b\">\n<choice id=\"c\" text=\"L\" persist=\"run\">\n@marina: hi\n</choice>\n</branch>\n",
        );
        let out = fix_document(&src, None);
        assert_eq!(out.changed, 0, "got:\n{}", out.text);
        assert_eq!(out.text, src, "persist without into must stay manual");
    }

    #[test]
    fn lute_fix_leaves_persist_non_run_value_manual() {
        // Only the provable `persist="run"` shape is auto-migrated; a `persist=`
        // with any other value stays MANUAL even alongside `into=`.
        let src = wrap(
            "<branch id=\"b\">\n<choice id=\"c\" text=\"L\" persist=\"scene\" into=\"run.x\">\n@marina: hi\n</choice>\n</branch>\n",
        );
        let out = fix_document(&src, None);
        assert_eq!(out.changed, 0, "got:\n{}", out.text);
        assert_eq!(out.text, src, "non-run persist value must stay manual");
    }

    #[test]
    fn strips_shot_heading_prefix_when_title_follows() {
        // dsl 0.6.0 §3.4: `## Shot 3. The Alley` → `## The Alley` — the legacy
        // grammar prefix is stripped, the free-text title survives byte-exact.
        let src =
            "---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 3. The Alley\n@marina: hi\n";
        let out = fix_document(src, None);
        assert_eq!(
            out.changed, 1,
            "only the heading prefix is stripped; got:\n{}",
            out.text
        );
        assert!(out.text.contains("## The Alley\n"), "got:\n{}", out.text);
        assert!(
            !out.text.contains("Shot 3."),
            "grammar prefix must be gone; got:\n{}",
            out.text
        );
        // idempotent: the stripped title no longer matches the prefix shape.
        let again = fix_document(&out.text, None);
        assert_eq!(
            again.changed, 0,
            "second pass is a no-op; got:\n{}",
            again.text
        );
        assert_eq!(again.text, out.text);
    }

    #[test]
    fn strips_scene_heading_prefix_when_title_follows() {
        let src = "---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Scene 2. Rooftop at dusk\n@marina: hi\n";
        let out = fix_document(src, None);
        assert_eq!(out.changed, 1, "got:\n{}", out.text);
        assert!(
            out.text.contains("## Rooftop at dusk\n"),
            "got:\n{}",
            out.text
        );
        assert!(!out.text.contains("Scene 2."), "got:\n{}", out.text);
    }

    #[test]
    fn leaves_bare_shot_heading_untouched() {
        // A BARE `## Shot 3.` (no trailing title) is a valid free title now —
        // stripping would leave an empty heading, so `lute fix` leaves it be.
        let src = "---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 3.\n@marina: hi\n";
        let out = fix_document(src, None);
        assert_eq!(
            out.changed, 0,
            "bare `## Shot 3.` must be untouched; got:\n{}",
            out.text
        );
        assert_eq!(out.text, src);
    }

    #[test]
    fn leaves_bare_scene_heading_untouched() {
        let src = "---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Scene 2.\n@marina: hi\n";
        let out = fix_document(src, None);
        assert_eq!(
            out.changed, 0,
            "bare `## Scene 2.` must be untouched; got:\n{}",
            out.text
        );
        assert_eq!(out.text, src);
    }

    #[test]
    fn leaves_free_shot_heading_untouched() {
        // A heading that isn't the legacy `Shot|Scene <int>.` shape is a plain
        // free title — never touched.
        let src = "---\ncharacter: x\nseason: 1\nepisode: 1\n---\n## The Alley\n@marina: hi\n";
        let out = fix_document(src, None);
        assert_eq!(
            out.changed, 0,
            "a non-grammar free heading is untouched; got:\n{}",
            out.text
        );
        assert_eq!(out.text, src);
    }

    /// Applies `fix_document` and asserts the exact output, the edit count,
    /// and idempotence (a second run changes nothing).
    fn fixes_to(body: &str, want: &str, changed: usize) {
        let core = lute_manifest::core::load_core_snapshot();
        let out = fix_document(&wrap(body), Some(&core));
        assert_eq!(out.text, wrap(want), "got:\n{}", out.text);
        assert_eq!(out.changed, changed, "got:\n{}", out.text);
        assert_eq!(out.rules.total(), changed);
        assert!(out.kept.is_empty(), "{:?}", out.kept);
        let again = fix_document(&out.text, Some(&core));
        assert_eq!(again.changed, 0, "not idempotent:\n{}", again.text);
        assert_eq!(again.text, out.text);
    }

    #[test]
    fn renames_auto_to_actor() {
        fixes_to(
            "::auto{character=\"m\" anchor=\"left\"} // enter\n",
            "::actor{character=\"m\" anchor=\"left\"} // enter\n",
            1,
        );
    }

    #[test]
    fn renames_cut_to_cg_with_its_action() {
        fixes_to(
            "::cut{assetId=\"C\" action=\"hide\"}\n",
            "::cg{assetId=\"C\" display=\"hide\"}\n",
            2,
        );
    }

    #[test]
    fn renames_next_and_mark() {
        fixes_to(
            "::next{to=\"x\" when=\"run.a\"}\n@m: skipped\n::mark{id=\"x\"} /* here */\n@m: hi\n",
            "::jump{to=\"x\" when=\"run.a\"}\n@m: skipped\n::label{name=\"x\"} /* here */\n@m: hi\n",
            3,
        );
    }

    #[test]
    fn renames_music_and_video_action() {
        fixes_to(
            "::music{mood=\"calm\" action=\"start\"}\n::video{assetId=\"V\" action=\"show\"}\n",
            "::music{mood=\"calm\" playback=\"start\"}\n::video{assetId=\"V\" display=\"show\"}\n",
            2,
        );
    }

    #[test]
    fn renames_directives_inside_timeline_clips() {
        fixes_to(
            "<timeline duration=\"1\">\n  <track subject=\"m\">\n    ::auto{character=\"m\"}\n  \
             </track>\n</timeline>\n",
            "<timeline duration=\"1\">\n  <track subject=\"m\">\n    ::actor{character=\"m\"}\n  \
             </track>\n</timeline>\n",
            1,
        );
    }

    #[test]
    fn renames_choice_label_to_text() {
        fixes_to(
            "<branch id=\"b\">\n<choice id=\"c\" label=\"Go\">\n@m: hi\n</choice>\n</branch>\n",
            "<branch id=\"b\">\n<choice id=\"c\" text=\"Go\">\n@m: hi\n</choice>\n</branch>\n",
            1,
        );
    }

    #[test]
    fn renames_match_on_to_subject() {
        fixes_to(
            "<match on=\"run.n\">\n<when is=\"1\">\n@m: one\n</when>\n<otherwise>\n@m: other\n\
             </otherwise>\n</match>\n",
            "<match subject=\"run.n\">\n<when is=\"1\">\n@m: one\n</when>\n<otherwise>\n@m: \
             other\n</otherwise>\n</match>\n",
            1,
        );
    }

    #[test]
    fn moves_line_id_to_a_preceding_label() {
        fixes_to(
            "  @m{id=\"x\"}: hi\n",
            "  ::label{name=\"x\"}\n  @m: hi\n",
            2,
        );
        fixes_to(
            "@m{emotion=\"calm\" id=\"x\"}: hi\n",
            "::label{name=\"x\"}\n@m{emotion=\"calm\"}: hi\n",
            2,
        );
    }

    /// Lossy forms are diagnosed by the checker, never guessed.
    #[test]
    fn leaves_lossy_forms_alone() {
        let src = wrap(
            "::camera{focus=\"m\" zoom=\"1.2\"}\n::cg{assetId=\"C\" full}\n::music{track=\"t\"}\n",
        );
        let out = fix_document(&src, None);
        assert_eq!(out.changed, 0, "got:\n{}", out.text);
        assert_eq!(out.text, src);
    }
}
