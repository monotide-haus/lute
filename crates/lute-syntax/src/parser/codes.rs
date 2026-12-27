//! The parser's diagnostic codes and its nesting limit.

/// Diagnostic code: a body line matched no §4.3 rule (rule 7).
pub const E_UNCLASSIFIED: &str = "E-UNCLASSIFIED";
/// Diagnostic code: a block open (`<tag>`) had no matching `</tag>` close, so
/// the `<tag>…</tag>` bracket rule (§5) for a nesting construct (§7.3, §7.4)
/// was left open at EOF.
pub const E_UNCLOSED_TAG: &str = "E-UNCLOSED-TAG";
/// Diagnostic code: a `{` was not closed by a `}` on its line — a
/// directive's or content line's attribute list, a `::set`, a `::assert` or a
/// `::retract` (§2.3). The span is the `{`, or the `(` of an `@ref(` with no
/// `)` that took the `}`.
pub const E_UNCLOSED_BRACE: &str = "E-UNCLOSED-BRACE";
/// Diagnostic code: a quoted value was not closed on its line (§2.3). The
/// span is the opening quote. It is the one report when the same list also
/// lost its `}` or `>` to the open quote.
pub const E_UNCLOSED_QUOTE: &str = "E-UNCLOSED-QUOTE";
/// Diagnostic code: something nests deeper than [`MAX_NESTING_DEPTH`].
pub const E_NESTING_DEPTH: &str = "E-NESTING-DEPTH";
/// How deep a document may nest: block elements open at once (a `::use`
/// counts as one level, plus the blocks of its component), inline modifier
/// spans in one line, and brackets in one CEL expression. Every pass over a
/// document recurses once per level, and a stack overflow cannot be caught.
pub const MAX_NESTING_DEPTH: usize = 100;
/// Diagnostic code: non-staging content inside a `<timeline>`/`<track>` (§7.4).
pub const E_TIMELINE_CONTENT: &str = "E-TIMELINE-CONTENT";
/// Diagnostic code: a `<branch>` body held a non-`<choice>` child, or a
/// `<match>` body a non-`<when>`/`<otherwise>` child (§7.3).
pub const E_LOGIC_CONTENT: &str = "E-LOGIC-CONTENT";
/// Diagnostic code: a `/* … */` block comment ran to EOF (§4.2).
pub const E_COMMENT_UNTERMINATED: &str = "E-COMMENT-UNTERMINATED";
/// Diagnostic code: a backslash escape in a quoted `String` value was not one
/// of the four defined escapes `\"` `\\` `\n` `\t` (§4.4). `\'` is exempted
/// because a `CelString` value (indistinguishable at the parser layer) may
/// embed a CEL single-quoted string whose own `\'` escape is well-formed.
pub const E_STRING_ESCAPE: &str = "E-STRING-ESCAPE";
/// Diagnostic code: an attribute value was single-quoted (`key='…'`). The
/// attribute grammar (§4.4/§4.5) quotes values with `"` only — a `'` there is
/// not a delimiter, so without this error the quotes would silently become
/// part of the value (a `label='"Hi."'` showed `'"Hi."'`). A `"` inside a
/// value is written `\"`.
pub const E_ATTR_QUOTE: &str = "E-ATTR-QUOTE";
/// Diagnostic code: a `::set{ path … }` whose path is not followed by an
/// assignment operator (`=`, `+=`, `-=`, `*=`) — `run.clues - 1`,
/// `run.clues 2`, `run.clues == 2` (dsl 0.27.0 §2, T1-1).
pub const E_SET_SHAPE: &str = "E-SET-SHAPE";
/// Diagnostic code: a name that is not an identifier written after a `.` in a
/// state path (`run.lab-b2`) — written as a quoted index instead,
/// `run["lab-b2"]`.
pub const E_PATH_IDENT: &str = "E-PATH-IDENT";
/// Diagnostic code: a `{{` interpolation had no closing `}}` before end of line
/// (§7.6).
pub const E_INTERP_UNTERMINATED: &str = "E-INTERP-UNTERMINATED";
/// Diagnostic code (0.52.0 §3.1): a `{{…}}` marker in line text whose
/// preceding decoded literal text ends in an odd run of `{`. The IR encoding
/// has no spelling for it ([`crate::line_text::brace_before_marker`]). The
/// checker reports it too for a marker in any `{{…}}` grammar that opened on
/// a literal brace run (0.53.0 §8, [`crate::line_text::brace_opened`]).
pub const E_INTERP_BRACE: &str = "E-INTERP-BRACE";
/// Diagnostic code (dsl 0.37.0 §3.1): a body `# ` heading. It is no document
/// title; the title is frontmatter `title:`.
pub const E_INERT_TITLE: &str = "E-INERT-TITLE";
/// Diagnostic code (dsl 0.37.0 §2.2): the removed `<scene>` tag. Document
/// sections are `## ` headings.
pub const E_REMOVED_TAG: &str = "E-REMOVED-TAG";
/// Diagnostic code: an `::assert`/`::retract` payload does not parse per the
/// Appendix C fact-pattern grammar (dsl 0.3.0 §5, Appendix C / D3).
pub const E_DATALOG_PARSE: &str = "E-DATALOG-PARSE";
/// Diagnostic code: an `::assert`/`::retract` payload contains a compound/
/// function term (dsl 0.3.0 §7.1).
pub const E_DATALOG_FUNCTION: &str = "E-DATALOG-FUNCTION";
/// Diagnostic code (dsl 0.5.0 §2.1): a content-shaped line (`@speaker…`,
/// `::directive`, `<tag>`) appears before the first `## ` section heading —
/// content belongs inside a section body (`0.6.0 §3.3`). Split off the
pub const E_CONTENT_OUTSIDE_SECTION: &str = "E-CONTENT-OUTSIDE-SECTION";
/// Diagnostic code (dsl 0.5.0 §2.1): a content line uses `[…]` where
/// attribute braces `{…}` are expected (e.g. `@mira[emotion="x"]: …`,
/// `0.1 §7.1`). Split off the missing-second-colon path so the message names
/// the bracket-vs-brace mistake instead of a generic "needs a second `:`".
pub const E_CONTENT_LINE_BRACKET: &str = "E-CONTENT-LINE-BRACKET";
/// Diagnostic code (dsl 0.5.0 §2.1, §2.3): a `<tag …>` opener's `>`/`/>` was
/// not reached on the tag's own physical line (its attributes ran past the
/// newline). Lute's one-physical-line model (§2.3) is retained, not relaxed —
/// this NAMES the violation instead of a misleading [`E_UNCLOSED_TAG`] /
/// [`E_UNCLASSIFIED`] for the same root cause.
pub const E_TAG_NOT_ONE_LINE: &str = "E-TAG-NOT-ONE-LINE";
/// Diagnostic code (dsl 0.5.0 §2.1/§2.2): a body line uses the pre-0.2.2
/// leading-`:` content-line speaker sigil (`:speaker: text`, replaced by
/// `@speaker{…}: text` in 0.2.2, dsl §7.1). This is a precisely-recognized
/// deprecated shape with its own migration `Fixit` (`lute fix` applies it
/// automatically) — split off the [`E_UNCLASSIFIED`] catch-all so the code
/// itself names the (fixable) deprecation instead of the residual
/// "unrecognized line" bucket.
pub const E_LEGACY_CONTENT_SIGIL: &str = "E-LEGACY-CONTENT-SIGIL";
/// A section heading contained a malformed trailing `{#id}` suffix.
pub const E_SECTION_SUFFIX: &str = "E-SECTION-SUFFIX";
/// A content-line modifier or nested span was malformed.
pub const E_TEXT_MODIFIER: &str = "E-TEXT-MODIFIER";
/// An inline modifier body used an undefined backslash escape.
pub const E_TEXT_ESCAPE: &str = "E-TEXT-ESCAPE";
/// Diagnostic code (dsl §2.3): an element's body — and, in the worst case, its
/// matching `</tag>` close — was written on the opener's own physical line
/// (`<tag …>body</tag>`). That single-line form is deliberately **not**
/// supported: an element with children uses the block form, children on their
/// **own** lines. Distinct from [`E_TAG_NOT_ONE_LINE`], whose subject is the
/// OPENER (its `>`/attributes running past the newline) — here the opener is
/// impeccable and the BODY is misplaced, so reusing that code would tell the
/// author to fix something already correct. Naming it also denies the three
/// misdirecting diagnostics this shape used to cause — a missing-close claim
/// against a close that is right there, an "unexpected block" against a
/// well-formed sibling, and (worst) `E-NONEXHAUSTIVE` against a `<match>`
/// whose arms merely failed to parse.
pub const E_TAG_INLINE_BODY: &str = "E-TAG-INLINE-BODY";
