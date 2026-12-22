//! `resolve_screen`: the tree a screen document resolves to, and one source
//! document per fault it reports.

use lute_check::{
    check, fold_env, resolve_screen, CheckInput, DataPath, FormatPart, Mode, ScreenAction,
    ScreenCall, ScreenComponent, ScreenNode, ScreenTree, ScreenValue,
};
use lute_core_span::{Diagnostic, Severity};
use lute_manifest::schema::{DirectiveDecl, FunctionDecl};
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::lit_str;

const COMPONENTS: &str = r"
- name: column
  component: { name: Column }
  attrs: [ { name: children, required: true, type: { list: component } } ]
- name: row
  component: { name: Row }
  attrs:
    - { name: children, required: true, type: { list: component } }
    - { name: justify, type: { enum: [start, end] } }
- name: card
  component: { name: Card }
  attrs: [ { name: child, required: true, type: component } ]
- name: text
  component: { name: Text }
  attrs:
    - { name: text, required: true, type: string }
    - { name: variant, type: { enum: [caption, body] } }
    - { name: lines, type: int }
- name: button
  component: { name: Button }
  attrs:
    - { name: child, required: true, type: component }
    - { name: action, required: true, type: action }
- name: textField
  component: { name: TextField }
  attrs:
    - { name: label, required: true, type: string }
    - { name: value, type: string }
- name: modal
  component: { name: Modal }
  attrs:
    - { name: trigger, required: true, type: component }
    - { name: content, required: true, type: component }
- name: wizard
  component: { name: Wizard }
  attrs:
    - { name: current, type: string }
    - name: steps
      required: true
      type:
        list:
          record:
            - { name: id, required: true, type: string }
            - { name: title, required: true, type: string }
            - { name: tone, type: { enum: [good, warn] } }
            - { name: badges, type: { list: { record: [ { name: label, required: true, type: string } ] } } }
- name: table
  component: { name: Table }
  attrs:
    - { name: rows, type: { list: { map: { key: string, value: string } } } }
    - { name: source, type: { record: [ { name: origin, required: true, type: string } ] } }
- name: stat
  component: { name: Stat }
  attrs:
    - { name: value, required: true, type: scalar }
    - { name: cells, type: { list: { map: { key: string, value: scalar } } } }
";

const FUNCTIONS: &str = r"
- name: length
  returns: bool
  args:
    - { name: value, required: true, type: string }
    - { name: min, type: int }
    - { name: max, type: int }
- name: openUrl
  returns: none
  args: [ { name: url, required: true, type: string } ]
- name: formatString
  returns: string
  args: [ { name: value, required: true, type: string } ]
";

const HEAD: &str = r#"---
kind: screen
state:
  data.form.email: { type: string, default: "" }
  data.open: { type: bool, default: true }
  data.mode: { type: { enum: [fresh, known] }, default: fresh }
  data.tasks:
    type: { list: { record: [ { name: title, required: true, type: string } ] } }
    default: []
---
"#;

fn snapshot() -> CapabilitySnapshot {
    let mut snapshot = lute_manifest::core::load_core_snapshot();
    let components: Vec<DirectiveDecl> =
        yaml_serde::from_str(COMPONENTS).expect("component fixture parses");
    let functions: Vec<FunctionDecl> =
        yaml_serde::from_str(FUNCTIONS).expect("function fixture parses");
    snapshot
        .elements
        .extend(components.into_iter().map(|d| (d.name.clone(), d)));
    snapshot
        .functions
        .extend(functions.into_iter().map(|f| (f.name.clone(), f)));
    snapshot
}

fn input(snapshot: CapabilitySnapshot, body: &str) -> CheckInput {
    CheckInput::new(
        format!("{HEAD}{body}"),
        "screen".into(),
        Mode::Ci,
        lute_check::InputSources::from_parts(
            snapshot,
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
        ),
    )
}

fn resolve(body: &str) -> (Option<ScreenTree>, Vec<Diagnostic>) {
    resolve_with(snapshot(), body)
}

fn resolve_with(snapshot: CapabilitySnapshot, body: &str) -> (Option<ScreenTree>, Vec<Diagnostic>) {
    let input = input(snapshot, body);
    let (doc, parse_diags) = lute_syntax::parse(&input.text);
    assert!(parse_diags.is_empty(), "{body}\n{parse_diags:?}");
    let (folded, fold_diags, merge_diags) = fold_env(&doc, &input);
    assert!(
        fold_diags
            .iter()
            .chain(&merge_diags)
            .all(|d| d.severity != Severity::Error),
        "the frontmatter is at fault: {fold_diags:?} {merge_diags:?}"
    );
    resolve_screen(&doc, &folded, &input)
}

/// `body` resolves without a finding; its tree as [`show_node`] writes it.
#[track_caller]
fn tree(body: &str) -> String {
    let (tree, diags) = resolve(body);
    assert!(diags.is_empty(), "{diags:?}");
    let mut out = String::new();
    show_node(
        &tree.expect("a clean document has a tree").root,
        0,
        &mut out,
    );
    out
}

/// `body` has exactly one fault, `code`, whose message holds `needle`.
#[track_caller]
fn fault(body: &str, code: &str, needle: &str) {
    let (tree, diags) = resolve(body);
    let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, [code], "{body}\n{diags:?}");
    assert!(
        diags[0].message.contains(needle),
        "`{needle}` is not in: {}",
        diags[0].message
    );
    assert!(tree.is_none(), "a faulty document has no tree");
}

fn line(depth: usize, text: &str, out: &mut String) {
    out.push_str(&"  ".repeat(depth));
    out.push_str(text);
    out.push('\n');
}

fn show_node(node: &ScreenNode, depth: usize, out: &mut String) {
    match node {
        ScreenNode::Component(c) => show_component(c, depth, out),
        ScreenNode::Match { subject, arms, .. } => {
            line(depth, &format!("match {}", subject.raw), out);
            for arm in arms {
                let values: Vec<String> = arm.values.iter().map(lit_str).collect();
                line(depth, &format!("arm [{}]", values.join(", ")), out);
                for node in &arm.body {
                    show_node(node, depth + 1, out);
                }
            }
        }
    }
}

fn show_component(c: &ScreenComponent, depth: usize, out: &mut String) {
    let id = c.id.as_ref().map_or(String::new(), |id| format!(" #{id}"));
    let guard = c
        .guard
        .as_ref()
        .map_or(String::new(), |g| format!(" when {}", g.raw));
    line(depth, &format!("{}{id}{guard}", c.wire_name), out);
    for (name, value) in &c.props {
        show_prop(name, value, depth + 1, out);
    }
    for check in &c.checks {
        let text = format!("check {} {:?}", show_call(&check.call), check.message);
        line(depth + 1, &text, out);
    }
}

fn show_prop(name: &str, value: &ScreenValue, depth: usize, out: &mut String) {
    match value {
        ScreenValue::Rows(rows) => {
            for row in rows {
                line(depth, &format!("{name} row"), out);
                for (name, value) in row {
                    show_prop(name, value, depth + 1, out);
                }
            }
        }
        ScreenValue::Record(fields) => {
            line(depth, &format!("{name} record"), out);
            for (name, value) in fields {
                show_prop(name, value, depth + 1, out);
            }
        }
        ScreenValue::Child(child) => {
            line(depth, &format!("{name}:"), out);
            show_node(child, depth + 1, out);
        }
        ScreenValue::Children(children) => {
            line(depth, &format!("{name}: list"), out);
            for child in children {
                show_node(child, depth + 1, out);
            }
        }
        ScreenValue::Each { rows, child } => {
            line(depth, &format!("{name}: each {}", show_path(rows)), out);
            show_node(child, depth + 1, out);
        }
        value => line(depth, &format!("{name} = {}", show_value(value)), out),
    }
}

fn show_value(value: &ScreenValue) -> String {
    match value {
        ScreenValue::Literal(lit) => lit_str(lit),
        ScreenValue::Bind(path) => show_path(path),
        ScreenValue::Format(parts) => {
            let parts: Vec<String> = parts
                .iter()
                .map(|p| match p {
                    FormatPart::Text(text) => format!("{text:?}"),
                    FormatPart::Bind(path) => show_path(path),
                })
                .collect();
            parts.join(" + ")
        }
        ScreenValue::Action(ScreenAction::Event { name, context }) => {
            format!("event {name}({})", show_args(context))
        }
        ScreenValue::Action(ScreenAction::Call(call)) => format!("call {}", show_call(call)),
        nested => panic!("not a one-line value: {nested:?}"),
    }
}

fn show_call(call: &ScreenCall) -> String {
    format!("{}({})", call.name, show_args(&call.args))
}

fn show_args(args: &[(String, ScreenValue)]) -> String {
    let args: Vec<String> = args
        .iter()
        .map(|(name, value)| format!("{name}: {}", show_value(value)))
        .collect();
    args.join(", ")
}

fn show_path(path: &DataPath) -> String {
    match path {
        DataPath::Root(segs) => format!("/{}", segs.join("/")),
        DataPath::Item(segs) => format!("item/{}", segs.join("/")),
    }
}

/// Rows with nested rows, a second slot, `each`, an action with a context, a
/// declared function, a check and a `<match>`.
const EVERYTHING: &str = r#"<column>
  ::text{text="Hi {{data.form.email}}!" variant="caption" lines="2"}
  <wizard current="two">
    ::steps{id="one" title="First" tone="good"}
    <steps id="two" title="Second">
      ::badges{label="New"}
      ::badges{label="{{data.mode}}"}
    </steps>
  </wizard>
  <modal id="help" when="data.open">
    ::text{text="Open"}
    <content>
      ::text{text="Body"}
    </content>
  </modal>
  <row justify="end" each="data.tasks">
    ::text{text="{{item.title}}"}
  </row>
  <textField label="E-mail" value="{{data.form.email}}">
    ::check{call="length({'max': 80})" message="Too long"}
  </textField>
  <match subject="data.mode">
    <when is="fresh">
      <button action="signIn({'from': 'home', 'email': data.form.email})">
        ::text{text="Sign in"}
      </button>
    </when>
    <otherwise>
      <button action="openUrl('https://example.com')">
        ::text{text="Read more"}
      </button>
    </otherwise>
  </match>
</column>
"#;

#[test]
fn a_whole_screen_resolves_to_its_tree() {
    let expected = r#"Column
  children: list
    Text
      text = "Hi " + /form/email + "!"
      variant = "caption"
      lines = 2
    Wizard
      current = "two"
      steps row
        id = "one"
        title = "First"
        tone = "good"
      steps row
        id = "two"
        title = "Second"
        badges row
          label = "New"
        badges row
          label = /mode
    Modal #help when data.open
      trigger:
        Text
          text = "Open"
      content:
        Text
          text = "Body"
    Row
      children: each /tasks
        Text
          text = item/title
      justify = "end"
    TextField
      label = "E-mail"
      value = /form/email
      check length(value: /form/email, max: 80) "Too long"
    match data.mode
    arm ["fresh"]
      Button
        child:
          Text
            text = "Sign in"
        action = event signIn(from: "home", email: /form/email)
    arm []
      Button
        child:
          Text
            text = "Read more"
        action = call openUrl(url: "https://example.com")
"#;
    assert_eq!(tree(EVERYTHING), expected);
}

#[test]
fn a_record_is_one_child_and_a_map_row_names_its_own_entries() {
    let body = "<table>\n::source{origin=\"{{data.form.email}}\"}\n\
                ::rows{name=\"Kim\" due=\"Fri\"}\n::rows{name=\"Lee\"}\n</table>\n";
    let expected = "Table\n  rows row\n    name = \"Kim\"\n    due = \"Fri\"\n  rows row\n    \
                    name = \"Lee\"\n  source record\n    origin = /form/email\n";
    assert_eq!(tree(body), expected);
    fault(
        "<table>\n::source{origin=\"a\"}\n::source{origin=\"b\"}\n</table>\n",
        "E-SCREEN-CHILD",
        "is one record",
    );
}

#[test]
fn text_decodes_its_escapes_and_literal_braces() {
    let (tree, diags) = resolve("::text{text=\"a\\nC:\\\\new \\{{name}}\"}\n");
    assert!(diags.is_empty(), "{diags:?}");
    let Some(ScreenTree {
        root: ScreenNode::Component(text),
    }) = tree
    else {
        panic!("expected one component");
    };
    assert_eq!(
        show_value(&text.props[0].1),
        "\"a\nC:\\new {{name}}\"",
        "{text:?}"
    );
}

#[test]
fn a_screen_has_one_root_that_is_always_shown() {
    fault(
        "::text{text=\"a\"}\n::text{text=\"b\"}\n",
        "E-SCREEN-ROOT",
        "inside one layout component",
    );
    fault(
        "::text{text=\"a\" when=\"data.open\"}\n",
        "E-SCREEN-ROOT",
        "remove its `when`",
    );
}

#[test]
fn an_unknown_component_names_the_nearest_one() {
    fault(
        "<column>\n::textt{text=\"a\"}\n</column>\n",
        "E-UNKNOWN-COMPONENT",
        "did you mean `text`?",
    );
}

#[test]
fn every_arm_is_checked_whichever_is_chosen() {
    fault(
        "<column>\n<match subject=\"data.mode\">\n<when is=\"fresh\">\n::text{text=\"a\"}\n\
         </when>\n<when is=\"known\">\n::textt{text=\"b\"}\n</when>\n</match>\n</column>\n",
        "E-UNKNOWN-COMPONENT",
        "did you mean `text`?",
    );
}

#[test]
fn children_must_fit_the_slots() {
    fault(
        "<text text=\"a\">\n::text{text=\"b\"}\n</text>\n",
        "E-SCREEN-CHILD",
        "holds no components",
    );
    fault(
        "<card>\n::text{text=\"a\"}\n::text{text=\"b\"}\n</card>\n",
        "E-SCREEN-CHILD",
        "holds one component, and there are 2",
    );
    fault(
        "<modal>\n::text{text=\"a\"}\n<content>\n::text{text=\"b\"}\n</content>\n\
         <content>\n::text{text=\"c\"}\n</content>\n</modal>\n",
        "E-SCREEN-CHILD",
        "`content` of `<modal>` is filled twice",
    );
    fault(
        "<row each=\"data.tasks\">\n::text{text=\"Tasks\"}\n::text{text=\"{{item.title}}\"}\n\
         </row>\n",
        "E-SCREEN-CHILD",
        "repeats one child, and there are 2",
    );
}

#[test]
fn story_constructs_are_refused_with_what_a_screen_uses() {
    for (construct, instead) in [
        ("@narrator: Hi.", "in an attribute of a component"),
        ("::set{run.a = 1}", "through a binding"),
        ("::bg{location=\"room\"}", "write a component"),
    ] {
        fault(
            &format!("<column>\n{construct}\n</column>\n"),
            "E-SCREEN-CONTENT",
            instead,
        );
    }
}

#[test]
fn an_action_is_one_call_whose_context_is_one_map() {
    for (action, instead) in [
        ("signIn", "write `signIn()`"),
        ("1 + 2", "it holds one call"),
        ("signIn('home')", "context is one map"),
        ("signIn({from: 'home'})", "write `'from': …`"),
    ] {
        fault(
            &format!("<button action=\"{action}\">\n::text{{text=\"a\"}}\n</button>\n"),
            "E-ACTION-SHAPE",
            instead,
        );
    }
}

#[test]
fn an_id_is_unique_among_components_shown_together() {
    fault(
        "<column>\n::text{id=\"a\" text=\"x\"}\n::text{id=\"a\" text=\"y\"}\n</column>\n",
        "E-SCREEN-ID-DUP",
        "give this one another `id`",
    );
    let arms = "<match subject=\"data.open\">\n<when is=\"true\">\n::text{id=\"a\" text=\"x\"}\n\
                </when>\n<when is=\"false\">\n::text{id=\"a\" text=\"y\"}\n</when>\n</match>\n";
    tree(&format!("<column>\n{arms}</column>\n"));
    fault(
        &format!("<column>\n{arms}::text{{id=\"a\" text=\"z\"}}\n</column>\n"),
        "E-SCREEN-ID-DUP",
        "give this one another `id`",
    );
}

#[test]
fn attributes_and_row_fields_are_checked_alike() {
    fault(
        "::text{text=\"a\" varient=\"body\"}\n",
        "E-UNKNOWN-ATTR",
        "did you mean `variant`?",
    );
    fault(
        "::text{variant=\"body\"}\n",
        "E-MISSING-ATTR",
        "write `text=\"…\"`",
    );
    fault(
        "::text{text=\"a\" lines=\"two\"}\n",
        "E-ATTR-TYPE",
        "`lines`",
    );
    fault(
        "::text{text=\"a\" lines=\"{{data.form.email}}\"}\n",
        "E-ATTR-TYPE",
        "`data.form.email` is `string`",
    );
    fault(
        "<wizard>\n::steps{id=\"one\"}\n</wizard>\n",
        "E-MISSING-ATTR",
        "`::steps` requires `title`",
    );
    fault(
        "<wizard>\n<steps id=\"one\" title=\"a\">\n::badges{lable=\"b\" label=\"c\"}\n</steps>\n\
         </wizard>\n",
        "E-UNKNOWN-ATTR",
        "did you mean `label`?",
    );
    fault(
        "<wizard>\n::steps{id=\"one\" title=\"a\" tone=\"bad\"}\n</wizard>\n",
        "E-BAD-ENUM",
        "good, warn",
    );
}

#[test]
fn data_is_declared_and_item_is_a_field_of_the_row() {
    fault(
        "::text{text=\"{{data.form.emial}}\"}\n",
        "E-UNDECLARED",
        "did you mean `data.form.email`?",
    );
    fault(
        "::text{text=\"{{item.title}}\"}\n",
        "E-UNDECLARED",
        "add `each`",
    );
    fault(
        "<row each=\"data.tasks\">\n::text{text=\"{{item.titel}}\"}\n</row>\n",
        "E-UNDECLARED",
        "did you mean `title`?",
    );
    fault(
        "<column each=\"data.tasks\">\n<row>\n::text{text=\"a\" when=\"item.title == 'b'\"}\n\
         </row>\n</column>\n",
        "E-UNDECLARED",
        "no value in a condition",
    );
}

#[test]
fn text_around_a_binding_needs_the_catalogs_string_function() {
    let mut snapshot = snapshot();
    snapshot.functions.remove("formatString");
    let (tree, diags) = resolve_with(
        snapshot.clone(),
        "::text{text=\"Hi {{data.form.email}}!\"}\n",
    );
    let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E-ATTR-TYPE"], "{diags:?}");
    for advice in ["bind one path", "write plain text"] {
        assert!(diags[0].message.contains(advice), "{}", diags[0].message);
    }
    assert!(tree.is_none());
    for whole in ["{{data.form.email}}", "Hi"] {
        let (tree, diags) =
            resolve_with(snapshot.clone(), &format!("::text{{text=\"{whole}\"}}\n"));
        assert!(tree.is_some() && diags.is_empty(), "{whole}: {diags:?}");
    }
}

#[test]
fn state_holds_no_call_and_no_component() {
    for ty in ["action", "{ list: component }", "scalar"] {
        let text = format!(
            "---\nkind: screen\nstate:\n  data.x: {{ type: {ty} }}\n---\n::text{{text=\"a\"}}\n"
        );
        let (doc, _) = lute_syntax::parse(&text);
        let (_, fold_diags, _) = fold_env(&doc, &input(snapshot(), ""));
        let codes: Vec<&str> = fold_diags.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["E-STATE-DECL"], "{ty}: {fold_diags:?}");
    }
}

#[test]
fn a_scalar_is_the_boolean_number_or_text_it_reads_as() {
    let value = |text: &str| {
        let tree = tree(&format!("::stat{{value=\"{text}\"}}\n"));
        let shown = tree.strip_prefix("Stat\n  value = ").map(str::trim_end);
        shown.unwrap_or_else(|| panic!("{tree}")).to_string()
    };
    for text in ["true", "false", "0", "412", "-2.1", "0.5"] {
        assert_eq!(value(text), text);
    }
    for text in [
        "", "True", "010", "-01", "1e3", "+5", "5.", ".5", "-", "1.2.3", "1,200", " 7", "SEL-01",
    ] {
        assert_eq!(value(text), format!("{text:?}"));
    }
    let bound = tree("::stat{value=\"{{data.form.email}}\"}\n");
    assert_eq!(bound, "Stat\n  value = /form/email\n");
    let row =
        tree("<stat value=\"1\">\n::cells{name=\"Kim\" count=\"3\" open=\"true\"}\n</stat>\n");
    assert_eq!(
        row,
        "Stat\n  value = 1\n  cells row\n    name = \"Kim\"\n    count = 3\n    open = true\n"
    );
}

#[test]
fn a_match_uses_the_coverage_of_every_match() {
    let screen = |arms: &str| {
        format!("<column>\n<match subject=\"data.mode\">\n{arms}</match>\n</column>\n")
    };
    let fresh = "<when is=\"fresh\">\n::text{text=\"a\"}\n</when>\n";
    let other = "<otherwise>\n::text{text=\"b\"}\n</otherwise>\n";
    fault(&screen(fresh), "E-NONEXHAUSTIVE", "`known`");
    fault(
        &screen(&format!(
            "<when is=\"old\">\n::text{{text=\"a\"}}\n</when>\n{other}"
        )),
        "E-WHEN-LITERAL-DOMAIN",
        "`old`",
    );
    fault(
        &screen(&format!(
            "<when test=\"$ == 'fresh'\">\n::text{{text=\"a\"}}\n</when>\n{other}"
        )),
        "E-UNKNOWN-ATTR",
        "takes `is=` only",
    );
}

#[test]
fn a_check_calls_a_declared_function_on_a_bound_value() {
    let field = |value: &str, call: &str| {
        format!(
            "<textField label=\"a\"{value}>\n::check{{call=\"{call}\" message=\"b\"}}\n\
             </textField>\n"
        )
    };
    let bound = " value=\"{{data.form.email}}\"";
    fault(
        &field(bound, "lenght()"),
        "E-UNDECLARED",
        "did you mean `length`?",
    );
    fault(&field("", "length()"), "E-MISSING-ATTR", "bound to no data");
    fault(&field(bound, "openUrl()"), "E-ATTR-TYPE", "returns `bool`");
}

#[test]
fn every_fault_is_reported_at_once() {
    let (_, diags) = resolve(
        "<column>\n::textt{text=\"a\"}\n::text{variant=\"tiny\"}\n<card>\n</card>\n</column>\n",
    );
    let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(
        codes,
        [
            "E-UNKNOWN-COMPONENT",
            "E-BAD-ENUM",
            "E-MISSING-ATTR",
            "E-MISSING-ATTR"
        ],
        "{diags:?}"
    );
}

/// `check` runs the screen check: a clean screen passes, and a fault reaches
/// its result.
#[test]
fn check_reports_what_the_screen_check_finds() {
    let clean = check(&input(snapshot(), EVERYTHING));
    assert!(clean.ok, "{:?}", clean.diagnostics);
    let faulty = check(&input(snapshot(), "::textt{text=\"a\"}\n"));
    assert!(!faulty.ok);
    assert!(
        faulty
            .diagnostics
            .iter()
            .any(|d| d.code == "E-UNKNOWN-COMPONENT"),
        "{:?}",
        faulty.diagnostics
    );
}
