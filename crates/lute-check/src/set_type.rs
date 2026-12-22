//! dsl 0.10.0 §3 (backlog #1, D-M): the `::set` right-hand side is typed
//! against the path it writes — `E-SET-TYPE`.
//!
//! [`crate::set_op`] owns the LEFT-hand side: write policy, declaredness and
//! the `AssignOp` op/type matrix. Its module doc states outright that it "does
//! NOT perform … RHS value-type compatibility" (`set_op.rs:27-29`). This
//! module is that missing half and nothing else.
//!
//! ## The tree
//!
//! The rules run over **`CelSlot.ast`** — the `cel_parser::ast::Expr` that
//! [`lute_cel::parse_slot`] fills for EVERY slot in a document, a `::set`'s
//! included (`lute-cel/src/fill.rs:53-54`), resolved through
//! [`lute_cel::CelArena::get`].
//!
//! It is **NOT** `lute-compile`'s `ExprNode` (`lute-compile/src/expr.rs:41`),
//! the crate's portable serialized expression AST. `ExprNode` carries no
//! `holds`/`count`/`now` node at all, and an unknown call there lowers to
//! `None` while a `None` child poisons its parent: implemented over it, rule 4
//! is unimplementable and rule 3 is lost for every expression containing a
//! fact query — two rules silently under-implemented with no failure to show
//! for it.
//!
//! ## Proof obligation, never a guess (D-M)
//!
//! An expression this module cannot decide is **accepted, with no
//! diagnostic**. A false `E-SET-TYPE` on a correct counter is strictly worse
//! than the silence §3 removes, because the author's only remedy would be to
//! stop declaring the type. The decidable set MAY grow in a later release; it
//! MUST never be widened by inference that can be wrong.

use cel_parser::ast::{operators as op, CallExpr, Expr, SelectExpr};
use cel_parser::reference::Val;
use lute_cel::CelArena;
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::types::Type;
use lute_syntax::ast::Set;

use crate::cel_paths::select_path;
use crate::cel_resolve::compatible;
use crate::ctx::ExpectedType;
use crate::set_op::resolve_type;

pub const E_SET_TYPE: &str = "E-SET-TYPE";

/// Def name -> produced type, for a `@name` / `@name(args)` reference inside
/// a def body (round-5 T3-14). Only [`decide_raw`] parses with the ref marker
/// that makes such a reference visible; a document slot's AST never carries
/// it, so every other entry point passes [`NO_DEFS`].
pub(crate) type DefTypes = std::collections::BTreeMap<String, Type>;
static NO_DEFS: DefTypes = DefTypes::new();

/// The outcome of deciding ONE expression's produced type (§3.3). Also the
/// produced-type inference for a `defs:` entry without a `type:` (dsl 0.21.0
/// §7b, [`decide_raw`]) — one closed procedure, so a def and a `::set` can
/// never be typed by two different judgements.
pub(crate) enum Decision {
    /// Decided: the expression produces this type.
    Ty(Type),
    /// Ill-typed on its own — rule 5 (a decidably non-`number` operand under
    /// `-`/`*`/`/`) or rule 6 (a `+` whose two decided sides disagree). The
    /// `String` describes the offending operand for the message.
    Ill(String),
    /// Outside the decidable set — accepted, no diagnostic.
    Undecidable,
}

/// dsl 0.10.0 §3: type one `::set`'s right-hand side against the declared type
/// of the path it writes. Returns an empty vec for everything §3 does not
/// decide.
pub(crate) fn check_set_type(
    set: &Set,
    arena: &CelArena,
    schema: &crate::StateView,
) -> Vec<Diagnostic> {
    // §3.3 rule 8 plus its closing paragraph, in one gate. A WHOLE-slot `@ref`
    // already carries this position's expected type and a mismatch there is
    // the pre-existing `E-REF-TYPE` (`cel_resolve.rs:135-146`, driven by the
    // SAME `ExpectedType::Ty` the caller computes) — no construct grows a
    // second name for one fault. A `@ref` EMBEDDED in a compound expression is
    // undecidable. `$` is not a declared path either. And `parse_slot`
    // substitutes `@`->' ' and `$`->'_' before parsing
    // (`lute-cel/src/lib.rs:275-277`), so `slot.ast` cannot tell us which case
    // we are in: read the raw, and in all three cases say nothing.
    if !lute_cel::scan_refs(&set.expr.raw).is_empty() {
        return Vec::new();
    }
    // An undeclared target is `E-UNDECLARED`; `set_op::check_set` owns it.
    let Some(declared) = resolve_type(&set.path, schema) else {
        return Vec::new();
    };
    // dsl 0.27.0 §2 (T1-2): a `{ domain: K }` / `{ entity: K }` target whose
    // `K` is known is checked as `{ enum: [K's members] }`.
    let (declared_as, resolved) = match (declared, schema.domain_members(&set.path)) {
        (Type::Domain(_) | Type::Entity(_), Some((name, ms))) => {
            let word = if matches!(declared, Type::Entity(_)) {
                "entity"
            } else {
                "domain"
            };
            (format!("{word}: {name}"), Some(Type::Enum(ms.clone())))
        }
        _ => (String::new(), None),
    };
    let declared = resolved.as_ref().unwrap_or(declared);
    // §3.2: only the four author-declarable SCALAR types have a required type
    // under §3. `domain`/`providerRef`/`slotId`/`assetKind`/`enumFromOption`
    // are the five the author-`state:` guard falls THROUGH for (§14) and have
    // no row in §3.2's table; `list`/`record`/`map`/`narrativeTime` are
    // rejected at the declaration. A `::set` into any of them has no required
    // type and draws no `E-SET-TYPE`, whatever `E` produces.
    if !matches!(
        declared,
        Type::Bool | Type::Int | Type::Double | Type::Str | Type::Enum(_)
    ) {
        return Vec::new();
    }
    // §3.1: `E-SET-TYPE` is SUPPRESSED wherever `E-SET-OP-TYPE` fires
    // (`set_op.rs:153`) — the target is wrong, and reporting the value against
    // a type the target does not have sends the author to the wrong end of the
    // line. With that suppression applied the table's two rows collapse: a
    // compound op survives only on a `number` target, whose required type is
    // `number` = `T`, and `=` requires `T`. The required type is ALWAYS `T`.
    if matches!(set.op.as_str(), "+=" | "-=" | "*=")
        && !matches!(declared, Type::Int | Type::Double)
    {
        return Vec::new();
    }
    // A slot that did not parse is already `E-CEL-PARSE`'d once; never cascade.
    let Some(root) = set.expr.ast.clone().and_then(|h| arena.get(h)) else {
        return Vec::new();
    };
    match decide(&root.expr, schema, &NO_DEFS) {
        Decision::Undecidable => Vec::new(),
        Decision::Ill(what) => vec![diag(
            format!(
                "`::set` writes an ill-typed expression into `{}`: {what} (dsl 0.10.0 §3)",
                set.path
            ),
            set.expr.span,
        )],
        Decision::Ty(produced) => {
            // §3.2's `enum` row: when `E` IS a string literal the member is in
            // hand, so it must be a declared one. Every other decided
            // right-hand side falls to `compatible` below, which admits the
            // whole string family — so an `enum`-typed READ satisfies a
            // required `string`, and an `enum: [a…]` -> `enum: [b…]` copy is
            // accepted because the checker cannot know which member the source
            // path holds at that point. That is D-M applied to its own table.
            if let (Type::Enum(members), Expr::Literal(Val::String(s))) = (declared, &root.expr) {
                if members.iter().any(|m| m == s.as_str()) {
                    return Vec::new();
                }
                let what = if declared_as.is_empty() {
                    format!("`enum: [{}]`", members.join(", "))
                } else {
                    format!("`{declared_as}` ({})", members.join(", "))
                };
                let mut msg = format!(
                    "`::set` writes `\"{s}\"` into `{}`, which is not a member of its declared \
                     {what}",
                    set.path,
                );
                if let Some(sugg) = nearest_member(s, members) {
                    msg.push_str(&format!(" — did you mean `{sugg}`?"));
                }
                msg.push_str(" (dsl 0.10.0 §3)");
                return vec![diag(msg, set.expr.span)];
            }
            if compatible(&produced, &ExpectedType::Ty(declared.clone())) {
                return Vec::new();
            }
            vec![diag(
                format!(
                    "`::set` writes a `{}` into `{}`, declared `{}` (dsl 0.10.0 §3)",
                    scalar_name(&produced),
                    set.path,
                    scalar_name(declared)
                ),
                set.expr.span,
            )]
        }
    }
}

/// §3.3 rules 1–8 over one expression node. Total: every shape the rules do
/// not name is [`Decision::Undecidable`].
pub(crate) fn decide(expr: &Expr, schema: &crate::StateView, defs: &DefTypes) -> Decision {
    match expr {
        // Rule 1: a literal.
        Expr::Literal(v) => match v {
            Val::Boolean(_) => Decision::Ty(Type::Bool),
            Val::Int(_) => Decision::Ty(Type::Int),
            Val::Double(_) => Decision::Ty(Type::Double),
            Val::UInt(_) => Decision::Undecidable,
            Val::String(_) => Decision::Ty(Type::Str),
            // CEL `null` is the DSL's `unset` sentinel (0.1 §11.2), not a
            // scalar; `Bytes` never appears in the closed Lute-CEL profile.
            Val::Null | Val::Bytes(_) => Decision::Undecidable,
        },
        // Rule 4's `has(p)`: a `Select` with `test: true`, NOT a path read.
        // Checked BEFORE rule 2, or `select_path` would swallow it.
        Expr::Select(SelectExpr { test: true, .. }) => Decision::Ty(Type::Bool),
        // A bare `@name` def reference takes the def's declared (or already
        // settled) type; an unknown or untyped one is undecidable.
        Expr::Ident(n) if n.starts_with(lute_cel::REF_MARKER) => {
            ref_type(&n[lute_cel::REF_MARKER.len()..], defs)
        }
        // Rule 2: a read of a declared state path. The substituted `$`
        // (`Ident("_")`) and any other bare ident resolve to nothing and fall
        // through to `Undecidable`.
        Expr::Ident(_) | Expr::Select(_) => {
            match select_path(expr)
                .as_deref()
                .and_then(|p| resolve_type(p, schema))
            {
                Some(t) => Decision::Ty(t.clone()),
                None => Decision::Undecidable,
            }
        }
        // Rule 2 over a quoted-name index (`run.visits["lab-b2"]`): the path
        // it names; failing that, the family's member type (below).
        Expr::Call(c) if crate::cel_paths::is_path_index(expr) => select_path(expr)
            .as_deref()
            .and_then(|p| resolve_type(p, schema))
            .map_or_else(|| decide_call(c, schema, defs), |t| Decision::Ty(t.clone())),
        Expr::Call(c) => decide_call(c, schema, defs),
        // A list literal, a map/struct literal, a comprehension, an unset
        // node: §3.3's closing paragraph — undecidable, and it passes.
        _ => Decision::Undecidable,
    }
}

/// dsl 0.21.0 §7b: [`decide`] over a raw CEL string — a def body, which is
/// not a document slot and so has no pre-filled `CelSlot.ast`. `None` when
/// the body does not parse: malformed CEL is `E-CEL-PARSE`'s, never a type
/// question. Parsed with each `@` kept as the ref marker, so a `@name` or
/// `@name(args)` reference takes its type from `defs`.
pub(crate) fn decide_raw(
    raw: &str,
    schema: &crate::StateView,
    defs: &DefTypes,
) -> Option<Decision> {
    let mut arena = CelArena::default();
    let handle = lute_cel::parse_slot_marked_refs(&mut arena, raw)?;
    let root = arena.get(handle)?;
    Some(decide(&root.expr, schema, defs))
}

/// The type a referenced def produces, when known.
fn ref_type(name: &str, defs: &DefTypes) -> Decision {
    defs.get(name)
        .map_or(Decision::Undecidable, |t| Decision::Ty(t.clone()))
}

/// Rules 3–7. Operators are synthetic `Call`s in this AST, so they and the
/// profile functions dispatch through one `func_name` match.
fn decide_call(c: &CallExpr, schema: &crate::StateView, defs: &DefTypes) -> Decision {
    match c.func_name.as_str() {
        // Rule 3: comparisons and logical operators produce `bool`.
        op::EQUALS
        | op::NOT_EQUALS
        | op::LESS
        | op::LESS_EQUALS
        | op::GREATER
        | op::GREATER_EQUALS
        | op::IN
        | op::LOGICAL_AND
        | op::LOGICAL_OR
        | op::LOGICAL_NOT => Decision::Ty(Type::Bool),
        // Rule 4: fact-query and narrative-time profile calls.
        "holds" | "validAt" | crate::cel_resolve::VISITED_FN => Decision::Ty(Type::Bool),
        "count" | "countDistinct" => Decision::Ty(Type::Int),
        "now" => Decision::Ty(Type::NarrativeTime),
        "int" => Decision::Ty(Type::Int),
        "double" => Decision::Ty(Type::Double),
        // Rule 5: `-` (binary and unary), `*` and `/` produce `number`, and
        // ANY operand whose type is decidable and is not `number` makes the
        // whole expression ill-typed, naming that operand.
        op::SUBSTRACT | op::MULTIPLY | op::DIVIDE | op::NEGATE => {
            let mut numeric: Option<Type> = None;
            for a in &c.args {
                match decide(&a.expr, schema, defs) {
                    Decision::Ill(w) => return Decision::Ill(w),
                    Decision::Ty(t) if matches!(t, Type::Int | Type::Double) => {
                        if let Some(prev) = &numeric {
                            if prev != &t {
                                return Decision::Ill(
                                    "integer and double arithmetic cannot be mixed".to_string(),
                                );
                            }
                        } else {
                            numeric = Some(t);
                        }
                    }
                    Decision::Ty(t) => return Decision::Ill(operand_desc(&a.expr, &t)),
                    Decision::Undecidable => return Decision::Undecidable,
                }
            }
            numeric.map_or(Decision::Undecidable, Decision::Ty)
        }
        // dsl 0.24.0 §1: integer `%` produces `number`. An operand that is not
        // an integer is `E-CEL-TYPE` — [`modulo_operand_fault`], reported by
        // `cel_resolve` on every slot — so it is undecidable here rather than
        // a second diagnostic (`E-SET-TYPE`) for the same fault.
        op::MODULO => {
            for a in &c.args {
                let d = decide(&a.expr, schema, defs);
                if let Decision::Ill(w) = d {
                    return Decision::Ill(w);
                }
                if integer_fault(&a.expr, &d).is_some() {
                    return Decision::Undecidable;
                }
            }
            Decision::Ty(Type::Int)
        }
        // Rule 6.
        op::ADD => decide_add(c, schema, defs),
        // Rule 7: a conditional is the common type of its two branches when
        // both are decidable and equal; undecidable otherwise.
        op::CONDITIONAL => {
            let (Some(a), Some(b)) = (c.args.get(1), c.args.get(2)) else {
                return Decision::Undecidable;
            };
            match (decide(&a.expr, schema, defs), decide(&b.expr, schema, defs)) {
                (Decision::Ill(w), _) | (_, Decision::Ill(w)) => Decision::Ill(w),
                (Decision::Ty(x), Decision::Ty(y)) if x == y => Decision::Ty(x),
                _ => Decision::Undecidable,
            }
        }
        // dsl 0.28.0 (T3-39): `family[i]` reads one member of an
        // entity-indexed family (`user.bond[occasion.target]`) or one value
        // of a declared map — the member's (the value's) declared type.
        op::INDEX => c
            .args
            .first()
            .and_then(|family| select_path(&family.expr))
            .and_then(|family| indexed_type(&family, schema))
            .map_or(Decision::Undecidable, Decision::Ty),
        // Rule 4's `isSet(p)`: matched case-insensitively, exactly as
        // `cel_resolve::is_profile_isset_call` matches it, so the two passes
        // can never disagree about which calls are `isSet`.
        name if name.eq_ignore_ascii_case("isSet") => Decision::Ty(Type::Bool),
        // A `@name(args)` call of a def takes the def's type.
        name if name.starts_with(lute_cel::REF_MARKER) => {
            ref_type(&name[lute_cel::REF_MARKER.len()..], defs)
        }
        _ => Decision::Undecidable,
    }
}

/// The type one element of `family` has: a declared map's value type, or —
/// for an entity-indexed family (`per: <kind>`, declared as one path per
/// member) — the members' declared type when they all agree.
fn indexed_type(family: &str, schema: &crate::StateView) -> Option<Type> {
    if let Some(Type::Map { value, .. }) = resolve_type(family, schema) {
        return Some((**value).clone());
    }
    let mut members = schema.members_of(family).map(|(_, d)| &d.ty);
    let first = members.next()?;
    members.all(|t| t == first).then(|| first.clone())
}

/// Rule 6: `+` is `number + number` or `string + string`. Two DECIDED sides
/// that disagree are ill-typed; anything else is undecidable.
fn decide_add(c: &CallExpr, schema: &crate::StateView, defs: &DefTypes) -> Decision {
    let (Some(l), Some(r)) = (c.args.first(), c.args.get(1)) else {
        return Decision::Undecidable;
    };
    match (decide(&l.expr, schema, defs), decide(&r.expr, schema, defs)) {
        (Decision::Ill(w), _) | (_, Decision::Ill(w)) => Decision::Ill(w),
        (Decision::Ty(a), Decision::Ty(b)) => {
            if is_id_family(&a) || is_id_family(&b) {
                Decision::Undecidable
            } else if a == b && matches!(a, Type::Int | Type::Double) {
                Decision::Ty(a)
            } else if is_string_family(&a) && is_string_family(&b) {
                Decision::Ty(Type::Str)
            } else {
                Decision::Ill(format!(
                    "a `{}` and a `{}` cannot be added",
                    scalar_name(&a),
                    scalar_name(&b)
                ))
            }
        }
        _ => Decision::Undecidable,
    }
}

/// The namespaced id types — value-level strings whose membership validity is
/// a separate concern (`cel_resolve.rs:748-753`).
fn is_id_family(t: &Type) -> bool {
    matches!(
        t,
        Type::ProviderRef(_)
            | Type::Domain(_)
            | Type::Entity(_)
            | Type::SlotId { .. }
            | Type::AssetKind(_)
    )
}

/// The mutually-compatible string family (`cel_resolve.rs:757-759`): an enum
/// value IS a string at the value level.
fn is_string_family(t: &Type) -> bool {
    matches!(t, Type::Str | Type::Enum(_) | Type::EnumFromOption(_))
}

/// Name the operand rule 5 rejects. A comparison is named by its authored
/// spelling — §3.3's own worked case wants the message to name the comparison,
/// not the whole write.
fn operand_desc(expr: &Expr, t: &Type) -> String {
    format!(
        "{} is a `{}`, not a `number`",
        operand_subject(expr),
        scalar_name(t)
    )
}

/// How [`operand_desc`] and [`integer_fault`] name an operand.
fn operand_subject(expr: &Expr) -> String {
    if let Some(p) = select_path(expr) {
        return format!(
            "`{}`",
            lute_manifest::text::bracket_spelling_of(&p).replace(lute_cel::REF_MARKER, "@")
        );
    }
    match expr {
        Expr::Call(c) => match op_spelling(&c.func_name) {
            Some(sym) => format!("the `{sym}` comparison"),
            None => format!(
                "the `{}(…)` call",
                c.func_name.replace(lute_cel::REF_MARKER, "@")
            ),
        },
        _ => "an operand".to_string(),
    }
}

/// dsl 0.24.0 §1: why one `%` operand is not an integer, or `None` when it
/// may be one. Statically an integer is any operand whose type is `number`
/// (or undecidable) and that is not a fractional numeric literal: a number
/// PATH cannot be proven integral here, so the runtime owns that half — a
/// fractional value makes `%` unknown there (docs/runtime/cel-and-facts.md).
/// The namespaced id family stays undecidable, as in rule 5.
pub(crate) fn modulo_operand_fault(expr: &Expr, schema: &crate::StateView) -> Option<String> {
    integer_fault(expr, &decide(expr, schema, &NO_DEFS))
}

/// [`modulo_operand_fault`] over an already-decided operand.
fn integer_fault(expr: &Expr, decided: &Decision) -> Option<String> {
    if let Some(lit) = fractional_literal(expr) {
        return Some(format!("`{lit}` is not an integer"));
    }
    let Decision::Ty(t) = decided else {
        return None;
    };
    if matches!(t, Type::Int) {
        return None;
    }
    let what = match expr {
        Expr::Literal(Val::String(s)) => format!("`'{s}'`"),
        Expr::Literal(Val::Boolean(b)) => format!("`{b}`"),
        _ => operand_subject(expr),
    };
    Some(format!("{what} is a `{}`, not an integer", scalar_name(t)))
}

/// The authored spelling of a numeric literal (or its negation) that has a
/// fractional part — `2.5`, `-0.5`. `None` for everything else, `7.0`
/// included: it is an integer value.
fn fractional_literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Literal(Val::Double(d)) if d.fract() != 0.0 || !d.is_finite() => Some(d.to_string()),
        Expr::Call(c) if c.func_name == op::NEGATE && c.args.len() == 1 => {
            fractional_literal(&c.args[0].expr).map(|s| format!("-{s}"))
        }
        _ => None,
    }
}

/// The authored spelling of a CEL synthetic operator name.
fn op_spelling(func_name: &str) -> Option<&'static str> {
    Some(match func_name {
        op::EQUALS => "==",
        op::NOT_EQUALS => "!=",
        op::LESS => "<",
        op::LESS_EQUALS => "<=",
        op::GREATER => ">",
        op::GREATER_EQUALS => ">=",
        op::IN => "in",
        op::LOGICAL_AND => "&&",
        op::LOGICAL_OR => "||",
        op::LOGICAL_NOT => "!",
        _ => return None,
    })
}

/// The nearest declared enum member to `got` within 2 edits — the same bound
/// and the same `min_by_key` tie-break `cel_paths::nearest_declared_path` uses
/// for `E-UNDECLARED`'s did-you-mean, so the two suggestions behave alike.
fn nearest_member<'m>(got: &str, members: &'m [String]) -> Option<&'m str> {
    lute_manifest::suggest::nearest(got, members.iter().map(std::string::String::as_str), 2)
}

/// The author-facing type name §3.2's table and §3.4's message use. Distinct
/// from `set_op::type_name`, which spells `Type::Str` as `str` for
/// `E-SET-OP-TYPE`; §3.4 quotes `string` verbatim and this diagnostic matches
/// the spec text rather than its neighbour.
fn scalar_name(t: &Type) -> &'static str {
    match t {
        Type::Bool => "bool",
        Type::Int => "int",
        Type::Double => "double",
        Type::Str => "string",
        Type::Text => "text",
        Type::Enum(_) | Type::EnumFromOption(_) => "enum",
        Type::NarrativeTime => "narrativeTime",
        Type::Action => "action",
        Type::Component => "component",
        Type::Scalar => "scalar",
        Type::List(_) => "list",
        Type::Record(_) => "record",
        Type::Map { .. } => "map",
        Type::ProviderRef(_) => "providerRef",
        Type::Domain(_) => "domain",
        Type::Entity(_) => "entity",
        Type::SlotId { .. } => "slotId",
        Type::AssetKind(_) => "assetKind",
    }
}

/// `Layer::Staging` — `::set` is a staging directive (dsl §7.3.4), the same
/// layer `set_op.rs`'s own `diag` builds.
fn diag(message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: E_SET_TYPE.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}
