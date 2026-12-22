//! The A2UI v1.0 writer for screen documents: a resolved [`ScreenTree`]
//! becomes the message list. `<match>` and `when=` are decided here from the
//! initial data model; nothing here reads attribute text.

use std::collections::HashSet;

use cel_parser::ast::{operators as op, CallExpr, Expr};
use cel_parser::reference::Val;
use lute_cel::{CelArena, CelParseError};
use lute_check::screen::{
    DataPath, FormatPart, ScreenAction, ScreenArm, ScreenCall, ScreenComponent, ScreenNode,
    ScreenTree, ScreenValue, FORMAT_FUNCTION,
};
use lute_check::{apply_op, Decided, StateView};
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::suggest::did_you_mean;
use lute_manifest::types::{type_accepts, type_str, Literal, Type};
use lute_syntax::ast::CelSlot;
use serde_json::{Map, Value};

/// The id A2UI's implicit surface component refers to.
const ROOT_ID: &str = "root";
const SURFACE_ID: &str = "main";

/// The initial data model: `given`, and the declared default of every `data.*`
/// path it does not set.
pub fn initial_data(state: &StateView, given: &Map<String, Value>) -> Map<String, Value> {
    const ROOT: &str = "data.";
    let mut data = given.clone();
    for (path, decl) in state.with_prefix(ROOT) {
        if let Some(default) = &decl.default {
            set_if_absent(&mut data, &path[ROOT.len()..], default);
        }
    }
    data
}

/// What of `given` is not in the data model `state` declares: a value at a path
/// it does not declare, or one of another type. The declared path would keep
/// its default, and the screen would show it as if nothing were wrong.
pub fn data_faults(state: &StateView, given: &Map<String, Value>) -> Vec<String> {
    let mut faults = Vec::new();
    group_faults(state, "data", given, &mut faults);
    faults
}

fn group_faults(
    state: &StateView,
    at: &str,
    group: &Map<String, Value>,
    faults: &mut Vec<String>,
) {
    for (key, value) in group {
        let path = format!("{at}.{key}");
        if let Some(decl) = state.get(&path) {
            // `null` is no value: `has()` is false for it.
            if !value.is_null() && !is_of_type(&decl.ty, value) {
                faults.push(format!(
                    "the data gives `{path}` {}, and the screen declares it `{}`",
                    kind_of(value),
                    type_str(&decl.ty)
                ));
            }
        } else if state.has_descendant(&path) {
            match value {
                Value::Object(inner) => group_faults(state, &path, inner, faults),
                _ => faults.push(format!(
                    "the data gives `{path}` {}, and the screen declares values inside it",
                    kind_of(value)
                )),
            }
        } else {
            let declared: Vec<_> = state.with_prefix("data.").map(|(path, _)| path).collect();
            let near = did_you_mean(&path, declared.iter().map(AsRef::as_ref));
            faults.push(format!(
                "the data gives `{path}`, which the screen does not declare{near}; the keys of the \
                 data are the names after `data.`, one object per dot"
            ));
        }
    }
}

/// Whether `value` is one of `ty`; a whole number is a `double` too.
fn is_of_type(ty: &Type, value: &Value) -> bool {
    match (ty, value) {
        (Type::Double, Value::Number(_)) => true,
        (Type::List(item), Value::Array(items)) => items.iter().all(|v| is_of_type(item, v)),
        (Type::Record(fields), Value::Object(row)) => {
            row.keys().all(|key| fields.iter().any(|f| f.name == *key))
                && fields.iter().all(|f| match row.get(&f.name) {
                    Some(value) => is_of_type(&f.ty, value),
                    None => !f.required,
                })
        }
        (Type::Map { value: item, .. }, Value::Object(entries)) => {
            entries.values().all(|v| is_of_type(item, v))
        }
        _ => serde_json::from_value(value.clone()).is_ok_and(|l: Literal| type_accepts(ty, &l)),
    }
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "no value",
        Value::Bool(_) => "a bool",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

fn set_if_absent(mut at: &mut Map<String, Value>, path: &str, default: &Literal) {
    let mut segments = path.split('.').peekable();
    while let Some(segment) = segments.next() {
        if segments.peek().is_none() {
            at.entry(segment).or_insert_with(|| literal(default));
            return;
        }
        let group = at
            .entry(segment)
            .or_insert_with(|| Value::Object(Map::new()));
        // The host gave the whole group as something else.
        let Value::Object(group) = group else { return };
        at = group;
    }
}

fn literal(value: &Literal) -> Value {
    serde_json::to_value(value).expect("a Literal has only string keys, so it always serializes")
}

/// Writes `tree` as A2UI v1.0 messages: one `createSurface` holding the
/// catalogue id, the flat component list and `data` as the initial data model.
///
/// # Errors
/// Returns every diagnostic found while writing: a condition that `data` does
/// not decide, a root left without exactly one component, or an id that cannot
/// be kept.
pub fn messages(
    tree: &ScreenTree,
    catalog_id: &str,
    data: &Map<String, Value>,
) -> Result<Vec<Value>, Vec<Diagnostic>> {
    let mut used = HashSet::from([ROOT_ID.to_string()]);
    collect_ids(&tree.root, &mut used);
    let mut writer = Writer {
        data: Data(data),
        used,
        authored: HashSet::new(),
        components: Vec::new(),
        errors: Vec::new(),
    };
    let mut roots = Vec::new();
    writer.node(&tree.root, ROOT_ID.to_string(), true, &mut roots);
    if writer.errors.is_empty() && roots.len() != 1 {
        writer.errors.push(error(
            "E-SCREEN-ROOT",
            span_of(&tree.root),
            format!(
                "a screen has exactly one root component; the conditions leave {}",
                roots.len()
            ),
        ));
    }
    if !writer.errors.is_empty() {
        return Err(writer.errors);
    }
    let surface = object([
        ("surfaceId", SURFACE_ID.into()),
        ("catalogId", catalog_id.into()),
        ("components", Value::Array(writer.components)),
        ("dataModel", Value::Object(data.clone())),
    ]);
    Ok(vec![object([
        ("version", "1.0".into()),
        ("createSurface", surface),
    ])])
}

struct Writer<'t, 'd> {
    data: Data<'d>,
    /// Ids a generated id must not take: every authored one, in any arm, and
    /// every id generated so far.
    used: HashSet<String>,
    /// Authored ids already written.
    authored: HashSet<&'t str>,
    components: Vec<Value>,
    errors: Vec<Diagnostic>,
}

impl<'t> Writer<'t, '_> {
    /// Writes what `node` stands for and pushes the written ids onto `ids`: a
    /// component guarded out gives none, a `<match>` those of its chosen arm.
    /// `seed` is the id the node's position gives it.
    fn node(&mut self, node: &'t ScreenNode, seed: String, is_root: bool, ids: &mut Vec<Value>) {
        match node {
            ScreenNode::Match { subject, arms, .. } => match self.data.arm(subject, arms) {
                Ok(arm) => {
                    for (index, child) in arm.body.iter().enumerate() {
                        self.node(child, format!("{seed}_{index}"), is_root, ids);
                    }
                }
                Err(fault) => self.errors.push(undecided(subject, &fault)),
            },
            ScreenNode::Component(component) => {
                if let Some(guard) = &component.guard {
                    match self.data.condition(guard) {
                        Ok(true) => {}
                        Ok(false) => return,
                        Err(fault) => {
                            self.errors.push(undecided(guard, &fault));
                            return;
                        }
                    }
                }
                let id = self.id(component, seed, is_root);
                ids.push(Value::String(id.clone()));
                self.component(component, id);
            }
        }
    }

    fn id(&mut self, component: &'t ScreenComponent, mut seed: String, is_root: bool) -> String {
        let Some(authored) = component.id.as_deref() else {
            if is_root {
                return ROOT_ID.to_string();
            }
            while self.used.contains(&seed) {
                seed.push('_');
            }
            self.used.insert(seed.clone());
            return seed;
        };
        let fault = if is_root {
            (authored != ROOT_ID).then(|| {
                format!("the root component's id is `{ROOT_ID}`; it cannot be `{authored}`")
            })
        } else if authored == ROOT_ID {
            Some(format!("the id `{ROOT_ID}` belongs to the root component"))
        } else {
            (!self.authored.insert(authored))
                .then(|| format!("the id `{authored}` is used by two components"))
        };
        if let Some(message) = fault {
            self.errors
                .push(error("E-SCREEN-ID", component.span, message));
        }
        authored.to_string()
    }

    /// Appends `component` ahead of its descendants.
    fn component(&mut self, component: &'t ScreenComponent, id: String) {
        let at = self.components.len();
        self.components.push(Value::Null);
        // Child positions are counted across all of the component's slots.
        let mut position = 0;
        let mut out = Map::new();
        for (name, value) in &component.props {
            if let Some(value) = self.value(value, &id, &mut position) {
                out.insert(name.clone(), value);
            }
        }
        if !component.checks.is_empty() {
            let checks = component
                .checks
                .iter()
                .map(|check| {
                    object([
                        ("condition", self.call(&check.call, &id, &mut position)),
                        ("message", check.message.as_str().into()),
                    ])
                })
                .collect();
            out.insert("@checks".to_string(), Value::Array(checks));
        }
        out.insert("component".to_string(), component.wire_name.as_str().into());
        out.insert("id".to_string(), Value::String(id));
        self.components[at] = Value::Object(out);
    }

    /// `None` for an optional slot whose component is guarded out: the property
    /// is left out, as when nothing is written there. `check` lets no required
    /// slot be empty and no single-child slot hold two.
    fn value(
        &mut self,
        value: &'t ScreenValue,
        owner: &str,
        position: &mut usize,
    ) -> Option<Value> {
        Some(match value {
            ScreenValue::Literal(value) => literal(value),
            ScreenValue::Bind(path) => object([("@path", pointer(path).into())]),
            ScreenValue::Format(parts) => object([
                ("@call", FORMAT_FUNCTION.into()),
                ("args", object([("value", template(parts).into())])),
            ]),
            ScreenValue::Action(ScreenAction::Event { name, context }) => {
                let mut event = Map::from_iter([("name".to_string(), name.as_str().into())]);
                if !context.is_empty() {
                    let context = self.fields(context, owner, position);
                    event.insert("context".to_string(), context);
                }
                object([("event", Value::Object(event))])
            }
            ScreenValue::Action(ScreenAction::Call(call)) => {
                object([("functionCall", self.call(call, owner, position))])
            }
            ScreenValue::Record(fields) => self.fields(fields, owner, position),
            ScreenValue::Rows(rows) => Value::Array(
                rows.iter()
                    .map(|row| self.fields(row, owner, position))
                    .collect(),
            ),
            ScreenValue::Child(node) => {
                let mut ids = Vec::new();
                self.slot(node, owner, position, &mut ids);
                debug_assert!(ids.len() <= 1, "`check` counts the children of a slot");
                return ids.pop();
            }
            ScreenValue::Children(nodes) => {
                let mut ids = Vec::new();
                for node in nodes {
                    self.slot(node, owner, position, &mut ids);
                }
                Value::Array(ids)
            }
            ScreenValue::Each { rows, child } => {
                let mut ids = Vec::new();
                self.slot(child, owner, position, &mut ids);
                debug_assert!(ids.len() <= 1, "`check` counts the child of an `each`");
                object([("componentId", ids.pop()?), ("path", pointer(rows).into())])
            }
        })
    }

    fn slot(
        &mut self,
        node: &'t ScreenNode,
        owner: &str,
        position: &mut usize,
        ids: &mut Vec<Value>,
    ) {
        let seed = format!("{owner}_{position}");
        *position += 1;
        self.node(node, seed, false, ids);
    }

    fn fields(
        &mut self,
        fields: &'t [(String, ScreenValue)],
        owner: &str,
        position: &mut usize,
    ) -> Value {
        Value::Object(
            fields
                .iter()
                .filter_map(|(name, value)| {
                    Some((name.clone(), self.value(value, owner, position)?))
                })
                .collect(),
        )
    }

    fn call(&mut self, call: &'t ScreenCall, owner: &str, position: &mut usize) -> Value {
        object([
            ("@call", call.name.as_str().into()),
            ("args", self.fields(&call.args, owner, position)),
        ])
    }
}

fn collect_ids(node: &ScreenNode, ids: &mut HashSet<String>) {
    match node {
        ScreenNode::Match { arms, .. } => {
            for child in arms.iter().flat_map(|arm| &arm.body) {
                collect_ids(child, ids);
            }
        }
        ScreenNode::Component(component) => {
            if let Some(id) = &component.id {
                ids.insert(id.clone());
            }
            for (_, value) in &component.props {
                collect_value_ids(value, ids);
            }
        }
    }
}

fn collect_value_ids(value: &ScreenValue, ids: &mut HashSet<String>) {
    match value {
        ScreenValue::Child(child) | ScreenValue::Each { child, .. } => collect_ids(child, ids),
        ScreenValue::Children(children) => {
            for child in children {
                collect_ids(child, ids);
            }
        }
        ScreenValue::Record(fields) => {
            for (_, value) in fields {
                collect_value_ids(value, ids);
            }
        }
        ScreenValue::Rows(rows) => {
            for (_, value) in rows.iter().flatten() {
                collect_value_ids(value, ids);
            }
        }
        // Actions, literals and bindings hold no components.
        ScreenValue::Action(_)
        | ScreenValue::Literal(_)
        | ScreenValue::Bind(_)
        | ScreenValue::Format(_) => {}
    }
}

/// A root path is a JSON Pointer; a row path is relative to its row.
fn pointer(path: &DataPath) -> String {
    let (segments, absolute) = match path {
        DataPath::Root(segments) => (segments, true),
        DataPath::Item(segments) => (segments, false),
    };
    let mut out = String::new();
    for (index, segment) in segments.iter().enumerate() {
        if absolute || index > 0 {
            out.push('/');
        }
        for c in segment.chars() {
            match c {
                '~' => out.push_str("~0"),
                '/' => out.push_str("~1"),
                _ => out.push(c),
            }
        }
    }
    out
}

/// The `formatString` template: bindings as `${path}`, a literal `${` escaped.
fn template(parts: &[FormatPart]) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            FormatPart::Text(text) => {
                for (index, piece) in text.split("${").enumerate() {
                    if index > 0 {
                        out.push_str("\\${");
                    }
                    out.push_str(piece);
                }
            }
            FormatPart::Bind(path) => {
                out.push_str("${");
                out.push_str(&pointer(path));
                out.push('}');
            }
        }
    }
    out
}

fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Object(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn span_of(node: &ScreenNode) -> Span {
    match node {
        ScreenNode::Match { span, .. } => *span,
        ScreenNode::Component(component) => component.span,
    }
}

pub(crate) fn error(code: &str, span: Span, message: String) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

/// Why the data does not decide a condition.
enum Fault {
    Syntax(CelParseError),
    Missing(String),
    Item,
    Unsupported,
    NotBool,
    NoArm,
}

fn undecided(slot: &CelSlot, fault: &Fault) -> Diagnostic {
    let why = match fault {
        Fault::Syntax(cause) => cause.to_string(),
        Fault::Missing(path) => format!("the data has no value for `{path}`"),
        Fault::Item => "`item` has no value until the list is rendered".to_string(),
        Fault::Unsupported => "it cannot be worked out from the data values".to_string(),
        Fault::NotBool => "it is not true or false".to_string(),
        Fault::NoArm => {
            "no arm matches the value in the data and there is no `<otherwise>`".to_string()
        }
    };
    let text = slot.authored.as_deref().unwrap_or(&slot.raw);
    error(
        "E-SCREEN-DATA",
        slot.span,
        format!("cannot decide `{text}`: {why}"),
    )
}

/// The data model conditions read, as the CEL name `data`.
#[derive(Clone, Copy)]
struct Data<'d>(&'d Map<String, Value>);

impl<'d> Data<'d> {
    fn slot(self, slot: &CelSlot) -> Result<Decided, Fault> {
        let mut arena = CelArena::default();
        let handle = lute_cel::parse_slot(&mut arena, &slot.raw, 0).map_err(Fault::Syntax)?;
        let expr = arena
            .get(handle)
            .expect("parse_slot returns a handle into the arena it filled");
        self.eval(&expr.expr)
    }

    fn condition(self, slot: &CelSlot) -> Result<bool, Fault> {
        as_bool(self.slot(slot)?)
    }

    fn arm<'t>(self, subject: &CelSlot, arms: &'t [ScreenArm]) -> Result<&'t ScreenArm, Fault> {
        let value = self.slot(subject)?;
        arms.iter()
            .find(|arm| {
                arm.values.is_empty() || arm.values.iter().any(|literal| is_value(literal, &value))
            })
            .ok_or(Fault::NoArm)
    }

    fn eval(self, expr: &Expr) -> Result<Decided, Fault> {
        match expr {
            Expr::Literal(literal) => constant(literal),
            // `has(a.b)`
            Expr::Select(select) if select.test => Ok(Decided::Bool(
                self.member(&select.operand.expr, &select.field)?.is_some(),
            )),
            Expr::Call(call) if call.func_name != op::INDEX => self.operation(call),
            _ => scalar(self.lookup(expr)?),
        }
    }

    /// The value a path or index expression reads.
    fn lookup(self, expr: &Expr) -> Result<&'d Value, Fault> {
        match expr {
            Expr::Select(select) if !select.test => self
                .member(&select.operand.expr, &select.field)?
                .ok_or_else(|| Fault::Missing(dotted(expr))),
            Expr::Call(call) if call.func_name == op::INDEX => {
                let [container, key] = call.args.as_slice() else {
                    return Err(Fault::Unsupported);
                };
                match self.eval(&key.expr)? {
                    Decided::Str(key) => self.member(&container.expr, &key)?.ok_or_else(|| {
                        Fault::Missing(format!("{}.{key}", dotted(&container.expr)))
                    }),
                    Decided::Num(n) => {
                        let index = list_index(n).ok_or(Fault::Unsupported)?;
                        self.lookup(&container.expr)?
                            .get(index)
                            .filter(|value| !value.is_null())
                            .ok_or_else(|| {
                                Fault::Missing(format!("{}[{index}]", dotted(&container.expr)))
                            })
                    }
                    Decided::Bool(_) => Err(Fault::Unsupported),
                }
            }
            Expr::Ident(name) if name == "item" => Err(Fault::Item),
            _ => Err(Fault::Unsupported),
        }
    }

    /// `operand.key`, `None` when the operand has no such value.
    fn member(self, operand: &Expr, key: &str) -> Result<Option<&'d Value>, Fault> {
        let value = match operand {
            Expr::Ident(name) if name == "data" => self.0.get(key),
            _ => self.lookup(operand)?.get(key),
        };
        Ok(value.filter(|value| !value.is_null()))
    }

    fn operation(self, call: &CallExpr) -> Result<Decided, Fault> {
        if call.target.is_some() {
            return Err(Fault::Unsupported);
        }
        match (call.func_name.as_str(), call.args.as_slice()) {
            (op::LOGICAL_AND, [a, b]) => self.connective(&a.expr, &b.expr, false),
            (op::LOGICAL_OR, [a, b]) => self.connective(&a.expr, &b.expr, true),
            (op::CONDITIONAL, [test, then, other]) => {
                let chosen = if as_bool(self.eval(&test.expr)?)? {
                    then
                } else {
                    other
                };
                self.eval(&chosen.expr)
            }
            (op::IN, [needle, haystack]) => {
                let needle = self.eval(&needle.expr)?;
                self.contains(&haystack.expr, &needle).map(Decided::Bool)
            }
            (name @ ("int" | "double"), [a]) => match self.eval(&a.expr)? {
                Decided::Num(n) => Ok(Decided::Num(if name == "int" { n.trunc() } else { n })),
                Decided::Bool(_) | Decided::Str(_) => Err(Fault::Unsupported),
            },
            (name, args) => {
                let args = args
                    .iter()
                    .map(|arg| self.eval(&arg.expr))
                    .collect::<Result<Vec<_>, _>>()?;
                apply_op(name, &args).ok_or(Fault::Unsupported)
            }
        }
    }

    /// `&&` (`decisive` false) and `||` (`decisive` true): one decisive side
    /// settles the result even when the other has no value, as in CEL.
    fn connective(self, a: &Expr, b: &Expr, decisive: bool) -> Result<Decided, Fault> {
        let left = self.eval(a).and_then(as_bool);
        if matches!(left, Ok(value) if value == decisive) {
            return Ok(Decided::Bool(decisive));
        }
        let right = self.eval(b).and_then(as_bool);
        if matches!(right, Ok(value) if value == decisive) {
            return Ok(Decided::Bool(decisive));
        }
        left?;
        right?;
        Ok(Decided::Bool(!decisive))
    }

    fn contains(self, haystack: &Expr, needle: &Decided) -> Result<bool, Fault> {
        if let Expr::List(list) = haystack {
            let mut fault = None;
            for element in &list.elements {
                match self.eval(&element.expr) {
                    Ok(value) if value == *needle => return Ok(true),
                    Ok(_) => {}
                    Err(cause) => fault = Some(cause),
                }
            }
            return fault.map_or(Ok(false), Err);
        }
        match self.lookup(haystack)? {
            Value::Array(items) => Ok(items
                .iter()
                .any(|item| scalar(item).is_ok_and(|value| value == *needle))),
            Value::Object(map) => Ok(matches!(needle, Decided::Str(key) if map.contains_key(key))),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                Err(Fault::Unsupported)
            }
        }
    }
}

fn as_bool(value: Decided) -> Result<bool, Fault> {
    match value {
        Decided::Bool(value) => Ok(value),
        Decided::Num(_) | Decided::Str(_) => Err(Fault::NotBool),
    }
}

fn constant(literal: &Val) -> Result<Decided, Fault> {
    match literal {
        Val::Boolean(b) => Ok(Decided::Bool(*b)),
        Val::Int(i) => Ok(Decided::Num(*i as f64)),
        Val::UInt(u) => Ok(Decided::Num(*u as f64)),
        Val::Double(d) => Ok(Decided::Num(*d)),
        Val::String(s) => Ok(Decided::Str(s.clone())),
        Val::Null | Val::Bytes(_) => Err(Fault::Unsupported),
    }
}

fn scalar(value: &Value) -> Result<Decided, Fault> {
    match value {
        Value::Bool(b) => Ok(Decided::Bool(*b)),
        Value::Number(n) => n.as_f64().map(Decided::Num).ok_or(Fault::Unsupported),
        Value::String(s) => Ok(Decided::Str(s.clone())),
        Value::Null | Value::Array(_) | Value::Object(_) => Err(Fault::Unsupported),
    }
}

fn is_value(literal: &Literal, value: &Decided) -> bool {
    match (literal, value) {
        (Literal::Bool(a), Decided::Bool(b)) => a == b,
        (Literal::Int(a), Decided::Num(b)) => *a as f64 == *b,
        (Literal::Double(a), Decided::Num(b)) => a == b,
        (Literal::Str(a), Decided::Str(b)) => a == b,
        _ => false,
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "only a whole, non-negative number is cast, and an index past the list reads nothing"
)]
fn list_index(n: f64) -> Option<usize> {
    (n >= 0.0 && n.fract() == 0.0).then_some(n as usize)
}

/// A path expression as the author writes it, for a message.
fn dotted(expr: &Expr) -> String {
    match expr {
        Expr::Ident(name) => name.clone(),
        Expr::Select(select) => format!("{}.{}", dotted(&select.operand.expr), select.field),
        _ => "…".to_string(),
    }
}
