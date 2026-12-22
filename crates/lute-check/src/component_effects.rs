//! dsl 0.24.0 §4: component `effects: true` and `speaker` params — the
//! pieces of `::use` expansion the checker and the compiler share.
//!
//! * **Binding and folding** (dsl §13, 0.4.0 §6.4): `@param` → argument
//!   substitution ([`bind_attrs`], [`bind_slot_raw`]) and the param-scoped
//!   `<match>` fold ([`fold_component_matches`]). `lute-compile`'s
//!   `normalize` expands a `::use` with these; the checker binds an effects
//!   body's writes with the SAME functions, so both see the same writes.
//! * **Effects splice** ([`splice_component_effects`]): right after every
//!   `::use` of an `effects: true` component, the bound, folded writes of its
//!   body — `::set` / `::assert` / `::retract`, a directive declaring state
//!   writes, and any `<match>` still holding one — are inserted into the
//!   HOST document, every span re-anchored at the `::use`. The host's own
//!   passes (schema, set type, ownership, relation vocabulary, permissions,
//!   definite assignment, fact Must/may) then judge each write where it
//!   happens, against the host's schema. The `::use` itself stays; `lute
//!   compile` expands the whole body through `normalize` as before.
//! * **Display args**: a `speaker` param is an enum over the host's cast
//!   ids (plus `narrator`) when a cast is declared, a string otherwise
//!   ([`host_param_types`]); `{{@p}}` renders the cast member's name, and
//!   (dsl 0.27.0 §7) a param typed by an entity kind or a named enum renders
//!   the kind's label for its argument ([`display_args`]).

use std::collections::BTreeMap;
use std::fmt;

use lute_core_span::Span;
use lute_manifest::fact::{FactPattern, FactTerm};
use lute_manifest::schema::CastMember;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::Type;
use lute_syntax::ast::{Arm, Attr, AttrValue, CelSlot, ClipNode, Directive, Document, Line, Node};
use lute_syntax::is_pattern::{classify_is_literal, IsLiteral};

/// Why a component argument cannot be used as a ground fact term.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FactArgError {
    InvalidName { value: String },
    RuntimeExpression { expression: String },
}

impl fmt::Display for FactArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName { value } => write!(
                f,
                "`{value}` is not a name: letters, digits, `_` and `-`, not starting with `-`"
            ),
            Self::RuntimeExpression { expression } => {
                write!(
                    f,
                    "`{expression}` is an expression, decided only at runtime"
                )
            }
        }
    }
}

impl std::error::Error for FactArgError {}

use crate::cel_expand::DefTable;
use crate::component_import::{ComponentDef, ComponentSet};
use crate::decide::{decide_slot, DecideCtx, Decided, DollarBinding};
use crate::match_check::is_pattern_literals;

/// The type a `speaker` param has at a host (dsl 0.24.0 §4): the host's cast
/// ids plus `narrator` (always a speaker) as an enum when any cast is
/// declared; a string when speakers are shape-only.
pub fn speaker_param_type(cast: &BTreeMap<String, CastMember>) -> Type {
    if cast.is_empty() {
        return Type::Str;
    }
    let mut ids: Vec<String> = cast.keys().cloned().collect();
    if !cast.contains_key("narrator") {
        ids.push("narrator".to_string());
        ids.sort();
    }
    Type::Enum(ids)
}

/// A component's params as a host sees them: each `speaker` param typed by
/// [`speaker_param_type`], every other param as declared.
pub fn host_param_types(
    params: &[(String, Type)],
    speakers: &[String],
    cast: &BTreeMap<String, CastMember>,
) -> Vec<(String, Type)> {
    params
        .iter()
        .map(|(name, ty)| {
            if speakers.contains(name) {
                (name.clone(), speaker_param_type(cast))
            } else {
                (name.clone(), ty.clone())
            }
        })
        .collect()
}

/// The `::use` component arguments by name. `component` and the reserved
/// identity attribute `instance` are invocation metadata, never parameters.
pub fn use_args(d: &Directive) -> BTreeMap<String, AttrValue> {
    d.attrs
        .iter()
        .filter(|a| a.key != "component" && a.key != "instance")
        .map(|a| (a.key.clone(), a.value.clone()))
        .collect()
}

/// dsl 0.26.0 §3.3: the arguments a `::use` of `def` binds — [`use_args`]
/// plus, for every param it omits, that param's `default:`, anchored at the
/// `::use` (a `@def` default resolves in the host exactly like `p=@def`).
pub fn use_args_for(d: &Directive, def: &ComponentDef) -> BTreeMap<String, AttrValue> {
    let mut args = use_args(d);
    for (p, v) in &def.defaults {
        args.entry(p.clone()).or_insert_with(|| match v {
            AttrValue::Ref(slot) => {
                let mut slot = slot.clone();
                slot.span = d.span;
                AttrValue::Ref(slot)
            }
            v => v.clone(),
        });
    }
    args
}

/// For text interpolation only: each param bound to a literal id, mapped to
/// its display text — a `speaker` param to its cast member's `name` (the id
/// when there is none); a param typed `{ entity: K }` / `{ domain: K }` to
/// `K`'s `labels:` entry, else the cast `name:` of a cast id, absent without
/// either, so its literal argument renders verbatim.
/// Attribute positions keep the id; this map is only ever handed to the
/// line-text binder.
pub fn display_args(
    def: &ComponentDef,
    args: &BTreeMap<String, AttrValue>,
    cast: &BTreeMap<String, CastMember>,
    domains: &BTreeMap<String, lute_manifest::snapshot::Domain>,
) -> BTreeMap<String, AttrValue> {
    let cast_name = |id: &str| cast.get(id).and_then(|c| c.name.clone());
    def.params
        .iter()
        .filter_map(|(p, ty)| {
            let AttrValue::Str(id) = args.get(p)? else {
                return None;
            };
            let shown = if def.speakers.contains(p) {
                cast_name(id).unwrap_or_else(|| id.clone())
            } else {
                let (Type::Entity(kind) | Type::Domain(kind)) = ty else {
                    return None;
                };
                domains
                    .get(kind)
                    .and_then(|d| d.labels.get(id).cloned())
                    .or_else(|| cast_name(id))?
            };
            Some((p.clone(), AttrValue::Str(shown)))
        })
        .collect()
}

/// Bind every `@param` in `attrs`: a whole-slot `@param` value is replaced
/// VALUE-LEVEL (a string arg becomes a plain `Str` attr — what a
/// string-typed attr position needs); a `@param` inside a larger CEL is
/// substituted textually ([`bind_slot_raw`]).
pub fn bind_attrs(
    attrs: &mut [Attr],
    args: &BTreeMap<String, AttrValue>,
    params: &[(String, Type)],
) {
    for a in attrs {
        let AttrValue::Ref(slot) = &mut a.value else {
            continue;
        };
        if let Some(name) = slot.raw.trim().strip_prefix('@') {
            if let Some(arg) = args.get(name) {
                a.value = arg.clone();
                continue;
            }
        }
        bind_slot_raw(slot, args, params);
    }
}

/// Textual `@param` → arg substitution inside a CEL fragment (right-to-left),
/// each arg rendered as CEL by its param's declared [`Type`].
pub fn bind_slot_raw(
    slot: &mut CelSlot,
    args: &BTreeMap<String, AttrValue>,
    params: &[(String, Type)],
) {
    let refs = lute_cel::scan_refs(&slot.raw);
    for r in refs.iter().rev() {
        if r.is_dollar || r.call.is_some() {
            continue; // params are 0-arity; calls/`$` belong to the expander
        }
        let Some(arg) = args.get(&r.name) else {
            continue;
        };
        // dsl 0.24.0 §3/§4: `run.approval[@who]` reads the member the
        // argument names — `run.approval.isolde`, `run.approval["lab-b2"]`.
        let (s, e) = (r.span.byte_start, r.span.byte_end);
        let indexed = s > 0
            && slot.raw.as_bytes()[s - 1] == b'['
            && slot.raw.as_bytes().get(e) == Some(&b']');
        if let (true, Ok(FactTerm::Ident(member))) = (indexed, fact_arg_constant(arg)) {
            slot.raw.replace_range(
                s - 1..e + 1,
                &lute_manifest::text::bracket_spelling(&["", &member]),
            );
            continue;
        }
        let ty = params.iter().find(|(n, _)| n == &r.name).map(|(_, t)| t);
        let text = arg_cel_text(arg, ty);
        slot.raw.replace_range(s..e, &text);
    }
}

/// Bind `@param` uses to `::use` args. A whole-slot `@param` attr value is
/// replaced VALUE-LEVEL (a string arg becomes a plain `Str` attr — what a
/// string-typed attr position needs); a `@param` inside a larger CEL is
/// substituted textually, typed by the param's declared [`Type`]. Each
/// line's text goes through `line_text` (`lute-compile` renders its
/// `{{@param}}` interpolations there). `lute-compile`'s `::use` expansion
/// and the project raise table ([`crate::raises`]) bind a body with this one
/// function, then fold it with [`fold_component_matches`].
pub fn bind_component_body(
    nodes: &mut [Node],
    args: &BTreeMap<String, AttrValue>,
    params: &[(String, Type)],
    line_text: &mut dyn FnMut(&mut Line),
) {
    for node in nodes {
        match node {
            Node::Line(l) => {
                // T11 fix: a component-body gated line's `when=` slot is a
                // CEL fragment just like any attr — it must see the SAME
                // `@param` -> arg substitution `l.attrs` gets, or the T11
                // desugar (and T8's `fold_component_matches`, which runs
                // right after this on the same bound clone) would fold/
                // decide against an unbound `@tier`-shaped marker instead
                // of the caller's actual argument text.
                if let Some(w) = &mut l.when {
                    bind_slot_raw(w, args, params);
                }
                bind_attrs(&mut l.attrs, args, params);
                line_text(l);
            }
            Node::Directive(d) => {
                // dsl 0.26.0 §4: a directive's guard is a CEL slot like any.
                if let Some(w) = &mut d.when {
                    bind_slot_raw(w, args, params);
                }
                bind_attrs(&mut d.attrs, args, params);
            }
            Node::Set(s) => {
                bind_slot_raw(&mut s.expr, args, params);
                if let Some(w) = &mut s.when {
                    bind_slot_raw(w, args, params);
                }
                bind_set_path(&mut s.path, args);
            }
            Node::Branch(b) => {
                for c in &mut b.choices {
                    if let Some(w) = &mut c.when {
                        bind_slot_raw(w, args, params);
                    }
                    bind_attrs(&mut c.attrs, args, params);
                    bind_component_body(&mut c.body, args, params, line_text);
                }
            }
            Node::Match(m) => {
                bind_slot_raw(&mut m.subject, args, params);
                for arm in &mut m.arms {
                    match arm {
                        Arm::When { test, body, .. } => {
                            bind_slot_raw(test, args, params);
                            bind_component_body(body, args, params, line_text);
                        }
                        Arm::Otherwise { body, .. } => {
                            bind_component_body(body, args, params, line_text);
                        }
                    }
                }
            }
            Node::Timeline(t) => {
                for track in &mut t.tracks {
                    for clip in &mut track.clips {
                        match &mut clip.node {
                            ClipNode::Directive(d) => bind_attrs(&mut d.attrs, args, params),
                            ClipNode::Set(s) => bind_slot_raw(&mut s.expr, args, params),
                        }
                    }
                }
            }
            Node::Hub(h) => {
                for c in &mut h.choices {
                    if let Some(w) = &mut c.when {
                        bind_slot_raw(w, args, params);
                    }
                    bind_attrs(&mut c.attrs, args, params);
                    bind_component_body(&mut c.body, args, params, line_text);
                }
                if let Some(r) = &mut h.on_return {
                    bind_component_body(&mut r.body, args, params, line_text);
                }
            }
            Node::On(on) => {
                if let Some(w) = &mut on.when {
                    bind_slot_raw(w, args, params);
                }
                bind_attrs(&mut on.attrs, args, params);
                bind_component_body(&mut on.body, args, params, line_text);
            }
            Node::Objective(o) => {
                bind_slot_raw(&mut o.done, args, params);
                if let Some(w) = &mut o.visible_when {
                    bind_slot_raw(w, args, params);
                }
                for deadline in o.by.iter_mut().chain(o.until.iter_mut()) {
                    bind_slot_raw(deadline, args, params);
                }
                bind_attrs(&mut o.attrs, args, params);
                bind_component_body(&mut o.body, args, params, line_text);
            }
            // dsl 0.24.0 §4: an `effects: true` body's `@param` fact
            // arguments take their `::use` constants (the checker rejects a
            // non-constant argument, so a bound build leaves none).
            Node::Assert(a) => {
                bind_fact(&mut a.pattern, args);
                if let Some(w) = &mut a.when {
                    bind_slot_raw(w, args, params);
                }
            }
            Node::Retract(r) => {
                bind_fact(&mut r.pattern, args);
                if let Some(w) = &mut r.when {
                    bind_slot_raw(w, args, params);
                }
            }
            Node::Element(e) => {
                if let Some(w) = &mut e.when {
                    bind_slot_raw(w, args, params);
                }
                bind_attrs(&mut e.attrs, args, params);
                bind_component_body(&mut e.body, args, params, line_text);
            }
        }
    }
}

fn arg_cel_text(arg: &AttrValue, ty: Option<&Type>) -> String {
    match arg {
        AttrValue::BoolTrue => "true".to_string(),
        AttrValue::Ref(slot) => slot.raw.clone(),
        // dsl 0.28.0 §3: the member the enclosing kind or `for=` beat runs
        // for, read where the body reads the param.
        AttrValue::Str(s) if s == lute_manifest::semantics::beats::OCCASION_TARGET => s.clone(),
        AttrValue::Str(s) => match ty {
            Some(Type::Int | Type::Double | Type::Bool) => s.clone(),
            _ => cel_string_literal(s),
        },
    }
}

/// The fact-atom constant a `::use` argument binds a `@param` to (dsl 0.24.0
/// §4): a name (an entity or enum member id, `lab-b2`) or `true`/`false`.
/// `Err` names why any other argument — a CEL expression, a `@def`, a
/// number, a string that is no name — cannot be a fact argument, which is
/// ground.
pub fn fact_arg_constant(arg: &AttrValue) -> Result<FactTerm, FactArgError> {
    match arg {
        AttrValue::BoolTrue => Ok(FactTerm::Bool(true)),
        AttrValue::Str(s) => match s.as_str() {
            "true" => Ok(FactTerm::Bool(true)),
            "false" => Ok(FactTerm::Bool(false)),
            // dsl 0.28.0 §3: the member the enclosing kind or `for=` beat
            // runs for, bound when the write executes.
            lute_manifest::semantics::beats::OCCASION_TARGET => Ok(FactTerm::Target),
            _ if lute_manifest::ident::is_name(s) => Ok(FactTerm::Ident(s.clone())),
            _ => Err(FactArgError::InvalidName { value: s.clone() }),
        },
        AttrValue::Ref(slot) => Err(FactArgError::RuntimeExpression {
            expression: slot.raw.trim().to_string(),
        }),
    }
}

/// Bind every `@param` argument of `pattern` whose `::use` argument is a
/// constant ([`fact_arg_constant`]); `false` when one stays unbound (the
/// `::use` check reports why).
pub fn bind_fact(pattern: &mut FactPattern, args: &BTreeMap<String, AttrValue>) -> bool {
    let mut bound = true;
    for a in &mut pattern.args {
        if let FactTerm::Param(p) = &a.term {
            match args.get(p).map(fact_arg_constant) {
                Some(Ok(term)) => a.term = term,
                _ => bound = false,
            }
        }
    }
    bound
}

/// Quote `s` as a single-quoted CEL string literal (backslash escaping, §4.4).
pub fn cel_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if c == '\\' || c == '\'' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// §6.4: fold a param-scoped `<match>` at `::use` expansion time (dsl 0.4.0
/// §6.4) — runs on the bound clone of a component body, and ONLY there (B2:
/// a scene-level `<match>` is never touched by this pass).
///
/// By the time this runs, every `@param` occurrence in `nodes` has ALREADY
/// been textually substituted with its bound arg's CEL text: a literal arg
/// becomes a literal (`'fond'`, `true`, `3`); a caller-side `@def` ref
/// (`tier=@currentTier`) becomes that ref's bare text (`@currentTier`). A
/// component body may never itself hold a `@def` (§6.2 purity —
/// `E-COMPONENT-STATE`), so no def table is ever needed here, and the
/// substituted `@currentTier` text is unexpandable (D3: a bodiless ref stays
/// a marker) — undecided by construction, exactly the case-2 split.
///
/// Case 1 (subject AND every needed arm condition decide): splice the
/// selected arm's body in place of the match — no match record emitted.
/// This function's OWN scan loop re-visits the spliced nodes at the SAME
/// index (it never advances `i` after a splice), so a nested param
/// `<match>` folds recursively too.
///
/// Case 2 (subject or any needed condition undecided): leave the
/// `Node::Match` intact — it lowers to the ordinary `MatchCmd` later — but
/// still recurse into every arm's body: an unrelated NESTED param `<match>`
/// inside a residual arm may still fold on its own terms.
pub fn fold_component_matches(nodes: &mut Vec<Node>, schema: &crate::StateView) {
    let mut i = 0;
    while i < nodes.len() {
        let selection = if let Node::Match(m) = &nodes[i] {
            decide_component_expr(&m.subject.raw, None, schema)
                .and_then(|subj| select_component_arm(&m.arms, &subj, schema))
        } else {
            None
        };
        if let Some(idx) = selection {
            let Node::Match(m) = nodes.remove(i) else {
                unreachable!("`selection` is Some only when nodes[i] was Node::Match")
            };
            let Some(Arm::When { body, .. } | Arm::Otherwise { body, .. }) =
                m.arms.into_iter().nth(idx)
            else {
                unreachable!("idx came from select_component_arm over these SAME arms")
            };
            nodes.splice(i..i, body);
            continue; // re-scan from `i`: the recursion this fold owns (see doc comment).
        }
        if let Node::Match(m) = &mut nodes[i] {
            for arm in &mut m.arms {
                match arm {
                    Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                        fold_component_matches(body, schema);
                    }
                }
            }
        }
        if let Node::Element(e) = &mut nodes[i] {
            fold_component_matches(&mut e.body, schema);
        }
        i += 1;
    }
}

/// Decide `raw` under §5.1 with an empty def table and an empty param-domain
/// map (nothing is ever left to resolve through either by the time this
/// runs — see [`fold_component_matches`]'s doc comment). `dollar` is
/// `Some(v)` in arm-decision mode (`$` bound to the already-decided
/// subject, `DollarBinding::Value`) and `None` in subject-decision mode (no
/// `$` in scope for the subject slot itself).
fn decide_component_expr(
    raw: &str,
    dollar: Option<Decided>,
    schema: &crate::StateView,
) -> Option<Decided> {
    let empty_bodies = BTreeMap::new();
    let empty_def_params = BTreeMap::new();
    let defs = DefTable {
        bodies: &empty_bodies,
        params: &empty_def_params,
    };
    let empty_params = BTreeMap::new();
    let ctx = DecideCtx {
        schema,
        dollar: dollar.map(DollarBinding::Value),
        params: &empty_params,
        facts: None,
    };
    decide_slot(raw, &defs, &ctx)
}

/// Walk `arms` top-to-bottom against the decided subject `subj` (§6.4 step
/// 2): an `is` pattern is literal-set membership ([`is_pattern_literals`] +
/// [`is_literal_matches`]) — always decidable given a decided subject, no
/// runtime unknowns possible; a `test` guard decides via `decide_slot` with
/// `$` bound to `subj`. `is` + `test` together is AND (dsl §7.3.1) — an
/// `is` miss skips the arm WITHOUT needing `test` to decide.
///
/// Returns `Some(idx)` — the DEFINITELY-selected arm — only when every arm
/// visited before it definitely does NOT fire; `None` the instant an arm's
/// firing is itself undecided (§6.4 case 2). `<otherwise>` always selects
/// when reached (exhaustiveness is proven statically, §6.3).
fn select_component_arm(arms: &[Arm], subj: &Decided, schema: &crate::StateView) -> Option<usize> {
    for (idx, arm) in arms.iter().enumerate() {
        match arm {
            Arm::Otherwise { .. } => return Some(idx),
            Arm::When { is, test, .. } => {
                if let Some(pat) = is {
                    let literals = is_pattern_literals(&pat.raw, pat.span);
                    if !literals
                        .iter()
                        .any(|(lit, _)| is_literal_matches(lit, subj))
                    {
                        continue; // `is` provably misses: skip, `test` irrelevant.
                    }
                }
                if test.raw.trim().is_empty() {
                    return Some(idx); // `is` matched (or absent) and no guard to add.
                }
                match decide_component_expr(&test.raw, Some(subj.clone()), schema) {
                    Some(Decided::Bool(true)) => return Some(idx),
                    Some(Decided::Bool(false)) => continue,
                    _ => return None, // undecided (or an ill-typed non-bool verdict): bail.
                }
            }
        }
    }
    None // exhaustiveness is a checker invariant; total fallback: stay residual.
}

/// Compare one `is=` literal, classified by the shared
/// [`classify_is_literal`], against a §6.4-decided constant. A param is never
/// `unset` (§6.3), so `unset` never matches here. A numeric range matches a
/// decided number inside its inclusive bounds and never a non-number; a
/// malformed range (`E-WHEN-RANGE`) matches nothing.
fn is_literal_matches(lit: &str, decided: &Decided) -> bool {
    match (classify_is_literal(lit), decided) {
        (Ok(IsLiteral::Bool(b)), Decided::Bool(d)) => b == *d,
        (Ok(IsLiteral::Num(n)), Decided::Num(d)) => n == *d,
        (Ok(IsLiteral::Range(range)), Decided::Num(d)) => range.contains(*d),
        (Ok(IsLiteral::Str(s)), Decided::Str(d)) => s == *d,
        _ => false,
    }
}

/// Insert, right after every `::use` of an `effects: true` component in
/// `doc` (shots, quests, entries, bundle beats, at any depth), that use's
/// bound and folded writes — see the module docs. A no-op when no imported
/// component declares `effects: true`, and on a component file itself (it is
/// no host: its writes land wherever it is used).
pub fn splice_component_effects(
    doc: &mut Document,
    components: &ComponentSet,
    snapshot: &CapabilitySnapshot,
) {
    if !components.table.values().any(|d| d.effects)
        || crate::meta::infer_meta_kind_from_shape(&doc.meta, true)
            == Some(crate::meta::MetaKind::Component)
    {
        return;
    }
    let bodies = doc
        .sections
        .iter_mut()
        .map(|s| &mut s.body)
        .chain(doc.quests.iter_mut().map(|q| &mut q.body))
        .chain(doc.entries.iter_mut().map(|e| &mut e.body))
        .chain(doc.beats.iter_mut().map(|b| &mut b.body));
    for body in bodies {
        splice_nodes(body, components, snapshot);
    }
}

fn splice_nodes(nodes: &mut Vec<Node>, components: &ComponentSet, snapshot: &CapabilitySnapshot) {
    let mut i = 0;
    while i < nodes.len() {
        let writes = match &mut nodes[i] {
            Node::Directive(d) if d.tag == "use" => {
                use_writes(d, components, snapshot, &mut Vec::new())
            }
            Node::Branch(b) => {
                for c in &mut b.choices {
                    splice_nodes(&mut c.body, components, snapshot);
                }
                Vec::new()
            }
            Node::Hub(h) => {
                for b in h.bodies_mut() {
                    splice_nodes(b, components, snapshot);
                }
                Vec::new()
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            splice_nodes(body, components, snapshot);
                        }
                    }
                }
                Vec::new()
            }
            Node::On(o) => {
                splice_nodes(&mut o.body, components, snapshot);
                Vec::new()
            }
            Node::Objective(o) => {
                splice_nodes(&mut o.body, components, snapshot);
                Vec::new()
            }
            Node::Element(e) => {
                splice_nodes(&mut e.body, components, snapshot);
                Vec::new()
            }
            _ => Vec::new(),
        };
        let n = writes.len();
        nodes.splice(i + 1..i + 1, writes);
        i += n + 1;
    }
}

/// The writes one `::use` performs in its host, every span at the `::use`.
/// Empty for a presentational component, an unknown one, or a `::use`
/// cycle (each diagnosed elsewhere).
fn use_writes(
    d: &Directive,
    components: &ComponentSet,
    snapshot: &CapabilitySnapshot,
    stack: &mut Vec<String>,
) -> Vec<Node> {
    let Some((name, def)) = d.attrs.iter().find_map(|a| match (&*a.key, &a.value) {
        ("component", AttrValue::Str(s)) => components.table.get(s).map(|def| (s, def)),
        _ => None,
    }) else {
        return Vec::new();
    };
    if !def.effects || stack.contains(name) {
        return Vec::new();
    }
    let mut writes = Vec::new();
    for shot in &def.body.sections {
        write_skeleton(&shot.body, snapshot, &mut writes);
    }
    let args = use_args_for(d, def);
    bind_writes(&mut writes, &args, &def.params);
    fold_component_matches(&mut writes, &crate::StateView::default());
    stack.push(name.clone());
    expand_nested(&mut writes, components, snapshot, stack);
    stack.pop();
    respan(&mut writes, d.span);
    // dsl 0.26.0 §4: a guarded `::use` performs its writes only when its
    // guard holds — each write carries the guard, so every host pass treats
    // it as a guarded write (possible, never definite).
    if let Some(guard) = &d.when {
        // A guard that does not parse is reported at the `::use`; conjoined
        // with a write's own guard it would be reported again as other text.
        let parses =
            lute_cel::parse_slot(&mut lute_cel::CelArena::default(), &guard.raw, 0).is_ok();
        guard_writes(&mut writes, guard, parses);
    }
    writes
}

/// Put every write of `nodes` under `guard` (conjoined with its own guard
/// when `conjoin`, else replacing it); a `<match>` holding writes keeps its
/// subject and guards its arms' writes.
fn guard_writes(nodes: &mut [Node], guard: &CelSlot, conjoin: bool) {
    let conj = |own: &mut Option<CelSlot>| {
        let raw = match own.take() {
            Some(a) if conjoin => format!("({}) && ({})", guard.raw, a.raw),
            _ => guard.raw.clone(),
        };
        *own = Some(CelSlot::raw(guard.kind, raw, guard.span));
    };
    for node in nodes {
        match node {
            Node::Set(s) => conj(&mut s.when),
            Node::Assert(a) => conj(&mut a.when),
            Node::Retract(r) => conj(&mut r.when),
            Node::Directive(d) => conj(&mut d.when),
            Node::Match(m) => {
                for arm in &mut m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    guard_writes(body, guard, conjoin);
                }
            }
            _ => {}
        }
    }
}

/// The write-bearing part of a component body: `::set`/`::assert`/
/// `::retract`, a directive whose decl declares state writes, a nested
/// `::use` of another effects component, and a `<match>` holding any of
/// them (every arm kept, so arm selection is unchanged).
fn write_skeleton(nodes: &[Node], snapshot: &CapabilitySnapshot, out: &mut Vec<Node>) {
    for node in nodes {
        match node {
            Node::Set(_) | Node::Assert(_) | Node::Retract(_) => out.push(node.clone()),
            Node::Directive(d)
                if d.tag == "use" || crate::check::directive_writes_state(snapshot, &d.tag) =>
            {
                out.push(node.clone());
            }
            Node::Match(m) => {
                let mut arms = Vec::with_capacity(m.arms.len());
                let mut any = false;
                for arm in &m.arms {
                    let mut arm = arm.clone();
                    let body = match &mut arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => body,
                    };
                    let mut kept = Vec::new();
                    write_skeleton(body, snapshot, &mut kept);
                    any |= !kept.is_empty();
                    *body = kept;
                    arms.push(arm);
                }
                if any {
                    let mut m = m.clone();
                    m.arms = arms;
                    out.push(Node::Match(m));
                }
            }
            Node::Element(e) => write_skeleton(&e.body, snapshot, out),
            _ => {}
        }
    }
}

/// dsl 0.26.0 §3.2: bind every `@@p:` speaker of `nodes` (at any depth) to
/// the member id its argument names, and every nested `::use`'s arguments
/// and guard — so `who=@who` passes the id through. A speaker whose
/// argument is no literal id stays `@p` (the `::use` check reports it).
pub fn bind_speaker_params(
    nodes: &mut [Node],
    args: &BTreeMap<String, AttrValue>,
    params: &[(String, Type)],
) {
    for node in nodes {
        match node {
            Node::Line(l) => {
                if let Some(AttrValue::Str(id)) =
                    l.speaker.strip_prefix('@').and_then(|p| args.get(p))
                {
                    l.speaker = id.clone();
                }
            }
            Node::Directive(d) if d.tag == "use" => {
                if let Some(w) = &mut d.when {
                    bind_slot_raw(w, args, params);
                }
                bind_attrs(&mut d.attrs, args, params);
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    bind_speaker_params(body, args, params);
                }
            }
            Node::Element(e) => bind_speaker_params(&mut e.body, args, params),
            _ => {}
        }
    }
}

/// dsl 0.26.0 §3.2: every `@@p:` line one `::use` speaks, bound — its
/// speaker is the member the `speaker` argument names (through nested
/// `::use`s too), its attributes and `when` take the arguments, every
/// param-scoped `<match>` the arguments decide is folded (an undecided one
/// keeps all its arms), a nested guarded `::use` adds its guard to the
/// line's own, and every span is the `::use`'s. What the host judges each
/// such line by: cast membership, emotions and presence. A line whose
/// argument is no literal id is left out (the `::use` check reports it).
pub fn use_speaker_lines(d: &Directive, components: &ComponentSet) -> Vec<Line> {
    let mut out = Vec::new();
    for node in speaker_nodes(d, components, &mut Vec::new()) {
        collect_bound_lines(node, d.span, &mut out);
    }
    out
}

fn speaker_nodes(d: &Directive, components: &ComponentSet, stack: &mut Vec<String>) -> Vec<Node> {
    let Some((name, def)) = d.attrs.iter().find_map(|a| match (&*a.key, &a.value) {
        ("component", AttrValue::Str(s)) => components.table.get(s).map(|def| (s, def)),
        _ => None,
    }) else {
        return Vec::new();
    };
    if stack.contains(name) {
        return Vec::new();
    }
    let mut nodes = Vec::new();
    for shot in &def.body.sections {
        speaker_skeleton(&shot.body, &mut nodes);
    }
    if nodes.is_empty() {
        return nodes;
    }
    let args = use_args_for(d, def);
    for node in &mut nodes {
        bind_skeleton(node, &args, &def.params);
    }
    fold_component_matches(&mut nodes, &crate::StateView::default());
    stack.push(name.clone());
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        expand_nested_speakers(node, components, stack, &mut out);
    }
    stack.pop();
    out
}

/// The `@@p:` lines of a component body, the nested `::use`s, and every
/// `<match>` holding either (all arms kept, so arm selection is unchanged).
fn speaker_skeleton(nodes: &[Node], out: &mut Vec<Node>) {
    for node in nodes {
        match node {
            Node::Line(l) if l.speaker.starts_with('@') => out.push(node.clone()),
            Node::Directive(d) if d.tag == "use" => out.push(node.clone()),
            Node::Match(m) => {
                let mut m = m.clone();
                let mut any = false;
                for arm in &mut m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    let mut kept = Vec::new();
                    speaker_skeleton(body, &mut kept);
                    any |= !kept.is_empty();
                    *body = kept;
                }
                if any {
                    out.push(Node::Match(m));
                }
            }
            Node::Element(e) => speaker_skeleton(&e.body, out),
            _ => {}
        }
    }
}

fn bind_skeleton(node: &mut Node, args: &BTreeMap<String, AttrValue>, params: &[(String, Type)]) {
    match node {
        Node::Line(l) => {
            bind_attrs(&mut l.attrs, args, params);
            if let Some(w) = &mut l.when {
                bind_slot_raw(w, args, params);
            }
        }
        Node::Match(m) => {
            bind_slot_raw(&mut m.subject, args, params);
            for arm in &mut m.arms {
                match arm {
                    Arm::When { test, body, .. } => {
                        bind_slot_raw(test, args, params);
                        for n in body {
                            bind_skeleton(n, args, params);
                        }
                    }
                    Arm::Otherwise { body, .. } => {
                        for n in body {
                            bind_skeleton(n, args, params);
                        }
                    }
                }
            }
            return;
        }
        _ => {}
    }
    bind_speaker_params(std::slice::from_mut(node), args, params);
}

/// Replace a nested `::use` with ITS bound speaker lines, each under the
/// nested guard (when it has one).
fn expand_nested_speakers(
    node: Node,
    components: &ComponentSet,
    stack: &mut Vec<String>,
    out: &mut Vec<Node>,
) {
    match node {
        Node::Directive(d) if d.tag == "use" => {
            for mut inner in speaker_nodes(&d, components, stack) {
                if let Some(g) = &d.when {
                    guard_lines(&mut inner, g);
                }
                out.push(inner);
            }
        }
        Node::Match(mut m) => {
            for arm in &mut m.arms {
                let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                let mut kept = Vec::new();
                for n in std::mem::take(body) {
                    expand_nested_speakers(n, components, stack, &mut kept);
                }
                *body = kept;
            }
            out.push(Node::Match(m));
        }
        Node::Element(mut e) => {
            let mut kept = Vec::new();
            for n in std::mem::take(&mut e.body) {
                expand_nested_speakers(n, components, stack, &mut kept);
            }
            e.body = kept;
            out.push(Node::Element(e));
        }
        other => out.push(other),
    }
}

fn guard_lines(node: &mut Node, guard: &CelSlot) {
    match node {
        Node::Line(l) => {
            let raw = match l.when.take() {
                Some(a) => format!("({}) && ({})", guard.raw, a.raw),
                None => guard.raw.clone(),
            };
            l.when = Some(CelSlot::raw(guard.kind, raw, guard.span));
        }
        Node::Match(m) => {
            for arm in &mut m.arms {
                let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                for n in body {
                    guard_lines(n, guard);
                }
            }
        }
        Node::Element(e) => {
            for n in &mut e.body {
                guard_lines(n, guard);
            }
        }
        _ => {}
    }
}

/// The bound lines of `node` (every arm of a residual `<match>`), spans at
/// `at`; a speaker left unbound is dropped.
fn collect_bound_lines(node: Node, at: Span, out: &mut Vec<Line>) {
    match node {
        Node::Line(mut l) if !l.speaker.starts_with('@') => {
            l.span = at;
            l.text_span = at;
            for a in &mut l.attrs {
                a.span = at;
                a.value_span = at;
            }
            if let Some(w) = &mut l.when {
                w.span = at;
            }
            out.push(l);
        }
        Node::Match(m) => {
            for arm in m.arms {
                let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                for n in body {
                    collect_bound_lines(n, at, out);
                }
            }
        }
        Node::Element(e) => {
            for n in e.body {
                collect_bound_lines(n, at, out);
            }
        }
        _ => {}
    }
}

/// A `::set` path's `[@param]` member index (dsl 0.24.0 §3/§4):
/// `run.approval[@who]` → `("run.approval", "who")`.
pub fn set_path_index(path: &str) -> Option<(&str, &str)> {
    let (family, rest) = path.split_once("[@")?;
    Some((family, rest.strip_suffix(']')?))
}

/// Bind a `::set` path's `[@param]` index to its `::use` constant:
/// `run.approval[@who]` with `who="isolde"` → `run.approval.isolde`. `false`
/// when the argument is no identifier (the `::use` check reports why).
pub fn bind_set_path(path: &mut String, args: &BTreeMap<String, AttrValue>) -> bool {
    let Some((family, param)) = set_path_index(path) else {
        return true;
    };
    match args.get(param).map(fact_arg_constant) {
        Some(Ok(FactTerm::Ident(member))) => {
            *path = format!("{family}.{member}");
            true
        }
        // dsl 0.28.0 §3: the member the enclosing kind or `for=` beat runs for.
        Some(Ok(FactTerm::Target)) => {
            *path = format!(
                "{family}{}",
                lute_manifest::semantics::target_writes::TARGET_INDEX
            );
            true
        }
        _ => false,
    }
}

/// Bind every `@param` in the skeleton. An `::assert` / `::retract` whose
/// param argument is no constant is dropped: the `::use` check reports it
/// (`E-COMPONENT-ARG`), and an unbound atom would only pile on.
fn bind_writes(
    nodes: &mut Vec<Node>,
    args: &BTreeMap<String, AttrValue>,
    params: &[(String, Type)],
) {
    nodes.retain_mut(|node| match node {
        Node::Set(s) => {
            bind_slot_raw(&mut s.expr, args, params);
            if let Some(w) = &mut s.when {
                bind_slot_raw(w, args, params);
            }
            bind_set_path(&mut s.path, args)
        }
        Node::Assert(lute_syntax::ast::Assert { pattern, when, .. })
        | Node::Retract(lute_syntax::ast::Retract { pattern, when, .. }) => {
            if let Some(w) = when {
                bind_slot_raw(w, args, params);
            }
            bind_fact(pattern, args)
        }
        Node::Directive(d) => {
            if let Some(w) = &mut d.when {
                bind_slot_raw(w, args, params);
            }
            bind_attrs(&mut d.attrs, args, params);
            true
        }
        Node::Match(m) => {
            bind_slot_raw(&mut m.subject, args, params);
            for arm in &mut m.arms {
                match arm {
                    Arm::When { test, body, .. } => {
                        bind_slot_raw(test, args, params);
                        bind_writes(body, args, params);
                    }
                    Arm::Otherwise { body, .. } => bind_writes(body, args, params),
                }
            }
            true
        }
        _ => true,
    });
}

/// Replace each nested `::use` left in a bound skeleton with ITS writes (a
/// presentational nested component contributes none).
fn expand_nested(
    nodes: &mut Vec<Node>,
    components: &ComponentSet,
    snapshot: &CapabilitySnapshot,
    stack: &mut Vec<String>,
) {
    let mut i = 0;
    while i < nodes.len() {
        if let Node::Directive(d) = &nodes[i] {
            if d.tag == "use" {
                let inner = use_writes(d, components, snapshot, stack);
                let n = inner.len();
                nodes.splice(i..=i, inner);
                i += n;
                continue;
            }
        }
        if let Node::Match(m) = &mut nodes[i] {
            for arm in &mut m.arms {
                match arm {
                    Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                        expand_nested(body, components, snapshot, stack);
                    }
                }
            }
        }
        i += 1;
    }
}

/// Anchor every span of a spliced write at the `::use` (the component
/// file's own offsets mean nothing in the host document).
fn respan(nodes: &mut [Node], at: Span) {
    let slot = |s: &mut CelSlot| s.span = at;
    let attrs = |attrs: &mut [Attr]| {
        for a in attrs {
            a.span = at;
            a.value_span = at;
            if let AttrValue::Ref(s) = &mut a.value {
                s.span = at;
            }
        }
    };
    for node in nodes {
        match node {
            Node::Set(s) => {
                s.span = at;
                s.path_span = at;
                slot(&mut s.expr);
                if let Some(w) = &mut s.when {
                    slot(w);
                }
            }
            Node::Assert(lute_syntax::ast::Assert {
                span,
                pattern_base,
                when,
                ..
            })
            | Node::Retract(lute_syntax::ast::Retract {
                span,
                pattern_base,
                when,
                ..
            }) => {
                *span = at;
                *pattern_base = at.byte_start;
                if let Some(w) = when {
                    slot(w);
                }
            }
            Node::Directive(d) => {
                d.span = at;
                attrs(&mut d.attrs);
                if let Some(w) = &mut d.when {
                    slot(w);
                }
            }
            Node::Match(m) => {
                m.span = at;
                slot(&mut m.subject);
                attrs(&mut m.attrs);
                for arm in &mut m.arms {
                    match arm {
                        Arm::When {
                            is,
                            test,
                            attrs: a,
                            body,
                            span,
                        } => {
                            *span = at;
                            if let Some(p) = is {
                                p.span = at;
                            }
                            slot(test);
                            attrs(a);
                            respan(body, at);
                        }
                        Arm::Otherwise {
                            attrs: a,
                            body,
                            span,
                        } => {
                            *span = at;
                            attrs(a);
                            respan(body, at);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cel_string_literal_escapes_quotes_and_backslashes() {
        assert_eq!(cel_string_literal("warm"), "'warm'");
        assert_eq!(cel_string_literal("it's"), "'it\\'s'");
        assert_eq!(cel_string_literal("a\\b"), "'a\\\\b'");
    }

    /// dsl 0.18.0: a range literal decides against a folded number constant
    /// by inclusive-bound membership, never against a non-number; a
    /// malformed/empty range (`E-WHEN-RANGE`) matches nothing.
    #[test]
    fn range_literal_matches_decided_numbers_inclusively() {
        let num = |n: f64| Decided::Num(n);
        assert!(is_literal_matches("1..3", &num(1.0)));
        assert!(is_literal_matches("1..3", &num(3.0)));
        assert!(!is_literal_matches("1..3", &num(3.5)));
        assert!(is_literal_matches("..0", &num(-1e9)));
        assert!(is_literal_matches("2..", &num(1e9)));
        assert!(!is_literal_matches("2..", &num(1.9)));
        assert!(!is_literal_matches("1..3", &Decided::Str("2".into())));
        assert!(!is_literal_matches("3..1", &num(2.0)));
        assert!(!is_literal_matches("1..2..3", &num(2.0)));
    }
}
