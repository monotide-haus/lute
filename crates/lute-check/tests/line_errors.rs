//! What `check` reports for a cut-off line, text left on a directive line, an
//! escape before a multi-byte character, a line `variant` that is not an
//! integer, and nesting past the limit.

use lute_check::{CheckInput, Mode, SchemaImports, check};
use lute_core_span::{Diagnostic, Severity};
use lute_manifest::provider::ProviderSet;
use lute_manifest::schema::{AttrDecl, DirectiveDecl, Lowering};
use lute_manifest::types::Type;

const FRONT: &str = "kind: scene\ncharacter: x\nseason: 1\nepisode: 1\n";

/// The errors of `text`, checked with a plugin directive `::note` whose `id`
/// and `text` are both required.
fn errors(text: &str) -> Vec<Diagnostic> {
    let mut snapshot = lute_test_vocab::vocab_snapshot();
    let required = |name: &str| AttrDecl {
        name: name.into(),
        required: true,
        ty: Type::Str,
        default: None,
    };
    snapshot.directives.insert(
        "note".into(),
        DirectiveDecl {
            name: "note".into(),
            layer: None,
            attrs: vec![required("id"), required("text")],
            semantics: Vec::new(),
            state: None,
            effects: None,
            bridge: None,
            lower: Lowering::default(),
        },
    );
    let input = CheckInput::new(
        text.to_string(),
        "t".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            snapshot,
            ProviderSet::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    );
    check(&input)
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect()
}

fn scene(body: &str) -> String {
    format!("---\n{FRONT}---\n## Shot 1.\n{body}")
}

fn reported<'s>(src: &'s str, diags: &[Diagnostic]) -> Vec<(String, &'s str)> {
    diags
        .iter()
        .map(|d| (d.code.clone(), &src[d.span.byte_start..d.span.byte_end]))
        .collect()
}

#[test]
fn a_cut_off_line_is_exactly_one_error_at_its_opening_delimiter() {
    for (body, code, at) in [
        // A core directive, then a plugin directive whose missing `text`
        // is not reported on top.
        (
            "::sfx{sound=\"x\"\n@narrator: Hello.\n",
            "E-UNCLOSED-BRACE",
            "{",
        ),
        (
            "::note{id=\"a\"\n::note{id=\"b\" text=\"y\"}\n",
            "E-UNCLOSED-BRACE",
            "{",
        ),
        ("::note{id=\"a\" text=\"abc", "E-UNCLOSED-QUOTE", "\""),
        (
            "::set{scene.x = \n@narrator: Hello.\n",
            "E-UNCLOSED-BRACE",
            "{",
        ),
    ] {
        let src = scene(body);
        assert_eq!(
            reported(&src, &errors(&src)),
            [(code.to_string(), at)],
            "{body}"
        );
    }
    let src = scene("::sfx{sound=\"x\"}\n::note{id=\"a\" text=\"abc\"}\n@narrator: Hello.\n");
    let diags = errors(&src);
    assert!(diags.is_empty(), "{diags:#?}");
}

#[test]
fn text_left_on_a_directive_line_is_exactly_one_error() {
    // The attributes after the space are still read, so neither is "missing".
    let src = scene("::note {id=\"a\" text=\"b\"}\n::sfx{sound=\"x\"} loud\n");
    assert_eq!(
        reported(&src, &errors(&src)),
        [
            ("E-UNCLASSIFIED".to_string(), "{id=\"a\" text=\"b\"}"),
            ("E-UNCLASSIFIED".to_string(), "loud"),
        ]
    );
}

#[test]
fn a_backslash_before_a_hangul_syllable_is_a_string_escape_error() {
    let src = scene("::note{id=\"a\" text=\"경로 C:\\Users\\계약서\"}\n");
    assert_eq!(
        reported(&src, &errors(&src)),
        [
            ("E-STRING-ESCAPE".to_string(), "\\U"),
            ("E-STRING-ESCAPE".to_string(), "\\계"),
        ]
    );
}

#[test]
fn a_line_variant_is_an_integer() {
    for bad in ["b", "1.5"] {
        let src = scene(&format!("@narrator{{variant=\"{bad}\"}}: hi\n"));
        assert_eq!(
            reported(&src, &errors(&src)),
            [("E-ATTR-TYPE".to_string(), bad)]
        );
    }
    let src = scene("@narrator{variant=\"1\"}: hi\n");
    let diags = errors(&src);
    assert!(diags.is_empty(), "{diags:#?}");
}

#[test]
fn a_def_read_into_variant_must_be_an_integer() {
    let with_def = |def: &str| {
        format!("---\n{FRONT}defs:\n  v: {def}\n---\n## Shot 1.\n@narrator{{variant=@v}}: hi\n")
    };
    let src = with_def("{ type: int, cel: \"2\" }");
    let diags = errors(&src);
    assert!(diags.is_empty(), "{diags:#?}");
    let src = with_def("{ type: string, cel: \"'b'\" }");
    let codes: Vec<_> = errors(&src).into_iter().map(|d| d.code).collect();
    assert!(codes.iter().any(|c| c == "E-REF-TYPE"), "{codes:?}");
}

#[test]
fn nesting_past_the_limit_is_exactly_one_error() {
    // `<branch>`/`<choice>` pairs, two levels each.
    let nested = |pairs: usize| {
        let mut body = String::new();
        for i in 0..pairs {
            body.push_str(&format!(
                "<branch id=\"b{i}\">\n<choice id=\"c\" text=\"t\">\n"
            ));
        }
        body.push_str("@narrator: Deep.\n");
        body.push_str(&"</choice>\n</branch>\n".repeat(pairs));
        scene(&body)
    };
    let diags = errors(&nested(50));
    assert!(diags.is_empty(), "{diags:#?}");
    let codes: Vec<_> = errors(&nested(5000)).into_iter().map(|d| d.code).collect();
    assert_eq!(codes, ["E-NESTING-DEPTH"]);

    for deep in [
        format!("{}true{}", "(".repeat(5000), ")".repeat(5000)),
        format!("{}true", "!".repeat(5000)),
        format!("1{} == 5001", "+1".repeat(5000)),
        format!("{}true", "true ? true : ".repeat(5000)),
    ] {
        let src = scene(&format!("@narrator{{when=\"{deep}\"}}: hi\n"));
        let codes: Vec<_> = errors(&src).into_iter().map(|d| d.code).collect();
        assert_eq!(codes, ["E-NESTING-DEPTH"], "{}", &deep[..20]);
    }
}

#[test]
fn a_line_comment_may_follow_a_directive() {
    let src = format!(
        "---\n{FRONT}state:\n  run.n: {{ type: int, default: 0 }}\n---\n## Shot 1.\n\
         ::set{{run.n += 1}} // why\n::end // why\n"
    );
    let diags = errors(&src);
    assert!(diags.is_empty(), "{diags:#?}");
}
