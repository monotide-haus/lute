//! Where an unterminated block comment starts, and the body left without it.

use crate::lex::{line_text_start_blanked, strip_comments, text_start_for_line};

/// The body to parse when the `/*` at `pos` never closes: the comments before
/// it are stripped as usual and the rest of its line is blanked, so neither is
/// read as content and the one report is the comment's.
pub(crate) fn strip_before_unterminated(body: &str, pos: usize) -> String {
    let end = body[pos..].find('\n').map_or(body.len(), |n| pos + n);
    let mut out = strip_comments(&body[..pos]);
    out.extend(std::iter::repeat_n(' ', end - pos));
    out.push_str(&body[end..]);
    out
}

/// Body-relative offset of the `/*` that started the unterminated comment.
/// Mirrors [`strip_comments_checked`](crate::lex::strip_comments_checked)'s scan step for step (skips strings, `//`
/// line comments, and terminated block comments) so the reported position is the
/// exact `/*` that ran to EOF. Like that scan it honours §4.2 exclusion 2: past
/// a content line's second `:` the `Text` is opaque, so a `/*` (or a `"`) there
/// is literal and does not start a comment or a String. The opaque boundary is
/// recomputed from the *blanked* view after every terminated comment — not only
/// at newlines — so leading same-line trivia before the `:`ident (which the raw
/// line hides) cannot leave it stale (see [`line_text_start_blanked`],
/// [`text_start_for_line`]).
pub(crate) fn find_unterminated_comment(body: &str) -> usize {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.char_indices().peekable();
    let mut in_str = false;
    let mut esc = false;
    let mut text_start = text_start_for_line(body, 0);
    let mut line_start = 0usize;
    while let Some((a, c)) = chars.next() {
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            } else if c == '\n' {
                in_str = false;
                line_start = a + 1;
                text_start = text_start_for_line(body, line_start);
            }
            continue;
        }
        if c == '\n' {
            out.push(c);
            line_start = a + 1;
            text_start = text_start_for_line(body, line_start);
            continue;
        }
        // Opaque `Text` past a content line's second `:` (§4.2 exclusion 2): no
        // comment/String is recognized to EOL.
        if a >= text_start {
            out.push(c);
            continue;
        }
        // Line-leading `//` (only whitespace / blanked trivia precedes it) →
        // trivia to EOL (§4.2); mirror the strip scan so a `/*` inside a `//`
        // comment is not mistaken for an unterminated block comment.
        if c == '/'
            && matches!(chars.peek(), Some((_, '/')))
            && out[line_start..a].bytes().all(|x| x == b' ' || x == b'\t')
        {
            let line_end = body[a..].find('\n').map_or(body.len(), |n| a + n);
            for _ in a..line_end {
                out.push(' ');
            }
            while matches!(chars.peek(), Some(&(pos, _)) if pos < line_end) {
                chars.next();
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            continue;
        }
        if c == '/' && matches!(chars.peek(), Some((_, '*'))) {
            chars.next(); // consume '*'
            let mut end = None;
            while let Some((_, d)) = chars.next() {
                if d == '*' && matches!(chars.peek(), Some((_, '/'))) {
                    let (slash, _) = chars.next().expect("peeked '/'");
                    end = Some(slash + 1); // '/' is one byte
                    break;
                }
            }
            let Some(b) = end else {
                return a; // the `/*` at `a` ran to EOF
            };
            // Blank the whole comment range in place (space per byte, `\n` kept)
            // so the blanked view keeps `out.len() == b` and can re-derive the
            // content-line boundary revealed once leading trivia is removed.
            let comment = &body.as_bytes()[a..b];
            for &byte in comment {
                out.push(if byte == b'\n' { '\n' } else { ' ' });
            }
            if let Some(nl) = comment.iter().rposition(|&x| x == b'\n') {
                line_start = a + nl + 1;
            }
            text_start = line_text_start_blanked(&out, body, line_start, b);
            continue;
        }
        out.push(c);
    }
    0
}
