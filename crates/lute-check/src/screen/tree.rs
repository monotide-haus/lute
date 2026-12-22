//! The resolved tree of a screen document: what the message writer reads.

use lute_core_span::Span;
use lute_manifest::types::Literal;
use lute_syntax::ast::CelSlot;

/// A checked screen document. The root is one component, or a `<match>` whose
/// every arm holds exactly one.
#[derive(Clone, Debug)]
pub struct ScreenTree {
    pub root: ScreenNode,
}

#[derive(Clone, Debug)]
pub enum ScreenNode {
    Component(ScreenComponent),
    /// `subject` has its `@def`s expanded and reads `data.*` only; it carries
    /// no parsed AST.
    Match {
        subject: CelSlot,
        arms: Vec<ScreenArm>,
        span: Span,
    },
}

/// One arm of a [`ScreenNode::Match`], tried in order. `values` is empty for
/// `<otherwise>`, which is always the last arm.
#[derive(Clone, Debug)]
pub struct ScreenArm {
    pub values: Vec<Literal>,
    pub body: Vec<ScreenNode>,
}

#[derive(Clone, Debug)]
pub struct ScreenComponent {
    /// The component's name in the catalog.
    pub wire_name: String,
    /// The authored `id`; `None` when it is to be assigned.
    pub id: Option<String>,
    /// The `when="…"` condition, with its `@def`s expanded, reading `data.*`
    /// only and carrying no parsed AST.
    pub guard: Option<CelSlot>,
    /// The written attributes, rows and child slots, in declaration order. An
    /// omitted attribute is absent, whatever its declared default.
    pub props: Vec<(String, ScreenValue)>,
    pub checks: Vec<ScreenCheck>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ScreenValue {
    Literal(Literal),
    /// A two-way binding: the attribute is exactly one `{{path}}`.
    Bind(DataPath),
    /// Text around at least one `{{path}}`.
    Format(Vec<FormatPart>),
    Action(ScreenAction),
    /// A list of records or maps, one entry per row.
    Rows(Vec<Vec<(String, ScreenValue)>>),
    /// One record or map.
    Record(Vec<(String, ScreenValue)>),
    /// A `component` slot.
    Child(Box<ScreenNode>),
    /// A `{ list: component }` slot.
    Children(Vec<ScreenNode>),
    /// A `{ list: component }` slot that repeats `child` for each row.
    Each {
        rows: DataPath,
        child: Box<ScreenNode>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatPart {
    Text(String),
    Bind(DataPath),
}

/// A place in the data model, as segments without the `data` or `item` root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataPath {
    /// `data.form.email`: `["form", "email"]`.
    Root(Vec<String>),
    /// `item.title`, relative to the row: `["title"]`; empty for `item`.
    Item(Vec<String>),
}

#[derive(Clone, Debug)]
pub enum ScreenAction {
    /// Sent to the agent: a call to a name no plugin declares.
    Event {
        name: String,
        context: Vec<(String, ScreenValue)>,
    },
    /// Run by the renderer: a call to a declared function.
    Call(ScreenCall),
}

/// A call to a declared function, its arguments by name in declaration order.
#[derive(Clone, Debug)]
pub struct ScreenCall {
    pub name: String,
    pub args: Vec<(String, ScreenValue)>,
}

/// `::check{call="…" message="…"}`. The component's bound value is already the
/// first argument of `call`.
#[derive(Clone, Debug)]
pub struct ScreenCheck {
    pub call: ScreenCall,
    pub message: String,
}
