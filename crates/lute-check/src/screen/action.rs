//! Calls: the `action` of a component and the `call` of a `::check`.
//!
//! A call to a function a plugin declares runs it; a call to any other name
//! sends an event. Both are parsed as one CEL expression.

use cel_parser::ast::{EntryExpr, Expr, IdedExpr, MapExpr};
use cel_parser::reference::Val;
use lute_cel::{parse_slot, CelArena};
use lute_core_span::Span;
use lute_manifest::ident::is_ident;
use lute_manifest::schema::{FunctionDecl, FunctionReturn};
use lute_manifest::suggest::did_you_mean;
use lute_manifest::types::{Literal, Type};
use lute_syntax::ast::{Attr, AttrValue, Directive};
use lute_syntax::line_text::interp_markers;

use super::nodes::CHECK;
use super::value::Target;
use super::{
    DataPath, Resolver, ScreenAction, ScreenCall, ScreenCheck, ScreenValue, E_ACTION_SHAPE,
    E_ATTR_TYPE, E_MISSING_ATTR, E_UNDECLARED, E_UNKNOWN_ATTR,
};

/// A parsed call, `name(args)`.
struct Call {
    name: String,
    args: Vec<IdedExpr>,
}

impl Resolver<'_> {
    /// The action `attr` of `owner` writes.
    pub(crate) fn action(&mut self, owner: &str, attr: &Attr) -> Option<ScreenValue> {
        let span = attr.value_span;
        let call = self.call(owner, attr)?;
        if let Some(function) = self.snapshot.functions.get(&call.name) {
            return self
                .function(function, &call.args, None, span)
                .map(|call| ScreenValue::Action(ScreenAction::Call(call)));
        }
        let name = call.name;
        let context = match call.args.as_slice() {
            [] => Vec::new(),
            [IdedExpr {
                expr: Expr::Map(map),
                ..
            }] => self.context(&name, map, span)?,
            _ => {
                let near = did_you_mean(&name, self.snapshot.functions.keys().map(String::as_str));
                let advice = if near.is_empty() {
                    format!("write `{name}({{'<key>': <value>}})`, or `{name}()` with none")
                } else {
                    format!("write `{name}({{'<key>': <value>}})`{near}")
                };
                self.report(
                    E_ACTION_SHAPE,
                    format!(
                        "no plugin declares a function `{name}`, so this sends an event, whose \
                         context is one map — {advice}"
                    ),
                    span,
                );
                return None;
            }
        };
        Some(ScreenValue::Action(ScreenAction::Event { name, context }))
    }

    /// The one call `attr` holds, with its `@def`s expanded.
    fn call(&mut self, owner: &str, attr: &Attr) -> Option<Call> {
        let key = &attr.key;
        let shape = if key == "call" {
            "one call of a declared function, `call=\"<function>()\"`"
        } else {
            "one call: `<event>()` or `<event>({'<key>': <value>})` to send an event, or a \
             declared function"
        };
        let raw = match &attr.value {
            AttrValue::Str(s) => s.as_str(),
            AttrValue::Ref(slot) => slot.raw.as_str(),
            AttrValue::BoolTrue => {
                self.report(
                    E_ACTION_SHAPE,
                    format!("`{key}` of `{owner}` has no value — it holds {shape}"),
                    attr.span,
                );
                return None;
            }
        };
        let expanded = self.expand(raw, attr.value_span)?;
        let mut arena = CelArena::default();
        let root = parse_slot(&mut arena, &expanded, 0)
            .ok()
            .and_then(|h| arena.get(h));
        if let Some(Expr::Call(call)) = root.map(|r| &r.expr) {
            // An operator is a call too, by a name no identifier has.
            if call.target.is_none() && is_ident(&call.func_name) {
                return Some(Call {
                    name: call.func_name.clone(),
                    args: call.args.clone(),
                });
            }
        }
        let advice = if is_ident(raw.trim()) {
            format!("write `{}()`", raw.trim())
        } else {
            format!("it holds {shape}")
        };
        self.report(
            E_ACTION_SHAPE,
            format!("`{raw}` is not one call — {advice}"),
            attr.value_span,
        );
        None
    }

    /// The entries of `map`, each key a quoted string written once.
    fn entries<'m>(
        &mut self,
        call: &str,
        map: &'m MapExpr,
        span: Span,
    ) -> Option<Vec<(&'m str, &'m Expr)>> {
        let mut out: Vec<(&str, &Expr)> = Vec::with_capacity(map.entries.len());
        let mut clean = true;
        for entry in &map.entries {
            let (key, value) = match &entry.expr {
                EntryExpr::MapEntry(e) => (&e.key.expr, &e.value.expr),
                EntryExpr::StructField(_) => continue,
            };
            let fault = match key {
                Expr::Literal(Val::String(key)) => {
                    if out.iter().any(|(k, _)| k == key) {
                        format!("`{call}()` is given `{key}` twice — keep one")
                    } else {
                        out.push((key.as_str(), value));
                        continue;
                    }
                }
                Expr::Ident(key) => {
                    format!("a key of `{call}({{…}})` is quoted text — write `'{key}': …`")
                }
                _ => format!("a key of `{call}({{…}})` is quoted text — write `'<key>': …`"),
            };
            clean = false;
            self.report(E_ACTION_SHAPE, fault, span);
        }
        clean.then_some(out)
    }

    /// The context an event carries. Its values are the agent's to read, so
    /// they have no declared type.
    fn context(
        &mut self,
        event: &str,
        map: &MapExpr,
        span: Span,
    ) -> Option<Vec<(String, ScreenValue)>> {
        let owner = format!("{event}()");
        let mut context = Vec::with_capacity(map.entries.len());
        let mut clean = true;
        for (name, value) in self.entries(event, map, span)? {
            let target = Target {
                owner: &owner,
                name,
                ty: None,
                computed: E_ACTION_SHAPE,
            };
            match self.expression(value, &target, span) {
                Some(value) => context.push((name.to_string(), value)),
                None => clean = false,
            }
        }
        clean.then_some(context)
    }

    /// A call of the declared `function`. Its arguments are written in
    /// declared order, or as one map of names. `bound` is the value a check is
    /// on: it takes the first argument, and the written ones follow it.
    fn function(
        &mut self,
        function: &FunctionDecl,
        args: &[IdedExpr],
        bound: Option<&DataPath>,
        span: Span,
    ) -> Option<ScreenCall> {
        let decls = &function.args;
        let owner = format!("{}()", function.name);
        let mut values: Vec<Option<ScreenValue>> = decls.iter().map(|_| None).collect();
        let mut written = vec![false; decls.len()];
        let target = |i: usize| Target {
            owner: &owner,
            name: &decls[i].name,
            ty: Some(&decls[i].ty),
            computed: E_ACTION_SHAPE,
        };
        let mut clean = true;
        let mut first = 0;
        if let (Some(path), false) = (bound, decls.is_empty()) {
            written[0] = true;
            first = 1;
            values[0] = self
                .bind(&segments(path), &target(0), span)
                .map(ScreenValue::Bind);
        }
        let names = || {
            let names: Vec<String> = decls[first..]
                .iter()
                .map(|d| format!("`{}`", d.name))
                .collect();
            if names.is_empty() {
                "none".to_string()
            } else {
                names.join(", ")
            }
        };
        if let [IdedExpr {
            expr: Expr::Map(map),
            ..
        }] = args
        {
            for (name, value) in self.entries(&function.name, map, span)? {
                match decls.iter().position(|d| d.name == name) {
                    Some(0) if first == 1 => {
                        clean = false;
                        self.report(
                            E_UNKNOWN_ATTR,
                            format!(
                                "`{name}` of `{owner}` is already the value the component is \
                                 bound to — remove it"
                            ),
                            span,
                        );
                    }
                    Some(i) => {
                        written[i] = true;
                        values[i] = self.expression(value, &target(i), span);
                    }
                    None => {
                        clean = false;
                        let near =
                            did_you_mean(name, decls[first..].iter().map(|d| d.name.as_str()));
                        let advice = if near.is_empty() {
                            format!("; it takes {}", names())
                        } else {
                            near
                        };
                        self.report(
                            E_UNKNOWN_ATTR,
                            format!("`{owner}` has no argument `{name}`{advice}"),
                            span,
                        );
                    }
                }
            }
        } else {
            for (i, arg) in args.iter().enumerate() {
                let i = first + i;
                if i >= decls.len() {
                    clean = false;
                    self.report(
                        E_UNKNOWN_ATTR,
                        format!(
                            "`{owner}` is given {} arguments, more than it takes — write only \
                             these, in order: {}",
                            args.len(),
                            names()
                        ),
                        span,
                    );
                    break;
                }
                written[i] = true;
                values[i] = self.expression(&arg.expr, &target(i), span);
            }
        }
        for (decl, written) in decls.iter().zip(&written) {
            if decl.required && !written {
                clean = false;
                self.report(
                    E_MISSING_ATTR,
                    format!(
                        "`{owner}` requires the argument `{}` — write \
                         `{}({{'{}': <value>}})`, or the arguments in order: {}",
                        decl.name,
                        function.name,
                        decl.name,
                        names()
                    ),
                    span,
                );
            }
        }
        if !clean || written.iter().zip(&values).any(|(w, v)| *w && v.is_none()) {
            return None;
        }
        let args = decls
            .iter()
            .zip(values)
            .filter_map(|(d, v)| Some((d.name.clone(), v?)))
            .collect();
        Some(ScreenCall {
            name: function.name.clone(),
            args,
        })
    }

    /// `::check{call="…" message="…"}` inside `owner`, which edits `bound`.
    /// `faulty` says a value of `owner` was refused, so a missing `bound` may
    /// only follow from that.
    pub(crate) fn check(
        &mut self,
        check: &Directive,
        owner: &str,
        bound: Option<&DataPath>,
        faulty: bool,
    ) -> Option<ScreenCheck> {
        if let Some(when) = &check.when {
            self.report(
                E_UNKNOWN_ATTR,
                format!("`::{CHECK}` takes no `when` — guard `{owner}`, or remove it"),
                when.span,
            );
        }
        let (mut call, mut message) = (None, None);
        for attr in &check.attrs {
            let slot = match attr.key.as_str() {
                "call" => &mut call,
                "message" => &mut message,
                key => {
                    let near = did_you_mean(key, ["call", "message"]);
                    let advice = if near.is_empty() {
                        "; its attributes are `call`, `message`".to_string()
                    } else {
                        near
                    };
                    self.report(
                        E_UNKNOWN_ATTR,
                        format!("`::{CHECK}` has no attribute `{key}`{advice}"),
                        attr.span,
                    );
                    continue;
                }
            };
            if slot.replace(attr).is_some() {
                self.report(
                    E_UNKNOWN_ATTR,
                    format!(
                        "`{}` is written twice on `::{CHECK}` — remove one",
                        attr.key
                    ),
                    attr.span,
                );
            }
        }
        for (key, value, example) in [
            ("call", call, "<function>()"),
            ("message", message, "<what to correct>"),
        ] {
            if value.is_none() {
                self.report(
                    E_MISSING_ATTR,
                    format!("`::{CHECK}` requires `{key}` — write `{key}=\"{example}\"`"),
                    check.span,
                );
            }
        }
        let message = message.and_then(|attr| self.check_message(attr));
        let call = call.and_then(|attr| self.check_call(attr, owner, bound, faulty));
        Some(ScreenCheck {
            call: call?,
            message: message?,
        })
    }

    /// The fixed text shown while a check fails.
    fn check_message(&mut self, attr: &Attr) -> Option<String> {
        if let AttrValue::Str(s) = &attr.value {
            if interp_markers(s).next().is_none() {
                let shown = format!("::{CHECK}");
                let target = Target {
                    owner: &shown,
                    name: "message",
                    ty: Some(&Type::Str),
                    computed: E_ATTR_TYPE,
                };
                return match self.text(s, true, &target, attr.value_span)? {
                    ScreenValue::Literal(Literal::Str(message)) => Some(message),
                    _ => None,
                };
            }
        }
        self.report(
            E_ATTR_TYPE,
            format!(
                "`message` of `::{CHECK}` is fixed text and shows no data — write \
                 `message=\"…\"` without `{{{{…}}}}`"
            ),
            attr.value_span,
        );
        None
    }

    fn check_call(
        &mut self,
        attr: &Attr,
        owner: &str,
        bound: Option<&DataPath>,
        faulty: bool,
    ) -> Option<ScreenCall> {
        let span = attr.value_span;
        let call = self.call(&format!("::{CHECK}"), attr)?;
        let snapshot = self.snapshot;
        let Some(function) = snapshot.functions.get(&call.name) else {
            // Only a function that answers yes or no can check a value.
            let checks: Vec<&str> = snapshot
                .functions
                .values()
                .filter(|f| f.returns == FunctionReturn::Bool)
                .map(|f| f.name.as_str())
                .collect();
            let near = did_you_mean(&call.name, checks.iter().copied());
            let advice = if !near.is_empty() {
                near
            } else if checks.is_empty() {
                " — no active plugin declares one that returns `bool`".to_string()
            } else {
                let listed: Vec<String> = checks.iter().map(|c| format!("`{c}()`")).collect();
                format!(" — a check calls one of {}", listed.join(", "))
            };
            self.report(
                E_UNDECLARED,
                format!("`{}()` is not a declared function{advice}", call.name),
                span,
            );
            return None;
        };
        let mut clean = true;
        if function.returns != FunctionReturn::Bool {
            clean = false;
            self.report(
                E_ATTR_TYPE,
                format!(
                    "`{}()` does not answer yes or no, so it cannot check a value — call a \
                     function that returns `bool`",
                    function.name
                ),
                span,
            );
        }
        if bound.is_none() && !function.args.is_empty() {
            if faulty {
                self.incomplete = true;
            } else {
                self.report(
                    E_MISSING_ATTR,
                    format!(
                        "`{owner}` is bound to no data, so there is no value to check — write \
                         `value=\"{{{{data.<path>}}}}\"` on it"
                    ),
                    span,
                );
            }
            return None;
        }
        let call = self.function(function, &call.args, bound, span)?;
        clean.then_some(call)
    }
}

/// `path` as it is written: `data.form.email`, `item.title`.
fn segments(path: &DataPath) -> Vec<String> {
    let (root, rest) = match path {
        DataPath::Root(rest) => ("data", rest),
        DataPath::Item(rest) => ("item", rest),
    };
    std::iter::once(root.to_string())
        .chain(rest.iter().cloned())
        .collect()
}
