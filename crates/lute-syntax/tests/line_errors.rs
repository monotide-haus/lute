//! A `{` or a quoted value that its line never closes is one error at the
//! opening delimiter, text a directive line would drop is one error at its
//! first character, an escape before a multi-byte character spans the whole
//! character, and nesting past the limit is one error.

use lute_core_span::Diagnostic;
use lute_syntax::incremental::IncrementalContinuationParser;
use lute_syntax::parse;

/// `(code, spanned text)` of each diagnostic.
fn reported<'s>(src: &'s str, diags: &[Diagnostic]) -> Vec<(String, &'s str)> {
    diags
        .iter()
        .map(|d| (d.code.clone(), &src[d.span.byte_start..d.span.byte_end]))
        .collect()
}

#[test]
fn an_unclosed_line_is_one_error_and_the_next_line_parses() {
    for (line, code, at) in [
        ("::sfx{sound=\"x\"", "E-UNCLOSED-BRACE", '{'),
        ("::sfx{sound=\"x}", "E-UNCLOSED-QUOTE", '"'),
        ("::sfx{sound=@loud(\"x)}", "E-UNCLOSED-QUOTE", '"'),
        ("@x{mono: hi", "E-UNCLOSED-BRACE", '{'),
        ("::set{run.x", "E-UNCLOSED-BRACE", '{'),
        ("::set{run.x = 'ab}", "E-UNCLOSED-QUOTE", '\''),
        ("::assert{at(lab)", "E-UNCLOSED-BRACE", '{'),
        ("::retract{at(\"lab)}", "E-UNCLOSED-QUOTE", '"'),
    ] {
        let src = format!("## S\n{line}\n@y: after.\n");
        let (doc, diags) = parse(&src);
        let at = at.to_string();
        assert_eq!(
            reported(&src, &diags),
            [(code.to_string(), at.as_str())],
            "{line}"
        );
        assert!(
            matches!(
                doc.sections[0].body.last(),
                Some(lute_syntax::ast::Node::Line(l)) if l.text == "after."
            ),
            "{line}: {:?}",
            doc.sections[0].body
        );
    }
}

#[test]
fn a_tag_whose_close_is_inside_a_quote_is_reported() {
    let src =
        "## S\n<branch id=\"b\">\n<choice id=\"c\" text=\"Go>\n@y: in.\n</choice>\n</branch>\n";
    let (_, diags) = parse(src);
    assert_eq!(
        reported(src, &diags),
        [("E-UNCLOSED-QUOTE".to_string(), "\"")]
    );
}

#[test]
fn an_unterminated_comment_that_hides_the_brace_is_the_one_report() {
    let (_, diags) = parse("## S\n::sfx{sound=\"x\" /* cut");
    let codes: Vec<_> = diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E-COMMENT-UNTERMINATED"]);
}

#[test]
fn an_escape_before_a_multibyte_character_spans_it() {
    for (src, code) in [
        ("## S\n::sfx{sound=\"경로 C:\\계약\"}\n", "E-STRING-ESCAPE"),
        ("## S\n@y: :shake[a\\계]\n", "E-TEXT-ESCAPE"),
        ("## S\n@y: :speed[a]{rate=\"\\계\"}\n", "E-TEXT-ESCAPE"),
    ] {
        let (_, diags) = parse(src);
        assert_eq!(reported(src, &diags), [(code.to_string(), "\\계")], "{src}");
    }
}

#[test]
fn a_stream_reports_an_unclosed_line_only_once_it_ends() {
    let mut cut = IncrementalContinuationParser::new();
    assert!(cut.push("::sfx{sound=\"ab").units.is_empty());
    let finished = cut.finish();
    let codes: Vec<_> = finished.units[0]
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(codes, ["E-UNCLOSED-QUOTE"]);

    let mut whole = IncrementalContinuationParser::new();
    assert!(whole.push("::sfx{sound=\"ab").units.is_empty());
    let batch = whole.push("c\"}\n");
    assert!(batch.units[0].diagnostics.is_empty());
}

#[test]
fn text_a_directive_line_would_drop_is_one_error_at_its_first_character() {
    for (line, dropped) in [
        ("::sfx {sound=\"x\"}", "{sound=\"x\"}"),
        ("::sfx{sound=\"x\"} loud", "loud"),
        ("::sfx loud", "loud"),
        ("::set{run.x = 1} loud", "loud"),
        ("::set {run.x = 1}", "{run.x = 1}"),
        ("::assert{at(lab)} loud", "loud"),
        ("::retract {at(lab)}", "{at(lab)}"),
    ] {
        let src = format!("## S\n{line}\n");
        let (_, diags) = parse(&src);
        assert_eq!(
            reported(&src, &diags),
            [("E-UNCLASSIFIED".to_string(), dropped)],
            "{line}"
        );
    }
    for (line, codes) in [
        ("::sfx{sound=\"x\"} /* loud */", &[][..]),
        ("::set{run.x = 1} /* loud */", &[]),
        ("::sfx{sound=\"x\"} // loud", &[]),
        ("::sfx{sound=\"x\"}//loud", &[]),
        ("::sfx // {sound=\"x\"}", &[]),
        ("::end // why", &[]),
        ("::set{run.n += 1} // why", &[]),
        ("::assert{at(lab)} // why", &[]),
        ("::retract{at(lab)} // why", &[]),
        ("::sfx {sound=\"x\"", &["E-UNCLOSED-BRACE"]),
        ("::sfx{sound=\"x\"} /* cut", &["E-COMMENT-UNTERMINATED"]),
    ] {
        let (_, diags) = parse(&format!("## S\n{line}\n"));
        let found: Vec<_> = diags.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(found, codes, "{line}");
    }
}

/// `pairs` of `<branch>`/`<choice>`, two levels each, around one line.
fn nested(pairs: usize) -> String {
    let mut src = String::from("## S\n");
    for i in 0..pairs {
        src.push_str(&format!(
            "<branch id=\"b{i}\">\n<choice id=\"c\" text=\"t\">\n"
        ));
    }
    src.push_str("@narrator: Deep.\n");
    for _ in 0..pairs {
        src.push_str("</choice>\n</branch>\n");
    }
    src.push_str("@narrator: After.\n");
    src
}

#[test]
fn a_block_past_the_nesting_limit_is_one_error() {
    let (doc, diags) = parse(&nested(50));
    assert!(diags.is_empty(), "{diags:#?}");
    assert_eq!(doc.sections[0].body.len(), 2);

    let src = nested(5000);
    let (doc, diags) = parse(&src);
    assert_eq!(
        reported(&src, &diags),
        [("E-NESTING-DEPTH".to_string(), "<branch id=\"b50\">")]
    );
    // What follows the outermost block is read as usual.
    assert_eq!(doc.sections[0].body.len(), 2);

    let src = format!(
        "## S\n@narrator: {}x{}\n",
        ":a[".repeat(5000),
        "]".repeat(5000)
    );
    let (_, diags) = parse(&src);
    let found: Vec<_> = diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(found, ["E-NESTING-DEPTH"]);
}

#[test]
fn one_unterminated_comment_leaves_the_comments_before_it_alone() {
    let src = "## S\n::sfx{sound=\"x\"} /* ok */\n/* ok */\n// ok\n/* never\n";
    let (_, diags) = parse(src);
    assert_eq!(
        reported(src, &diags),
        [("E-COMMENT-UNTERMINATED".to_string(), "/* never\n")]
    );
}

#[test]
fn an_open_paren_in_a_ref_is_named() {
    let src = "## S\n::sfx{sound=@f(1}\n";
    let (_, diags) = parse(src);
    assert_eq!(
        reported(src, &diags),
        [("E-UNCLOSED-BRACE".to_string(), "(")]
    );
}

#[test]
fn a_self_closing_opener_holds_nothing() {
    // Each would otherwise be read inside the one before, past every limit.
    let src = format!("## S\n{}", "<on event=\"x\" />\n".repeat(20_000));
    let (doc, diags) = parse(&src);
    assert!(diags.is_empty(), "{diags:#?}");
    assert_eq!(doc.sections[0].body.len(), 20_000);
}

#[test]
fn a_close_tag_inside_an_attribute_does_not_hide_a_level() {
    let src = format!(
        "## S\n{}{}",
        "<branch id=\"b\">\n<choice id=\"c\" text=\"</choice>\">\n".repeat(5000),
        "</choice>\n</branch>\n".repeat(5000)
    );
    let (_, diags) = parse(&src);
    let found: Vec<_> = diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(found, ["E-NESTING-DEPTH"]);
}

/// A CRLF line ends before its `\r`: an error that runs to the line end
/// covers the same text as in the LF file.
#[test]
fn an_error_running_to_the_line_end_stops_before_the_line_ending() {
    for ending in ["\n", "\r\n"] {
        let src = ["## S", "<branch id=\"b\"", "@y: after.", ""].join(ending);
        let (_, diags) = parse(&src);
        let found = reported(&src, &diags);
        for code in ["E-TAG-NOT-ONE-LINE", "E-UNCLOSED-TAG"] {
            assert!(
                found.contains(&(code.to_string(), "<branch id=\"b\"")),
                "{ending:?}: {found:#?}"
            );
        }
    }
}
