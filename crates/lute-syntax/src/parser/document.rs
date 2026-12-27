//! The top-level loop, sections, and which construct a body line opens.

use crate::ast::{BundleBeat, Entry, Node, Quest, Section};
use lute_core_span::Layer;

use super::{
    E_CONTENT_OUTSIDE_SECTION, E_INERT_TITLE, E_REMOVED_TAG, E_SECTION_SUFFIX, E_UNCLASSIFIED,
    Hoisted, Parser, foreign, is_content_shaped_line, is_line_head, is_write_head, node_end,
    open_tag_name,
};

impl Parser<'_> {
    // -- top-level document ----------------------------------------------------

    pub(crate) fn skip_blanks(&mut self) {
        while self.cursor < self.lines.len() && self.trimmed(self.cursor).is_empty() {
            self.cursor += 1;
        }
    }

    pub(crate) fn parse_document_inner(
        &mut self,
    ) -> (Vec<Section>, Vec<Quest>, Vec<Entry>, Vec<BundleBeat>) {
        let mut sections = Vec::new();
        let mut quests = Vec::new();
        let mut entries = Vec::new();
        let mut beats = Vec::new();
        // One report per region of content outside every block: the first
        // content-shaped line is reported, and the rest of the region (its
        // other content lines and the closes that pair with them) is folded
        // into that one diagnostic. `(diag index, first line, last line)`.
        let mut outside: Option<(usize, usize, usize)> = None;
        loop {
            self.skip_blanks();
            if self.cursor >= self.lines.len() {
                break;
            }
            let trimmed = self.trimmed(self.cursor);
            let opens_block = trimmed.starts_with("## ")
                || trimmed.starts_with("# ")
                || (trimmed.starts_with('<')
                    && matches!(
                        open_tag_name(&trimmed).as_deref(),
                        Some("quest" | "entry" | "beat")
                    ));
            if opens_block {
                self.close_outside_region(outside.take());
            } else if outside.is_some()
                && (trimmed.starts_with("</") || is_content_shaped_line(&trimmed))
            {
                if let Some((_, _, last)) = outside.as_mut() {
                    *last = self.cursor;
                }
                self.cursor += 1;
                continue;
            }
            if trimmed.starts_with("## ") {
                sections.push(self.parse_section());
            } else if trimmed.starts_with('<')
                && open_tag_name(&trimmed).as_deref() == Some("quest")
            {
                quests.push(self.parse_quest());
            } else if trimmed.starts_with('<')
                && open_tag_name(&trimmed).as_deref() == Some("entry")
            {
                entries.push(self.parse_entry());
            } else if trimmed.starts_with('<') && open_tag_name(&trimmed).as_deref() == Some("beat")
            {
                beats.push(self.parse_bundle_beat());
            } else if trimmed.starts_with("# ") {
                self.report_inert_title(self.cursor, false);
                self.cursor += 1;
            } else if trimmed.starts_with('<')
                && open_tag_name(&trimmed).as_deref() == Some("scene")
            {
                self.report_removed_scene_tag(self.cursor);
                self.cursor += 1;
            } else if trimmed.starts_with("</") {
                // RC1 (dsl 0.5.0 §2.1): a top-level stray `</tag>` close is
                // never content — mirror `parse_shot_body`'s in-shot handling
                // (an unmatched close is always `E-UNCLOSED-TAG`, not
                // `E-CONTENT-OUTSIDE-SECTION`).
                self.report_stray_close();
                self.cursor += 1;
            } else if let Some(name) = self
                .template_component
                .clone()
                .filter(|_| is_content_shaped_line(&trimmed))
            {
                // A beat template's body is a beat body: it needs no shot.
                sections.push(self.parse_headless_section(name));
            } else if is_content_shaped_line(&trimmed) {
                // dsl 0.5.0 §2.1: a content-shaped line reached here only
                // because no shot/scene is currently open (this loop never
                // sees a line consumed by `parse_shot_body`) — it belongs
                // inside a shot/scene body, not at document top level. A
                // lore or quest document has no shots (lamplight F23): the
                // advice names its own block instead of a `## ` heading.
                let msg = match self.doc_kind.as_deref() {
                    Some("lore") => {
                        "content in a lore document lives inside an `<entry>` or `<beat>` block"
                    }
                    Some("quest") => "content in a quest document lives inside a `<quest>` block",
                    _ => "content lives inside a section; add a `## <title>` heading above it",
                };
                outside = Some((self.diags.len(), self.cursor, self.cursor));
                self.emit_line(E_CONTENT_OUTSIDE_SECTION, msg, self.cursor, Layer::Content);
                self.cursor += 1;
            } else {
                self.emit_unclassified(self.cursor, Layer::Content);
                self.cursor += 1;
            }
            // lamplight F23: blocks opened inside the one just parsed are
            // its siblings.
            for h in std::mem::take(&mut self.hoisted) {
                match h {
                    Hoisted::Entry(e) => entries.push(e),
                    Hoisted::Beat(b) => beats.push(b),
                    Hoisted::Quest(q) => quests.push(q),
                }
            }
        }
        self.close_outside_region(outside);
        (sections, quests, entries, beats)
    }

    /// Widen a region's one `E-CONTENT-OUTSIDE-SECTION` over every line folded
    /// into it and name that extent.
    fn close_outside_region(&mut self, region: Option<(usize, usize, usize)>) {
        let Some((at, first, last)) = region else {
            return;
        };
        if last == first {
            return;
        }
        let end = self.orig(self.line_content_end(last));
        let last_line = self.span_o(end, end).line;
        let (start, first_line) = (self.diags[at].span.byte_start, self.diags[at].span.line);
        let span = self.span_o(start, end);
        let d = &mut self.diags[at];
        d.message = format!("{} (this covers lines {first_line}–{last_line})", d.message);
        d.span = span;
    }

    /// `E-INERT-TITLE` (dsl 0.37.0 §3.1) for the `# ` line `i`: the
    /// frontmatter `title:` is the only document title. Inside a section the
    /// message also says what `#` is not (round-6 T3-60: Ink writes a tag line
    /// this way).
    fn report_inert_title(&mut self, i: usize, in_section: bool) {
        let t = self.trimmed(i);
        let text = t.strip_prefix("# ").unwrap_or(&t).trim().to_string();
        let mut msg = format!(
            "`# {text}` is not a document title — write `title: {text}` in the frontmatter \
             (dsl 0.37.0 §3.1)"
        );
        if in_section {
            msg.push_str(
                "; `#` starts neither a comment nor a tag (a comment is `// …` on its own line)",
            );
        }
        self.emit_line(E_INERT_TITLE, &msg, i, Layer::Content);
    }

    /// `E-REMOVED-TAG` (dsl 0.37.0 §2.2) for the `<scene>` / `</scene>` line `i`.
    pub(crate) fn report_removed_scene_tag(&mut self, i: usize) {
        self.emit_line(
            E_REMOVED_TAG,
            "the `<scene>` tag was removed (dsl 0.37.0 §2.2) — a document's sections are `## ` \
             headings, and its scene is the document itself",
            i,
            Layer::Logic,
        );
    }

    /// `ShotBlock ::= ShotHeading Node*`. Consumes the heading line then every
    /// body node up to the next `## ` heading or EOF.
    ///
    /// dsl 0.6.0 §3.1: `ShotHeading ::= "## " Text` (Text non-empty after
    /// trimming). The heading is an opaque title — the `Shot|Scene <int>.`/
    /// bookend grammar, `HeadingKind` classification, authored numbers, and
    /// `E-SHOT-HEADING` are all removed (shots are numbered by document order,
    /// §3.2). The non-empty guarantee is structural, not enforced here: the
    /// `## ` detector runs on the trimmed line (which carries no trailing
    /// whitespace), so a bare `## ` never matches and no empty-title shot forms.
    fn parse_section(&mut self) -> Section {
        let i = self.cursor;
        let cstart = self.line_content_start(i);
        let head_end = self.line_content_end(i);
        let full = self.trimmed(i);
        let heading_source = full.strip_prefix("## ").unwrap_or(&full);
        let heading_text = heading_source.trim();
        let mut heading = heading_text.to_string();
        let mut id = None;
        if let Some(open) = heading_source.rfind(" {#") {
            let candidate = &heading_source[open + 3..];
            if let Some(token) = candidate.strip_suffix('}') {
                let valid = !token.is_empty()
                    && token.len() <= 64
                    && token.as_bytes()[0].is_ascii_alphabetic()
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
                if valid {
                    heading = heading_source[..open].trim_end().to_string();
                    let id_start = cstart + 3 + open + 3;
                    id = Some((
                        token.to_string(),
                        self.span(id_start, id_start + token.len()),
                    ));
                } else {
                    let suffix_start = cstart + 3 + open;
                    self.emit_o(
                        E_SECTION_SUFFIX,
                        "section id suffix must be `{#id}` with an ASCII id matching [A-Za-z][A-Za-z0-9_-]{0,63}".into(),
                        self.orig(suffix_start),
                        self.orig(self.line_content_end(i)),
                        Layer::Content,
                    );
                }
            } else {
                let suffix_start = cstart + 3 + open;
                self.emit_o(
                    E_SECTION_SUFFIX,
                    "section id suffix must be the final ` {#id}` portion of the heading".into(),
                    self.orig(suffix_start),
                    self.orig(self.line_content_end(i)),
                    Layer::Content,
                );
            }
        } else if heading_source.contains("{#") {
            let open = heading_source.rfind("{#").unwrap_or(0);
            let suffix_start = cstart + 3 + open;
            self.emit_o(
                E_SECTION_SUFFIX,
                "section id suffix must be the final ` {#id}` portion of the heading".into(),
                self.orig(suffix_start),
                self.orig(self.line_content_end(i)),
                Layer::Content,
            );
        }
        let start_o = self.orig(cstart);
        let head_end_o = self.orig(head_end);
        self.cursor += 1;
        let body = self.parse_section_body();
        let end_o = body.last().map_or(head_end_o, node_end);
        Section {
            heading,
            id,
            body,
            span: self.span_o(start_o, end_o),
        }
    }

    /// A beat template's body written without a `## ` heading: the shot
    /// runs from the content line at `cursor` to the next heading, headed
    /// by the component's name (`heading`).
    fn parse_headless_section(&mut self, heading: String) -> Section {
        let start_o = self.orig(self.line_content_start(self.cursor));
        let body = self.parse_section_body();
        let end_o = body.last().map_or(start_o, node_end);
        Section {
            heading,
            id: None,
            body,
            span: self.span_o(start_o, end_o),
        }
    }

    pub(crate) fn parse_section_body(&mut self) -> Vec<Node> {
        let mut nodes = Vec::new();
        loop {
            self.skip_blanks();
            if self.cursor >= self.lines.len() {
                break;
            }
            let trimmed = self.trimmed(self.cursor);
            if trimmed.starts_with("## ") {
                break; // next shot: leave for the document loop.
            }
            if trimmed.starts_with("</") {
                self.report_stray_close();
                self.cursor += 1;
                continue;
            }
            if let Some(node) = self.next_node() {
                nodes.push(node);
            }
        }
        nodes
    }

    /// Parse ONE node starting at `cursor` per the §4.3 precedence, or emit an
    /// `E-UNCLASSIFIED` / `E-UNEXPECTED` diagnostic and skip the line.
    /// Precondition: `cursor` is on a non-blank, non-heading, non-close line.
    pub(crate) fn next_node(&mut self) -> Option<Node> {
        let trimmed = self.trimmed(self.cursor);
        if is_write_head(&trimmed, "::assert") {
            return Some(self.parse_fact_directive(false));
        }
        if is_write_head(&trimmed, "::retract") {
            return Some(self.parse_fact_directive(true));
        }
        if is_write_head(&trimmed, "::set") {
            return self.parse_set();
        }
        if trimmed.starts_with("::") {
            return Some(self.parse_directive());
        }
        // dsl §4.3 rule 5: content line. The sigil is `@` (0.2.2, foundation
        // C1); a lone leading `:` here is the sigil removed in 0.2.2 (through
        // 0.2.1), OR the older `:line[speaker]` bracket form (0.0.1) — both
        // route into `parse_line`, which accepts `@ident` as a real `Line`
        // and rejects any `:`-led shape with a `migrate` fix-it (dsl §7.1) so
        // `lute fix` (Task C3) can bulk-migrate a whole pre-0.2.2 document.
        // `::` rules already matched above, so a lone `:` here is never `::`.
        // dsl 0.26.0 §3.2: `@@who:` speaks as a component's `speaker` param.
        if is_line_head(&trimmed) {
            return self.parse_line();
        }
        if trimmed.starts_with('<') {
            match open_tag_name(&trimmed).as_deref() {
                Some("branch") => return Some(Node::Branch(self.parse_branch())),
                Some("match") => return Some(Node::Match(self.parse_match())),
                Some("timeline") => return Some(Node::Timeline(self.parse_timeline())),
                Some("hub") => return Some(Node::Hub(self.parse_hub())),
                Some("on") => return Some(Node::On(self.parse_on())),
                Some("objective") => return Some(Node::Objective(self.parse_objective())),
                Some(tag @ ("entry" | "beat" | "quest")) if self.top_block.is_some() => {
                    self.parse_nested_top_block(tag);
                    return None;
                }
                Some(tag @ ("choice" | "when" | "otherwise" | "track" | "reward" | "return")) => {
                    self.parse_misplaced_child(tag);
                    return None;
                }
                Some("scene") => {
                    self.report_removed_scene_tag(self.cursor);
                    self.cursor += 1;
                    return None;
                }
                other => {
                    let msg = match other {
                        Some(tag @ ("entry" | "beat" | "quest")) => format!(
                            "a `<{tag}>` block belongs at the top level of the document, not \
                             inside a shot"
                        ),
                        // round-6 T3-60: a Yarn `<<command>>`, an Ink thread
                        // `<- knot` or glue `<>` names its Lute form.
                        Some(tag) => foreign::foreign_line(&trimmed).map_or_else(
                            || format!("unexpected `<{tag}>` block here"),
                            |hint| format!("unrecognized line: {hint}"),
                        ),
                        None => foreign::foreign_line(&trimmed).map_or_else(
                            || "unexpected block here".to_string(),
                            |hint| format!("unrecognized line: {hint}"),
                        ),
                    };
                    self.emit_line(E_UNCLASSIFIED, &msg, self.cursor, Layer::Logic);
                    self.cursor += 1;
                    return None;
                }
            }
        }
        if trimmed.starts_with("# ") {
            self.report_inert_title(self.cursor, true);
            self.cursor += 1;
            return None;
        }
        self.emit_unclassified(self.cursor, Layer::Content);
        self.cursor += 1;
        None
    }
}
