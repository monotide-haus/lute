//! `kind: screen` documents: a component tree, and the unclosed-input errors
//! that every document kind shares (lute#311).

use lute_core_span::Diagnostic;
use lute_syntax::ast::{Arm, AttrValue, Element, Node};
use lute_syntax::{format_source, parse, FormatOptions};

/// The example of `docs/design/screen-documents.md` §2.
const SIGN_IN: &str = r#"---
kind: screen
---
<card>
  <column>
    ::text{text="Sign in"}
    ::textField{label="E-mail" value="{{data.form.email}}"}
    <row justify="end">
      <button variant="primary" action="signIn({'from': 'home'})">
        ::text{text="Sign in"}
      </button>
    </row>
  </column>
</card>
"#;

fn element<'a>(node: &'a Node, tag: &str) -> &'a Element {
    match node {
        Node::Element(e) if e.tag == tag => e,
        other => panic!("expected <{tag}>, got {other:?}"),
    }
}

fn leaf_tag(node: &Node) -> &str {
    match node {
        Node::Directive(d) => &d.tag,
        other => panic!("expected a leaf, got {other:?}"),
    }
}

fn str_attr<'a>(e: &'a Element, key: &str) -> &'a str {
    match e.attrs.iter().find(|a| a.key == key).map(|a| &a.value) {
        Some(AttrValue::Str(s)) => s,
        other => panic!("expected a string `{key}`, got {other:?}"),
    }
}

/// `(code, line, column)` of every diagnostic.
fn located(diags: &[Diagnostic]) -> Vec<(&str, u32, u32)> {
    diags
        .iter()
        .map(|d| (d.code.as_str(), d.span.line, d.span.column))
        .collect()
}

#[test]
fn nested_screen_parses_to_a_component_tree() {
    let (doc, diags) = parse(SIGN_IN);
    assert!(diags.is_empty(), "{diags:?}");
    assert!(doc.sections.is_empty());
    assert_eq!(doc.screen.len(), 1);

    let card = element(&doc.screen[0], "card");
    assert_eq!(
        &SIGN_IN[card.tag_span.byte_start..card.tag_span.byte_end],
        "card"
    );
    assert!(SIGN_IN[card.span.byte_start..card.span.byte_end].ends_with("</card>"));
    assert_eq!(card.body.len(), 1);

    let column = element(&card.body[0], "column");
    assert_eq!(column.body.len(), 3);
    assert_eq!(leaf_tag(&column.body[0]), "text");
    assert_eq!(leaf_tag(&column.body[1]), "textField");

    let row = element(&column.body[2], "row");
    assert_eq!(str_attr(row, "justify"), "end");
    let button = element(&row.body[0], "button");
    assert_eq!(str_attr(button, "action"), "signIn({'from': 'home'})");
    assert_eq!(leaf_tag(&button.body[0]), "text");
}

#[test]
fn when_guards_and_match_arms_take_components() {
    let src = "---\nkind: screen\n---\n<column when=\"data.open\">\n<match subject=\"data.mode\">\n\
               <when is=\"a\">\n<row>\n</row>\n</when>\n<otherwise>\n<card>\n</card>\n</otherwise>\n\
               </match>\n</column>\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");

    let column = element(&doc.screen[0], "column");
    assert_eq!(
        column.when.as_ref().map(|w| w.raw.as_str()),
        Some("data.open")
    );
    assert!(column.attrs.is_empty());
    let Node::Match(m) = &column.body[0] else {
        panic!("expected <match>, got {:?}", column.body[0]);
    };
    let [Arm::When { body: when, .. }, Arm::Otherwise { body: other, .. }] = m.arms.as_slice()
    else {
        panic!("expected two arms, got {:?}", m.arms);
    };
    element(&when[0], "row");
    element(&other[0], "card");
}

#[test]
fn missing_close_is_reported_at_the_opening_tag() {
    let src = SIGN_IN.replace("    </row>\n", "");
    let (_, diags) = parse(&src);
    assert_eq!(located(&diags), [("E-UNCLOSED-TAG", 8, 5)], "{diags:?}");
    assert!(diags[0].message.contains("`<row>`"), "{}", diags[0].message);
}

#[test]
fn self_closing_component_is_an_error_recovered_as_a_leaf() {
    let src = "---\nkind: screen\n---\n<column>\n<divider axis=\"x\"/>\n</column>\n";
    let (doc, diags) = parse(src);
    assert_eq!(located(&diags), [("E-UNCLASSIFIED", 5, 1)], "{diags:?}");
    assert!(
        diags[0].message.contains("::divider{"),
        "{}",
        diags[0].message
    );
    assert_eq!(
        leaf_tag(&element(&doc.screen[0], "column").body[0]),
        "divider"
    );
}

#[test]
fn section_heading_in_a_screen_is_an_error_that_ends_nothing() {
    let src = "---\nkind: screen\n---\n<column>\n## Shot 1.\n::text{text=\"a\"}\n</column>\n";
    let (doc, diags) = parse(src);
    assert_eq!(located(&diags), [("E-UNCLASSIFIED", 5, 1)], "{diags:?}");
    assert!(
        diags[0].message.contains("no sections"),
        "{}",
        diags[0].message
    );
    assert!(doc.sections.is_empty());
    assert_eq!(element(&doc.screen[0], "column").body.len(), 1);
}

#[test]
fn unclosed_brace_is_reported_at_the_brace() {
    for (line, column) in [
        ("::sfx{sound=\"x\"", 6),
        ("@narrator{mood=\"calm\": Hello.", 10),
        ("::set{run.a = 1", 6),
    ] {
        let (_, diags) = parse(&format!("## S\n{line}\n@narrator: Next.\n"));
        assert_eq!(
            located(&diags),
            [("E-UNCLOSED-BRACE", 2, column)],
            "{line}: {diags:?}"
        );
    }
}

#[test]
fn unclosed_string_is_reported_at_the_quote() {
    for (line, column) in [
        ("::note{id=\"a\" text=\"abc", 20),
        ("::note{text=\"abc}", 13),
        ("::set{run.a = \"abc}", 15),
    ] {
        let (_, diags) = parse(&format!("## S\n{line}\n"));
        assert_eq!(
            located(&diags),
            [("E-UNCLOSED-STRING", 2, column)],
            "{line}: {diags:?}"
        );
    }
    // A tag whose open quote swallows its `>` is otherwise a well-formed line.
    let (_, diags) = parse("---\nkind: screen\n---\n<row justify=\"end>\n</row>\n");
    assert_eq!(located(&diags), [("E-UNCLOSED-STRING", 4, 14)], "{diags:?}");
}

#[test]
fn formatting_a_nested_screen_indents_by_level_and_is_idempotent() {
    let flat: String = SIGN_IN
        .lines()
        .map(|l| format!("{}\n", l.trim_start()))
        .collect();
    let first = format_source(&flat, &FormatOptions::default())
        .expect("screen source formats")
        .text;
    assert_eq!(first, SIGN_IN);
    let second =
        format_source(&first, &FormatOptions::default()).expect("formatted source formats");
    assert!(!second.changed);
}

#[test]
fn scene_documents_do_not_open_components() {
    let (doc, diags) = parse("---\nkind: scene\n---\n## S\n<card>\n@narrator: Hi.\n");
    assert!(doc.screen.is_empty());
    assert_eq!(located(&diags), [("E-UNCLASSIFIED", 5, 1)], "{diags:?}");
    assert_eq!(doc.sections[0].body.len(), 1);
}
