//! The screen half of `lute context`: how a `kind: screen` document is
//! written, and the components, functions and `data.*` paths it may use.
//! Present only when the profile allows `screen`.
//!
//! The JSON surface is built from the declarations and the outline is
//! rendered from that JSON, so both forms carry the same facts.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cel_parser::ast::Expr;
use lute_check::screen::FORMAT_FUNCTION;
use lute_check::FoldedEnv;
use lute_manifest::relations::{EntityKindDecl, KindShape};
use lute_manifest::reserved::CEL_CALLS;
use lute_manifest::schema::{AttrDecl, DirectiveDecl, FunctionDecl};
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_manifest::types::{Field, Literal, Type};
use serde_json::{json, Map, Value};

use crate::cmd_context::literal_json;
use crate::context::strs;

/// The root of every path a screen reads.
const DATA_PREFIX: &str = "data.";

/// How a screen document is written: a rule, and a source fragment where one
/// is clearer than words. Language, not catalogue: the names in the fragments
/// are placeholders. The rules about `scalar` and bindings come between the
/// two parts.
const TREE_SYNTAX: &[(&str, Option<&str>)] = &[
    (
        "Write the frontmatter, then exactly one root component. The body holds only components, \
         rows, `<match>` and `::check`; there are no `## ` headings.",
        Some("---\nkind: screen\n---"),
    ),
    (
        "A component without children is one line; one with children is a block, each tag on its \
         own line. There is no `<name/>`. `id` is optional on every component; the root takes none.",
        Some("<name attr=\"value\">\n  ::child{attr=\"value\"}\n</name>"),
    ),
    (
        "Write every value as `attr=\"value\"` on one line, numbers and booleans too. Inside it `\\\"` is \
         a quote, `\\\\` a backslash, `\\n` a line break and `\\{{` two braces that bind nothing. Strings inside an expression take single quotes, and a list is `['a', 'b']`. Leave \
         an optional attribute out to keep its default.",
        None,
    ),
    (
        "Children written directly inside fill the first child slot; every further slot is a \
         block named after it.",
        Some(
            "<name>\n  ::child{attr=\"value\"}\n  <slot>\n    ::child{attr=\"value\"}\n  </slot>\n\
             </name>",
        ),
    ),
    (
        "A record attribute is written as a child tag named after it, a list of records as one \
         such tag per row, in order. A row with children of its own is a block. Or bind the \
         attribute whole, `row=\"{{data.rows}}\"`.",
        Some("<name>\n  ::row{title=\"First\"}\n  ::row{title=\"Second\"}\n</name>"),
    ),
    (
        "Declare every `data.<path>` you read in the frontmatter, unless it is listed below. Its \
         default is the initial value.",
        Some(
            "state:\n  data.form.email: { type: string, default: \"\" }\n  \
             data.rows: { type: { list: { record: [{ name: title, type: string }] } } }",
        ),
    ),
];

/// Shown only when a component has such an attribute.
const SCALAR: (&str, Option<&str>) = (
    "An attribute typed `text|number|bool` sends `true`, `false` and a plain number (`412`, \
     `-2.1`) as a boolean or a number, anything else as text.",
    None,
);

/// Bindings, in a catalog that has [`FORMAT_FUNCTION`].
const BINDING_AND_FORMAT: (&str, Option<&str>) = (
    "An attribute that is exactly one `{{path}}` is bound to the data; text around it makes a \
     formatted string.",
    Some("::name{value=\"{{data.form.email}}\" label=\"Hello {{data.name}}\"}"),
);

/// Bindings, in a catalog that has not.
const BINDING_ONLY: (&str, Option<&str>) = (
    "An attribute that is exactly one `{{path}}` is bound to the data. No text may stand around \
     it: bind one path or write plain text.",
    Some("::name{value=\"{{data.form.email}}\" label=\"E-mail\"}"),
);

const DYNAMIC_SYNTAX: &[(&str, Option<&str>)] = &[
    (
        "`each` on a component that takes `component…` repeats its one child per row; \
         `item.<field>` reads the row.",
        Some("<name each=\"data.rows\">\n  ::child{text=\"{{item.title}}\"}\n</name>"),
    ),
    (
        "`when` leaves a component out if its condition is false. A condition reads only `data.*` \
         and is decided once, when the document is compiled. It takes `==`, `!=`, `<`, `<=`, `>`, \
         `>=`, `&&`, `||`, `!`, `+`, `-`, `*`, `/`, `%`, `?:`, `in` and `has(data.x)`, which \
         tests for a value, and no other function. int and double do not mix; `double(data.n)` \
         converts.",
        Some("::name{when=\"data.count > 0 && data.role in ['admin', 'owner']\"}"),
    ),
    (
        "`<match>` writes the children of the arm whose `is` equals the subject. Cover every \
         value or end with `<otherwise>`; `is` takes plain values only.",
        Some(
            "<match subject=\"data.mode\">\n  <when is=\"edit\">\n    ::child{attr=\"value\"}\n  \
             </when>\n  <otherwise>\n    ::child{attr=\"value\"}\n  </otherwise>\n</match>",
        ),
    ),
    (
        "An `action` attribute holds one call. A function listed below is run; any other name is \
         an event, sent with at most one map: quoted keys, and values that are literals, \
         `data.<path>` or `item.<field>`.",
        Some("::name{action=\"submit({'email': data.form.email, 'from': 'home'})\"}"),
    ),
    (
        "`::check` inside an input adds a check, and makes the input a block. The bound value is \
         already the function's first argument; further ones go in declared order, or as one map \
         of names to skip an optional one.",
        Some(
            "<name value=\"{{data.form.email}}\">\n  \
             ::check{call=\"required()\" message=\"Enter an e-mail\"}\n</name>",
        ),
    ),
];

/// The commands an author of a screen asks, and what each answers.
const COMMANDS: &[(&str, &str)] = &[
    (
        "lute check <file>",
        "every problem in the document, with its line and what to write instead",
    ),
    (
        "lute compile <file> --data <values.json>",
        "the A2UI messages for those `data.*` values, which `when` and `<match>` are decided by; \
         a path the file leaves out keeps its default, and one the document does not declare is \
         an error",
    ),
];

/// Whether `path` belongs to a screen's data model rather than to story state.
pub(crate) fn is_data_path(path: &str) -> bool {
    path.starts_with(DATA_PREFIX)
}

/// Add `screenSyntax`, `screenComponents`, `functions`, `screenData` and
/// `screenCommands` to the surface.
pub(crate) fn extend_surface(
    root: &mut Map<String, Value>,
    folded: &FoldedEnv,
    snap: &CapabilitySnapshot,
) {
    let vocab = Vocab {
        domains: &folded.domains,
        kinds: &folded.env.rel_vocab.kinds,
    };
    let binding = if snap.functions.contains_key(FORMAT_FUNCTION) {
        &BINDING_AND_FORMAT
    } else {
        &BINDING_ONLY
    };
    let scalar = refers(snap, &|t| *t == Type::Scalar).then_some(&SCALAR);
    let syntax: Vec<Value> = TREE_SYNTAX
        .iter()
        .chain(scalar)
        .chain([binding])
        .chain(DYNAMIC_SYNTAX)
        .map(|(rule, source)| match source {
            Some(source) => json!({ "rule": rule, "source": source }),
            None => json!({ "rule": rule }),
        })
        .collect();
    root.insert("screenSyntax".into(), syntax.into());
    let components: Vec<Value> = snap.elements.values().map(|d| vocab.component(d)).collect();
    root.insert("screenComponents".into(), components.into());
    let functions: Vec<Value> = snap.functions.values().map(|f| vocab.function(f)).collect();
    root.insert("functions".into(), functions.into());
    let data: Vec<Value> = folded
        .env
        .state
        .iter()
        .filter(|(path, _)| is_data_path(path))
        .map(|(path, decl)| {
            let mut o = Map::new();
            o.insert("path".into(), path.to_string().into());
            vocab.insert_type(&mut o, &decl.ty);
            if let Some(default) = &decl.default {
                o.insert("default".into(), literal_json(default));
            }
            Value::Object(o)
        })
        .collect();
    root.insert("screenData".into(), data.into());
    let commands: Vec<Value> = COMMANDS
        .iter()
        .map(|(command, answers)| json!({ "command": command, "answers": answers }))
        .collect();
    root.insert("screenCommands".into(), commands.into());
}

/// Whether the type of some component attribute is or holds one `pred` takes.
fn refers(snap: &CapabilitySnapshot, pred: &dyn Fn(&Type) -> bool) -> bool {
    snap.elements
        .values()
        .flat_map(|d| &d.attrs)
        .any(|a| a.ty.any(&|t| pred(t)))
}

/// Add the `assetKinds` and `providers` that some component attribute refers
/// to: what a profile without story kinds still needs of those two sections.
pub(crate) fn insert_references(root: &mut Map<String, Value>, snap: &CapabilitySnapshot) {
    let assets: Map<String, Value> = snap
        .asset_kinds
        .iter()
        .filter(|(name, _)| refers(snap, &|t| matches!(t, Type::AssetKind(n) if n == *name)))
        .map(|(name, decl)| (name.clone(), json!(decl)))
        .collect();
    if !assets.is_empty() {
        root.insert("assetKinds".into(), assets.into());
    }
    let providers: Map<String, Value> = snap
        .providers
        .iter()
        .filter(|(name, _)| refers(snap, &|t| matches!(t, Type::ProviderRef(n) if n == *name)))
        .map(|(name, decl)| (name.clone(), json!(decl)))
        .collect();
    if !providers.is_empty() {
        root.insert("providers".into(), providers.into());
    }
}

/// Whether a screen can use the def `name`: it, and every def it uses, reads
/// nothing but `data.*`.
pub(crate) fn def_reads_data_only(name: &str, folded: &FoldedEnv) -> bool {
    fn usable(name: &str, folded: &FoldedEnv, open: &mut Vec<String>) -> bool {
        let Some(body) = folded.def_bodies.get(name) else {
            return false;
        };
        if open.iter().any(|n| n == name) {
            return false;
        }
        open.push(name.to_string());
        let params = folded.env.def_params.get(name);
        let is_param = |n: &str| params.is_some_and(|ps| ps.iter().any(|(p, _)| p == n));
        let refs = lute_cel::scan_refs(body)
            .iter()
            .all(|r| !r.is_dollar && (is_param(&r.name) || usable(&r.name, folded, open)));
        open.pop();
        refs && body_reads_data_only(body)
    }
    usable(name, folded, &mut Vec::new())
}

fn body_reads_data_only(body: &str) -> bool {
    let mut arena = lute_cel::CelArena::default();
    let Some(root) =
        lute_cel::parse_slot_marked_refs(&mut arena, body).and_then(|handle| arena.get(handle))
    else {
        return false;
    };
    let flow = lute_cel::walk(&root.expr, &mut |node| match node {
        lute_cel::Node::Expr(Expr::Ident(name))
            if name != "data" && !name.starts_with(lute_cel::REF_MARKER) =>
        {
            lute_cel::Flow::Stop
        }
        lute_cel::Node::Expr(Expr::Call(call)) if CEL_CALLS.contains(&call.func_name.as_str()) => {
            lute_cel::Flow::Stop
        }
        _ => lute_cel::Flow::Continue,
    });
    flow != lute_cel::Flow::Stop
}

/// One attribute, row field or function argument, whichever declares it.
struct Part<'a> {
    name: &'a str,
    ty: &'a Type,
    required: bool,
    default: Option<&'a Literal>,
    description: Option<&'a str>,
}

impl<'a> From<&'a AttrDecl> for Part<'a> {
    fn from(a: &'a AttrDecl) -> Self {
        Part {
            name: &a.name,
            ty: &a.ty,
            required: a.required,
            default: a.default.as_ref(),
            description: a.description.as_deref(),
        }
    }
}

impl<'a> From<&'a Field> for Part<'a> {
    fn from(f: &'a Field) -> Self {
        Part {
            name: &f.name,
            ty: &f.ty,
            required: f.required,
            default: f.default.as_ref(),
            description: None,
        }
    }
}

/// Where an attribute is written.
enum Place<'a> {
    /// In the tag, `name="value"`.
    Tag,
    /// Between the tags, as components.
    Slot { many: bool },
    /// Between the tags, as child tags named after the attribute.
    Rows { fields: Vec<Part<'a>>, many: bool },
}

/// The name a row's free attributes are listed under.
const ANY_NAME: &str = "*";

/// The fields of a row type: a record's own, or for a map one that stands for
/// every name.
fn row_fields(ty: &Type) -> Option<Vec<Part<'_>>> {
    match ty {
        Type::Record(fields) => Some(fields.iter().map(Part::from).collect()),
        Type::Map { value, .. } => Some(vec![Part {
            name: ANY_NAME,
            ty: value,
            required: false,
            default: None,
            description: None,
        }]),
        _ => None,
    }
}

fn place(ty: &Type) -> Place<'_> {
    let (item, many) = match ty {
        Type::List(item) => (&**item, true),
        _ => (ty, false),
    };
    if *item == Type::Component {
        return Place::Slot { many };
    }
    row_fields(item).map_or(Place::Tag, |fields| Place::Rows { fields, many })
}

/// The named member lists a type may refer to.
struct Vocab<'a> {
    domains: &'a BTreeMap<String, Domain>,
    kinds: &'a BTreeMap<String, EntityKindDecl>,
}

impl Vocab<'_> {
    fn component(&self, decl: &DirectiveDecl) -> Value {
        let parts: Vec<Part<'_>> = decl.attrs.iter().map(Part::from).collect();
        let mut o = self.tag(&decl.name, &parts);
        insert_str(&mut o, "description", decl.description.as_deref());
        insert_str(&mut o, "example", decl.example.as_deref());
        Value::Object(o)
    }

    fn function(&self, decl: &FunctionDecl) -> Value {
        let args: Vec<Value> = decl
            .args
            .iter()
            .map(|a| self.value(&Part::from(a)))
            .collect();
        let mut o = Map::new();
        o.insert("name".into(), decl.name.clone().into());
        o.insert("args".into(), args.into());
        o.insert("returns".into(), json!(decl.returns));
        insert_str(&mut o, "description", decl.description.as_deref());
        Value::Object(o)
    }

    /// A component or a row: `attrs` go in the tag, `children` between the
    /// tags, both in declaration order.
    fn tag(&self, name: &str, parts: &[Part<'_>]) -> Map<String, Value> {
        let mut attrs = Vec::new();
        let mut children = Vec::new();
        for part in parts {
            let (mut child, kind, many) = match place(part.ty) {
                Place::Tag => {
                    attrs.push(self.value(part));
                    continue;
                }
                Place::Slot { many } => {
                    let mut slot = Map::new();
                    slot.insert("name".into(), part.name.into());
                    (slot, "slot", many)
                }
                Place::Rows { fields, many } => (self.tag(part.name, &fields), "rows", many),
            };
            child.insert("kind".into(), kind.into());
            child.insert("takes".into(), if many { "many" } else { "one" }.into());
            child.insert("required".into(), part.required.into());
            insert_str(&mut child, "description", part.description);
            children.push(Value::Object(child));
        }
        let mut o = Map::new();
        o.insert("name".into(), name.into());
        o.insert("attrs".into(), attrs.into());
        if !children.is_empty() {
            o.insert("children".into(), children.into());
        }
        o
    }

    fn value(&self, part: &Part<'_>) -> Value {
        let mut o = Map::new();
        o.insert("name".into(), part.name.into());
        self.insert_type(&mut o, part.ty);
        o.insert("required".into(), part.required.into());
        if let Some(default) = part.default {
            o.insert("default".into(), literal_json(default));
        }
        insert_str(&mut o, "description", part.description);
        Value::Object(o)
    }

    /// `type`, with the members of an enumerable one as `domain` and the
    /// fields of a record as `fields`, read through any `list`.
    fn insert_type(&self, o: &mut Map<String, Value>, ty: &Type) {
        o.insert("type".into(), crate::attr_type_str(ty).0.into());
        let mut item = ty;
        while let Type::List(inner) = item {
            item = inner;
        }
        if let Type::Record(fields) = item {
            let fields: Vec<Value> = fields
                .iter()
                .map(|f| {
                    let mut field = Map::new();
                    field.insert("name".into(), f.name.clone().into());
                    self.insert_type(&mut field, &f.ty);
                    Value::Object(field)
                })
                .collect();
            o.insert("fields".into(), fields.into());
        } else if let Some(members) = self.members(item) {
            o.insert("domain".into(), members.into());
        }
    }

    fn members<'t>(&'t self, ty: &'t Type) -> Option<&'t [String]> {
        match ty {
            Type::Enum(members) => Some(members),
            Type::Domain(name) => self
                .domains
                .get(name)
                .filter(|d| !d.open)
                .map(|d| d.members.as_slice()),
            Type::Entity(kind) => match &self.kinds.get(kind)?.shape {
                KindShape::Members(members) => Some(members),
                KindShape::Open | KindShape::Invalid => None,
            },
            _ => None,
        }
    }
}

fn insert_str(o: &mut Map<String, Value>, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        o.insert(key.into(), value.into());
    }
}

/// Render the [`extend_surface`] keys, a section only when it has something in
/// it.
pub(crate) fn outline(out: &mut String, surface: &Value) {
    let rules = array(surface, "screenSyntax");
    if !rules.is_empty() {
        out.push_str("screenSyntax (how to write a `kind: screen` document):\n");
        for r in rules {
            let _ = writeln!(out, "  - {}", text(r, "rule"));
            indent(out, "      ", text(r, "source"));
        }
    }
    let components = array(surface, "screenComponents");
    if !components.is_empty() {
        let _ = writeln!(
            out,
            "screenComponents ({}; name(attributes) {{ children }} — meaning, then an example; \
             `?` optional, `= x` default, `a|b` one of, `[t]` a list, `…` any number, `<slot>` a \
             further slot, `*` any name):",
            components.len()
        );
        for c in components {
            let _ = writeln!(out, "  {}{}", tag_text(c, ""), meaning(c));
            indent(out, "    ", text(c, "example"));
        }
    }
    let functions = array(surface, "functions");
    if !functions.is_empty() {
        let _ = writeln!(
            out,
            "functions ({}; for `action` and `::check`):",
            functions.len()
        );
        for f in functions {
            let args: Vec<String> = array(f, "args").iter().map(value_text).collect();
            let _ = writeln!(
                out,
                "  {}({}): {}{}",
                text(f, "name"),
                args.join(", "),
                text(f, "returns"),
                meaning(f)
            );
        }
    }
    let data = array(surface, "screenData");
    if !data.is_empty() {
        let _ = writeln!(out, "screenData ({}; declared paths):", data.len());
        for d in data {
            let _ = writeln!(
                out,
                "  {}: {}{}",
                crate::output::spelled_path(text(d, "path")),
                type_text(d),
                default_text(d)
            );
        }
    }
    let commands = array(surface, "screenCommands");
    if !commands.is_empty() {
        out.push_str("screenCommands (what to run on a document, and what it answers):\n");
        for c in commands {
            let _ = writeln!(out, "  {} — {}", text(c, "command"), text(c, "answers"));
        }
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn indent(out: &mut String, by: &str, source: &str) {
    for line in source.lines() {
        let _ = writeln!(out, "{by}{line}");
    }
}

fn meaning(v: &Value) -> String {
    v["description"]
        .as_str()
        .map(|d| format!(" — {d}"))
        .unwrap_or_default()
}

fn optional(v: &Value) -> &'static str {
    if v["required"] == true {
        ""
    } else {
        "?"
    }
}

/// `name(attributes) { children }`, a component or a row.
fn tag_text(tag: &Value, mark: &str) -> String {
    let mut out = format!("{}{mark}", text(tag, "name"));
    let attrs: Vec<String> = array(tag, "attrs").iter().map(value_text).collect();
    if !attrs.is_empty() {
        let _ = write!(out, "({})", attrs.join(", "));
    }
    let mut slots = 0;
    let children: Vec<String> = array(tag, "children")
        .iter()
        .map(|child| {
            let many = if child["takes"] == "many" { "…" } else { "" };
            if child["kind"] == "rows" {
                return format!("{}{many}", tag_text(child, optional(child)));
            }
            slots += 1;
            let block = if slots == 1 {
                String::new()
            } else {
                format!("<{}> ", text(child, "name"))
            };
            format!("{block}component{}{many}", optional(child))
        })
        .collect();
    if !children.is_empty() {
        let _ = write!(out, " {{ {} }}", children.join("; "));
    }
    out
}

/// `name: type`, `name?: type = default`; a free name takes no `?`.
fn value_text(v: &Value) -> String {
    let name = text(v, "name");
    let mark = if name == ANY_NAME { "" } else { optional(v) };
    format!("{name}{mark}: {}{}", type_text(v), default_text(v))
}

/// ` = x`: an enum member bare, any other string quoted.
fn default_text(v: &Value) -> String {
    match (v.get("default"), v.get("domain")) {
        (None, _) => String::new(),
        (Some(Value::String(member)), Some(_)) => format!(" = {member}"),
        (Some(default), _) => format!(" = {default}"),
    }
}

/// A type with its members or fields in place: `a|b`, `[string]`,
/// `[{ title: string }]`.
fn type_text(v: &Value) -> String {
    let mut item = text(v, "type");
    let mut depth = 0;
    while let Some(inner) = item.strip_prefix("list<").and_then(|t| t.strip_suffix('>')) {
        item = inner;
        depth += 1;
    }
    let fields = array(v, "fields");
    let shown = if !fields.is_empty() {
        let fields: Vec<String> = fields
            .iter()
            .map(|f| format!("{}: {}", text(f, "name"), type_text(f)))
            .collect();
        format!("{{ {} }}", fields.join(", "))
    } else if v["domain"].is_array() {
        strs(&v["domain"]).join("|")
    } else {
        match item {
            "scalar" => "text|number|bool",
            other => other,
        }
        .to_string()
    };
    format!("{}{shown}{}", "[".repeat(depth), "]".repeat(depth))
}
