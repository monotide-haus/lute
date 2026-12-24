//! CEL parse wrapper for the Lute LSP.
//!
//! Wraps `cel-parser` 0.10.1 to parse the CEL fragment inside a `CelSlot`,
//! records the resulting AST in a [`CelArena`] (handing out a [`CelAstHandle`]),
//! and maps any parse error back into a document-relative [`Span`].
//!
//! It also provides [`scan_refs`], a DSL-level scanner for `@ref`/`$` tokens that
//! runs on the ORIGINAL source text (before token substitution) so the reported
//! names and spans reflect what the author actually wrote.
//!
//! ## cel-parser 0.10.1 limitation (T3.2 / T4.3 carry-forward)
//! On a SUCCESSFUL parse, cel-parser drops all source positions: `SourceInfo`
//! (which carries 0-based byte offsets via `offset_for(id)`) is only attached to
//! `ParseError` on the failure path, never to a successfully parsed `IdedExpr`.
//! Therefore we CANNOT recover per-node byte offsets from a successful CEL AST
//! without forking the crate — and we do not. The stored AST is used for
//! STRUCTURE only (walking Select/Ident chains); sub-expression positions come
//! from our own [`scan_refs`] or fall back to the enclosing slot span at check
//! time (T4.3).

use lute_core_span::Span;
use lute_manifest::text::cel_string_mask;
use lute_syntax::cel_ast::CelAstHandle;
use lute_syntax::parser::MAX_NESTING_DEPTH;

pub mod fill;
pub use fill::fill_document;
pub mod path;
pub mod walk;
pub use walk::{Flow, Node, walk};

/// Owns every parsed CEL AST and hands out opaque [`CelAstHandle`]s indexing into it.
#[derive(Debug, Default)]
pub struct CelArena {
    asts: Vec<cel_parser::ast::IdedExpr>,
}

impl CelArena {
    /// Resolve a handle back to its parsed AST node, if it belongs to this arena.
    pub fn get(&self, h: CelAstHandle) -> Option<&cel_parser::ast::IdedExpr> {
        self.asts.get(h.0 as usize)
    }
}

/// A CEL parse failure with a document-relative span (line/column filled at check time).
#[derive(Clone, Debug)]
pub struct CelParseError {
    pub message: String,
    pub span: Span,
    /// The fragment nests past [`MAX_NESTING_DEPTH`] and was not parsed.
    pub too_deep: bool,
}

/// The byte offset at which `raw` nests past [`MAX_NESTING_DEPTH`] levels.
/// cel-parser and every walker of its tree recurse once per level, and a stack
/// overflow cannot be caught. Brackets nest, and so does each operator, member
/// or index step applied to the result of the one before it (`1+1+1`, `a[0][0]`)
/// and each `? :`. A chain of `&&` or `||` does not: the parser balances it.
pub fn past_depth(raw: &str) -> Option<usize> {
    /// What a `,` or `:` does between a level's brackets.
    #[derive(Clone, Copy, Default)]
    enum Sep {
        /// Nothing: grouping, an index, the whole text.
        #[default]
        Nothing,
        /// A list or a call: `,` ends an item.
        Item,
        /// A map or a message, before the `:` of an entry and after it.
        Key,
        Value,
    }
    /// What the last token ends.
    #[derive(Clone, Copy, PartialEq)]
    enum Last {
        NoOperand,
        /// An identifier: a `(` after it opens a call.
        Name,
        Operand,
    }
    /// One open bracket, or the whole text.
    #[derive(Default)]
    struct Level {
        sep: Sep,
        /// A `,` that ends the item once another begins. Before a binary
        /// operator the parser closes the list there and nests on.
        comma: bool,
        /// The `?` still waiting for their `:`.
        open: usize,
        /// The height of the tallest finished list item or argument.
        items: usize,
        /// The height of the tallest finished operand of `&&`, `||` or `? :` in
        /// the item being read, and its `?` so far.
        ended: usize,
        choices: usize,
        /// The tallest term of the operand being read, and its operators.
        terms: usize,
        operators: usize,
        /// The bracket inside the term being read, and its `.a` and `[i]`.
        inner: usize,
        members: usize,
    }
    impl Level {
        fn operand(&self) -> usize {
            self.terms.max(self.inner + self.members) + self.operators
        }
        fn height(&self) -> usize {
            self.items
                .max(self.ended.max(self.operand()) + self.choices)
        }
        fn end_term(&mut self) {
            self.comma = false;
            self.terms = self.terms.max(self.inner + self.members);
            self.inner = 0;
            self.members = 0;
            self.operators += 1;
        }
        fn end_operand(&mut self) {
            self.ended = self.ended.max(self.operand());
            (self.terms, self.operators, self.inner, self.members) = (0, 0, 0, 0);
        }
        fn end_item(&mut self) {
            *self = Level {
                sep: match self.sep {
                    Sep::Value => Sep::Key,
                    sep => sep,
                },
                items: self.height(),
                ..Level::default()
            };
        }
    }
    if raw.len() <= MAX_NESTING_DEPTH {
        return None;
    }
    let text = raw.as_bytes();
    // The open brackets with the level each interrupts, and how deep those
    // levels are when they close.
    let mut outer: Vec<(u8, Level)> = Vec::new();
    let mut above = 0;
    let mut level = Level::default();
    // A separator where the grammar has none is an error: the parser may drop
    // it and nest on, so it ends nothing.
    let mut last = Last::NoOperand;
    let mut next = 0;
    while next < text.len() {
        let at = next;
        next = token_end(text, at);
        let token = &text[at..next];
        if level.comma
            && match token {
                b"in" => false,
                b"(" | b"[" | b"{" | b"-" | b"!" => true,
                [first, ..] => first.is_ascii_alphanumeric() || b"_.\"'`$".contains(first),
                [] => false,
            }
        {
            level.end_item();
        }
        let mut ends = Last::NoOperand;
        match token {
            [open @ (b'(' | b'[' | b'{')] => {
                let sep = match (open, last) {
                    (b'(', Last::Name) | (b'[', Last::NoOperand) => Sep::Item,
                    (b'{', Last::Name | Last::NoOperand) => Sep::Key,
                    _ => Sep::Nothing,
                };
                above += level.operators + level.choices + 1;
                let inside = Level {
                    sep,
                    ..Level::default()
                };
                outer.push((*open, std::mem::replace(&mut level, inside)));
            }
            [close @ (b')' | b']' | b'}')] => {
                let pair = match close {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                let Some((_, parent)) = outer.pop_if(|(open, _)| *open == pair) else {
                    continue;
                };
                let height = level.height() + 1;
                level = parent;
                above -= level.operators + level.choices + 1;
                level.inner = level.inner.max(height);
                level.members += usize::from(*close == b']');
                ends = Last::Operand;
            }
            b"," => {
                level.comma |= last != Last::NoOperand
                    && level.open == 0
                    && matches!(level.sep, Sep::Item | Sep::Value);
            }
            b":" if last != Last::NoOperand => {
                if level.open > 0 {
                    level.open -= 1;
                    level.end_operand();
                } else if matches!(level.sep, Sep::Key) {
                    level.sep = Sep::Value;
                    level.end_operand();
                }
            }
            b"&&" | b"||" if last != Last::NoOperand => level.end_operand(),
            b"?" => {
                level.end_operand();
                level.choices += 1;
                level.open += 1;
            }
            b"." => level.members += 1,
            b"+" | b"-" | b"*" | b"/" | b"%" | b"!" | b"<" | b">" | b"==" | b"!=" | b"<="
            | b">=" | b"in" => level.end_term(),
            [b'/', b'/', ..] => continue,
            [first, rest @ ..] if first.is_ascii_alphanumeric() || b"_.\"'`$".contains(first) => {
                // Not a number, a string (`r'…'`) or a keyword value.
                let name = (first.is_ascii_alphabetic() || b"_$".contains(first))
                    && !matches!(rest.last(), Some(b'"' | b'\''))
                    && !matches!(token, b"true" | b"false" | b"null");
                last = if name { Last::Name } else { Last::Operand };
                continue;
            }
            _ => continue,
        }
        last = ends;
        if above + level.height() > MAX_NESTING_DEPTH {
            return Some(at);
        }
    }
    None
}

/// The end of the token at `at`, cut as the CEL lexer cuts it: the longest
/// match, a string or comment whole, and text it rejects up to and with the
/// byte it stops at, because the parser goes on after that one.
fn token_end(text: &[u8], at: usize) -> usize {
    let second = text.get(at + 1).copied();
    let end = match text[at] {
        b'"' | b'\'' => string_end(text, at),
        b'/' if second == Some(b'/') => run_end(text, at, |c| c != b'\n'),
        b'`' => {
            run_end(text, at + 1, |c| {
                c.is_ascii_alphanumeric() || b"_.-/ ".contains(&c)
            }) + 1
        }
        b'&' | b'|' | b'=' => at + 2,
        b'!' | b'<' | b'>' if second == Some(b'=') => at + 2,
        b'.' if second.is_some_and(|c| c.is_ascii_digit()) => number_end(text, at),
        c if c.is_ascii_digit() => number_end(text, at),
        c if c.is_ascii_alphabetic() || c == b'_' => {
            let end = run_end(text, at, |c| c.is_ascii_alphanumeric() || c == b'_');
            match text[at..end].to_ascii_lowercase().as_slice() {
                b"r" | b"br" => raw_string_end(text, end).unwrap_or(end),
                _ => end,
            }
        }
        _ => at + 1,
    };
    end.min(text.len())
}

/// The end of the bytes from `at` that `keep` accepts.
fn run_end(text: &[u8], at: usize, keep: impl Fn(u8) -> bool) -> usize {
    at + text[at.min(text.len())..]
        .iter()
        .take_while(|c| keep(**c))
        .count()
}

fn number_end(text: &[u8], at: usize) -> usize {
    let digits = |from: usize| run_end(text, from, |c| c.is_ascii_digit());
    let mut end = digits(at);
    if text[at..].starts_with(b"0x") {
        let hex = run_end(text, at + 2, |c| c.is_ascii_hexdigit());
        end = if hex > at + 2 { hex } else { end };
    } else {
        if text.get(end) == Some(&b'.') && digits(end + 1) > end + 1 {
            end = digits(end + 1);
        }
        if matches!(text.get(end), Some(b'e' | b'E')) {
            let power = end + 1 + usize::from(matches!(text.get(end + 1), Some(b'+' | b'-')));
            end = if digits(power) > power {
                digits(power)
            } else {
                end
            };
        }
    }
    end + usize::from(matches!(text.get(end), Some(b'u' | b'U')))
}

fn string_end(text: &[u8], at: usize) -> usize {
    let quote = text[at];
    let triple = [quote; 3];
    if text[at..].starts_with(&triple) {
        let mut i = at + 3;
        while i < text.len() {
            if text[i..].starts_with(&triple) {
                return i + 3;
            }
            i = match text[i] {
                b'\\' => match escape_end(text, i) {
                    Ok(end) => end,
                    Err(_) => break,
                },
                _ => i + 1,
            };
        }
        // Never closed: an empty string, and another begins.
    }
    let mut i = at + 1;
    while i < text.len() {
        match text[i] {
            b'\\' => match escape_end(text, i) {
                Ok(end) => i = end,
                Err(end) => return end,
            },
            c if c == quote || c == b'\n' || c == b'\r' => return i + 1,
            _ => i += 1,
        }
    }
    i
}

/// The end of the escape at `at`, or of the text the lexer rejects in it.
fn escape_end(text: &[u8], at: usize) -> Result<usize, usize> {
    let (digits, octal) = match text.get(at + 1) {
        Some(b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v') => return Ok(at + 2),
        Some(b'"' | b'\'' | b'\\' | b'?' | b'`') => return Ok(at + 2),
        Some(b'x' | b'X') => (2, false),
        Some(b'u') => (4, false),
        Some(b'U') => (8, false),
        Some(b'0'..=b'3') => (2, true),
        _ => return Err(at + 2),
    };
    let from = at + 2;
    let end = run_end(text, from, |c| {
        c.is_ascii_hexdigit() && (!octal || c < b'8')
    });
    if end >= from + digits {
        Ok(from + digits)
    } else {
        Err(end + 1)
    }
}

/// The end of the raw string whose quotes open at `at`: `\` escapes nothing.
fn raw_string_end(text: &[u8], at: usize) -> Option<usize> {
    let quote = *text.get(at).filter(|c| matches!(c, b'"' | b'\''))?;
    if text[at..].starts_with(&[quote; 3]) {
        let body = &text[at + 3..];
        if let Some(n) = body.windows(3).position(|w| w == [quote; 3]) {
            return Some(at + 3 + n + 3);
        }
    }
    let end = run_end(text, at + 1, |c| c != quote && c != b'\n' && c != b'\r');
    (text.get(end) == Some(&quote)).then_some(end + 1)
}

/// The backend's message; the span is located by the caller.
impl std::fmt::Display for CelParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CelParseError {}

/// A DSL-level `@ref` or `$` (subject) token found in raw CEL source.
#[derive(Clone, Debug)]
pub struct RefUse {
    /// For `@name`, the bare name (no `@`). For `$`, the literal `"$"`.
    pub name: String,
    /// True for the `$` subject token, false for an `@ref`.
    pub is_dollar: bool,
    /// Byte span of the whole token within the raw source (`@name` including the `@`).
    pub span: Span,
    /// `Some` when the `@name` is IMMEDIATELY followed by a `(...)` call group
    /// (dsl §8.1 `@name(args)`); `None` for a bare `@ref` or the `$` subject.
    pub call: Option<Call>,
}

/// A parenthesized call group following an `@name` (dsl §8.1 `@name(args)`).
#[derive(Clone, Debug)]
pub struct Call {
    /// Byte span of the whole `(...)` group (parens inclusive), within the raw source.
    pub span: Span,
    /// One byte span per top-level, comma-separated argument (whitespace-trimmed).
    /// Empty for `@name()`.
    pub args: Vec<Span>,
}

/// Round-5 T3-4: the byte offset of the `.` in the first `.@name` outside a
/// string literal — a DSL param used as a member segment (`run.aff.@who`).
/// No expression means that: `@` is not an identifier character, so the
/// ordinary `@`->' ' substitution would silently read `run.aff.who`. A
/// family member is selected by indexing, `run.aff[@who]`.
pub fn param_segment_at(raw: &str) -> Option<usize> {
    let mask = cel_string_mask(raw);
    let b = raw.as_bytes();
    (1..b.len())
        .find(|&i| !mask[i] && b[i] == b'@' && b[i - 1] == b'.')
        .map(|i| i - 1)
}

/// Scan raw CEL source for DSL-level `@ref` / `$` tokens.
///
/// Runs on the ORIGINAL `raw` (never the substituted string) so names and spans
/// reflect the real source text. A `@`/`$` inside a CEL string literal (§4.4) is
/// a literal character, not a DSL token, so it is skipped ([`cel_string_mask`]).
pub fn scan_refs(raw: &str) -> Vec<RefUse> {
    let mut out = Vec::new();
    let b = raw.as_bytes();
    let mask = cel_string_mask(raw);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'@' && !mask[i] {
            let start = i;
            i += 1;
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'-') {
                i += 1;
            }
            let name = raw[s..i].to_string();
            let span = byte_span(start, i);
            // dsl §8.1: an `@name` IMMEDIATELY followed by `(` (no whitespace) is a
            // parameterized call. Scan the group with STRICT bracket matching,
            // honoring string literals.
            let mut call = None;
            if i < b.len() && b[i] == b'(' && !mask[i] {
                let open = i;
                // Stack of expected closers. Seeded with the outer `)` matching the
                // initial `(`; every nested opener pushes its own matching closer. A
                // closer must match the stack top (else the input is malformed); the
                // group closes exactly when the stack empties. Brackets inside CEL
                // string literals are ignored (`mask`).
                let mut stack: Vec<u8> = vec![b')'];
                let mut j = open + 1;
                let mut close = None;
                while j < b.len() {
                    if !mask[j] {
                        match b[j] {
                            b'(' => stack.push(b')'),
                            b'[' => stack.push(b']'),
                            b'{' => stack.push(b'}'),
                            b')' | b']' | b'}' => {
                                if stack.last() == Some(&b[j]) {
                                    stack.pop();
                                    if stack.is_empty() {
                                        close = Some(j);
                                        break;
                                    }
                                } else {
                                    // Mismatched closer: malformed group -> degrade.
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    j += 1;
                }
                if let Some(close) = close {
                    let args = split_args(raw, &mask, open + 1, close);
                    call = Some(Call {
                        span: byte_span(open, close + 1),
                        args,
                    });
                }
                // Whether the group matched or degraded (mismatched closer / EOF
                // before the stack empties), `i` is left at the `(`: on a match we
                // record the call but do NOT advance past the group, so subsequent
                // iterations scan the interior and emit RefUse entries for any nested
                // `@ref`/`$`; on a degrade `call` stays None. Either way the `(` (and
                // any `,`/`)` bytes) fall through the else branch as ordinary text,
                // so the cursor always advances (no infinite loop).
            }
            out.push(RefUse {
                name,
                is_dollar: false,
                span,
                call,
            });
        } else if b[i] == b'$' && !mask[i] {
            out.push(RefUse {
                name: "$".into(),
                is_dollar: true,
                span: byte_span(i, i + 1),
                call: None,
            });
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Build a byte-only [`Span`]; line/column/utf16 are recomputed by the caller's
/// `TextIndex` at check time.
fn byte_span(s: usize, e: usize) -> Span {
    Span {
        byte_start: s,
        byte_end: e,
        line: 0,
        column: 0,
        utf16_range: (0, 0),
    }
}

/// Split the interior of a call group (`start..end` byte range of `raw`, exclusive
/// of the parens) into per-argument trimmed spans, honoring string literals and
/// nested parens. An all-whitespace interior yields no args.
fn split_args(raw: &str, mask: &[bool], start: usize, end: usize) -> Vec<Span> {
    let b = raw.as_bytes();
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut seg_start = start;
    let mut i = start;
    let push_seg = |args: &mut Vec<Span>, s: usize, e: usize| {
        // trim ASCII whitespace at both ends; skip an empty segment
        let mut a = s;
        let mut z = e;
        while a < z && raw.as_bytes()[a].is_ascii_whitespace() {
            a += 1;
        }
        while z > a && raw.as_bytes()[z - 1].is_ascii_whitespace() {
            z -= 1;
        }
        if a < z {
            args.push(byte_span(a, z));
        }
    };
    while i < end {
        let c = b[i];
        if !mask[i] {
            match c {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b',' if depth == 0 => {
                    push_seg(&mut args, seg_start, i);
                    seg_start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    push_seg(&mut args, seg_start, end);
    args
}

/// Parse the CEL fragment `raw` (found at `base_byte` within the document) and
/// record it in `arena`, returning a handle. On failure, the returned span is
/// document-relative: `byte_start` is the error position mapped into the doc and
/// `byte_end` is the end of the slot.
pub fn parse_slot(
    arena: &mut CelArena,
    raw: &str,
    base_byte: usize,
) -> Result<CelAstHandle, CelParseError> {
    if let Some(dot) = param_segment_at(raw) {
        return Err(CelParseError {
            message: "a path segment cannot be a param".to_string(),
            span: Span {
                byte_start: base_byte + dot,
                byte_end: base_byte + raw.len(),
                line: 0,
                column: 0,
                utf16_range: (0, 0),
            },
            too_deep: false,
        });
    }
    // Length-preserving substitution (`@`->' ', `$`->'_') so byte offsets in the
    // prepared string line up 1:1 with `raw`.
    let prepared = substitute_dsl_tokens(raw);
    match parse_prepared(&prepared) {
        Parsed::Expr(expr) => {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "existing wrapping handle behaviour kept in 0.49.1; arena exhaustion is a separate behaviour change"
            )]
            let h = CelAstHandle(arena.asts.len() as u32);
            arena.asts.push(expr);
            Ok(h)
        }
        Parsed::Error(first) => {
            let (msg, byte) = match first {
                Some((msg, (line, column))) => (msg, linecol_to_byte(raw, line, column)),
                None => ("CEL parse error".to_string(), 0),
            };
            let start = base_byte + byte;
            Err(CelParseError {
                message: msg,
                span: Span {
                    byte_start: start,
                    byte_end: base_byte + raw.len(),
                    line: 0,
                    column: 0,
                    utf16_range: (0, 0),
                },
                too_deep: false,
            })
        }
        // Backend panic: no usable position — flag the whole slot.
        Parsed::Panic => Err(CelParseError {
            message: "invalid CEL expression".to_string(),
            span: Span {
                byte_start: base_byte,
                byte_end: base_byte + raw.len(),
                line: 0,
                column: 0,
                utf16_range: (0, 0),
            },
            too_deep: false,
        }),
        Parsed::TooDeep(at) => Err(CelParseError {
            message: format!(
                "this expression is nested too deeply: brackets and chained operators may \
                 nest at most {MAX_NESTING_DEPTH} levels"
            ),
            span: Span {
                byte_start: base_byte + at,
                byte_end: base_byte + raw.len(),
                line: 0,
                column: 0,
                utf16_range: (0, 0),
            },
            too_deep: true,
        }),
    }
}

/// One cel-parser run over a prepared fragment, as [`parse_prepared`] keeps it.
#[derive(Clone)]
enum Parsed {
    Expr(cel_parser::ast::IdedExpr),
    /// The primary error's message and 1-based (line, column) in the prepared
    /// text, when the parser names one (`ParseErrors.errors` is sorted by
    /// position).
    Error(Option<(String, (isize, isize))>),
    /// The antlr4rust backend panicked instead of returning an error.
    Panic,
    /// Not handed to the backend: at this byte offset the text nests past
    /// [`MAX_NESTING_DEPTH`].
    TooDeep(usize),
}

/// How many prepared fragments [`parse_prepared`] keeps per thread before
/// starting over: a long-running LSP sees a new fragment on every keystroke.
const PARSE_MEMO_CAP: usize = 4096;

/// The longest fragment [`parse_prepared`] keeps, so the memo's footprint is
/// bounded by size and not only by count. Authored fragments are far shorter:
/// the largest dogfood project's longest is 240 bytes (median 39).
const PARSE_MEMO_MAX_LEN: usize = 1024;

/// Parse one prepared (token-substituted) fragment, once per thread.
///
/// Parsing is pure, so the result depends on the text alone; a project check
/// parses each distinct fragment ~35 times (one large project: 48,183 parses
/// of 1,377 texts), which made cel-parser the largest share of the checker's
/// CPU.
///
/// cel-parser 0.10.1 (source-verified): `Parser::parse(mut self, &str) ->
/// Result<IdedExpr, ParseErrors>` consumes `self`, so a fresh parser runs per
/// miss. No free `cel_parser::parse` exists.
///
/// ROBUSTNESS: cel-parser's antlr4rust backend hits an `unreachable!()` panic
/// (not an `Err`) on many transient-malformed inputs an LSP sees every
/// keystroke (e.g. "", "1 +", "1 == ", "(", "a &&", "'unterminated"). We MUST
/// NOT let that crash the server, so the parse runs under `catch_unwind` and a
/// panic is an unrecoverable parse of the whole slot. `silence_antlr_panic()`
/// keeps the log clean for exactly that panic.
fn parse_prepared(prepared: &str) -> Parsed {
    thread_local! {
        static MEMO: std::cell::RefCell<std::collections::HashMap<String, Parsed>> =
            std::cell::RefCell::default();
    }
    if let Some(hit) = MEMO.with_borrow(|m| m.get(prepared).cloned()) {
        return hit;
    }
    if let Some(at) = past_depth(prepared) {
        return Parsed::TooDeep(at);
    }
    silence_antlr_panic();
    let parsed = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cel_parser::Parser::new().parse(prepared)
    })) {
        Ok(Ok(expr)) => Parsed::Expr(expr),
        Ok(Err(errs)) => Parsed::Error(errs.errors.first().map(|e| (e.msg.clone(), e.pos))),
        Err(_) => Parsed::Panic,
    };
    if prepared.len() <= PARSE_MEMO_MAX_LEN {
        MEMO.with_borrow_mut(|m| {
            if m.len() >= PARSE_MEMO_CAP {
                m.clear();
            }
            m.insert(prepared.to_string(), parsed.clone());
        });
    }
    parsed
}

/// Identifier prefix that [`parse_slot_marked_refs`] substitutes for a DSL `@`
/// sigil, so a `@name(...)` reference parses to a `Call`/`Ident` whose name is
/// `{REF_MARKER}name` — structurally distinct from a same-named runtime CEL
/// call. Chosen to be a valid CEL identifier start that no author would write.
pub const REF_MARKER: &str = "__lute_at_ref__";

/// Parse a slot like [`parse_slot`], but rewrite each DSL `@ref` sigil to the
/// [`REF_MARKER`] identifier prefix instead of a space. A compile-time
/// `@name(args)` reference (dsl §8.1) then parses to a `Call` named
/// `{REF_MARKER}name`, letting a caller tell it apart from a **same-named runtime
/// CEL call** — which the standard `@`->' ' substitution ([`parse_slot`]) makes
/// indistinguishable in the structure-only AST. `$` is still substituted to `_`.
///
/// The substitution is NOT length-preserving, so byte offsets are meaningless
/// here; this is intended for AST-**shape** analysis only (the Lute-CEL profile
/// gate, dsl §8.4). Returns `None` on a parse error/backend panic (the caller has
/// already reported malformed CEL via [`parse_slot`]).
pub fn parse_slot_marked_refs(arena: &mut CelArena, raw: &str) -> Option<CelAstHandle> {
    let prepared = substitute_marking_refs(raw);
    match parse_prepared(&prepared) {
        Parsed::Expr(expr) => {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "existing wrapping handle behaviour kept in 0.49.1; arena exhaustion is a separate behaviour change"
            )]
            let h = CelAstHandle(arena.asts.len() as u32);
            arena.asts.push(expr);
            Some(h)
        }
        Parsed::Error(_) | Parsed::Panic | Parsed::TooDeep(_) => None,
    }
}

/// Like [`substitute_dsl_tokens`] but replaces a DSL `@` with the [`REF_MARKER`]
/// prefix (merging into the following ref name) rather than a space; `$` -> `_`.
/// String-literal content is left untouched ([`cel_string_mask`]).
fn substitute_marking_refs(raw: &str) -> String {
    let mask = cel_string_mask(raw);
    let mut s = String::with_capacity(raw.len() + REF_MARKER.len());
    for (i, c) in raw.char_indices() {
        match c {
            '@' if !mask[i] => s.push_str(REF_MARKER),
            '$' if !mask[i] => s.push('_'),
            other => s.push(other),
        }
    }
    s
}

/// Install (once) a panic hook that swallows cel-parser's known-benign
/// antlr4rust `unreachable!()` panic on malformed CEL, while forwarding every
/// other panic to the previous hook. Without this, `catch_unwind` still recovers
/// but the default hook floods stderr on each malformed keystroke.
fn silence_antlr_panic() {
    use std::sync::Once;
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let benign = info
                .location()
                .is_some_and(|l| l.file().contains("antlr4rust"));
            if !benign {
                prev(info);
            }
        }));
    });
}

/// cel-parser reports errors as 1-based `(line, column)` where `column` is
/// code-point based (antlr). Convert to a BYTE offset within `raw` (which equals
/// `prepared` byte-for-byte since substitution is length-preserving). Robust to
/// multi-line CEL and multibyte characters.
fn linecol_to_byte(raw: &str, line: isize, col: isize) -> usize {
    let line = usize::try_from(line.max(1)).expect("max(1) is positive"); // 1-based
    let col = usize::try_from(col.max(1)).expect("max(1) is positive"); // 1-based, code points
    let mut cur_line = 1usize;
    let mut byte = 0usize;
    let bytes = raw.as_bytes();
    // advance to the start of `line`
    while cur_line < line && byte < bytes.len() {
        if bytes[byte] == b'\n' {
            cur_line += 1;
        }
        byte += 1;
    }
    // advance col-1 code points within the line
    let mut cp = 1usize;
    let mut idx = byte;
    while cp < col && idx < bytes.len() && bytes[idx] != b'\n' {
        // step one UTF-8 code point
        idx += 1;
        while idx < bytes.len() && (bytes[idx] & 0xC0) == 0x80 {
            idx += 1;
        }
        cp += 1;
    }
    idx.min(raw.len())
}

/// Replace DSL-level tokens with length-preserving placeholders so cel-parser
/// accepts the fragment and byte offsets stay aligned with `raw`:
/// `@` -> `' '` (the following name survives as a bare identifier), `$` -> `'_'`.
/// Iterates over chars so multibyte source stays byte-length-preserving.
///
/// A `@`/`$` INSIDE a CEL string literal (§4.4) is literal content — an enum-arm
/// value like `'@gold'` or `'$5'` — and is left untouched, so the parsed
/// `Val::String` keeps its real bytes and `match_check` compares them correctly
/// ([`cel_string_mask`]).
fn substitute_dsl_tokens(raw: &str) -> String {
    let mask = cel_string_mask(raw);
    let mut s = String::with_capacity(raw.len());
    for (i, c) in raw.char_indices() {
        match c {
            '@' if !mask[i] => s.push(' '),
            '$' if !mask[i] => s.push('_'),
            other => s.push(other),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn past_depth_counts_what_the_parser_nests() {
        let chain = |term: &str, by: &str, n: usize| vec![term; n].join(by);
        // Two sums of 50 and `n` operators around a separator.
        let split = |open: &str, sep: &str, close: &str, n: usize| {
            format!("{open}1{}{sep}{}{close}", "+1".repeat(50), "+1".repeat(n))
        };
        for (at_limit, past) in [
            (chain("1", "+", 101), chain("1", "+", 102)),
            (chain("1", " == ", 101), chain("1", " == ", 102)),
            (chain("a", " in ", 101), chain("a", " in ", 102)),
            (chain("a", ".", 101), chain("a", ".", 102)),
            (
                format!("a{}", "[0]".repeat(99)),
                format!("a{}", "[0]".repeat(101)),
            ),
            (
                format!("{}1", "a ? 1 : ".repeat(100)),
                format!("{}1", "a ? 1 : ".repeat(101)),
            ),
            (
                format!("{}true", "!".repeat(100)),
                format!("{}true", "!".repeat(101)),
            ),
            (
                format!("{}1{}", "(".repeat(50), "+1)".repeat(50)),
                format!("{}1{}", "(".repeat(51), "+1)".repeat(51)),
            ),
            // What a string or a comment holds is no operator and no bracket.
            (
                format!(r"r'\' == 'a' || {}", chain("1", "+", 101)),
                format!(r"r'\' == 'a' || {}", chain("1", "+", 102)),
            ),
            (
                format!("'''a'b''' == a || {}", chain("1", "+", 101)),
                format!("'''a'b''' == a || {}", chain("1", "+", 102)),
            ),
            (
                format!("// it's\n{}", chain("1", "+", 101)),
                format!("// it's\n{}", chain("1", "+", 102)),
            ),
            (
                format!("{}1{}", "(1 + // )\n".repeat(50), ")".repeat(50)),
                format!("{}1{}", "(1 + // )\n".repeat(51), ")".repeat(51)),
            ),
            (chain("1", "in ", 101), chain("1", "in ", 102)),
            // Broken text: the parser drops the stray token and nests on.
            (chain("1", "+,", 101), chain("1", "+,", 102)),
            ("(]".repeat(99), "(]".repeat(101)),
            ("1+(".repeat(49), "1+(".repeat(51)),
            // So it does past a `,` or `:` the grammar has no place for.
            (split("(", ",", ")", 49), split("(", ",", ")", 50)),
            (split("(", ":", ")", 49), split("(", ":", ")", 50)),
            // A closed `[` counts one more, as a step.
            (split("a[", ",", "]", 48), split("a[", ",", "]", 49)),
            (split("[", ",", "]", 48), split("[", ",", "]", 49)),
            (split("{1:", ":", "}", 49), split("{1:", ":", "}", 50)),
        ] {
            assert_eq!(past_depth(&at_limit), None, "{at_limit}");
            assert!(past_depth(&past).is_some(), "{past}");
            let mut arena = CelArena::default();
            assert!(parse_slot(&mut arena, &past, 0).unwrap_err().too_deep);
        }
        // Wide, not deep.
        let long = chain("1", "+", 60);
        for wide in [
            chain("run.score.alice == 1", " && ", 400),
            chain("run.score.alice > 1", " || ", 400),
            format!("[{}]", chain("run.a.b + 1.5", ", ", 400)),
            chain("run.score.alice", " + ", 90),
            format!("[{}]", chain("run.a ? 1 : 0", ", ", 400)),
            format!("1 // {}", "-".repeat(400)),
            format!("'{}' == run.a", "(+!".repeat(400)),
            // Separators the grammar has, each between sums of 60.
            format!("f({long}, {long})"),
            format!("x.f({long}, [{long}, {long},], {long})"),
            format!("{{{long}: {long}, a ? b : c: {long},}}"),
            format!("a.B{{x: {long}, y: b ? {long} : {long}}}"),
        ] {
            assert_eq!(past_depth(&wide), None, "{wide}");
            let mut arena = CelArena::default();
            assert!(parse_slot(&mut arena, &wide, 0).is_ok(), "{wide}");
        }
    }

    #[test]
    fn parses_valid_cel_and_records_ast() {
        let mut arena = CelArena::default();
        let h = parse_slot(&mut arena, "scene.affect.marina >= 1", 0).unwrap();
        assert!(arena.get(h).is_some());
    }

    #[test]
    fn invalid_cel_error_span_is_document_relative() {
        let mut arena = CelArena::default();
        // base_byte = 100 => the error offset must be >= 100
        let err = parse_slot(&mut arena, "1 +", 100).unwrap_err();
        assert!(err.span.byte_start >= 100);
    }

    #[test]
    fn dollar_and_ref_parse_as_identifiers() {
        // `$` and `@fond` are DSL-level; assert our detector finds them before
        // handing the (substituted) fragment to cel-parser.
        let refs = scan_refs("@fond && $ == 'gold'");
        assert!(refs.iter().any(|r| r.name == "fond"));
        assert!(refs.iter().any(|r| r.is_dollar));
    }

    #[test]
    fn ref_inside_single_quoted_cel_string_is_not_a_ref() {
        // §4.4/§8: a `@` inside a CEL string literal is a literal character, not a
        // DSL @ref. Only the real `@ref` OUTSIDE the string is a RefUse.
        let refs = scan_refs("@real == 'literal @x here'");
        assert!(refs.iter().any(|r| r.name == "real"), "real @ref lost");
        assert!(
            !refs.iter().any(|r| r.name == "x"),
            "@x inside a CEL string must NOT be a RefUse: {refs:?}"
        );
    }

    #[test]
    fn dollar_inside_double_quoted_cel_string_is_not_a_dollar() {
        // A `$` inside a `"..."` CEL string literal is literal, not the subject
        // token; a real `$` outside a string still is.
        let refs = scan_refs("$ == \"a $ b\"");
        assert_eq!(
            refs.iter().filter(|r| r.is_dollar).count(),
            1,
            "only the subject `$` outside the string is a dollar token: {refs:?}"
        );
    }

    #[test]
    fn escaped_quote_inside_string_does_not_end_it() {
        // A `\'` escape keeps the string open, so a following `@x` is still inside
        // the literal and not a ref.
        let refs = scan_refs(r"'it\'s @x' == foo");
        assert!(
            !refs.iter().any(|r| r.name == "x"),
            "@x after an escaped quote is still inside the string: {refs:?}"
        );
    }

    #[test]
    fn substitute_leaves_dsl_tokens_inside_strings_intact() {
        // substitute_dsl_tokens must NOT rewrite `@`/`$` inside a CEL string
        // literal (they are literal content, e.g. an enum-arm value like '@gold').
        // Outside a string, `@` -> ' ' and `$` -> '_' (length-preserving).
        let out = substitute_dsl_tokens("@r && '@lit $lit' == $");
        assert!(
            out.contains("'@lit $lit'"),
            "string content mutated: {out:?}"
        );
        assert_eq!(out.len(), "@r && '@lit $lit' == $".len());
        assert!(!out.starts_with('@'), "outer @r not substituted: {out:?}");
        assert!(out.ends_with('_'), "outer $ not substituted: {out:?}");
    }

    #[test]
    fn error_offset_is_within_slot_bounds() {
        // Tighter than the doc-relative test: a multi-token error offset must land
        // strictly inside the slot: >= base_byte AND < base_byte + raw.len().
        let mut arena = CelArena::default();
        let base = 100usize;
        let raw = "1 2"; // adjacent literals => parse error mid-fragment
        let err = parse_slot(&mut arena, raw, base).unwrap_err();
        assert!(
            err.span.byte_start >= base,
            "offset {} < base {base}",
            err.span.byte_start
        );
        assert!(
            err.span.byte_start < base + raw.len(),
            "offset {} >= slot end {}",
            err.span.byte_start,
            base + raw.len()
        );
    }

    #[test]
    fn malformed_cel_never_panics_and_returns_full_slot_span() {
        // cel-parser's antlr4rust backend panics (not Err) on these transient
        // inputs an LSP sees every keystroke; parse_slot must convert each to a
        // clean, document-relative error instead of crashing.
        let mut arena = CelArena::default();
        let base = 100usize;
        for raw in ["", "1 +", "1 == ", "(", ")", "a &&", "'unterminated"] {
            let err = parse_slot(&mut arena, raw, base).unwrap_err();
            assert_eq!(err.span.byte_start, base, "raw={raw:?}");
            assert_eq!(err.span.byte_end, base + raw.len(), "raw={raw:?}");
        }
    }

    #[test]
    fn repeated_fragment_maps_spans_at_each_call_site() {
        // The parse memo keys on the fragment text, so the same text at two
        // offsets must still get each call's own document-relative spans, and
        // each success its own arena handle.
        let mut arena = CelArena::default();
        for (raw, base) in [("1 2", 10usize), ("1 2", 400), ("1 2", 10)] {
            let err = parse_slot(&mut arena, raw, base).unwrap_err();
            let fresh = parse_slot(&mut CelArena::default(), raw, base).unwrap_err();
            assert_eq!(err.span, fresh.span, "base={base}");
            assert!(err.span.byte_start >= base && err.span.byte_end == base + raw.len());
        }
        for base in [0usize, 50] {
            let err = parse_slot(&mut arena, "(", base).unwrap_err();
            assert_eq!((err.span.byte_start, err.span.byte_end), (base, base + 1));
        }
        let a = parse_slot(&mut arena, "run.day >= 2", 0).unwrap();
        let b = parse_slot(&mut arena, "run.day >= 2", 0).unwrap();
        assert_ne!(a, b);
        assert_eq!(arena.get(a).map(|e| &e.expr), arena.get(b).map(|e| &e.expr));
    }

    #[test]
    fn scan_refs_captures_call_form() {
        let refs = scan_refs("@atLeast(2)");
        let r = refs.iter().find(|r| r.name == "atLeast").expect("ref");
        let call = r.call.as_ref().expect("call captured");
        assert_eq!(call.args.len(), 1);
    }

    #[test]
    fn scan_refs_bare_ref_has_no_call() {
        let refs = scan_refs("@fond");
        assert!(
            refs.iter()
                .find(|r| r.name == "fond")
                .unwrap()
                .call
                .is_none()
        );
    }

    #[test]
    fn scan_refs_empty_args() {
        let refs = scan_refs("@now()");
        assert_eq!(
            refs.iter()
                .find(|r| r.name == "now")
                .unwrap()
                .call
                .as_ref()
                .unwrap()
                .args
                .len(),
            0
        );
    }

    #[test]
    fn scan_refs_commas_in_nested_paren_and_string_not_split() {
        // top-level args: `max(a, b)` and `'x,y'` -> exactly 2 args
        let refs = scan_refs("@pick(max(a, b), 'x,y')");
        let call = refs
            .iter()
            .find(|r| r.name == "pick")
            .unwrap()
            .call
            .as_ref()
            .unwrap();
        assert_eq!(
            call.args.len(),
            2,
            "commas inside nested parens/strings must not split"
        );
    }

    #[test]
    fn scan_refs_space_before_paren_is_not_a_call() {
        // `@x (y)` is a bare ref `@x` then a separate parenthesized group.
        let refs = scan_refs("@x (y)");
        assert!(refs.iter().find(|r| r.name == "x").unwrap().call.is_none());
    }

    #[test]
    fn scan_refs_unterminated_paren_degrades_to_no_call() {
        // never panic; an unterminated `(` yields no call (bare ref).
        let refs = scan_refs("@x(a, b");
        assert!(refs.iter().find(|r| r.name == "x").unwrap().call.is_none());
    }

    #[test]
    fn scan_refs_nested_ref_inside_call_is_still_scanned() {
        // Bug 1: a nested `@ref` inside call args must ALSO get its own RefUse,
        // while the outer `@name(...)` still records its call group.
        let refs = scan_refs("@outer(@missing)");
        let outer = refs.iter().find(|r| r.name == "outer").expect("outer");
        let call = outer.call.as_ref().expect("outer call captured");
        assert_eq!(call.args.len(), 1);
        let missing = refs
            .iter()
            .find(|r| r.name == "missing")
            .expect("nested @missing scanned");
        assert!(missing.call.is_none(), "nested @missing has no call");
    }

    #[test]
    fn scan_refs_dollar_inside_call_is_still_scanned() {
        // Bug 1: a `$` inside call args must ALSO get its own RefUse.
        let refs = scan_refs("@outer($)");
        assert!(refs.iter().any(|r| r.is_dollar), "nested $ not scanned");
        let outer = refs.iter().find(|r| r.name == "outer").expect("outer");
        assert!(outer.call.is_some(), "outer call captured");
    }

    #[test]
    fn scan_refs_nested_call_inside_call() {
        // Bug 1: nested calls are all captured.
        let refs = scan_refs("@outer(@inner(x))");
        let outer = refs.iter().find(|r| r.name == "outer").expect("outer");
        assert!(outer.call.is_some(), "outer call captured");
        let inner = refs.iter().find(|r| r.name == "inner").expect("inner");
        assert!(inner.call.is_some(), "inner call captured");
    }

    #[test]
    fn scan_refs_mismatched_closer_degrades_to_no_call() {
        // Bug 2: `]` cannot close a `(` group -> malformed -> no call.
        let refs = scan_refs("@x(]");
        assert!(refs.iter().find(|r| r.name == "x").unwrap().call.is_none());
    }

    #[test]
    fn scan_refs_mismatched_closer_inside_degrades() {
        // Bug 2: a `]` with no matching `[` inside the group is malformed.
        let refs = scan_refs("@x(a]b)");
        assert!(refs.iter().find(|r| r.name == "x").unwrap().call.is_none());
    }
}
