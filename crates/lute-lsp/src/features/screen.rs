//! Completion and hover in a screen document (`kind: screen`). The vocabulary
//! is the profile's components, the rows and slots they declare, the catalog
//! functions and the `data.` model; no story construct is offered here.

use std::fmt::Write as _;

use lute_check::{SchemaImports, TypedMeta};
use lute_manifest::schema::{FunctionDecl, FunctionReturn};
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::{Field, Type};
use lute_syntax::ast::{AttrValue, Document};
use tower_lsp_server::ls_types::{CompletionItem, CompletionItemKind, Documentation};

use lute_resolve::cursor::{
    literal_label, resolve, span_contains, type_enum_values, type_label, Cursor,
};
use lute_resolve::screen::{open_block_at, row_fields, site_at, ScreenHead, TagAttr, TagDecl};

use super::completion::{
    at_ref, def_items, is_pattern_items, open_tag_at, open_tag_items, OpenTag,
};

/// Completion candidates at byte offset `off` of the screen document `src`.
pub(crate) fn completion(
    doc: &Document,
    src: &str,
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    meta: &TypedMeta,
    off: usize,
) -> Vec<CompletionItem> {
    let body_start = doc.meta.span.byte_end;
    if off < body_start || !snapshot.permissions.allows_kind("screen") {
        return Vec::new();
    }
    let Some(before) = src.get(..off) else {
        return Vec::new();
    };
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = &before[line_start..];

    // A `{{…}}` binding still open at the cursor.
    if line
        .rfind("{{")
        .is_some_and(|open| !line[open..].contains("}}"))
    {
        return read_items(doc, snapshot, meta, off);
    }

    let typed = line.trim_start();
    let tag = typed
        .strip_prefix("::")
        .map(|name| (name, false))
        .or_else(|| typed.strip_prefix('<').map(|name| (name, true)));
    if let Some((name, block)) = tag {
        if name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            let body = &src[body_start.min(line_start)..line_start];
            return tag_items(snapshot, body, block);
        }
    }

    match resolve(doc, off) {
        // A `<match>` with no `subject=` gets an empty subject slot spanning
        // its whole open tag: that is a key position, answered below.
        Some(Cursor::Cel {
            slot,
            in_match_subject,
        }) if !(in_match_subject
            && slot.raw.is_empty()
            && src
                .get(slot.span.byte_start..)
                .is_some_and(|s| s.starts_with("<match"))) =>
        {
            if at_ref(&slot.raw, off.saturating_sub(slot.span.byte_start)) {
                def_items(meta, snapshot)
            } else {
                data_items(meta, |_| true)
            }
        }
        Some(Cursor::IsPattern { subject_path }) => is_pattern_items(doc, meta, subject_path),
        _ => match open_tag_at(doc, src, off) {
            Some((OpenTag::Match, inner)) => open_tag_items(OpenTag::Match, inner),
            _ => head_items(doc, src, snapshot, imports, meta, off),
        },
    }
}

/// Tags after `<` (`block`) or `::`: the enclosing declaration's rows first,
/// then every component its rows and slots do not shadow. `body` is the source
/// up to the line being typed.
fn tag_items(snapshot: &CapabilitySnapshot, body: &str, block: bool) -> Vec<CompletionItem> {
    let (enclosing, in_arm) = open_block_at(snapshot, body);
    let mut items = Vec::new();
    if let Some(enclosing) = enclosing {
        items.extend(
            enclosing
                .named_children()
                // A further slot is only ever a block.
                .filter(|child| block || matches!(child, TagDecl::Row { .. }))
                .map(|child| tag_item(child, '0')),
        );
        // `::check` goes directly inside an input: a component with a `value`.
        if !block
            && !in_arm
            && matches!(enclosing, TagDecl::Component(_))
            && enclosing.key("value").is_some()
        {
            items.push(tag_item(TagDecl::Check, '1'));
        }
    }
    items.extend(
        snapshot
            .elements
            .values()
            // A tag naming a row or slot of the enclosing tag is that.
            .filter(|decl| {
                enclosing.is_none_or(|e| !e.named_children().any(|c| c.name() == decl.name))
            })
            .map(|decl| tag_item(TagDecl::Component(decl), '2')),
    );
    items
}

/// One tag; `rank` keeps the client's ordering the same as the list's.
fn tag_item(decl: TagDecl<'_>, rank: char) -> CompletionItem {
    let kind = match decl {
        TagDecl::Component(_) => CompletionItemKind::CLASS,
        TagDecl::Row { .. } => CompletionItemKind::STRUCT,
        TagDecl::Slot { .. } => CompletionItemKind::PROPERTY,
        TagDecl::Check => CompletionItemKind::FUNCTION,
    };
    CompletionItem {
        label: decl.name().to_string(),
        kind: Some(kind),
        detail: decl.description().map(str::to_string),
        sort_text: Some(format!("{rank}{}", decl.name())),
        ..Default::default()
    }
}

/// Keys or values inside the head of the tag at `off`.
fn head_items(
    doc: &Document,
    src: &str,
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    meta: &TypedMeta,
    off: usize,
) -> Vec<CompletionItem> {
    let Some(head) = site_at(doc, snapshot, off).head else {
        return Vec::new();
    };
    let (Some(decl), Some(inside)) = (head.decl, src.get(head.name_end()..off)) else {
        return Vec::new();
    };
    // A head is one line: `<name …>` or `::name{…}`.
    let (opened, terminator) = if head.block {
        (inside.starts_with(char::is_whitespace), b'>')
    } else {
        (inside.starts_with('{'), b'}')
    };
    if !opened || inside.contains('\n') {
        return Vec::new();
    }
    match scan_head(inside, terminator) {
        HeadPosition::Past => Vec::new(),
        HeadPosition::Key if inside.trim_end().ends_with('=') => Vec::new(),
        HeadPosition::Key => key_items(decl, &head),
        HeadPosition::Value { quote } => {
            let Some(before_eq) = inside[..quote].trim_end().strip_suffix('=') else {
                return Vec::new();
            };
            let key = before_eq
                .trim_end()
                .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .next()
                .unwrap_or_default();
            let Some(attr) = decl.key(key) else {
                return Vec::new();
            };
            if attr.name == "each" {
                return data_items(meta, |ty| matches!(ty, Type::List(_)));
            }
            if *attr.ty == Type::Action {
                let mut items = function_items(snapshot);
                // Past a `(`, an argument may read the model.
                if inside[quote..].contains('(') {
                    items.extend(read_items(doc, snapshot, meta, off));
                }
                return items;
            }
            type_enum_values(snapshot, imports, meta, attr.ty)
                .into_iter()
                .flatten()
                .map(|member| CompletionItem {
                    label: member,
                    kind: Some(CompletionItemKind::ENUM_MEMBER),
                    ..Default::default()
                })
                .collect()
        }
    }
}

/// Where the end of a tag head, cut at the cursor, leaves the cursor.
enum HeadPosition {
    /// Past the `>` or `}` that ends the head.
    Past,
    Key,
    /// Inside the value whose quote opens at `quote`.
    Value {
        quote: usize,
    },
}

fn scan_head(inside: &str, terminator: u8) -> HeadPosition {
    let mut open: Option<(u8, usize)> = None;
    let mut escaped = false;
    for (at, b) in inside.bytes().enumerate() {
        match open {
            Some((quote, _)) => {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == quote {
                    open = None;
                }
            }
            None if b == b'"' || b == b'\'' => open = Some((b, at)),
            None if b == terminator => return HeadPosition::Past,
            None => {}
        }
    }
    match open {
        Some((_, quote)) => HeadPosition::Value { quote },
        None => HeadPosition::Key,
    }
}

/// The keys `decl` takes that the head does not write yet.
fn key_items(decl: TagDecl<'_>, head: &ScreenHead<'_, '_>) -> Vec<CompletionItem> {
    decl.keys()
        .filter(|key| !(key.name == "when" && head.when.is_some()))
        .filter(|key| !head.attrs.iter().any(|a| a.key == key.name))
        .map(|key| CompletionItem {
            label: key.name.to_string(),
            kind: Some(CompletionItemKind::FIELD),
            detail: Some(type_label(key.ty)),
            documentation: key
                .description
                .map(|d| Documentation::String(d.to_string())),
            ..Default::default()
        })
        .collect()
}

fn function_items(snapshot: &CapabilitySnapshot) -> Vec<CompletionItem> {
    snapshot
        .functions
        .values()
        .map(|function| CompletionItem {
            label: function.name.clone(),
            kind: Some(CompletionItemKind::FUNCTION),
            detail: Some(signature(function)),
            documentation: function.description.clone().map(Documentation::String),
            ..Default::default()
        })
        .collect()
}

fn signature(function: &FunctionDecl) -> String {
    let args: Vec<String> = function
        .args
        .iter()
        .map(|a| {
            let optional = if a.required { "" } else { "?" };
            format!("{}{optional}: {}", a.name, type_label(&a.ty))
        })
        .collect();
    let returns = match function.returns {
        FunctionReturn::Bool => "bool",
        FunctionReturn::String => "string",
        FunctionReturn::None => "none",
    };
    format!("({}) -> {returns}", args.join(", "))
}

/// The declared `data.` paths whose type `keep` admits.
fn data_items(meta: &TypedMeta, keep: impl Fn(&Type) -> bool) -> Vec<CompletionItem> {
    meta.state
        .decls
        .iter()
        .filter(|(path, decl)| path.starts_with("data.") && keep(&decl.ty))
        .map(|(path, decl)| path_item(path.into_owned(), &decl.ty))
        .collect()
}

/// What a `{{…}}` or an action argument may read at `off`: the `data.` paths
/// and, inside a repeated child, the fields of its row.
fn read_items(
    doc: &Document,
    snapshot: &CapabilitySnapshot,
    meta: &TypedMeta,
    off: usize,
) -> Vec<CompletionItem> {
    let mut items = data_items(meta, |_| true);
    // A nested `each="item.…"` reads the row around it.
    let mut fields: Option<&[Field]> = None;
    for path in site_at(doc, snapshot, off).each {
        let ty = match path.strip_prefix("item.") {
            Some(name) => fields
                .unwrap_or_default()
                .iter()
                .find(|f| f.name == name)
                .map(|f| &f.ty),
            None => meta.state.decls.get(path).map(|decl| &decl.ty),
        };
        fields = ty.and_then(row_fields);
    }
    items.extend(
        fields
            .into_iter()
            .flatten()
            .map(|f| path_item(format!("item.{}", f.name), &f.ty)),
    );
    items
}

fn path_item(label: String, ty: &Type) -> CompletionItem {
    CompletionItem {
        label,
        kind: Some(CompletionItemKind::PROPERTY),
        detail: Some(type_label(ty)),
        ..Default::default()
    }
}

/// Hover Markdown for a tag name or an attribute at `off`; `None` elsewhere,
/// conditions and `@ref`s included.
pub(crate) fn hover(doc: &Document, snapshot: &CapabilitySnapshot, off: usize) -> Option<String> {
    let head = site_at(doc, snapshot, off).head?;
    let decl = head.decl?;
    if (head.span.byte_start..=head.name_end()).contains(&off) {
        return Some(tag_hover(decl, head.block));
    }
    if let Some(attr) = head.attrs.iter().find(|a| span_contains(a.span, off)) {
        if matches!(&attr.value, AttrValue::Ref(slot) if span_contains(slot.span, off)) {
            return None;
        }
        return decl.key(&attr.key).map(|key| key_hover(decl, key));
    }
    // `when="…"` is lifted out of the attributes: its key sits before the slot.
    let when = head.when?.span.byte_start;
    if (when.saturating_sub("when=\"".len())..when).contains(&off) {
        return decl.key("when").map(|key| key_hover(decl, key));
    }
    None
}

fn tag_hover(decl: TagDecl<'_>, block: bool) -> String {
    let name = decl.name();
    let mut s = if block {
        format!("**\\<{name}>**")
    } else {
        format!("**::{name}**")
    };
    match decl {
        TagDecl::Component(component) => {
            if let Some(wire) = &component.component {
                let _ = write!(s, " — component `{}`", wire.name);
            }
        }
        TagDecl::Row { .. } => {
            let _ = write!(s, " — one row of `{name}`");
        }
        TagDecl::Slot { .. } => {
            let _ = write!(s, " — the `{name}` children");
        }
        TagDecl::Check => {}
    }
    if let Some(description) = decl.description() {
        let _ = write!(s, "\n\n{description}");
    }
    let mut attrs = decl.attrs().peekable();
    if attrs.peek().is_some() {
        s.push_str("\n\n**attributes:**");
    }
    for attr in attrs {
        let required = if attr.required { " (required)" } else { "" };
        let _ = write!(s, "\n- `{}`: {}{required}", attr.name, type_label(attr.ty));
        if let Some(default) = attr.default {
            let _ = write!(s, " = {}", literal_label(default));
        }
        if let Some(description) = attr.description {
            let _ = write!(s, " — {description}");
        }
    }
    if let TagDecl::Component(component) = decl {
        if let Some(example) = &component.example {
            let _ = write!(s, "\n\n**example:**\n\n```lute\n{example}\n```");
        }
    }
    s
}

fn key_hover(decl: TagDecl<'_>, attr: TagAttr<'_>) -> String {
    let required = if attr.required {
        "required"
    } else {
        "optional"
    };
    let mut s = format!("**`{}`** ({required}): {}", attr.name, type_label(attr.ty));
    if let Some(description) = attr.description {
        let _ = write!(s, "\n\n{description}");
    }
    if let Some(default) = attr.default {
        let _ = write!(s, "\n\ndefault: {}", literal_label(default));
    }
    let _ = write!(s, "\n\non `{}`", decl.name());
    s
}

/// The component plugin and document the feature tests share.
#[cfg(test)]
pub(crate) mod fixture {
    use lute_manifest::schema::{DirectiveDecl, FunctionDecl};
    use lute_manifest::snapshot::CapabilitySnapshot;

    const COMPONENTS: &[&str] = &[
        r#"
name: column
component: { name: Column }
description: Stacks its children.
attrs:
  - { name: children, type: { list: component } }
  - { name: align, type: { enum: [start, center] }, description: Cross-axis alignment. }
"#,
        r#"
name: text
component: { name: Text }
description: Shows a string.
example: '::text{text="Sign in"}'
attrs:
  - { name: text, type: string, required: true, description: The string shown. }
  - { name: variant, type: { enum: [caption, body] } }
"#,
        r#"
name: button
component: { name: Button }
description: Sends an action when pressed.
attrs:
  - { name: child, type: component }
  - { name: action, type: action, required: true }
"#,
        r#"
name: textField
component: { name: TextField }
attrs:
  - { name: label, type: string }
  - { name: value, type: string }
"#,
        r#"
name: tabs
component: { name: Tabs }
description: One panel per tab.
attrs:
  - name: tabs
    description: One tab.
    type:
      list:
        record:
          - { name: title, type: string, required: true }
          - { name: tone, type: { enum: [plain, loud] } }
          - { name: child, type: component }
"#,
        r#"
name: modal
component: { name: Modal }
attrs:
  - { name: trigger, type: component }
  - { name: content, type: component }
"#,
    ];

    const FUNCTIONS: &[&str] = &[
        r#"
name: required
description: Fails on an empty value.
args: [{ name: value, type: string, required: true }]
returns: bool
"#,
        r#"
name: openUrl
args: [{ name: url, type: string, required: true }]
returns: none
"#,
    ];

    /// The frontmatter of a screen document with a small `data.` model.
    pub(crate) const HEADER: &str = "---\nkind: screen\nstate:\n  data.form.email: { type: string, default: \"\" }\n  data.form.agreed: { type: bool, default: false }\n  data.rows: { type: { list: { record: [{ name: title, type: string }] } }, default: [] }\n---\n";

    pub(crate) fn snapshot() -> CapabilitySnapshot {
        let mut snapshot = lute_manifest::core::load_core_snapshot();
        for yaml in COMPONENTS {
            let decl: DirectiveDecl = yaml_serde::from_str(yaml).unwrap();
            snapshot.elements.insert(decl.name.clone(), decl);
        }
        for yaml in FUNCTIONS {
            let function: FunctionDecl = yaml_serde::from_str(yaml).unwrap();
            snapshot.functions.insert(function.name.clone(), function);
        }
        snapshot
    }

    /// `body` under [`HEADER`], with the `|` marking the cursor removed, and
    /// that offset.
    pub(crate) fn at_cursor(body: &str) -> (String, usize) {
        let marked = format!("{HEADER}{body}");
        let off = marked.find('|').expect("a `|` marks the cursor");
        (marked.replacen('|', "", 1), off)
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::{at_cursor, snapshot};
    use crate::features::completion::complete_at;
    use crate::features::hover::hover_at;
    use lute_check::SchemaImports;
    use lute_manifest::permissions::{PermissionSet, Permissions};
    use lute_manifest::provider::ProviderSet;
    use lute_manifest::snapshot::CapabilitySnapshot;
    use lute_syntax::parse;
    use tower_lsp_server::ls_types::{CompletionItem, HoverContents};

    const COMPONENTS: [&str; 6] = ["button", "column", "modal", "tabs", "text", "textField"];

    fn items_in(snapshot: &CapabilitySnapshot, src: &str, off: usize) -> Vec<CompletionItem> {
        complete_at(
            &parse(src).0,
            src,
            snapshot,
            &ProviderSet::default(),
            &SchemaImports::default(),
            off,
        )
    }

    /// The labels offered at the `|` of the screen body `body`.
    fn offered(body: &str) -> Vec<String> {
        let (src, off) = at_cursor(body);
        items_in(&snapshot(), &src, off)
            .into_iter()
            .map(|i| i.label)
            .collect()
    }

    fn hovered(body: &str) -> Option<String> {
        let (src, off) = at_cursor(body);
        let hover = hover_at(&parse(&src).0, &snapshot(), &SchemaImports::default(), off)?;
        let HoverContents::Markup(markup) = hover.contents else {
            panic!("expected markup hover");
        };
        Some(markup.value)
    }

    #[test]
    fn components_are_offered_after_either_tag_opener() {
        for body in [
            "<|",
            "::|",
            "<column>\n  <te|\n</column>\n",
            "<column>\n  ::|\n",
        ] {
            assert_eq!(offered(body), COMPONENTS, "at {body:?}");
        }
        let (src, off) = at_cursor("::|");
        let text = items_in(&snapshot(), &src, off)
            .into_iter()
            .find(|i| i.label == "text")
            .unwrap();
        assert_eq!(text.detail.as_deref(), Some("Shows a string."));
    }

    #[test]
    fn row_and_slot_tags_come_first_inside_their_component() {
        let rows = offered("<tabs>\n  ::|\n</tabs>\n");
        // The component's own tag is shadowed by its row list.
        assert_eq!(
            rows,
            ["tabs", "button", "column", "modal", "text", "textField"]
        );
        // Inside the row, the component's rows are not offered again.
        assert_eq!(
            offered("<tabs>\n<tabs title=\"A\">\n::|\n</tabs>\n</tabs>\n"),
            COMPONENTS
        );
        // A further slot is a block, so only `<` offers it.
        assert_eq!(offered("<modal>\n  <|\n</modal>\n")[0], "content");
        assert_eq!(offered("<modal>\n  ::|\n</modal>\n"), COMPONENTS);
        // Once the block is closed, its rows are gone.
        assert_eq!(
            offered("<column>\n<tabs>\n::tabs{title=\"A\"}\n</tabs>\n::|\n</column>\n"),
            COMPONENTS
        );
    }

    #[test]
    fn check_is_offered_directly_inside_an_input() {
        assert_eq!(offered("<textField>\n  ::|\n</textField>\n")[0], "check");
        assert!(!offered("<column>\n  ::|\n</column>\n").contains(&"check".to_string()));
    }

    #[test]
    fn a_profile_without_screens_offers_no_component() {
        let mut snapshot = snapshot();
        snapshot.restrict_permissions(&Permissions {
            layers: vec![PermissionSet {
                kinds: Some(std::collections::BTreeSet::from(["scene".to_string()])),
                ..Default::default()
            }],
        });
        let (src, off) = at_cursor("::|");
        assert!(items_in(&snapshot, &src, off).is_empty());
    }

    #[test]
    fn keys_of_a_component_leave_out_children_and_written_keys() {
        assert_eq!(offered("::text{text=\"a\" |}"), ["variant", "id", "when"]);
        assert_eq!(
            offered("<column when=\"true\" |>\n</column>\n"),
            ["align", "id", "each"]
        );
        assert_eq!(offered("<button |>\n</button>\n"), ["action", "id", "when"]);
    }

    #[test]
    fn keys_of_a_row_are_its_fields() {
        assert_eq!(offered("<tabs>\n::tabs{|}\n</tabs>\n"), ["title", "tone"]);
    }

    #[test]
    fn check_keys_are_offered() {
        assert_eq!(
            offered("<textField>\n::check{|}\n</textField>\n"),
            ["call", "message"]
        );
    }

    #[test]
    fn enum_members_are_offered_for_components_and_rows() {
        assert_eq!(offered("::text{variant=\"|\"}"), ["caption", "body"]);
        assert_eq!(
            offered("<column align=\"|\">\n</column>\n"),
            ["start", "center"]
        );
        assert_eq!(
            offered("<tabs>\n::tabs{title=\"A\" tone=\"|\"}\n</tabs>\n"),
            ["plain", "loud"]
        );
    }

    #[test]
    fn functions_are_offered_in_action_and_call_values() {
        assert_eq!(
            offered("<button action=\"|\">\n</button>\n"),
            ["openUrl", "required"]
        );
        assert_eq!(
            offered("<textField>\n::check{call=\"|\"}\n</textField>\n"),
            ["openUrl", "required"]
        );
        let args = offered("<button action=\"signIn({'e': |})\">\n</button>\n");
        assert!(args.contains(&"data.form.email".to_string()), "{args:?}");
    }

    #[test]
    fn data_paths_are_offered_in_bindings_and_conditions() {
        let all = ["data.form.agreed", "data.form.email", "data.rows"];
        for body in [
            "::text{text=\"Hi {{|\"}",
            "::text{text=\"a\" when=\"|\"}",
            "<column when=\"data.|\">\n</column>\n",
            "<column>\n<match subject=\"|\">\n<otherwise>\n</otherwise>\n</match>\n</column>\n",
        ] {
            assert_eq!(offered(body), all, "at {body:?}");
        }
        assert_eq!(offered("<column each=\"|\">\n</column>\n"), ["data.rows"]);
    }

    #[test]
    fn a_repeated_child_reads_its_row_fields() {
        let inside = offered("<column each=\"data.rows\">\n::text{text=\"{{|\"}\n</column>\n");
        assert!(inside.contains(&"item.title".to_string()), "{inside:?}");
        let condition = offered("<column each=\"data.rows\">\n::text{when=\"|\"}\n</column>\n");
        assert!(
            !condition.contains(&"item.title".to_string()),
            "{condition:?}"
        );
    }

    #[test]
    fn story_items_are_never_offered_in_a_screen() {
        for body in [
            "::|",
            "@|",
            "<column>\n@|\n</column>\n",
            "<on event=\"|\">\n</on>\n",
        ] {
            let labels = offered(body);
            for story in ["camera", "bg", "accept", "narrator", "questActive", "id"] {
                assert!(!labels.contains(&story.to_string()), "{story} at {body:?}");
            }
        }
    }

    #[test]
    fn a_scene_offers_no_component() {
        for src in [
            "---\nkind: scene\n---\n## Shot 1.\n::",
            "---\nkind: scene\n---\n## Shot 1.\n<",
        ] {
            let labels: Vec<String> = items_in(&snapshot(), src, src.len())
                .into_iter()
                .map(|i| i.label)
                .collect();
            for component in COMPONENTS {
                assert!(
                    !labels.contains(&component.to_string()),
                    "{component}: {labels:?}"
                );
            }
        }
    }

    #[test]
    fn hover_on_a_tag_shows_description_attributes_and_example() {
        let text = hovered("::te|xt{text=\"a\"}").unwrap();
        for part in [
            "component `Text`",
            "Shows a string.",
            "- `text`: string (required) — The string shown.",
            "::text{text=\"Sign in\"}",
        ] {
            assert!(text.contains(part), "{part:?} in {text}");
        }
        let block = hovered("<col|umn>\n</column>\n").unwrap();
        assert!(block.contains("Stacks its children."), "{block}");
        let row = hovered("<tabs>\n::ta|bs{title=\"A\"}\n</tabs>\n").unwrap();
        assert!(
            row.contains("one row of `tabs`") && row.contains("`title`"),
            "{row}"
        );
    }

    #[test]
    fn hover_on_an_attribute_shows_its_type_and_description() {
        let align = hovered("<column al|ign=\"start\">\n</column>\n").unwrap();
        assert!(align.contains("enum [start, center]"), "{align}");
        assert!(align.contains("Cross-axis alignment."), "{align}");
        let when = hovered("::text{text=\"a\" wh|en=\"true\"}").unwrap();
        assert!(when.contains("condition"), "{when}");
        let path = hovered("::text{text=\"a\" when=\"data.form.ag|reed\"}").unwrap();
        assert!(
            path.contains("**state** `data.form.agreed`: bool"),
            "{path}"
        );
    }
}
