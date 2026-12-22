//! The A2UI writer over hand-built screen trees: whole messages in, whole
//! messages out.

use lute_check::screen::{
    DataPath, FormatPart, ScreenAction, ScreenArm, ScreenCall, ScreenCheck, ScreenComponent,
    ScreenNode, ScreenTree, ScreenValue,
};
use lute_compile::a2ui::messages;
use lute_core_span::{Diagnostic, Span};
use lute_manifest::types::Literal;
use lute_syntax::ast::{CelKind, CelSlot};
use serde_json::{json, Value};

const CATALOG: &str = "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json";

/// A span told apart by where it starts.
fn span(at: usize) -> Span {
    Span {
        byte_start: at,
        byte_end: at + 1,
        line: 1,
        column: 1,
        utf16_range: (0, 1),
    }
}

fn component(wire_name: &str, props: Vec<(&str, ScreenValue)>) -> ScreenComponent {
    ScreenComponent {
        wire_name: wire_name.to_string(),
        id: None,
        guard: None,
        props: fields(props),
        checks: Vec::new(),
        span: span(0),
    }
}

fn node(wire_name: &str, props: Vec<(&str, ScreenValue)>) -> ScreenNode {
    ScreenNode::Component(component(wire_name, props))
}

fn with_id(id: &str, mut component: ScreenComponent) -> ScreenNode {
    component.id = Some(id.to_string());
    ScreenNode::Component(component)
}

fn guarded(when: &str, at: usize, mut component: ScreenComponent) -> ScreenNode {
    component.guard = Some(CelSlot::raw(CelKind::Condition, when.to_string(), span(at)));
    ScreenNode::Component(component)
}

fn fields(fields: Vec<(&str, ScreenValue)>) -> Vec<(String, ScreenValue)> {
    fields
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}

fn text(text: &str) -> ScreenValue {
    ScreenValue::Literal(Literal::Str(text.to_string()))
}

fn label(content: &str) -> ScreenNode {
    node("Text", vec![("text", text(content))])
}

fn path(segments: &[&str]) -> Vec<String> {
    segments.iter().map(|s| (*s).to_string()).collect()
}

fn bind(segments: &[&str]) -> ScreenValue {
    ScreenValue::Bind(DataPath::Root(path(segments)))
}

fn child(node: ScreenNode) -> ScreenValue {
    ScreenValue::Child(Box::new(node))
}

fn write(root: ScreenNode, data: &Value) -> Result<Vec<Value>, Vec<Diagnostic>> {
    messages(
        &ScreenTree { root },
        CATALOG,
        data.as_object().expect("test data is an object"),
    )
}

fn surface(components: Value, data: &Value) -> Vec<Value> {
    vec![json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "main",
            "catalogId": CATALOG,
            "components": components,
            "dataModel": data,
        }
    })]
}

/// The code and start offset of every diagnostic.
fn failures(result: Result<Vec<Value>, Vec<Diagnostic>>) -> Vec<(String, usize)> {
    result
        .expect_err("the writer should refuse")
        .into_iter()
        .map(|d| (d.code, d.span.byte_start))
        .collect()
}

#[test]
fn nested_screen_with_bindings() {
    let greeting = ScreenValue::Format(vec![
        FormatPart::Text("Hi ${not a binding} ".to_string()),
        FormatPart::Bind(DataPath::Root(path(&["user", "a/b~c"]))),
        FormatPart::Text("!".to_string()),
    ]);
    let email = component(
        "TextField",
        vec![
            ("label", text("E-mail")),
            ("value", bind(&["form", "email"])),
        ],
    );
    let root = node(
        "Card",
        vec![(
            "child",
            child(node(
                "Column",
                vec![(
                    "children",
                    ScreenValue::Children(vec![
                        node("Text", vec![("text", greeting)]),
                        with_id("email", email),
                        node(
                            "Row",
                            vec![
                                ("justify", text("end")),
                                ("children", ScreenValue::Children(vec![label("ok")])),
                            ],
                        ),
                    ]),
                )],
            )),
        )],
    );
    let data = json!({"form": {"email": ""}, "user": {"a/b~c": "Kim"}});
    let expected = json!([
        {"id": "root", "component": "Card", "child": "root_0"},
        {"id": "root_0", "component": "Column",
         "children": ["root_0_0", "email", "root_0_2"]},
        {"id": "root_0_0", "component": "Text",
         "text": {"@call": "formatString",
                  "args": {"value": "Hi \\${not a binding} ${/user/a~1b~0c}!"}}},
        {"id": "email", "component": "TextField", "label": "E-mail",
         "value": {"@path": "/form/email"}},
        {"id": "root_0_2", "component": "Row", "justify": "end", "children": ["root_0_2_0"]},
        {"id": "root_0_2_0", "component": "Text", "text": "ok"},
    ]);
    assert_eq!(write(root, &data), Ok(surface(expected, &data)));
}

#[test]
fn actions_send_nested_context_or_run_a_function() {
    let nested = Literal::Map(
        [(
            "tags".to_string(),
            Literal::List(vec![Literal::Str("a".to_string()), Literal::Int(2)]),
        )]
        .into(),
    );
    let send = ScreenValue::Action(ScreenAction::Event {
        name: "signIn".to_string(),
        context: fields(vec![
            ("from", text("home")),
            ("meta", ScreenValue::Literal(nested)),
            ("email", bind(&["form", "email"])),
        ]),
    });
    let ping = ScreenValue::Action(ScreenAction::Event {
        name: "ping".to_string(),
        context: Vec::new(),
    });
    let open = ScreenValue::Action(ScreenAction::Call(ScreenCall {
        name: "openUrl".to_string(),
        args: fields(vec![("url", text("https://example.com"))]),
    }));
    let button = |action| {
        node(
            "Button",
            vec![("child", child(label("go"))), ("action", action)],
        )
    };
    let root = node(
        "Row",
        vec![(
            "children",
            ScreenValue::Children(vec![button(send), button(ping), button(open)]),
        )],
    );
    let data = json!({});
    let expected = json!([
        {"id": "root", "component": "Row", "children": ["root_0", "root_1", "root_2"]},
        {"id": "root_0", "component": "Button", "child": "root_0_0",
         "action": {"event": {"name": "signIn", "context": {
             "from": "home",
             "meta": {"tags": ["a", 2]},
             "email": {"@path": "/form/email"},
         }}}},
        {"id": "root_0_0", "component": "Text", "text": "go"},
        {"id": "root_1", "component": "Button", "child": "root_1_0",
         "action": {"event": {"name": "ping"}}},
        {"id": "root_1_0", "component": "Text", "text": "go"},
        {"id": "root_2", "component": "Button", "child": "root_2_0",
         "action": {"functionCall": {"@call": "openUrl",
                                     "args": {"url": "https://example.com"}}}},
        {"id": "root_2_0", "component": "Text", "text": "go"},
    ]);
    assert_eq!(write(root, &data), Ok(surface(expected, &data)));
}

#[test]
fn checks_sit_under_the_checks_key() {
    let mut field = component("TextField", vec![("value", bind(&["form", "email"]))]);
    field.checks = vec![ScreenCheck {
        call: ScreenCall {
            name: "required".to_string(),
            args: fields(vec![("value", bind(&["form", "email"]))]),
        },
        message: "E-mail is required".to_string(),
    }];
    let data = json!({"form": {"email": ""}});
    let expected = json!([
        {"id": "root", "component": "TextField", "value": {"@path": "/form/email"},
         "@checks": [{
             "condition": {"@call": "required", "args": {"value": {"@path": "/form/email"}}},
             "message": "E-mail is required",
         }]},
    ]);
    assert_eq!(
        write(ScreenNode::Component(field), &data),
        Ok(surface(expected, &data))
    );
}

#[test]
fn each_repeats_a_template_with_row_relative_paths() {
    let item = |segments: &[&str]| DataPath::Item(path(segments));
    let template = node(
        "Row",
        vec![(
            "children",
            ScreenValue::Children(vec![
                node("Text", vec![("text", ScreenValue::Bind(item(&["title"])))]),
                node(
                    "Text",
                    vec![(
                        "text",
                        ScreenValue::Format(vec![
                            FormatPart::Text("by ".to_string()),
                            FormatPart::Bind(item(&["author", "name"])),
                        ]),
                    )],
                ),
            ]),
        )],
    );
    let root = node(
        "List",
        vec![(
            "children",
            ScreenValue::Each {
                rows: DataPath::Root(path(&["rows"])),
                child: Box::new(template),
            },
        )],
    );
    let data = json!({"rows": [{"title": "t", "author": {"name": "n"}}]});
    let expected = json!([
        {"id": "root", "component": "List",
         "children": {"componentId": "root_0", "path": "/rows"}},
        {"id": "root_0", "component": "Row", "children": ["root_0_0", "root_0_1"]},
        {"id": "root_0_0", "component": "Text", "text": {"@path": "title"}},
        {"id": "root_0_1", "component": "Text",
         "text": {"@call": "formatString", "args": {"value": "by ${author/name}"}}},
    ]);
    assert_eq!(write(root, &data), Ok(surface(expected, &data)));
}

#[test]
fn rows_hold_children_and_generated_ids_avoid_authored_ones() {
    let tab = |title: &str, content: ScreenNode| {
        fields(vec![("title", text(title)), ("child", child(content))])
    };
    let root = node(
        "Tabs",
        vec![(
            "tabs",
            ScreenValue::Rows(vec![
                tab("One", label("first")),
                // Takes the id the first tab's child would have had.
                tab(
                    "Two",
                    with_id("root_0", component("Text", vec![("text", text("second"))])),
                ),
            ]),
        )],
    );
    let data = json!({});
    let expected = json!([
        {"id": "root", "component": "Tabs", "tabs": [
            {"title": "One", "child": "root_0_"},
            {"title": "Two", "child": "root_0"},
        ]},
        {"id": "root_0_", "component": "Text", "text": "first"},
        {"id": "root_0", "component": "Text", "text": "second"},
    ]);
    assert_eq!(write(root, &data), Ok(surface(expected, &data)));
}

#[test]
fn a_record_is_one_object_and_its_slots_are_written() {
    let header = fields(vec![
        ("title", bind(&["title"])),
        (
            "child",
            child(with_id(
                "root_0",
                component("Text", vec![("text", text("second"))]),
            )),
        ),
    ]);
    let root = node(
        "Panel",
        vec![
            // Its generated id is taken by the one authored inside the record.
            ("child", child(label("first"))),
            ("header", ScreenValue::Record(header)),
        ],
    );
    let data = json!({"title": "t"});
    let expected = json!([
        {"id": "root", "component": "Panel", "child": "root_0_",
         "header": {"title": {"@path": "/title"}, "child": "root_0"}},
        {"id": "root_0_", "component": "Text", "text": "first"},
        {"id": "root_0", "component": "Text", "text": "second"},
    ]);
    assert_eq!(write(root, &data), Ok(surface(expected, &data)));
}

fn matched() -> ScreenNode {
    let arm = |values: &[&str], body| ScreenArm {
        values: values
            .iter()
            .map(|v| Literal::Str((*v).to_string()))
            .collect(),
        body,
    };
    let choice = ScreenNode::Match {
        subject: CelSlot::raw(CelKind::MatchSubject, "data.kind".to_string(), span(7)),
        arms: vec![
            arm(&["a"], vec![label("A")]),
            arm(&["b", "c"], vec![label("B1"), label("B2")]),
            arm(&[], vec![label("other")]),
        ],
        span: span(6),
    };
    node(
        "Column",
        vec![(
            "children",
            ScreenValue::Children(vec![choice, label("after")]),
        )],
    )
}

#[test]
fn match_writes_only_the_chosen_arm() {
    let cases = [
        ("a", vec![("root_0_0", "A")]),
        ("c", vec![("root_0_0", "B1"), ("root_0_1", "B2")]),
        ("z", vec![("root_0_0", "other")]),
    ];
    for (kind, chosen) in cases {
        let mut ids: Vec<&str> = chosen.iter().map(|(id, _)| *id).collect();
        ids.push("root_1");
        let mut components = vec![json!({"id": "root", "component": "Column", "children": ids})];
        for (id, content) in chosen.into_iter().chain([("root_1", "after")]) {
            components.push(json!({"id": id, "component": "Text", "text": content}));
        }
        let data = json!({"kind": kind});
        assert_eq!(
            write(matched(), &data),
            Ok(surface(Value::Array(components), &data)),
            "kind = {kind}"
        );
    }
}

#[test]
fn match_without_a_value_or_an_arm_is_an_error_at_the_subject() {
    let data_error = vec![("E-SCREEN-DATA".to_string(), 7)];
    assert_eq!(failures(write(matched(), &json!({}))), data_error);
    assert_eq!(
        failures(write(matched(), &json!({"kind": null}))),
        data_error
    );

    let closed = ScreenNode::Match {
        subject: CelSlot::raw(CelKind::MatchSubject, "data.n".to_string(), span(7)),
        arms: vec![ScreenArm {
            values: vec![Literal::Int(1)],
            body: vec![label("one")],
        }],
        span: span(6),
    };
    assert_eq!(failures(write(closed, &json!({"n": 2}))), data_error);
}

#[test]
fn guards_are_decided_from_the_data() {
    let root = || {
        let guard = |when: &str, content: &str| {
            guarded(when, 3, component("Text", vec![("text", text(content))]))
        };
        node(
            "Column",
            vec![(
                "children",
                ScreenValue::Children(vec![
                    guard("data.count > 1 && data.role in ['admin', 'owner']", "many"),
                    guard("has(data.user.name)", "named"),
                    // Settled by the left side, so `data.absent` is never needed.
                    guard("data.count > 1 || data.absent", "either"),
                ]),
            )],
        )
    };
    let data = json!({"count": 2, "role": "owner", "user": {}});
    let expected = json!([
        {"id": "root", "component": "Column", "children": ["root_0", "root_2"]},
        {"id": "root_0", "component": "Text", "text": "many"},
        {"id": "root_2", "component": "Text", "text": "either"},
    ]);
    assert_eq!(write(root(), &data), Ok(surface(expected, &data)));

    // With `count` at 1 the first is false whatever `role` is; the third now
    // needs `absent`.
    assert_eq!(
        failures(write(root(), &json!({"count": 1, "user": {}}))),
        vec![("E-SCREEN-DATA".to_string(), 3)]
    );
}

#[test]
fn an_optional_slot_guarded_out_is_left_out() {
    let hidden = guarded("data.show", 3, component("Text", vec![("text", text("x"))]));
    let root = node("Card", vec![("child", child(hidden))]);
    let data = json!({"show": false});
    let expected = json!([{"id": "root", "component": "Card"}]);
    assert_eq!(write(root, &data), Ok(surface(expected, &data)));
}

#[test]
fn ids_that_cannot_be_kept_are_errors() {
    let named = |id: &str| with_id(id, component("Text", vec![("text", text("x"))]));
    let column = |children| {
        component(
            "Column",
            vec![("children", ScreenValue::Children(children))],
        )
    };
    let id_error = vec![("E-SCREEN-ID".to_string(), 0)];
    let data = json!({});

    let twice = column(vec![named("a"), named("a")]);
    assert_eq!(
        failures(write(ScreenNode::Component(twice), &data)),
        id_error
    );

    let taken = column(vec![named("root")]);
    assert_eq!(
        failures(write(ScreenNode::Component(taken), &data)),
        id_error
    );

    let renamed = with_id("page", column(Vec::new()));
    assert_eq!(failures(write(renamed, &data)), id_error);
}
