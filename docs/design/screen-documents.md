---
status: Draft
---

# Screen documents

A fourth document kind, `kind: screen`, whose body is a tree of components
declared by a plugin and whose artifact is a list of A2UI v1.0 messages. The
language stays Lute: frontmatter, directives, blocks, `<match>`, conditions,
`{{…}}`, diagnostics, the language server and profiles are the existing ones.
Compatibility with story documents is not a goal of this branch, but story
documents keep working: they are the other vocabulary.

## 1. A vocabulary is a profile

- `permissions.kinds` in a profile is an allow-list of document kinds
  (`scene`, `quest`, `lore`, `screen`), one more category of `PermissionSet`.
  Absent means every kind. It conjoins like the other categories.
- `lute context`, the checker and the language server offer a construct only
  when a kind that admits it is allowed: beat keys with `scene` or `lore`,
  quest, objective and reward keys with `quest`, delivery flags, text
  modifiers and cast with `scene`, `quest` or `lore`, components with `screen`.
- A document of a kind the profile denies is `E-PERMISSION-KIND`.

## 2. Syntax

```lute
---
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
```

- A component without children is a leaf, `::name{…}`. A component with
  children is a block, `<name …>` … `</name>`, tags on their own lines. There
  is no self-closing block: `<name/>` is an error that names `::name`.
- Every value is written with its attribute name. No positional values.
- The document has exactly one root component (`E-SCREEN-ROOT`). There are no
  `## ` sections.
- `id="…"` is optional on every component. Omitted ids are assigned.
- `<match>` / `<when>` / `<otherwise>` choose children. `when="…"` guards one
  component.
- An attribute whose type is a list of records is written as children named
  after the attribute, one per row, in order: `::steps{id="a" title="…"}`, or
  `<steps …>` when the row has row lists of its own. Inside an element, a child
  tag that names such an attribute is a row; any other tag is a component.
- An attribute typed `record` is written the same way, once. A list of `map`
  takes rows with free attribute names: `::rows{name="Kim" due="Fri"}`.
- Lines (`@who:`), `<branch>`, `<hub>`, `<timeline>`, `<on>`, `<objective>`,
  `::set`, `::assert`, `::retract` and staging directives are errors in a
  screen document.

## 3. Values

- `data.<path>` is the A2UI data model; `data.form.email` is `/form/email`. It
  is declared like other state, in the project's schema or in the document;
  its defaults are the initial data. A list of records is allowed here.
- An attribute that is exactly one `{{path}}` is a binding. Text around it
  makes a formatted string.
- `each="data.rows"` on a component with a `{ list: component }` slot repeats
  its one child; `item.<field>` reads the row.
- An attribute of type `action` holds one call: `name({…})` sends an event
  with that context; a declared function runs it. It is parsed as an
  expression.
- `::check{call="required()" message="…"}` inside an input adds a check. The
  bound value is the first argument.

## 4. Declarations

`DirectiveDecl` gains, all optional:

| key | meaning |
| --- | --- |
| `description` | one line, shown by `lute context` and completion |
| `example` | the smallest source that checks; a block spans lines |
| `component` | marks a component: `name`, the wire name |

Components live in their own namespace, `CapabilitySnapshot.elements`: a tag in
a screen document names a component, never a directive, so a component may share
a name with a core directive (`video`). Only `match`, `when`, `otherwise` and
`check` are reserved for it.

`AttrDecl` gains `description`. `Type` gains `action` and `component`. Component
attributes may be `list` and `record`; other directives stay scalar.

`Type` also gains `scalar`, for the attributes of a component and the values of
its maps: `true`, `false` and a plain number (`412`, `-2.1`) are sent as a
boolean or a number, any other text as a string.

An attribute typed `component` holds one child, `{ list: component }` holds
many. Children written directly inside a component fill its first such
attribute; every further one is written as a block named after it
(`<content>` … `</content>`). A record field may be a slot too: the children of
that row fill it. A component without a slot is a leaf.

## 5. Tree

`Node::Element` is the block form. A leaf stays `Node::Directive`.

```rust
/// `<name attrs>` Node* `</name>`: a component with children (screen documents).
pub struct Element {
    pub tag: String,
    pub tag_span: Span,
    pub attrs: Vec<Attr>,
    pub when: Option<CelSlot>,
    pub body: Vec<Node>,
    pub span: Span,
}
```

`Document` gains `screen: Vec<Node>`, the root nodes of a screen document,
empty for every other kind.

## 6. Output

`lute compile` on a screen document writes `createSurface` with the catalog id,
the components and the initial data. Conditions are decided at compile time
from the data values the host passes; a condition without a value is
an error, and so is a value the screen does not declare or one of another type.
Every branch is checked, chosen or not. An optional slot whose component is
guarded out is left out of the message; `check` refuses a guard that could
leave a required one empty.

## 7. The resolved tree

`lute_check::screen` turns a checked document into a typed tree, the only thing
the A2UI writer reads. Nothing downstream looks at attribute text again.

```rust
pub struct ScreenTree { pub root: ScreenNode }
pub enum ScreenNode {
    Component(ScreenComponent),
    Match { subject: CelSlot, arms: Vec<ScreenArm>, span: Span },
}
/// `values` is empty for `<otherwise>`.
pub struct ScreenArm { pub values: Vec<Literal>, pub body: Vec<ScreenNode> }
pub struct ScreenComponent {
    pub wire_name: String,
    pub id: Option<String>,
    pub guard: Option<CelSlot>,
    pub props: Vec<(String, ScreenValue)>,
    pub checks: Vec<ScreenCheck>,
    pub span: Span,
}
pub enum ScreenValue {
    Literal(Literal),
    Bind(DataPath),
    Format(Vec<FormatPart>),
    Action(ScreenAction),
    Rows(Vec<Vec<(String, ScreenValue)>>),
    Record(Vec<(String, ScreenValue)>),
    Child(Box<ScreenNode>),
    Children(Vec<ScreenNode>),
    Each { rows: DataPath, child: Box<ScreenNode> },
}
pub enum FormatPart { Text(String), Bind(DataPath) }
pub enum DataPath { Root(Vec<String>), Item(Vec<String>) }
pub enum ScreenAction {
    Event { name: String, context: Vec<(String, ScreenValue)> },
    Call(ScreenCall),
}
pub struct ScreenCall { pub name: String, pub args: Vec<(String, ScreenValue)> }
pub struct ScreenCheck { pub call: ScreenCall, pub message: String }

pub fn resolve_screen(doc: &Document, folded: &FoldedEnv, input: &CheckInput)
    -> (Option<ScreenTree>, Vec<Diagnostic>);
```

`check` reports the diagnostics of `resolve_screen`; `lute compile` calls it
again on a clean document. Catalogue functions are declared by the plugin as
`functions:` (`name`, `args` as `AttrDecl`s, `returns`), kept in
`CapabilitySnapshot.functions`.

`lute_compile::a2ui::messages(tree, catalog_id, data) -> Result<Vec<serde_json::Value>, Vec<Diagnostic>>`
writes the messages. `catalogId` is a key of the plugin manifest.
