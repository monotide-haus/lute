//! The writes: `::set`, `::assert` and `::retract`.

use crate::ast::{Assert, CelKind, CelSlot, Node, Retract, Set};
use lute_core_span::{Layer, Span};
use lute_manifest::fact::{DatalogError, FactPattern, parse_fact};

use super::{
    E_DATALOG_FUNCTION, E_DATALOG_PARSE, E_PATH_IDENT, E_SET_SHAPE, Parser, is_ident_byte,
    leading_ws,
};

impl Parser<'_> {
    /// `Set ::= "::set{" Path WS AssignOp WS CelExpr (WS "when=" Quoted)? "}"`
    /// (§7.3.4; dsl 0.24.0 §1 adds the trailing guard). Layer = Logic.
    pub(crate) fn parse_set(&mut self) -> Option<Node> {
        let (s, e) = self.lines[self.cursor];
        let cstart = s + leading_ws(&self.body[s..e]);
        let name = (cstart, cstart + "::set".len());
        let open = name.1 + leading_ws(&self.body[name.1..e]); // at '{'
        let close = self.find_matching_brace(open);
        if let Ok(close) = close {
            self.report_leftover(name, Some(open), close + 1);
        }
        let mark = self.diags.len();
        let node = self.parse_set_body(cstart, open, close.ok());
        if let Err(stop) = close {
            // Whatever else a half-written body says is a guess: the one
            // report is the delimiter.
            self.diags.truncate(mark);
            self.report_unclosed(open, stop);
        }
        node
    }

    /// [`Parser::parse_set`]'s body: from the `{` at `open` to its `}` at
    /// `close`, else to the line end.
    fn parse_set_body(&mut self, cstart: usize, open: usize, close: Option<usize>) -> Option<Node> {
        let (_, e) = self.lines[self.cursor];
        let inner_start = open + 1;
        let inner_end = close.unwrap_or(e);
        let node_end = close.map_or(e, |c| c + 1);

        let inner = &self.body[inner_start..inner_end];
        let ib = inner.as_bytes();
        let n = ib.len();
        let mut j = 0;
        while j < n && (ib[j] == b' ' || ib[j] == b'\t') {
            j += 1;
        }
        let path_start = j;
        // The path as named: dotted segments and quoted indexes
        // (`run.visits["lab-b2"]`) are one path, canonical with `.`.
        let mut canon = String::new();
        // The first name written after a `.` that is not an identifier
        // (`run.lab-b2`): the path is still the one meant, but a condition
        // cannot spell it so, and neither does a `::set`.
        let mut glued: Option<String> = None;
        loop {
            let run_start = j;
            // A `-` joins the path only inside a segment — `run.clues-found`,
            // `run.lab-b2`, `run.zero-coke-001 = 1`. Before a lone number,
            // `=`, a space or the end it is the author's operator:
            // `run.clues-1` is `run.clues -= 1` meant (FS-F3), `run.clues-=1`
            // is `run.clues -= 1`.
            while j < n
                && (ib[j] == b'.'
                    || (is_ident_byte(ib[j]) && (ib[j] != b'-' || set_hyphen_joins(inner, j))))
            {
                j += 1;
            }
            let run = &inner[run_start..j];
            if glued.is_none() {
                glued = run
                    .split('.')
                    .enumerate()
                    .find(|&(k, seg)| {
                        (k > 0 || run_start > path_start)
                            && !seg.is_empty()
                            && !lute_manifest::ident::is_ident(seg)
                    })
                    .map(|(_, seg)| seg.to_string());
            }
            canon.push_str(run);
            match crate::path::read_index(&inner[j..]) {
                Some((name, len)) if j > path_start => {
                    canon.push('.');
                    canon.push_str(&name);
                    j += len;
                }
                _ => break,
            }
        }
        let named_end = j;
        let glued_msg = glued.map(|name| {
            let segs: Vec<&str> = canon.split('.').collect();
            crate::path::glued_message(&inner[path_start..named_end], &name, &segs)
        });
        // dsl 0.24.0 §3/§4: `run.approval[@who]` — a `per:` family member
        // chosen by a component param, bound to `run.approval.<arg>` at each
        // `::use`. Only the `[@ident]` form joins the path.
        if ib.get(j) == Some(&b'[') && ib.get(j + 1) == Some(&b'@') {
            let mut k = j + 2;
            while k < n && is_ident_byte(ib[k]) {
                k += 1;
            }
            if k > j + 2 && ib.get(k) == Some(&b']') {
                canon.push_str(&inner[j..k + 1]);
                j = k + 1;
            }
        }
        // dsl 0.28.0 §3: `run.count[occasion.target]` — the member a kind or
        // `for=` beat runs for, bound when the write executes. The index
        // joins the path exactly as spelled; the checker judges it per member.
        const TARGET_INDEX: &str = "[occasion.target]";
        // Any other bracket index (`run.count[cod]`) is one `E-SET-SHAPE`
        // naming the quoted member, recovered as that path so the leftover
        // `[…]` does not cascade into operator/expression errors (with no
        // node at all when the index names no member).
        let mut literal_index: Option<(String, Option<(String, String)>)> = None;
        if inner[j..].starts_with(TARGET_INDEX) {
            canon.push_str(TARGET_INDEX);
            j += TARGET_INDEX.len();
        } else if j > path_start
            && ib.get(j) == Some(&b'[')
            && ib.get(j + 1) != Some(&b'@')
            && let Some(close) = inner[j..].find(']')
        {
            let key = inner[j + 1..j + close].trim();
            let member = (!key.is_empty()
                && key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'))
            .then(|| {
                (
                    format!("{canon}.{key}"),
                    format!("{}[\"{key}\"]", &inner[path_start..j]),
                )
            });
            literal_index = Some((inner[path_start..j + close + 1].to_string(), member));
            j += close + 1;
        }
        // `run.aff.@who` — a param as a dotted segment. Only `run.aff[@who]`
        // indexes a family; recover as that path so the error does not
        // cascade into `E-UNDECLARED run.aff.` / `E-CEL-PARSE`.
        let mut param_segment: Option<String> = None;
        if j > path_start && ib[j - 1] == b'.' && ib.get(j) == Some(&b'@') {
            let mut k = j + 1;
            while k < n && is_ident_byte(ib[k]) {
                k += 1;
            }
            if k > j + 1 {
                param_segment = Some(format!("{}[{}]", canon.trim_end_matches('.'), &inner[j..k]));
                j = k;
            }
        }
        let path_end = j;
        let path = param_segment
            .clone()
            .or_else(|| {
                literal_index
                    .as_ref()
                    .and_then(|(_, member)| member.as_ref().map(|(canon, _)| canon.clone()))
            })
            .unwrap_or(canon);
        let path_span = self.span(inner_start + path_start, inner_start + path_end);
        while j < n && (ib[j] == b' ' || ib[j] == b'\t') {
            j += 1;
        }
        let op_start = j;
        let rest = &inner[j..];
        // dsl 0.27.0 §2 (T1-1): only `=`, `+=`, `-=` and `*=` assign. Anything
        // else is `E-SET-SHAPE` — never a silent `=` that eats the author's
        // operator (`run.clues - 1` became `run.clues = 1`). The recovered node
        // takes the operator the author most likely meant, so the error does
        // not cascade into type errors on the leftover expression.
        // (op, bytes consumed, Some(guess) when the shape is wrong)
        let (op, skip, shape_err): (&str, usize, Option<Option<&str>>) = if rest.starts_with("+=") {
            ("+=", 2, None)
        } else if rest.starts_with("-=") {
            ("-=", 2, None)
        } else if rest.starts_with("*=") {
            ("*=", 2, None)
        } else if rest.starts_with("==") {
            ("=", 2, Some(Some("=")))
        } else if rest.starts_with("=+") {
            // `=+ 1` (the operator's halves swapped); `=-1` is `= -1`.
            ("+=", 2, Some(Some("+=")))
        } else if rest.starts_with('=') {
            ("=", 1, None)
        } else if rest.starts_with("++") {
            ("+=", 2, Some(Some("+=")))
        } else if rest.starts_with("--") {
            ("-=", 2, Some(Some("-=")))
        } else if rest.starts_with('+') {
            ("+=", 1, Some(Some("+=")))
        } else if rest.starts_with('-') {
            ("-=", 1, Some(Some("-=")))
        } else if rest.starts_with('*') {
            ("*=", 1, Some(Some("*=")))
        } else if rest.starts_with(':') {
            // `run.clues: 4` — the YAML habit.
            ("=", 1, Some(Some("=")))
        } else {
            ("=", 0, Some(None))
        };
        // `run.clues++` / `run.clues--` step by one.
        let step = rest.starts_with("++") || rest.starts_with("--");
        j += skip;
        while j < n && (ib[j] == b' ' || ib[j] == b'\t') {
            j += 1;
        }
        let expr_start = j;
        let tail = &inner[expr_start..];
        let (expr_len, when) = match split_set_when(tail) {
            Some((expr_len, q_open, q_close)) => {
                let (a, b) = (
                    inner_start + expr_start + q_open,
                    inner_start + expr_start + q_close,
                );
                let slot = CelSlot::raw(
                    CelKind::Condition,
                    self.body[a..b].to_string(),
                    self.span(a, b),
                );
                (expr_len, Some(slot))
            }
            None => (tail.trim_end().len(), None),
        };
        let expr_end = expr_start + expr_len;
        let expr = CelSlot::raw(
            CelKind::SetExpr,
            inner[expr_start..expr_end].to_string(),
            self.span(inner_start + expr_start, inner_start + expr_end),
        );
        // `::set{ add 1 to run.cluesFound }`: the text does not open with a
        // state path and an operator (or a value), so any operator guess
        // (`add = 1 to …`) would be invented. Name the shape once and emit no
        // node, so the leftover words do not cascade into `E-UNDECLARED` /
        // `E-CEL-PARSE`.
        let first_word_is_bare = shape_err == Some(None)
            && expr.raw.split_whitespace().next().is_some_and(|w| {
                w.bytes().all(|c| c.is_ascii_alphabetic() || c == b'_')
                    && !matches!(w, "true" | "false" | "null")
            });
        if shape_err.is_some() && (!path.contains('.') || first_word_is_bare) {
            let (a, b) = (
                self.orig(inner_start + path_start),
                self.orig(inner_start + expr_end.max(op_start)),
            );
            self.emit_o(
                E_SET_SHAPE,
                "`::set` takes `<path> <op> <value>`, e.g. `run.cluesFound += 1`".to_string(),
                a,
                b,
                Layer::Logic,
            );
            self.cursor += 1;
            return None;
        }
        // The path as the author spells it, for the hints below.
        let shown = match &literal_index {
            Some((_, Some((_, quoted)))) => quoted.clone(),
            _ => inner[path_start..path_end].to_string(),
        };
        if let Some(guess) = shape_err {
            let value = match expr.raw.trim() {
                "" if step => "1",
                value => value,
            };
            let hint = match (guess, value.is_empty()) {
                (Some(g), true) => format!(" with no value — write `{shown} {g} <value>`"),
                (None, true) => format!(" — write `{shown} = <value>`"),
                (Some(g), false) => format!(" — did you mean `{shown} {g} {value}`?"),
                (None, false) => format!(" — did you mean `{shown} = {value}`?"),
            };
            let end = expr_end.max(op_start);
            let written = self.body[inner_start + op_start..inner_start + end].trim();
            let found = if written.is_empty() {
                "nothing".to_string()
            } else {
                format!("`{written}`")
            };
            let msg = format!(
                "`::set` needs an assignment operator after `{shown}` — `=` (replace), `+=` \
                 (add), `-=` (subtract) or `*=` (multiply) — but found {found}{hint}"
            );
            let (a, b) = (
                self.orig(inner_start + op_start),
                self.orig(inner_start + end),
            );
            self.emit_o(E_SET_SHAPE, msg, a, b, Layer::Logic);
        }
        if param_segment.is_some() {
            let written = self.body[inner_start + path_start..inner_start + path_end].to_string();
            let msg = format!(
                "`{written}`: a path segment cannot be a param — index the family: `{path}`"
            );
            let (a, b) = (
                self.orig(inner_start + path_start),
                self.orig(inner_start + path_end),
            );
            self.emit_o(E_SET_SHAPE, msg, a, b, Layer::Logic);
        }
        if let Some((written, member)) = &literal_index {
            let fix = member
                .as_ref()
                .map_or_default(|(_, quoted)| format!("quote the member's name, `{quoted}`; "));
            let msg = format!(
                "`{written}`: {fix}an unquoted index in a `::set` path is only \
                 `[occasion.target]` (in a beat or entry that targets a kind or runs for each \
                 member of one) or a component's `[@param]`"
            );
            let (a, b) = (
                self.orig(inner_start + path_start),
                self.orig(inner_start + path_end),
            );
            self.emit_o(E_SET_SHAPE, msg, a, b, Layer::Logic);
            if member.is_none() {
                self.cursor += 1;
                return None;
            }
        }
        if let Some(msg) = glued_msg {
            let (a, b) = (
                self.orig(inner_start + path_start),
                self.orig(inner_start + named_end),
            );
            self.emit_o(E_PATH_IDENT, msg, a, b, Layer::Logic);
        }
        let span = self.span(cstart, node_end);
        self.cursor += 1;
        Some(Node::Set(Set {
            path,
            path_span,
            op: op.to_string(),
            expr,
            span,
            when,
        }))
    }

    /// `Assert ::= "::assert{" FactPattern "}"` / `Retract ::= "::retract{"
    /// FactPattern "}"` (dsl 0.3.0 §5, Appendix C). Layer = Logic. The payload
    /// is parsed by the ONE shared Datalog grammar (`lute_manifest::fact::parse_fact`,
    /// 0.3.0 T1) — NOT the `key="value"` attr form `::set`/`::directive` use.
    /// A parse failure still produces a node carrying the D13 empty-relation
    /// sentinel (`pattern.relation == ""`) so every downstream consumer skips
    /// an already-diagnosed pattern in exactly one place. Wildcard legality
    /// (`_` in `::assert`) is NOT checked here — that's the checker's job
    /// (0.3.0 T10); the parser accepts `_` in both directives. dsl 0.26.0 §4:
    /// a trailing `when="…"` after the pattern is the write's guard (split
    /// exactly like `::set`'s, `split_set_when`).
    pub(crate) fn parse_fact_directive(&mut self, retract: bool) -> Node {
        let i = self.cursor;
        let (s, e) = self.lines[i];
        let cstart = s + leading_ws(&self.body[s..e]);
        let prefix_len = if retract {
            "::retract".len()
        } else {
            "::assert".len()
        };
        let name = (cstart, cstart + prefix_len);
        let open = name.1 + leading_ws(&self.body[name.1..e]); // at '{'
        let close = match self.find_matching_brace(open) {
            Ok(close) => close,
            Err(stop) => {
                self.report_unclosed(open, stop);
                self.cursor += 1;
                let span = self.span(cstart, e);
                return build_fact_node(
                    retract,
                    sentinel_fact_pattern(),
                    self.orig(open + 1),
                    String::new(),
                    span,
                    None,
                );
            }
        };
        self.report_leftover(name, Some(open), close + 1);
        self.cursor += 1;

        let inner_start = open + 1;
        let (inner_end, when) = match split_set_when(&self.body[inner_start..close]) {
            Some((expr_len, q_open, q_close)) => {
                let (a, b) = (inner_start + q_open, inner_start + q_close);
                let slot = CelSlot::raw(
                    CelKind::Condition,
                    self.body[a..b].to_string(),
                    self.span(a, b),
                );
                (inner_start + expr_len, Some(slot))
            }
            None => (close, None),
        };
        let inner = &self.body[inner_start..inner_end];
        let trim_lead = leading_ws(inner);
        let raw = inner.trim().to_string();
        let base = inner_start + trim_lead; // body-relative start of `raw`
        let pattern_base = self.orig(base);
        let span = self.span(cstart, close + 1);

        let pattern = match parse_fact(&raw) {
            Ok(p) => p,
            Err(DatalogError::FunctionTerm { at, name }) => {
                self.emit_o(
                    E_DATALOG_FUNCTION,
                    format!(
                        "`{name}(…)` — function/compound terms are not Datalog; terms are declared constants or (in rules) variables (dsl 0.3.0 §7.1)"
                    ),
                    self.orig(base + at),
                    self.orig(base + at + name.len().max(1)),
                    Layer::Logic,
                );
                sentinel_fact_pattern()
            }
            Err(DatalogError::Malformed { at, msg }) => {
                self.emit_o(
                    E_DATALOG_PARSE,
                    format!("malformed fact pattern: {msg} (dsl 0.3.0 §5, Appendix C)"),
                    self.orig(base + at),
                    self.orig(base + at),
                    Layer::Logic,
                );
                sentinel_fact_pattern()
            }
        };

        build_fact_node(retract, pattern, pattern_base, raw, span, when)
    }
}

// -- free helpers -------------------------------------------------------------

/// Whether the `-` at `at` in a `::set` body joins its path segment
/// (`run.lab-b2`, `run.zero-coke-001 = 1`) rather than opening the author's
/// operator (`run.clues-1` for `-= 1`, `run.clues-=1`). Before a letter or
/// `_` it joins; before a number it joins only when the path goes on, or an
/// assignment operator follows the number.
fn set_hyphen_joins(inner: &str, at: usize) -> bool {
    let b = inner.as_bytes();
    match b.get(at + 1) {
        Some(c) if c.is_ascii_alphabetic() || *c == b'_' => true,
        Some(c) if c.is_ascii_digit() => {
            let end = at
                + 1
                + b[at + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit())
                    .count();
            match b.get(end) {
                Some(c) if is_ident_byte(*c) || matches!(c, b'.' | b'[') => true,
                _ => {
                    let rest = inner[end..].trim_start();
                    rest.starts_with('=') && !rest.starts_with("==")
                        || ["+=", "-=", "*="].iter().any(|op| rest.starts_with(op))
                }
            }
        }
        _ => false,
    }
}

/// dsl 0.24.0 §1: split a `::set` tail (`<expr> when="<cel>"`) at its
/// trailing guard. Returns `(expr_len, q_open, q_close)` — the trimmed
/// expression's length and the byte range of the guard text between its
/// double quotes, all relative to `tail` — or `None` when the tail does not
/// END in a well-formed `when="…"`. The scan skips quoted CEL strings (so a
/// `"when=…"` string literal in the expression never splits) and requires a
/// non-empty expression before whitespace-separated `when`. A malformed or
/// non-trailing `when=` stays part of the expression, where the CEL parse
/// reports it.
fn split_set_when(tail: &str) -> Option<(usize, usize, usize)> {
    let b = tail.as_bytes();
    let mut quote: Option<u8> = None;
    let mut k = 0;
    while k < b.len() {
        let c = b[k];
        if let Some(q) = quote {
            if c == b'\\' {
                k += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            k += 1;
            continue;
        }
        if c == b'"' || c == b'\'' {
            quote = Some(c);
            k += 1;
            continue;
        }
        if k > 0 && (b[k - 1] == b' ' || b[k - 1] == b'\t') && tail[k..].starts_with("when") {
            let mut m = k + "when".len();
            while m < b.len() && (b[m] == b' ' || b[m] == b'\t') {
                m += 1;
            }
            if m < b.len() && b[m] == b'=' {
                m += 1;
                while m < b.len() && (b[m] == b' ' || b[m] == b'\t') {
                    m += 1;
                }
                if m < b.len() && b[m] == b'"' {
                    let q_open = m + 1;
                    if let Some(rel) = tail[q_open..].find('"') {
                        let q_close = q_open + rel;
                        let expr_len = tail[..k].trim_end().len();
                        if tail[q_close + 1..].trim().is_empty() && expr_len > 0 {
                            return Some((expr_len, q_open, q_close));
                        }
                    }
                }
            }
        }
        k += 1;
    }
    None
}

/// The D13 malformed-parse sentinel: an empty-relation [`FactPattern`] every
/// downstream consumer (checker, compiler) recognizes as "already diagnosed,
/// skip".
fn sentinel_fact_pattern() -> FactPattern {
    FactPattern {
        relation: String::new(),
        relation_span: (0, 0),
        args: Vec::new(),
        span: (0, 0),
    }
}

fn build_fact_node(
    retract: bool,
    pattern: FactPattern,
    pattern_base: usize,
    raw: String,
    span: Span,
    when: Option<CelSlot>,
) -> Node {
    if retract {
        Node::Retract(Retract {
            pattern,
            pattern_base,
            raw,
            span,
            when,
        })
    } else {
        Node::Assert(Assert {
            pattern,
            pattern_base,
            raw,
            span,
            when,
        })
    }
}
