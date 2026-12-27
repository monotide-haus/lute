//! `lute loc` — localization export/import and production word-count reporting.
//!
//! Three surfaces over a project's `.lute` documents. `export` and `report` are
//! read-only walks built on the SAME deterministic file walk whole-project `check`
//! uses ([`crate::find_lute_files`] — byte-sorted, symlink-deduped) and the SAME
//! syntax-layer parse the checker runs ([`lute_syntax::parse`]). Neither
//! validates: a document that fails to parse (any `Error`-severity parse
//! diagnostic — the exact guard [`lute_check::tag_document`] uses before it will
//! rewrite) is reported to stderr and SKIPPED, never crashed on.
//! `lute_syntax::parse` itself never panics (best-effort AST + diagnostics), so
//! the skip is a policy choice, not a panic guard. `import` reads back what
//! `export` wrote and touches no `.lute` file at all.
//!
//! ## Translatable units (`export`)
//! Four kinds, all walked in document order (descending into `<branch>`/`<hub>`
//! choice bodies, `<match>` arms, `<objective>`/`<on>` bodies, quest bodies,
//! lore `<entry>` bodies, lore `<beat>` bundle bodies and `<timeline>`
//! clips — mirroring `lute-check`'s own `collect_lines`):
//! - **content lines** (`@speaker: text`, dsl §7.1) — `file`, `line`, `lineId`,
//!   the stable `code` (dsl §12; `null` when the line carries no `code="…"`
//!   string attr, i.e. it has not been through `lute tag`), `speaker`, and
//!   `text`.
//! - **choice / hub labels** (dsl §7.3.1/§7.3.2) — `file`, `line`, `lineId`, the
//!   `key` `{branchOrHubId}.{choiceId}`, and the label `text`.
//! - **branch / hub prompts** (dsl 0.47.0 §3.1) — `kind: "prompt"`, `file`,
//!   `line`, `lineId` `{prefix}.{branchOrHubId}.prompt`, `key`
//!   `{branchOrHubId}.prompt` and the prompt `text`, before that branch's or
//!   hub's options.
//! - **directive texts** (0.51.0 §5.5) — `kind: "directive"`, one row per
//!   `text` attribute of a directive call, in the directive's declaration
//!   order: `file`, `line`, `lineId` `{prefix}~{tag}~{code}~{attr}` (outside
//!   the `lineId` template; `null` until the call has an authored `code`, as
//!   for a line), `code`, `key` `{tag}.{attr}` and the value as authored,
//!   `{{…}}` markers intact.
//!
//! Every row carries `sourceHash` (dsl 0.47.0 §3.2): `sha256:` of the plain
//! source text the compiler emits for the record
//! ([`lute_compile::locale::source_hash`]) — a line's text with inline markup
//! and escapes removed, an option's text, a prompt, a directive text's
//! `fields.<attr>`. `loc import` stores it in
//! the bundle and `compile --locale-bundle` reports `W-L10N-STALE` when the source
//! has changed since.
//!
//! ### `lineId` — the join that makes the round trip possible
//! `lineId` is the stable content join `lute-compile`'s addressing pass stamps
//! on every line and option record (`address.rs`), and the ONLY key
//! `compile --locale-bundle` can merge a translation back onto (`addr` is a
//! REGENERATED position, spec §4.2/§12). It is reproduced here at the SYNTAX
//! layer from exactly the same three inputs the addressing pass uses:
//! - the identity PREFIX — a scene's `{character}.{episodeId}`
//!   ([`canonical_episode_key`](lute_check::meta::canonical_episode_key), the shared implementation compile's own prefix
//!   join calls), the enclosing `<quest id>` for a quest document, or the
//!   enclosing `<entry id>` for a lore document (dsl 0.19.0 §4) — for a lore
//!   `<beat>` bundle, its canonical `<document id>.<beat id>` (dsl 0.23.0 §4);
//! - the line's authored `code` and speaker, rendered through the project's
//!   [`IdentityTemplates`](lute_manifest::project::IdentityTemplates) (dsl 0.8.0 §9) — never a hardcoded shape, so a
//!   project that retemplated `lineId` exports the ids it actually compiles;
//! - a choice/hub option's structural `{prefix}.{branchOrHubId}.{optionId}`,
//!   which the spec fixes and does NOT template.
//!
//! `lineId` is `null` exactly when it cannot be reproduced faithfully: a line
//! with no authored `code` (the addressing pass BACK-FILLS one, and that
//! back-fill is a property of the post-expansion command stream, not of the
//! source text). Run `lute tag` first and those become real ids — which is
//! exactly what the untagged-line advisory below already tells you to do, and
//! it is now true of every null row without exception.
//!
//! ### `::use` is expanded before extraction (0.10.0, #3)
//! A component has no frontmatter and therefore no `{prefix}`, so exporting
//! its lines under their own file produced rows with `lineId: null` that
//! carried a `code` — rows `lute tag` could never fix, which `loc import`
//! skipped and which `compile --locales` then reported as `W-L10N-MISSING`
//! under a caller-derived id no export contained. Adopting the language's
//! only reuse mechanism removed a line from the localization pipeline.
//!
//! The walk therefore runs [`lute_compile::normalize::normalize_document`]
//! first — the same pass `lute trace` and `lute compile` run — so a
//! component's lines are extracted once PER CALL SITE, under the caller's
//! prefix and with its `@param`s bound. The component FILE and line ride
//! along in a `source` field, so a TMS dedupes identical source text and the
//! translator still sees the string once. A `component:`-declaring file
//! contributes no rows of its own. `expand_document` is deliberately NOT run:
//! `{{…}}` interpolation is what a translator must see intact.
//!
//! The export array is sorted by (`file`, the `::use` site's byte offset in
//! the CALLER, the unit's own byte offset) so it is byte-identical across
//! runs regardless of directory-iteration order, and a whole expansion sorts
//! where its invocation sits. JSON
//! (the default) emits a stable JSON array; `--format csv` emits an RFC-4180 file
//! (header row, minimal quoting). An unknown format is refused.
//! `-o <FILE>` writes the export there; otherwise it goes to stdout. With
//! `--json` and no `-o` the array is the answer's `data`, so `--format csv`
//! needs `-o` there; with `-o` the answer names the file and counts its units.
//! When any exported content line is untagged, a single
//! `N lines untagged — run lute tag` summary is noted (advisory; never changes
//! the exit code).
//!
//! ## `import` — the reverse direction
//! [`run_import`] canonicalizes one translated export PER LOCALE into a locale
//! bundle ([`LocaleBundle`](lute_compile::locale::LocaleBundle)); see its doc comment for the accepted input shapes
//! and the `E-LOCALE-BUNDLE` rules.
//!
//! ## Word/line report (`report`)
//! Per-document and per-speaker word counts, total lines, tagged-vs-untagged
//! line counts, choice-label counts and branch/hub prompt counts (dsl 0.47.0
//! §3.1), plus project-wide totals. `--json`
//! emits a stable object; otherwise aligned human tables.
//!
//! ### Word-counting rule
//! A content line's word count is computed from its `text` by first REMOVING the
//! `{{` and `}}` interpolation delimiters (dsl §7.6) — the interior referent
//! text is kept in place — then splitting on Unicode whitespace and counting
//! each maximal run of non-whitespace characters as one word. So
//! `Hello {{@player.name}}!` counts as two words (`Hello`, `@player.name}}`→
//! `@player.name!`). Choice/hub labels are counted as units (their count), not
//! folded into the word totals. A branch/hub prompt is counted both ways: its
//! words join the document and project word totals (not any speaker's), and
//! `prompts` counts the prompts. A directive text (0.51.0 §5.5) is counted as
//! a prompt is, under `directiveTexts`, which the report shows only when
//! nonzero.

mod collect;
mod export;
mod import;
mod import_rows;
mod report;
mod units;
mod walk;

pub use export::run_export;
pub use import::{E_LOCALE_BUNDLE, run_import};
pub use report::run_report;
