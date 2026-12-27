//! The `::name{…}` directive.

use crate::ast::{CelKind, Directive, Node};

use super::{Parser, attrs, is_ident_byte, leading_ws};

impl Parser<'_> {
    /// `Directive ::= "::" Ident Attrs?` (§7.2). Layer = Staging.
    ///
    /// dsl 0.12.0 §…: `::jump{to when?}`'s `when` is extracted into a typed
    /// CEL slot the SAME way `Line.when`/`Choice.when` are (`take_cel`).
    /// dsl 0.26.0 §4: every directive's `when=` is its guard, so it is
    /// extracted for every tag; which directives may carry one is the
    /// checker's call (a `<track>` clip never keeps one, `parse_track`).
    pub(crate) fn parse_directive(&mut self) -> Node {
        let i = self.cursor;
        let (s, e) = self.lines[i];
        let cstart = s + leading_ws(&self.body[s..e]);
        let b = self.body.as_bytes();
        let mut j = cstart + 2; // past "::"
        let id_start = j;
        while j < e && is_ident_byte(b[j]) {
            j += 1;
        }
        let name = (cstart, j);
        let tag = self.body[id_start..j].to_string();
        while j < e && (b[j] == b' ' || b[j] == b'\t') {
            j += 1;
        }
        let (mut attrs, end) = if j < e && b[j] == b'{' {
            let (attrs, after, stop) = self.scan_attrs(j + 1, b'}');
            if stop == attrs::ListEnd::Closed {
                self.report_leftover(name, Some(j), after);
            } else {
                self.report_unclosed(j, stop);
            }
            (attrs, after)
        } else {
            // A write without its `{…}` is no directive, which the checker
            // says (`E-UNKNOWN-DIRECTIVE`): one report.
            if !matches!(tag.as_str(), "set" | "assert" | "retract") {
                self.report_leftover(name, None, name.1);
            }
            (Vec::new(), name.1)
        };
        let when = attrs::take_cel(&mut attrs, "when", CelKind::Condition);
        let span = self.span(cstart, end);
        self.cursor += 1;
        Node::Directive(Directive {
            tag,
            attrs,
            when,
            span,
        })
    }
}
