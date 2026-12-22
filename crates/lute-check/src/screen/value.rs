//! Values of a screen document: literals, `{{path}}` bindings, formatted
//! text, and the data paths they read.

use std::borrow::Cow;

use cel_parser::ast::{operators, EntryExpr, Expr};
use cel_parser::reference::Val;
use lute_cel::path::{parse_path_text, static_path};
use lute_cel::{parse_slot, CelArena};
use lute_core_span::Span;
use lute_manifest::suggest::{did_you_mean, nearest};
use lute_manifest::text::render_path;
use lute_manifest::types::{lit_str, type_str, Literal, Type};
use lute_syntax::ast::{Attr, AttrValue, Interp, InterpKind};
use lute_syntax::line_text::{interp_markers, interp_sites, InterpSite};
use lute_syntax::scan_label_interps;

use super::component::{is_rows, is_slot, Decl};
use super::{
    DataPath, FormatPart, Item, Resolver, ScreenValue, E_ATTR_TYPE, E_UNDECLARED, FORMAT_FUNCTION,
};
use crate::cel_resolve::E_CEL_PROFILE;
use crate::def_inline::E_ATTR_DEF_DYNAMIC;
use crate::directives::check_attr_value;

/// Where a value goes: what messages call it and the type it must have.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target<'t> {
    /// As written: `<card>`, `::text`, `openUrl()`.
    pub(crate) owner: &'t str,
    pub(crate) name: &'t str,
    /// `None` takes any value: an entry of an event's context.
    pub(crate) ty: Option<&'t Type>,
    /// The code of an expression that is neither a literal nor a path.
    pub(crate) computed: &'static str,
}

/// What a declared data path holds.
#[derive(Clone, Copy, Debug)]
enum Data<'a> {
    Typed(&'a Type),
    /// Not declared itself, but paths under it are: `data.form`.
    Group,
    /// Its declaration is at fault, so nothing is judged against it.
    Unknown,
}

impl<'a> Resolver<'a> {
    /// The value `attr` gives the attribute or row field `decl` of `owner`.
    pub(crate) fn attribute(
        &mut self,
        owner: &str,
        decl: Decl<'_>,
        attr: &Attr,
    ) -> Option<ScreenValue> {
        let (name, ty) = (decl.name(), decl.ty());
        if *ty == Type::Action {
            return self.action(owner, attr);
        }
        if is_slot(ty) {
            self.report(
                E_ATTR_TYPE,
                format!(
                    "`{name}` of `{owner}` holds components, not text — write them as children, \
                     each on its own line inside the block"
                ),
                attr.span,
            );
            return None;
        }
        let target = Target {
            owner,
            name,
            ty: Some(ty),
            computed: E_ATTR_DEF_DYNAMIC,
        };
        let text = match &attr.value {
            AttrValue::Ref(slot) => return self.reference(&slot.raw, &target, attr.value_span),
            AttrValue::Str(s) => Some(s.as_str()),
            AttrValue::BoolTrue if *ty == Type::Scalar => {
                return Some(ScreenValue::Literal(Literal::Bool(true)));
            }
            AttrValue::BoolTrue => None,
        };
        if let Some(s) = text {
            if *ty == Type::Scalar {
                if let Some(value) = bool_or_number(s) {
                    return Some(ScreenValue::Literal(value));
                }
            }
            if takes_text(ty) || interp_markers(s).next().is_some() {
                return self.text(s, true, &target, attr.value_span);
            }
        }
        if is_rows(ty) {
            self.report(
                E_ATTR_TYPE,
                format!(
                    "`{name}` of `{owner}` is written as children, not as text — write \
                     `::{name}{{…}}` inside `{owner}`{}, or bind it whole: \
                     `{name}=\"{{{{data.<path>}}}}\"`",
                    if matches!(ty, Type::List(_)) {
                        ", one per row"
                    } else {
                        ""
                    }
                ),
                attr.span,
            );
            return None;
        }
        match (ty, text) {
            // A bare path would be a second spelling of a binding.
            (Type::List(_), Some(s)) if parse_path_text(s).is_some() => {
                self.report(
                    E_ATTR_TYPE,
                    format!(
                        "`{name}` of `{owner}` takes {}, not `{s}` — to bind a data path, write \
                         `{name}=\"{{{{data.<path>}}}}\"`",
                        spelling(Some(ty))
                    ),
                    attr.value_span,
                );
                None
            }
            (Type::List(_), Some(s)) => self.reference(s, &target, attr.value_span),
            _ => self.literal(owner, decl, attr),
        }
    }

    /// The plain literal `attr` writes, judged as a directive attribute is.
    fn literal(&mut self, owner: &str, decl: Decl<'_>, attr: &Attr) -> Option<ScreenValue> {
        let mut found = Vec::new();
        check_attr_value(
            owner,
            &decl.as_attr(),
            attr,
            self.snapshot,
            self.providers,
            &self.folded.domains,
            &mut found,
        );
        if self.take(found) {
            return None;
        }
        let value = match (&attr.value, decl.ty()) {
            (value, Type::Bool) => value.flag().map(Literal::Bool),
            (AttrValue::Str(s), Type::Int) => s.parse().ok().map(Literal::Int),
            (AttrValue::Str(s), Type::Double) => s
                .parse()
                .ok()
                .filter(|n: &f64| n.is_finite())
                .map(Literal::Double),
            (AttrValue::Str(s), _) => Some(Literal::Str(s.clone())),
            _ => None,
        };
        if value.is_none() {
            self.report(
                E_ATTR_TYPE,
                format!(
                    "`{}` of `{owner}` takes {} — write it as `{}=\"…\"`",
                    decl.name(),
                    type_str(decl.ty()),
                    decl.name()
                ),
                attr.value_span,
            );
        }
        value.map(ScreenValue::Literal)
    }

    /// The value of the expression `raw`, an attribute written `name=@def` or
    /// a list literal.
    fn reference(&mut self, raw: &str, target: &Target<'_>, span: Span) -> Option<ScreenValue> {
        let expanded = self.expand(raw, span)?;
        let mut arena = CelArena::default();
        let Some(root) = parse_slot(&mut arena, &expanded, 0)
            .ok()
            .and_then(|h| arena.get(h))
        else {
            self.report(
                E_ATTR_TYPE,
                format!(
                    "`{raw}` is not a value for `{}` of `{}` — write {}",
                    target.name,
                    target.owner,
                    spelling(target.ty)
                ),
                span,
            );
            return None;
        };
        self.expression(&root.expr, target, span)
    }

    /// The value the CEL expression `expr` writes: a literal or a data path.
    pub(crate) fn expression(
        &mut self,
        expr: &Expr,
        target: &Target<'_>,
        span: Span,
    ) -> Option<ScreenValue> {
        let presence_test = matches!(expr, Expr::Select(sel) if sel.test);
        if !presence_test {
            if let Some(segs) = static_path(expr) {
                return self.bind(&segs, target, span).map(ScreenValue::Bind);
            }
        }
        match expr {
            Expr::Literal(Val::String(s)) if s.contains("{{") => self.text(s, false, target, span),
            _ => {
                let Some(value) = literal_of(expr) else {
                    self.report(
                        target.computed,
                        format!(
                            "`{}` of `{}` is computed, and a screen holds plain values — write a \
                             literal or one `data.<path>`, and let the host compute the data",
                            target.name, target.owner
                        ),
                        span,
                    );
                    return None;
                };
                self.typed(value, target, span)
            }
        }
    }

    /// `value` as `target` takes it, or `E-ATTR-TYPE` / `E-BAD-ENUM`.
    fn typed(&mut self, value: Literal, target: &Target<'_>, span: Span) -> Option<ScreenValue> {
        let Some(ty) = target.ty else {
            return Some(ScreenValue::Literal(value));
        };
        self.fit_literal(value, ty, target, span)
            .map(ScreenValue::Literal)
    }

    fn fit_literal(
        &mut self,
        value: Literal,
        ty: &Type,
        target: &Target<'_>,
        span: Span,
    ) -> Option<Literal> {
        match (ty, value) {
            (Type::List(item), Literal::List(items)) => items
                .into_iter()
                .map(|v| self.fit_literal(v, item, target, span))
                // Judge every item before giving up on the list.
                .collect::<Vec<_>>()
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .map(Literal::List),
            (Type::Double, Literal::Int(n)) => Some(Literal::Double(n as f64)),
            (Type::Bool, v @ Literal::Bool(_))
            | (Type::Int, v @ Literal::Int(_))
            | (Type::Double, v @ Literal::Double(_))
            | (Type::Str | Type::Text, v @ Literal::Str(_))
            | (
                Type::Scalar,
                v @ (Literal::Bool(_) | Literal::Int(_) | Literal::Double(_) | Literal::Str(_)),
            ) => Some(v),
            (
                Type::Enum(_)
                | Type::EnumFromOption(_)
                | Type::ProviderRef(_)
                | Type::Domain(_)
                | Type::Entity(_)
                | Type::SlotId { .. }
                | Type::AssetKind(_),
                Literal::Str(s),
            ) => {
                let decl = lute_manifest::schema::AttrDecl {
                    name: target.name.to_string(),
                    required: false,
                    ty: ty.clone(),
                    default: None,
                    description: None,
                };
                let attr = Attr {
                    key: target.name.to_string(),
                    value: AttrValue::Str(s.clone()),
                    value_span: span,
                    span,
                };
                let mut found = Vec::new();
                check_attr_value(
                    target.owner,
                    &decl,
                    &attr,
                    self.snapshot,
                    self.providers,
                    &self.folded.domains,
                    &mut found,
                );
                (!self.take(found)).then_some(Literal::Str(s))
            }
            (ty, value) => {
                self.report(
                    E_ATTR_TYPE,
                    format!(
                        "`{}` of `{}` takes `{}`, not {} — write {}",
                        target.name,
                        target.owner,
                        type_str(ty),
                        lit_str(&value),
                        spelling(Some(ty))
                    ),
                    span,
                );
                None
            }
        }
    }

    /// Text that may hold `{{…}}`. Text that is exactly one `{{path}}` is a
    /// binding; `\{{` is a literal `{{`. `escapes` decodes the string escapes
    /// of an attribute value; a CEL string has none left.
    pub(crate) fn text(
        &mut self,
        raw: &str,
        escapes: bool,
        target: &Target<'_>,
        span: Span,
    ) -> Option<ScreenValue> {
        let decode = |s: &str, out: &mut String| {
            if escapes {
                decode_escapes(s, out);
            } else {
                out.push_str(s);
            }
        };
        let mut interps = scan_label_interps(raw, span).into_iter();
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut at = 0;
        let mut whole = true;
        for site in interp_sites(raw) {
            match site {
                InterpSite::Escaped { run, end } => {
                    decode(&raw[at..run], &mut literal);
                    push_backslashes((end - 2 - run) / 2, &mut literal);
                    literal.push_str("{{");
                    at = end;
                }
                InterpSite::Marker { run, start, end } => {
                    let interp = interps
                        .next()
                        .expect("scan_label_interps yields one interp per marker of interp_sites");
                    if start == 0 && end == raw.len() {
                        return self.interpolation(&interp, target, span);
                    }
                    decode(&raw[at..run], &mut literal);
                    push_backslashes((start - run) / 2, &mut literal);
                    at = end;
                    let part = Target {
                        ty: Some(&Type::Str),
                        ..*target
                    };
                    match self.interpolation(&interp, &part, span) {
                        Some(ScreenValue::Bind(path)) => {
                            if !literal.is_empty() {
                                parts.push(FormatPart::Text(std::mem::take(&mut literal)));
                            }
                            parts.push(FormatPart::Bind(path));
                        }
                        Some(ScreenValue::Literal(Literal::Str(s))) => literal.push_str(&s),
                        _ => whole = false,
                    }
                }
                InterpSite::Unterminated { .. } => {
                    self.report(
                        lute_syntax::parser::E_INTERP_UNTERMINATED,
                        format!(
                            "`{{{{` in `{}` of `{}` has no closing `}}}}` — write \
                             `{{{{data.<path>}}}}`, or `\\{{{{` for two literal braces",
                            target.name, target.owner
                        ),
                        span,
                    );
                    return None;
                }
            }
        }
        decode(&raw[at..], &mut literal);
        if parts.is_empty() {
            return if whole {
                self.typed(Literal::Str(literal), target, span)
            } else {
                None
            };
        }
        if let Some(ty) = target.ty.filter(|ty| !takes_text(ty)) {
            self.report(
                E_ATTR_TYPE,
                format!(
                    "`{}` of `{}` takes `{}`, not text around a binding — write the binding \
                     alone, `{}=\"{{{{data.<path>}}}}\"`",
                    target.name,
                    target.owner,
                    type_str(ty),
                    target.name
                ),
                span,
            );
            return None;
        }
        if !self.snapshot.functions.contains_key(FORMAT_FUNCTION) {
            self.report(
                E_ATTR_TYPE,
                format!(
                    "`{name}` of `{}` puts text around a binding, and the active catalog declares \
                     no `{FORMAT_FUNCTION}` function to join them — bind one path, \
                     `{name}=\"{{{{data.<path>}}}}\"`, or write plain text",
                    target.owner,
                    name = target.name,
                ),
                span,
            );
            return None;
        }
        if !literal.is_empty() {
            parts.push(FormatPart::Text(literal));
        }
        whole.then_some(ScreenValue::Format(parts))
    }

    /// One `{{…}}`: a data path, or an `@def` standing for a literal or one.
    fn interpolation(
        &mut self,
        interp: &Interp,
        target: &Target<'_>,
        span: Span,
    ) -> Option<ScreenValue> {
        if let Some(hint) = interp.hint_text() {
            self.report(
                E_CEL_PROFILE,
                format!(
                    "`{{{{{}}}}}` has the format hint `:{hint}`, which a screen does not apply — \
                     write `{{{{{}}}}}` and give the host's data the text to show",
                    interp.source, interp.raw
                ),
                span,
            );
            return None;
        }
        if interp.kind == InterpKind::Ref {
            return self.reference(&interp.raw, target, span);
        }
        let Some(segs) = parse_path_text(&interp.raw) else {
            self.report(
                E_CEL_PROFILE,
                format!(
                    "`{{{{{}}}}}` is not a data path — a screen shows one path, \
                     `{{{{data.<path>}}}}`; choose between texts with a `<match>`, or show a \
                     component only under `when=\"…\"`",
                    interp.source
                ),
                span,
            );
            return None;
        };
        self.bind(&segs, target, span).map(ScreenValue::Bind)
    }

    /// The path `segs`, declared and of a type `target` takes.
    pub(crate) fn bind(
        &mut self,
        segs: &[String],
        target: &Target<'_>,
        span: Span,
    ) -> Option<DataPath> {
        let (path, data) = self.data_path(segs, span)?;
        let Some(ty) = target.ty else {
            return Some(path);
        };
        let shown = render_path(segs);
        match data {
            Data::Unknown => Some(path),
            Data::Typed(got) if self.fits(ty, got) => Some(path),
            Data::Typed(got) => {
                self.report(
                    E_ATTR_TYPE,
                    format!(
                        "`{shown}` is `{}`, but `{}` of `{}` takes `{}` — bind a path declared \
                         with that type",
                        type_str(got),
                        target.name,
                        target.owner,
                        type_str(ty)
                    ),
                    span,
                );
                None
            }
            Data::Group => {
                let prefix = format!("{shown}.");
                let inside: Vec<String> = self
                    .folded
                    .env
                    .state
                    .with_prefix(&prefix)
                    .take(6)
                    .map(|(p, _)| format!("`{p}`"))
                    .collect();
                self.report(
                    E_ATTR_TYPE,
                    format!(
                        "`{shown}` is a group of paths, but `{}` of `{}` takes `{}` — bind one of \
                         them: {}",
                        target.name,
                        target.owner,
                        type_str(ty),
                        inside.join(", ")
                    ),
                    span,
                );
                None
            }
        }
    }

    /// The list `attr` (`each="data.rows"`) repeats over, and what `item`
    /// reads under it.
    pub(crate) fn each_rows(&mut self, owner: &str, attr: &Attr) -> (Option<DataPath>, Item<'a>) {
        let segs = match &attr.value {
            AttrValue::Str(s) => parse_path_text(s),
            AttrValue::Ref(_) | AttrValue::BoolTrue => None,
        };
        let Some(segs) = segs else {
            self.report(
                E_ATTR_TYPE,
                format!(
                    "`each` of `{owner}` names the list to repeat over, as a bare path — write \
                     `each=\"data.<path>\"`"
                ),
                attr.value_span,
            );
            return (None, Item::Unknown);
        };
        let Some((path, data)) = self.data_path(&segs, attr.value_span) else {
            return (None, Item::Unknown);
        };
        match data {
            Data::Typed(Type::List(item)) => (Some(path), Item::Row(item)),
            Data::Unknown => (Some(path), Item::Unknown),
            Data::Typed(_) | Data::Group => {
                self.report(
                    E_ATTR_TYPE,
                    format!(
                        "`{}` is not a list, so `each` cannot repeat over it — name a path \
                         declared `{{ type: {{ list: … }} }}`",
                        render_path(&segs)
                    ),
                    attr.value_span,
                );
                (None, Item::Unknown)
            }
        }
    }

    /// Resolve `segs` against the declared data, or against the row under
    /// `each`; `E-UNDECLARED` for anything else.
    fn data_path(&mut self, segs: &[String], span: Span) -> Option<(DataPath, Data<'a>)> {
        let (root, rest) = segs.split_first()?;
        match root.as_str() {
            "data" if !rest.is_empty() => {
                let path = render_path(segs);
                let state = &self.folded.env.state;
                let data = if let Some(ty) = crate::set_op::resolve_type(&path, state) {
                    Data::Typed(ty)
                } else if state.is_faulty(&path) {
                    Data::Unknown
                } else if state.has_descendant(&path) {
                    Data::Group
                } else {
                    self.report_undeclared_data(&path, span);
                    return None;
                };
                Some((DataPath::Root(rest.to_vec()), data))
            }
            "item" => {
                let data = match self.item {
                    Item::Unknown => Data::Unknown,
                    Item::Row(row) => Data::Typed(self.row_field(row, rest, span)?),
                    Item::Outside => {
                        self.report(
                            E_UNDECLARED,
                            format!(
                                "`{}` has no row to read: `item` exists only in the child of a \
                                 component with `each=\"data.<path>\"` — add `each` to the \
                                 component around it, or read a `data.<path>`",
                                render_path(segs)
                            ),
                            span,
                        );
                        return None;
                    }
                };
                Some((DataPath::Item(rest.to_vec()), data))
            }
            _ => {
                let written = render_path(segs);
                let declared = format!("data.{written}");
                let advice = if self.folded.env.state.covers(&declared) {
                    format!("write `{declared}`")
                } else if rest.is_empty() && root != "data" {
                    format!("quote it if it is text (`'{written}'`), or name a `data.<path>`")
                } else {
                    "a screen reads `data.<path>`, and `item.<field>` under `each`".to_string()
                };
                self.report(
                    E_UNDECLARED,
                    format!("`{written}` is not a data path — {advice}"),
                    span,
                );
                None
            }
        }
    }

    /// The type of `item.<rest>` in a row of type `row`.
    fn row_field(&mut self, row: &'a Type, rest: &[String], span: Span) -> Option<&'a Type> {
        let mut ty = row;
        for (i, seg) in rest.iter().enumerate() {
            let fields = match ty {
                Type::Record(fields) => fields.as_slice(),
                Type::Map { value, .. } => {
                    ty = value;
                    continue;
                }
                _ => &[],
            };
            if let Some(field) = fields.iter().find(|f| f.name == *seg) {
                ty = &field.ty;
                continue;
            }
            let mut held = String::from("item");
            for seg in &rest[..i] {
                held.push('.');
                held.push_str(seg);
            }
            let names = || fields.iter().map(|f| f.name.as_str());
            let near = did_you_mean(seg, names());
            let advice = if fields.is_empty() {
                format!(": it is `{}` — read `{held}` itself", type_str(ty))
            } else if near.is_empty() {
                let listed: Vec<String> = names().map(|n| format!("`{held}.{n}`")).collect();
                format!(" — the row has {}", listed.join(", "))
            } else {
                near
            };
            self.report(
                E_UNDECLARED,
                format!("`{held}.{seg}` is not a field of the row{advice}"),
                span,
            );
            return None;
        }
        Some(ty)
    }

    /// `E-UNDECLARED` for the `data.` path `path`, naming the nearest declared
    /// one or the declaration to add.
    pub(crate) fn report_undeclared_data(&mut self, path: &str, span: Span) {
        let state = &self.folded.env.state;
        let declared: Vec<Cow<'_, str>> = state.with_prefix("data.").map(|(p, _)| p).collect();
        let under_list = state
            .nearest_ancestor(path)
            .filter(|(_, decl)| matches!(decl.ty, Type::List(_)));
        let advice = if let Some((list, _)) = under_list {
            let field = &path[list.len() + 1..];
            format!(
                "`{list}` is a list; repeat a component over it with `each=\"{list}\"` and read \
                 `item.{field}` in its child"
            )
        } else if let Some(near) = nearest(path, declared.iter().map(AsRef::as_ref), 2) {
            format!("did you mean `{near}`?")
        } else {
            format!(
                "declare it in `state:`, here or in the project's schema: \
                 `{path}: {{ type: string }}`"
            )
        };
        self.report(
            E_UNDECLARED,
            format!("`{path}` is not declared — {advice}"),
            span,
        );
    }

    /// The members of a finite string type.
    fn members<'t>(&self, ty: &'t Type) -> Option<&'t [String]>
    where
        'a: 't,
    {
        match ty {
            Type::Enum(members) => Some(members),
            Type::Domain(name) | Type::Entity(name) => self
                .folded
                .domains
                .get(name)
                .filter(|d| !d.open)
                .map(|d| d.members.as_slice()),
            _ => None,
        }
    }

    /// Whether every value of `got` is one `want` takes. Text shows any
    /// scalar.
    fn fits(&self, want: &Type, got: &Type) -> bool {
        match (want, got) {
            (Type::List(want), Type::List(got)) => self.fits(want, got),
            (Type::Record(want), Type::Record(got)) => {
                want.iter()
                    .all(|w| match got.iter().find(|g| g.name == w.name) {
                        Some(g) => self.fits(&w.ty, &g.ty),
                        None => !w.required,
                    })
            }
            (Type::Map { value: want, .. }, Type::Map { value: got, .. }) => self.fits(want, got),
            (Type::Map { value: want, .. }, Type::Record(got)) => {
                got.iter().all(|g| self.fits(want, &g.ty))
            }
            (Type::Double, Type::Int) => true,
            (Type::Bool | Type::Int | Type::Double, _) => want == got,
            (Type::Str | Type::Text | Type::Scalar, _) => {
                matches!(got, Type::Bool | Type::Int | Type::Double) || is_stringly(got)
            }
            _ => match (self.members(want), self.members(got)) {
                (Some(want), Some(got)) => got.iter().all(|m| want.contains(m)),
                (Some(_), None) => false,
                (None, _) => is_stringly(want) && is_stringly(got),
            },
        }
    }
}

/// A type that takes any text, and so text around a binding.
fn takes_text(ty: &Type) -> bool {
    matches!(ty, Type::Str | Type::Text | Type::Scalar)
}

/// The boolean or number the authored text of a `scalar` spells: `true`,
/// `false`, or a JSON number without an exponent. `None` is text.
fn bool_or_number(text: &str) -> Option<Literal> {
    match text {
        "true" => return Some(Literal::Bool(true)),
        "false" => return Some(Literal::Bool(false)),
        _ => {}
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (unsigned, None),
    };
    let leading_zero = whole.len() > 1 && whole.starts_with('0');
    if !digits(whole) || leading_zero || fraction.is_some_and(|f| !digits(f)) {
        return None;
    }
    match text.parse() {
        Ok(n) if fraction.is_none() => Some(Literal::Int(n)),
        // A fraction, or a whole number past the range of an integer.
        _ => text
            .parse()
            .ok()
            .filter(|n: &f64| n.is_finite())
            .map(Literal::Double),
    }
}

/// A type whose values are strings.
fn is_stringly(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Str
            | Type::Text
            | Type::Enum(_)
            | Type::EnumFromOption(_)
            | Type::ProviderRef(_)
            | Type::Domain(_)
            | Type::Entity(_)
            | Type::SlotId { .. }
            | Type::AssetKind(_)
    )
}

/// How a value of `ty` is written inside an expression, for a message.
fn spelling(ty: Option<&Type>) -> String {
    match ty {
        Some(Type::Bool) => "`true` or `false`".to_string(),
        Some(Type::Int) => "a whole number (`3`)".to_string(),
        Some(Type::Double) => "a number (`0.5`)".to_string(),
        Some(Type::Scalar) => "quoted text (`'…'`), a number, `true` or `false`".to_string(),
        Some(Type::List(item)) => match &**item {
            Type::Bool => "a list, `[true, false]`".to_string(),
            Type::Int | Type::Double => "a list, `[1, 2]`".to_string(),
            _ => "a list, `['a', 'b']`".to_string(),
        },
        Some(ty) if !is_stringly(ty) => format!("a `{}`", type_str(ty)),
        _ => "quoted text (`'…'`)".to_string(),
    }
}

/// The literal `expr` writes, lists and maps of literals included. A nested
/// string with a `{{…}}` is not one: a literal is written out as it stands.
fn literal_of(expr: &Expr) -> Option<Literal> {
    match expr {
        Expr::Literal(Val::String(s)) => (!s.contains("{{")).then(|| Literal::Str(s.clone())),
        Expr::Literal(Val::Boolean(b)) => Some(Literal::Bool(*b)),
        Expr::Literal(Val::Int(n)) => Some(Literal::Int(*n)),
        Expr::Literal(Val::Double(n)) => Some(Literal::Double(*n)),
        Expr::Call(call) if call.func_name == operators::NEGATE => {
            match literal_of(&call.args.first()?.expr)? {
                Literal::Int(n) => n.checked_neg().map(Literal::Int),
                Literal::Double(n) => Some(Literal::Double(-n)),
                _ => None,
            }
        }
        Expr::List(list) => list
            .elements
            .iter()
            .map(|e| literal_of(&e.expr))
            .collect::<Option<_>>()
            .map(Literal::List),
        Expr::Map(map) => map
            .entries
            .iter()
            .map(|entry| match &entry.expr {
                EntryExpr::MapEntry(e) => match &e.key.expr {
                    Expr::Literal(Val::String(key)) => {
                        Some((key.clone(), literal_of(&e.value.expr)?))
                    }
                    _ => None,
                },
                EntryExpr::StructField(_) => None,
            })
            .collect::<Option<_>>()
            .map(Literal::Map),
        _ => None,
    }
}

fn push_backslashes(n: usize, out: &mut String) {
    for _ in 0..n {
        out.push('\\');
    }
}

/// Append `raw` with its string escapes (`\\`, `\n`, `\t`, `\'`) decoded. The
/// lexer decodes `\"` and leaves the rest, since it cannot tell text from CEL;
/// it has already reported any other escape, which stays as written.
fn decode_escapes(raw: &str, out: &mut String) {
    let mut rest = raw;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        let mut after = rest[i + 1..].chars();
        match after.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(c @ ('\\' | '\'')) => out.push(c),
            Some(c) => {
                out.push('\\');
                out.push(c);
            }
            None => out.push('\\'),
        }
        rest = after.as_str();
    }
    out.push_str(rest);
}

#[cfg(test)]
mod tests {
    use super::decode_escapes;

    fn decoded(raw: &str) -> String {
        let mut out = String::new();
        decode_escapes(raw, &mut out);
        out
    }

    #[test]
    fn escapes_are_read_in_pairs() {
        assert_eq!(decoded(r"a\nb\tc"), "a\nb\tc");
        // `\\n` is a backslash and an `n`, never a line break.
        assert_eq!(decoded(r"C:\\new\\table"), r"C:\new\table");
        assert_eq!(decoded(r"끝\"), r"끝\");
    }
}
