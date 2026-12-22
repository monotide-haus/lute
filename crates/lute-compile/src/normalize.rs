//! D8: AST normalization BEFORE lowering — (a) `::use` → the component body
//! inlined as real `Node`s with each `@param` bound (recursive; acyclic per
//! the checker's E-COMPONENT-CYCLE); (b) `<choice into="run.<path>" …>` → a
//! synthesized trailing `::set` node (dsl 0.6.0 §2.1: the record sugar IS
//! exactly a `::set{run.<path> = <value>}` appended to the arm).
//!
//! Component-sourced regions are wrapped in `__component-begin`/`-end`
//! sentinel directives (reserved `__` prefix — the parser can never produce
//! them from source). The stage walker (Task 8) consumes them into
//! source { component } stamps; they emit no records. The begin sentinel
//! also carries the expansion's identity segment `{component}#{instance}` for
//! authored uses (or a warning-bearing transition fallback).

use std::collections::BTreeMap;

use lute_check::component_effects::{
    bind_component_body, cel_string_literal, display_args, fold_component_matches, use_args_for,
};
use lute_check::occasion_bind::OccasionScopes;
use lute_check::ComponentSet;
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::schema::CastMember;
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_manifest::types::Type;
use lute_syntax::ast::{
    classify_interp, interp_from_inner, Arm, Attr, AttrValue, CelKind, CelSlot, Choice, ClipNode,
    Directive, Document, InlineNode, Interp, InterpKind, Line, Match, Node, Set,
};
use lute_syntax::line_text::{interp_markers, InterpSite};

pub const COMPONENT_BEGIN: &str = "__component-begin";
pub const COMPONENT_END: &str = "__component-end";

/// The begin sentinel's identity segment: `{component}#{instance}` for an
/// authored key, or `{component}#{n}` for the warning-bearing transition
/// fallback. The latter is never exposed as stable identity metadata.
const COMPONENT_SCOPE_ATTR: &str = "scope";
const COMPONENT_STABLE_ATTR: &str = "__stable";

/// The identity segment a begin sentinel carries ([`COMPONENT_SCOPE_ATTR`]).
pub fn component_scope(d: &Directive) -> &str {
    d.attrs
        .iter()
        .find_map(|a| match (&*a.key, &a.value) {
            (COMPONENT_SCOPE_ATTR, AttrValue::Str(s)) => Some(s.as_str()),
            _ => None,
        })
        .unwrap_or("")
}

/// Whether a component scope is authored. Missing/invalid uses use the
/// transition ordinal only as a warning-bearing fallback.
pub fn component_stable(d: &Directive) -> bool {
    d.attrs
        .iter()
        .find_map(|a| {
            (a.key == COMPONENT_STABLE_ATTR).then(|| match &a.value {
                AttrValue::Str(s) => s == "true",
                _ => false,
            })
        })
        .unwrap_or(false)
}

/// dsl 0.27.0 §6: carried by the two sentinels a template's `::body` split
/// adds around a `<beat use>`'s own body (the end before it, the begin after
/// it). They pause and resume ONE expansion — its scope stack pops and pushes
/// as for any end/begin — rather than close it and open another.
const BODY_SPLIT_ATTR: &str = "__body";

/// Is `d` one of the [`BODY_SPLIT_ATTR`] sentinels?
pub fn is_body_split(d: &Directive) -> bool {
    d.attrs.iter().any(|a| a.key == BODY_SPLIT_ATTR)
}

/// dsl 0.26.0 §4: the `::use` as authored (`::use{component="eff" n="5"}`),
/// carried by a guarded use's begin sentinel onto the one-arm match that
/// wraps its expansion (`expand`), whose record reports it as authored
/// ([`crate::ir::Command::authored`]) — `lute play` names a skipped guarded
/// `::use` by it.
pub(crate) const AUTHORED_ATTR: &str = "__authored";

/// Marks the `<match subject="occasion.target">` [`expand_target_uses`]
/// synthesizes to play a `::use{… who=occasion.target}` for the bound
/// member: its record is compiler-injected, never an authored decision.
pub(crate) const TARGET_USE_ATTR: &str = "__targetUse";

/// The internal attr carrying a component line's — or `text` directive
/// call's (0.51.0 §5.3) — SOURCE-ORDER back-filled `code` (ashen N7).
/// [`expand_use`] stamps it on every untagged line and call of the cloned
/// body BEFORE binding and folding; the lowering reads it when no authored
/// `code` exists. It is deliberately not `code`: the line is still untagged
/// (`lute loc` keeps reporting it so), it only no longer depends on which
/// arms a call site's arguments fold away.
pub const COMPONENT_CODE_ATTR: &str = "__code";

/// Give every untagged line of a component body the code `lute tag` would
/// write into the component file: one identity scope over the whole body in
/// source order, per speaker, max authored + 10 (lute-check `tag.rs`). Run on
/// the fresh clone, before any `<match>` folds, so a call site with a literal
/// argument and one with a `@def` argument mint the same code for the same
/// source line (decision 10: allocation never depends on the argument form).
fn backfill_component_codes(body: &mut [Node]) {
    let mut max: BTreeMap<String, u64> = BTreeMap::new();
    visit_lines(body, &mut |l| {
        let cur = max.entry(l.speaker.clone()).or_insert(0);
        for a in l.attrs.iter().filter(|a| a.key == "code") {
            if let AttrValue::Str(s) = &a.value {
                if let Ok(n) = s.trim().parse::<u64>() {
                    *cur = (*cur).max(n);
                }
            }
        }
    });
    visit_lines(body, &mut |l| {
        if l.attrs.iter().any(|a| a.key == "code") {
            return;
        }
        let cur = max.entry(l.speaker.clone()).or_insert(0);
        // Overflow fails closed for this line only, as `tag.rs` does.
        let Some(next) = cur.checked_add(10) else {
            return;
        };
        *cur = next;
        l.attrs.push(Attr {
            key: COMPONENT_CODE_ATTR.to_string(),
            value: AttrValue::Str(format!("{next:04}")),
            value_span: l.span,
            span: l.span,
        });
    });
}

/// [`backfill_component_codes`] for the calls of `text` directives
/// (0.51.0 §5.3): the codes `lute tag` writes into the component file —
/// per tag, in source order, above the tag's highest authored code, `+10`
/// (lute-check `tag.rs` `tag_directive_scope`). A call with any `code`
/// attribute is tagged and keeps it.
fn backfill_component_directive_codes(body: &mut [Node], snapshot: &CapabilitySnapshot) {
    let is_text = |d: &Directive| {
        snapshot
            .directive(&d.tag)
            .is_some_and(lute_manifest::schema::DirectiveDecl::has_text_attr)
    };
    let code_of = |d: &Directive| {
        d.attrs
            .iter()
            .find(|a| a.key == lute_manifest::schema::DIRECTIVE_TEXT_CODE_ATTR)
            .map(|a| a.value.clone())
    };
    let mut calls: Vec<(usize, String, Option<AttrValue>)> = Vec::new();
    visit_directives(body, &mut |d| {
        if is_text(d) {
            calls.push((d.span.byte_start, d.tag.clone(), code_of(d)));
        }
    });
    calls.sort_by_key(|(at, ..)| *at);
    let mut max: BTreeMap<&str, u64> = BTreeMap::new();
    for (_, tag, code) in &calls {
        let cur = max.entry(tag.as_str()).or_insert(0);
        if let Some(AttrValue::Str(s)) = code {
            if let Ok(n) = s.trim().parse::<u64>() {
                *cur = (*cur).max(n);
            }
        }
    }
    let mut filled: BTreeMap<usize, String> = BTreeMap::new();
    for (at, tag, code) in &calls {
        if code.is_some() {
            continue;
        }
        let cur = max.entry(tag.as_str()).or_insert(0);
        // Overflow fails closed for this call only, as `tag.rs` does.
        let Some(next) = cur.checked_add(10) else {
            continue;
        };
        *cur = next;
        filled.insert(*at, format!("{next:04}"));
    }
    if filled.is_empty() {
        return;
    }
    visit_directives(body, &mut |d| {
        if !is_text(d) || code_of(d).is_some() {
            return;
        }
        if let Some(code) = filled.get(&d.span.byte_start) {
            d.attrs.push(Attr {
                key: COMPONENT_CODE_ATTR.to_string(),
                value: AttrValue::Str(code.clone()),
                value_span: d.span,
                span: d.span,
            });
        }
    });
}

/// Every directive call of `nodes`, at any depth and in timeline clips.
fn visit_directives(nodes: &mut [Node], f: &mut dyn FnMut(&mut Directive)) {
    for node in nodes {
        match node {
            Node::Directive(d) => f(d),
            Node::Timeline(t) => {
                for track in &mut t.tracks {
                    for clip in &mut track.clips {
                        if let ClipNode::Directive(d) = &mut clip.node {
                            f(d);
                        }
                    }
                }
            }
            Node::Branch(b) => {
                for c in &mut b.choices {
                    visit_directives(&mut c.body, f);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies_mut() {
                    visit_directives(b, f);
                }
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    let (Arm::When { body, .. } | Arm::Otherwise { body, .. }) = arm;
                    visit_directives(body, f);
                }
            }
            Node::Objective(o) => visit_directives(&mut o.body, f),
            Node::On(o) => visit_directives(&mut o.body, f),
            Node::Element(e) => visit_directives(&mut e.body, f),
            Node::Line(_) | Node::Set(_) | Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// 0.51.0 §5.4: bind each `{{@param}}` of the `text` attributes of the
/// `text` directive calls in `nodes` as a content line's text binds it
/// ([`bind_text`]): a literal argument (a speaker or kind-typed param's
/// display text, `names`, first) spliced, its hint applied; a `@ref`
/// argument rebound to the caller's ref. Every other marker is kept.
fn bind_text_attrs(
    nodes: &mut [Node],
    snapshot: &CapabilitySnapshot,
    args: &BTreeMap<String, AttrValue>,
    names: &BTreeMap<String, AttrValue>,
) {
    visit_directives(nodes, &mut |d| {
        let Some(decl) = snapshot.directive(&d.tag).filter(|d| d.has_text_attr()) else {
            return;
        };
        for a in &mut d.attrs {
            if !decl.text_attrs().any(|t| t.name == a.key) {
                continue;
            }
            if let AttrValue::Str(s) = &a.value {
                if s.contains("{{") {
                    a.value = AttrValue::Str(bind_attr_text(s, a.value_span, args, names));
                }
            }
        }
    });
}

/// One `text` attribute value (at `span`) with its `{{@param}}` markers
/// bound ([`bind_text_attrs`]).
fn bind_attr_text(
    text: &str,
    span: Span,
    args: &BTreeMap<String, AttrValue>,
    names: &BTreeMap<String, AttrValue>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (s, e) in interp_markers(text) {
        let interp = interp_from_inner(&text[s + 2..e - 2], span);
        let value = (interp.kind == InterpKind::Ref)
            .then(|| interp.raw.strip_prefix('@'))
            .flatten()
            .and_then(|p| names.get(p).or_else(|| args.get(p)));
        let bound = match value {
            Some(AttrValue::Ref(slot)) => rebound_marker(&slot.raw, &interp),
            Some(AttrValue::Str(v)) => literal_text(&interp, v),
            Some(AttrValue::BoolTrue) => "true".to_string(),
            None => continue,
        };
        out.push_str(&text[copied..s]);
        out.push_str(&bound);
        copied = e;
    }
    out.push_str(&text[copied..]);
    out
}

/// `{{<referent>[:hint]}}`: `interp` rebound to the caller's ref `referent`,
/// keeping its hint (dsl 0.24.0 §4).
fn rebound_marker(referent: &str, interp: &Interp) -> String {
    match interp.hint_text() {
        Some(hint) => format!("{{{{{referent}:{hint}}}}}"),
        None => format!("{{{{{referent}}}}}"),
    }
}

/// The text a literal argument `arg` splices for `interp`: its decoded value
/// (lute 0.47.1 §3), or, under a hint, the form the hint renders.
fn literal_text(interp: &Interp, arg: &str) -> String {
    // lute 0.47.1 §3: what is spliced is the argument's decoded value, so
    // its `{{` escapes are judged on that — a `\\` pair before `{{` is one
    // backslash there (`p="\\{{x}}"` passes a literal `{{x}}`).
    let s = decode_opener_runs(arg);
    // dsl 0.24.0 §4: no placeholder survives a literal splice to carry the
    // hint, so it applies here — `ordinal` / `ordinalWord` / `cardinalWord`
    // on a number literal renders its word, `plural` (dsl 0.27.0 §7) its
    // form, and a text hint the literal's text (its fallback forms: the
    // spliced literal is text, not a member with forms).
    let shown = s.trim();
    let formatted = interp.format.as_deref().and_then(|f| {
        match shown.parse::<f64>() {
            Ok(n) => lute_manifest::text::format_number(f, interp.forms.as_deref(), n, shown),
            Err(_) => None,
        }
        .or_else(|| lute_manifest::text::format_text(f, &s, None, None))
    });
    formatted.unwrap_or(s)
}

/// Every content line of `nodes`, at any depth, in source order.
fn visit_lines(nodes: &mut [Node], f: &mut dyn FnMut(&mut Line)) {
    for node in nodes {
        match node {
            Node::Line(l) => f(l),
            Node::Branch(b) => {
                for c in &mut b.choices {
                    visit_lines(&mut c.body, f);
                }
            }
            Node::Hub(h) => {
                for b in h.bodies_mut() {
                    visit_lines(b, f);
                }
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            visit_lines(body, f);
                        }
                    }
                }
            }
            Node::Objective(o) => visit_lines(&mut o.body, f),
            Node::On(o) => visit_lines(&mut o.body, f),
            Node::Element(e) => visit_lines(&mut e.body, f),
            Node::Directive(_)
            | Node::Set(_)
            | Node::Timeline(_)
            | Node::Assert(_)
            | Node::Retract(_) => {}
        }
    }
}

/// What a `::use` expands against: the imported components, the host's
/// declared cast (dsl 0.24.0 §4: a `speaker` param renders the member's name)
/// and its domains (dsl 0.27.0 §7: a kind-typed param renders its label),
/// and its capability snapshot (0.51.0 §5: which directives take `text`).
struct Components<'a> {
    set: &'a ComponentSet,
    cast: &'a BTreeMap<String, CastMember>,
    domains: &'a BTreeMap<String, Domain>,
    snapshot: &'a CapabilitySnapshot,
    /// The outermost `::use` being expanded (`None` outside an expansion):
    /// a fault of the text an expansion splices is reported there, the
    /// component-body anchoring (0.52.0 §3.1).
    site: Option<Span>,
}

/// Per-owner component instance allocation. Explicit keys are independent of
/// positional fallback counters, so inserting a keyed use never renumbers a
/// keyed sibling.
#[derive(Default)]
struct UseIdentityState {
    fallback_ordinals: BTreeMap<String, u32>,
    explicit: std::collections::BTreeSet<(String, String)>,
}

/// Normalize the tree in place: no `::use` survives; persists are real `Set`s.
/// Total; failures (gate-proven unreachable) degrade to `E-COMPILE-COMPONENT`.
///
/// `pub` for the `lute-trace` consumer (dsl 0.4 §4.4: trace walks the
/// document exactly as compile expansion binds it — D14). `lute-trace`
/// calls this BEFORE [`crate::expand::expand_document`] so component
/// binding (§13.2), the §6.4 folds, and the `when=`/`into=` desugars are
/// inherited by construction, with zero duplicated logic. `targets`: the
/// members `occasion.target` names in each kind or `for=` beat of the
/// document ([`expand_target_uses`]); `snapshot`: the host's, under which
/// every expanded component body is read.
pub fn normalize_document(
    doc: &mut Document,
    components: &ComponentSet,
    cast: &BTreeMap<String, CastMember>,
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
    schema: &lute_check::StateView,
    targets: &OccasionScopes,
) -> Vec<Diagnostic> {
    let components = &Components {
        set: components,
        cast,
        domains,
        snapshot,
        site: None,
    };
    let mut diags = Vec::new();
    // One ordinal counter per identity scope (see `COMPONENT_SCOPE_ATTR`):
    // shots share one, each quest and each entry gets its own.
    let mut shot_uses = UseIdentityState::default();
    for shot in &mut doc.sections {
        expand_target_uses(&mut shot.body, targets);
        normalize_nodes(
            &mut shot.body,
            components,
            schema,
            &mut shot_uses,
            &mut diags,
        );
    }
    for quest in &mut doc.quests {
        normalize_nodes(
            &mut quest.body,
            components,
            schema,
            &mut UseIdentityState::default(),
            &mut diags,
        );
    }
    // dsl 0.19.0 §4: entry bodies admit content lines (incl. `when=` guards)
    // and `<match>` — the same desugars a quest body gets.
    for entry in &mut doc.entries {
        expand_target_uses(&mut entry.body, targets);
        normalize_nodes(
            &mut entry.body,
            components,
            schema,
            &mut UseIdentityState::default(),
            &mut diags,
        );
    }
    // dsl 0.23.0 §4: a bundle beat body is a scene body, its own identity
    // scope (like an entry's).
    for beat in &mut doc.beats {
        expand_target_uses(&mut beat.body, targets);
        normalize_nodes(
            &mut beat.body,
            components,
            schema,
            &mut UseIdentityState::default(),
            &mut diags,
        );
    }
    // Subquest synthesis (2026-08-31 design §2.1/§2.2) — MUST run here (not
    // in `stage::walk_quest`) so `lute-trace` inherits the derived
    // predicates verbatim: trace calls `normalize_document` before its own
    // walk, so upward semantics need zero engine code. `stage.rs` then
    // reads the already-synthesized `done.raw`/`fail.raw` through the
    // ordinary `CelPair::from_raw` path — no subquest-aware branch in the
    // lowerer.
    synthesize_subquests(&mut doc.quests);
    diags
}

/// dsl 0.28.0 §3: a `::use` passing `occasion.target` as an argument, in a
/// beat or entry that targets a kind or runs for each member of one, plays
/// the component for the member the beat runs for: it becomes a
/// `<match subject="occasion.target">` with one `<when is="<member>">` arm per
/// member of `targets`' enclosing scope, each holding the `::use` with that
/// member as the argument. So a `speaker` param speaks as the member, a
/// kind-typed one renders its label, and the body's writes name it — every
/// arm is an ordinary literal `::use`. A `<beat use>` host whose template
/// body splits (`::body`) takes its host body into each arm with it. The
/// checker has judged the argument for every member; outside such a beat
/// (already an error) the `::use` is left as written.
fn expand_target_uses(nodes: &mut Vec<Node>, targets: &OccasionScopes) {
    let mut i = 0;
    while i < nodes.len() {
        let members = match &nodes[i] {
            Node::Directive(d) if d.tag == "use" && target_arg(d).is_some() => targets
                .members_at(d.span.byte_start, d.span.byte_end)
                .filter(|ms| !ms.is_empty())
                .map(<[String]>::to_vec),
            _ => None,
        };
        let Some(members) = members else {
            match &mut nodes[i] {
                Node::Branch(b) => {
                    for c in &mut b.choices {
                        expand_target_uses(&mut c.body, targets);
                    }
                }
                Node::Hub(h) => {
                    for c in &mut h.choices {
                        expand_target_uses(&mut c.body, targets);
                    }
                    if let Some(r) = &mut h.on_return {
                        expand_target_uses(&mut r.body, targets);
                    }
                }
                Node::Match(m) => {
                    for arm in &mut m.arms {
                        match arm {
                            Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                                expand_target_uses(body, targets);
                            }
                        }
                    }
                }
                Node::On(on) => expand_target_uses(&mut on.body, targets),
                Node::Objective(o) => expand_target_uses(&mut o.body, targets),
                Node::Element(e) => expand_target_uses(&mut e.body, targets),
                _ => {}
            }
            i += 1;
            continue;
        };
        // A `<beat use>` template whose body splits closes at the host's
        // `::body{component}` marker: the run up to it plays per member.
        let Node::Directive(d) = &nodes[i] else {
            unreachable!("matched a `::use` directive above")
        };
        let span = d.span;
        let end = marker_component(d)
            .and_then(|name| {
                nodes[i + 1..]
                    .iter()
                    .position(|n| is_body_marker(n) && body_marker_for(n) == Some(name))
            })
            .map_or(i, |k| i + 1 + k);
        let run: Vec<Node> = nodes.drain(i..=end).collect();
        let arms = members
            .iter()
            .map(|m| {
                let mut body = run.clone();
                if let Some(Node::Directive(u)) = body.first_mut() {
                    for a in u
                        .attrs
                        .iter_mut()
                        .filter(|a| a.key != "component" && is_target_arg(&a.value))
                    {
                        a.value = AttrValue::Str(m.clone());
                    }
                }
                expand_target_uses(&mut body, targets);
                Arm::When {
                    is: Some(lute_syntax::ast::IsPattern {
                        raw: m.clone(),
                        span,
                    }),
                    test: CelSlot::raw(CelKind::Condition, String::new(), span),
                    attrs: Vec::new(),
                    body,
                    span,
                }
            })
            .collect();
        nodes.insert(
            i,
            Node::Match(Match {
                subject: CelSlot::raw(
                    CelKind::MatchSubject,
                    lute_manifest::semantics::beats::OCCASION_TARGET.to_string(),
                    span,
                ),
                // Synthesized, not authored: only the marker.
                attrs: vec![Attr {
                    key: TARGET_USE_ATTR.to_string(),
                    value: AttrValue::Str(String::new()),
                    value_span: span,
                    span,
                }],
                arms,
                span,
            }),
        );
        i += 1;
    }
}

/// An argument that is `occasion.target` ([`expand_target_uses`]).
fn is_target_arg(value: &AttrValue) -> bool {
    lute_check::target_writes::is_target_value(value)
}

/// The first argument of a `::use` that passes `occasion.target`.
fn target_arg(d: &Directive) -> Option<&Attr> {
    d.attrs
        .iter()
        .find(|a| a.key != "component" && is_target_arg(&a.value))
}

/// Fill the empty `done` slot of every `<objective quest=c>` with §2.1's
/// synthesized predicate and extend the parent quest's `fail` with §2.2's
/// required-child disjunction. Both text forms are load-bearing wire
/// contract shared with `lute-trace` (see `docs/superpowers/plans/
/// 2026-08-31-lute-subquest.md` Global Constraints):
///
/// - done raw: `quest.<c>.state == 'complete'` — exact, single-quoted.
/// - fail raw: `(<authoredFail>) || quest.<c1>.state == 'failed' || …` when
///   an authored fail exists; the disjunction alone (no wrapping parens)
///   otherwise. Only REQUIRED children (`!optional`) contribute a `failed`
///   test; children appear in document order.
/// - dsl 0.24.0 §2, `complete="any"`: the synthesized part is instead the
///   `&&`-conjunction over EVERY required objective (a child's
///   `quest.<c>.state == 'failed'`, any other's
///   `quest.<q>.objectives.<o>.failed`), parenthesized when it has more
///   than one term — one failed alternative leaves the others open.
///
/// Non-goals: this pass does NOT validate anything the checker owns
/// (`E-OBJECTIVE-QUEST-DONE` on a `quest=` + non-empty `done` collision;
/// unknown / cycled / multi-parent references). Compile only runs after
/// the checker's error gate, so a subquest objective reaching here has a
/// well-formed empty `done` slot; a non-empty `done` slot on a `quest=`
/// objective is left untouched (the checker already flagged it).
fn synthesize_subquests(quests: &mut [lute_syntax::ast::Quest]) {
    for quest in quests {
        // Collect required children in document order (`!optional` filter,
        // spec §2.2) BEFORE mutating anything: the fail synthesis needs
        // the ordered id list, and the done fill would otherwise force a
        // second scan. `Node::Objective` is the only body node that can
        // carry `quest=` (grammar admission, dsl 0.2.0 §6.4/§6.7 —
        // objectives never nest), so a single top-level pass is complete.
        let mut required_children: Vec<String> = Vec::new();
        // dsl 0.24.0 §2: a `complete="any"` quest fails only once EVERY
        // required objective has failed — a child by failing, any other
        // objective by its reserved `failed` flag.
        let mut required_exhausted: Vec<String> = Vec::new();
        for node in &mut quest.body {
            let Node::Objective(o) = node else { continue };
            let Some(child) = o.quest.clone() else {
                if !o.optional && !o.id.is_empty() {
                    required_exhausted
                        .push(format!("quest.{}.objectives.{}.failed", quest.id, o.id));
                }
                continue;
            };
            // §2.1: fill an empty `done` slot only. A non-empty `done`
            // means the author wrote both `quest=` and `done=` — the
            // checker fires `E-OBJECTIVE-QUEST-DONE` and compile aborts
            // upstream; if we somehow reach here with that shape we must
            // NOT clobber the authored text (would poison error recovery
            // and hide the collision from downstream tools).
            if o.done.raw.trim().is_empty() {
                o.done.raw = format!("quest.{child}.state == 'complete'");
            }
            if !o.optional {
                required_exhausted.push(format!("quest.{child}.state == 'failed'"));
                required_children.push(child);
            }
        }
        let any = quest.completes_on_any();
        if required_children.is_empty() && (!any || required_exhausted.is_empty()) {
            continue;
        }
        let disjunction = if any {
            // One alternative failing leaves the others open; all of them
            // failing (document order, `&&`-joined) fails the quest.
            let all = required_exhausted.join(" && ");
            if required_exhausted.len() > 1 {
                format!("({all})")
            } else {
                all
            }
        } else {
            required_children
                .iter()
                .map(|c| format!("quest.{c}.state == 'failed'"))
                .collect::<Vec<_>>()
                .join(" || ")
        };
        // §2.2: `<authoredFail>` in parentheses (precedence-safe for any
        // authored expression — `||` binds looser than everything CEL
        // admits, but the parens make the wrapping legible and immune to
        // future operator changes), then one `failed` test per required
        // child, `||`-joined in document order. No authored fail → the
        // bare disjunction (no surrounding parens; the whole slot IS the
        // disjunction).
        match quest.fail.as_mut() {
            Some(slot) if !slot.raw.trim().is_empty() => {
                slot.raw = format!("({}) || {}", slot.raw, disjunction);
            }
            _ => {
                // No authored fail (or a degenerate empty-raw slot):
                // materialize a fresh `CelSlot` at the quest's id span
                // (the most localized span the AST offers a top-level
                // quest — mirrors how `quest_span`/`after_span` fall back
                // to the open-tag span when the attr is absent).
                quest.fail = Some(CelSlot::raw(CelKind::Condition, disjunction, quest.id_span));
            }
        }
    }
}

fn normalize_nodes(
    nodes: &mut Vec<Node>,
    components: &Components<'_>,
    schema: &lute_check::StateView,
    uses: &mut UseIdentityState,
    diags: &mut Vec<Diagnostic>,
) {
    // dsl 0.27.0 §6: the tail (after `::body`) of a template expanded
    // earlier in `nodes`, waiting for the host's `::body{component}` marker.
    let mut pending: Vec<(String, Vec<Node>)> = Vec::new();
    let mut i = 0;
    while i < nodes.len() {
        let is_use = matches!(&nodes[i], Node::Directive(d) if d.tag == "use");
        if is_use {
            let d = match nodes.remove(i) {
                Node::Directive(d) => d,
                other => {
                    // Structurally impossible (guarded above); stay total.
                    nodes.insert(i, other);
                    i += 1;
                    continue;
                }
            };
            let mut spliced = expand_use(&d, components, schema, uses, diags);
            // dsl 0.27.0 §6: a template body's top-level `::body` splits the
            // expansion. With the host's `::body{component}` marker later in
            // `nodes` (a `<beat use>`), the tail waits there in its own
            // begin/end pair of the same scope; otherwise (a plain `::use`)
            // the marker places nothing.
            if let Some(k) = spliced.iter().position(is_body_marker) {
                let mut tail = spliced.split_off(k);
                tail.remove(0);
                let name = marker_component(&d).unwrap_or_default().to_string();
                let hosted = nodes[i..]
                    .iter()
                    .any(|n| is_body_marker(n) && body_marker_for(n) == Some(name.as_str()));
                match (hosted, spliced.first().cloned(), tail.last().cloned()) {
                    (true, Some(begin), Some(end)) => {
                        spliced.push(body_split(end));
                        tail.insert(0, body_split(begin));
                        pending.push((name, tail));
                    }
                    _ => spliced.append(&mut tail),
                }
            }
            let n = spliced.len();
            nodes.splice(i..i, spliced);
            i += n; // bodies were normalized recursively — skip past them
            continue;
        }
        if is_body_marker(&nodes[i]) {
            let at = body_marker_for(&nodes[i])
                .and_then(|name| pending.iter().position(|(n, _)| n == name));
            if let Some(at) = at {
                let (_, tail) = pending.remove(at);
                nodes.remove(i);
                let n = tail.len();
                nodes.splice(i..i, tail);
                i += n;
                continue;
            }
        }
        // §7.2/§7.4 (D8): a gated content line desugars to a one-arm
        // `<match>` BEFORE expand/stage/address — same identity-preserving
        // idiom as the `is_use` splice above (remove, rebuild, reinsert at
        // the SAME index so the outer loop's `i += 1` below still lands
        // past it). Recursion into `Node::Branch`/`Node::Hub`/`Node::Match`/
        // `Node::On`/`Node::Objective` bodies below already re-enters this
        // function, so a gated line nested in any of those is caught on
        // that recursive call — no extra wiring needed here.
        let is_gated_line = matches!(&nodes[i], Node::Line(l) if l.when.is_some());
        if is_gated_line {
            let line = match nodes.remove(i) {
                Node::Line(l) => l,
                other => {
                    // Structurally impossible (guarded above); stay total.
                    nodes.insert(i, other);
                    i += 1;
                    continue;
                }
            };
            nodes.insert(i, synth_when_match(line));
            i += 1;
            continue;
        }
        // dsl 0.12.0: a GUARDED `::jump{to when}` desugars to a one-arm
        // `<match>` the SAME way a gated line does (`synth_when_next_match`
        // mirrors `synth_when_match` exactly, wrapping the directive
        // instead of the line) — so `stage::walk_match`'s existing two-arm
        // lowering handles both fall-through cases with zero new code.
        let is_gated_next = matches!(
            &nodes[i],
            Node::Directive(d) if d.tag == lute_manifest::core::JUMP_DIRECTIVE && d.when.is_some()
        );
        if is_gated_next {
            let d = match nodes.remove(i) {
                Node::Directive(d) => d,
                other => {
                    // Structurally impossible (guarded above); stay total.
                    nodes.insert(i, other);
                    i += 1;
                    continue;
                }
            };
            nodes.insert(i, synth_when_next_match(d));
            i += 1;
            continue;
        }
        match &mut nodes[i] {
            Node::Branch(b) => {
                for c in &mut b.choices {
                    synth_into(c, schema);
                    normalize_nodes(&mut c.body, components, schema, uses, diags);
                }
            }
            Node::Hub(h) => {
                for c in &mut h.choices {
                    synth_into(c, schema);
                    normalize_nodes(&mut c.body, components, schema, uses, diags);
                }
                if let Some(r) = &mut h.on_return {
                    normalize_nodes(&mut r.body, components, schema, uses, diags);
                }
            }
            Node::Match(m) => {
                for arm in &mut m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            normalize_nodes(body, components, schema, uses, diags);
                        }
                    }
                }
            }
            Node::Timeline(t) => {
                // A `ClipNode` is `Directive|Set` (§13/AST), so a `::use` inside a
                // timeline clip cannot be inline-expanded. Fail loud here (before the
                // stage walk) rather than let it reach lowering and be dropped
                // silently (spec-gap note 9). Requires `use lute_syntax::ast::ClipNode;`.
                for track in &t.tracks {
                    for clip in &track.clips {
                        if let ClipNode::Directive(cd) = &clip.node {
                            if cd.tag == "use" {
                                diags.push(Diagnostic {
                                    code: "E-COMPILE-COMPONENT".to_string(),
                                    severity: Severity::Error,
                                    message: "`::use` is not allowed inside a <timeline> clip"
                                        .to_string(),
                                    evidence: None,
                                    span: cd.span,
                                    layer: Layer::Content,
                                    fixits: Vec::new(),
                                    provenance: None,
                                    covered: Vec::new(),
                                    related: Vec::new(),
                                });
                            }
                        }
                    }
                }
            }
            Node::On(on) => normalize_nodes(&mut on.body, components, schema, uses, diags),
            Node::Objective(o) => normalize_nodes(&mut o.body, components, schema, uses, diags),
            Node::Element(e) => normalize_nodes(&mut e.body, components, schema, uses, diags),
            _ => {}
        }
        i += 1;
    }
}

/// dsl 0.27.0 §6: a `::body` directive — a template body's split point, or
/// the host marker a `<beat use>` desugars to.
fn is_body_marker(n: &Node) -> bool {
    matches!(n, Node::Directive(d) if d.tag == lute_check::templates::BODY_DIRECTIVE)
}

/// A sentinel copy marked [`BODY_SPLIT_ATTR`].
fn body_split(mut node: Node) -> Node {
    if let Node::Directive(d) = &mut node {
        d.attrs.push(Attr {
            key: BODY_SPLIT_ATTR.to_string(),
            value: AttrValue::Str(String::new()),
            value_span: d.span,
            span: d.span,
        });
    }
    node
}

/// The template a host `::body{component="…"}` marker closes.
fn body_marker_for(n: &Node) -> Option<&str> {
    match n {
        Node::Directive(d) => marker_component(d),
        _ => None,
    }
}

/// A directive's plain `component="…"` attribute.
fn marker_component(d: &Directive) -> Option<&str> {
    d.attrs.iter().find_map(|a| match (&*a.key, &a.value) {
        ("component", AttrValue::Str(s)) => Some(s.as_str()),
        _ => None,
    })
}

/// §7.2/§7.4 (D8): `Node::Line{when: Some(g), ..}` → `Node::Match{ subject:
/// g, arms: [When{is: None, test: synthesized "$" Condition slot, body:
/// [the line, when=None]}, Otherwise{body: []}] }` — the guard `g` is
/// HOISTED to be the match subject verbatim (not re-typed to
/// `CelKind::MatchSubject`; downstream lowering (`stage::walk_match`,
/// `expr::synth_arm_expr`) reads only `.raw`, so the slot's `kind` never
/// reaches the artifact) and the arm's `test` is the literal text `"$"` —
/// the arm fires iff the guard itself decides true, exactly
/// `<match subject="G"><when test="$">…</when><otherwise/></match>` (§7.4's
/// "MUST lower to that same match record", pinned by
/// `when_sugar::sugared_line_lowers_to_canonical_match_record`). The
/// `<otherwise>` alternative is the sugar's implicit empty else-case
/// (§7.2) — already a legal zero-body arm, no new IR shape. `line.when` is
/// cleared on the nested copy so a re-normalized desugared line can never
/// re-enter this rewrite (idempotent by construction).
fn synth_when_match(mut line: Line) -> Node {
    let guard = line
        .when
        .take()
        .expect("caller guarantees `line.when.is_some()`");
    let span = line.span;
    one_arm_match(guard, Node::Line(line), span)
}

/// dsl 0.12.0: `Node::Directive{tag:"next", when: Some(g), ..}` →
/// `Node::Match{ subject: g, arms: [When{test: "$", body: [the next,
/// when=None]}, Otherwise{body: []}] }` — mirrors [`synth_when_match`]
/// EXACTLY (same hoisted subject, same synthesized `"$"` test arm, same
/// implicit empty `<otherwise>` fall-through), so `stage::walk_match` lowers
/// a guarded `::jump` through the IDENTICAL two-arm machinery a gated line
/// already uses — no new lowering code. `d.when` is cleared on the nested
/// copy so a re-normalized desugared `::jump` can never re-enter this
/// rewrite (idempotent by construction, mirrors `synth_when_match`).
fn synth_when_next_match(mut d: Directive) -> Node {
    let guard = d.when.take().expect("caller guarantees `d.when.is_some()`");
    let span = d.span;
    one_arm_match(guard, Node::Directive(d), span)
}

/// dsl 0.24.0 §1: `Node::Set{when: Some(g), ..}` → the same one-arm
/// `<match subject="g"><when test="$">::set{…}</when><otherwise/></match>` as
/// [`synth_when_match`], so the IR, `lute run`/`lute play` and `lute trace`
/// all apply the write exactly when the guard holds with no new record
/// shape. `s.when` is cleared on the nested copy (idempotent).
///
/// Unlike the line/`::jump` sugar this runs from `expand::expand_nodes`, NOT
/// [`normalize_nodes`]: a `::set` RHS may read an enclosing `<match>`'s `$`,
/// which must expand against THAT subject before the write is wrapped in a
/// match of its own (whose `$` is the guard). dsl 0.26.0 §4: a guarded
/// directive, `::assert`/`::retract` and `::use` expansion
/// ([`guard_match`]) desugar there for the same reason.
pub(crate) fn synth_when_set_match(mut s: Set) -> Node {
    let guard = s.when.take().expect("caller guarantees `s.when.is_some()`");
    let span = s.span;
    one_arm_match(guard, Node::Set(s), span)
}

/// The canonical guard desugar shared by every `when=`-sugar above:
/// `guard` hoisted verbatim as the subject, one `<when test="$">` arm
/// holding `node`, and the implicit empty `<otherwise>` fall-through.
fn one_arm_match(guard: CelSlot, node: Node, span: Span) -> Node {
    guard_match(guard, vec![node], span)
}

/// [`one_arm_match`] over a whole run of nodes — dsl 0.26.0 §4: a guarded
/// `::use` runs its entire expansion (sentinels included) or none of it.
pub(crate) fn guard_match(guard: CelSlot, body: Vec<Node>, span: Span) -> Node {
    let test = CelSlot::raw(CelKind::Condition, "$".to_string(), span);
    Node::Match(Match {
        subject: guard,
        // Synthesized, not authored: no residual attributes exist.
        attrs: Vec::new(),
        arms: vec![
            Arm::When {
                is: None,
                test,
                attrs: Vec::new(),
                body,
                span,
            },
            Arm::Otherwise {
                attrs: Vec::new(),
                body: Vec::new(),
                span,
            },
        ],
        span,
    })
}
fn identity_diag(code: &str, severity: Severity, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity,
        message,
        evidence: None,
        span,
        layer: Layer::Content,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

fn valid_instance_token(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

/// `::use{component="name" <arg>=…}` → `[begin, …bound body…, end]`.
fn expand_use(
    d: &Directive,
    components: &Components<'_>,
    schema: &lute_check::StateView,
    uses: &mut UseIdentityState,
    diags: &mut Vec<Diagnostic>,
) -> Vec<Node> {
    let name = d
        .attrs
        .iter()
        .find(|a| a.key == "component")
        .and_then(|a| match &a.value {
            AttrValue::Str(s) => Some(s.clone()),
            _ => None,
        });
    let Some(def) = name.as_deref().and_then(|n| components.set.table.get(n)) else {
        // Gate-proven unreachable (E-COMPONENT-UNDECLARED); degrade.
        diags.push(Diagnostic {
            code: "E-COMPILE-COMPONENT".to_string(),
            severity: Severity::Error,
            message: "`::use` names no resolvable component (gate should have caught this)"
                .to_string(),
            evidence: None,
            span: d.span,
            layer: Layer::Content,
            fixits: Vec::new(),
            provenance: None,
            covered: Vec::new(),
            related: Vec::new(),
        });
        return Vec::new();
    };
    let name = name.unwrap_or_default();
    let instance_attrs: Vec<&Attr> = d.attrs.iter().filter(|a| a.key == "instance").collect();
    let mut stable = false;
    let mut instance = None;
    if instance_attrs.len() > 1 {
        for attr in instance_attrs.iter().skip(1) {
            diags.push(identity_diag(
                "E-COMPONENT-INSTANCE-INVALID",
                Severity::Error,
                format!(
                    "`::use` has more than one `instance` identity attribute for component `{name}`"
                ),
                attr.span,
            ));
        }
    } else if let Some(attr) = instance_attrs.first() {
        match &attr.value {
            AttrValue::Str(value) if valid_instance_token(value) => {
                if !uses.explicit.insert((name.clone(), value.clone())) {
                    diags.push(identity_diag(
                        "E-COMPONENT-INSTANCE-DUPLICATE",
                        Severity::Error,
                        format!(
                            "component `{name}` instance `{value}` is duplicated in one expansion owner"
                        ),
                        attr.span,
                    ));
                }
                stable = true;
                instance = Some(value.clone());
            }
            AttrValue::Str(value) => {
                diags.push(identity_diag(
                    "E-COMPONENT-INSTANCE-INVALID",
                    Severity::Error,
                    format!(
                        "component `{name}` instance must match [A-Za-z][A-Za-z0-9_-]{{0,63}}, got `{value}`"
                    ),
                    attr.value_span,
                ));
            }
            _ => {
                diags.push(identity_diag(
                    "E-COMPONENT-INSTANCE-INVALID",
                    Severity::Error,
                    format!("component `{name}` instance must be an ASCII token"),
                    attr.value_span,
                ));
            }
        }
    } else {
        // The checker emits W-COMPONENT-INSTANCE-UNTAGGED. Normalization
        // carries the unstable fallback marker but does not duplicate the
        // front-end warning.
    }
    let args = use_args_for(d, def);
    // Defensive arg/param validation (checker gate: E-COMPONENT-ARG). The
    // invocation's arg key set MUST match `def.params` exactly — no missing,
    // no extra. Compile gates on a clean check, so reaching here with a
    // mismatch is gate-proven unreachable; degrade fail-loud (like the
    // unresolvable-component arm) rather than expand with an unbound `@param`.
    let missing: Vec<&str> = def
        .params
        .iter()
        .map(|(p, _)| p.as_str())
        .filter(|p| !args.contains_key(*p))
        .collect();
    let extra: Vec<&str> = args
        .keys()
        .map(String::as_str)
        .filter(|k| !def.params.iter().any(|(p, _)| p == k))
        .collect();
    if !missing.is_empty() || !extra.is_empty() {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("missing [{}]", missing.join(", ")));
        }
        if !extra.is_empty() {
            parts.push(format!("unknown [{}]", extra.join(", ")));
        }
        diags.push(Diagnostic {
            code: "E-COMPILE-COMPONENT".to_string(),
            severity: Severity::Error,
            message: format!(
                "`::use` args for component `{name}` do not match its params: {} (gate should have caught this)",
                parts.join("; ")
            ),
            evidence: None,
            span: d.span,
            layer: Layer::Content,
            fixits: Vec::new(),
            provenance: None,
            covered: Vec::new(),
            related: Vec::new(),
        });
        return Vec::new();
    }
    let mut body: Vec<Node> = def
        .body
        .sections
        .iter()
        .flat_map(|s| s.body.iter().cloned())
        .collect();
    backfill_component_codes(&mut body);
    backfill_component_directive_codes(&mut body, components.snapshot);
    // dsl 0.24.0 §4: `{{@p}}` over a `speaker` param renders the cast
    // member's NAME, and (dsl 0.27.0 §7) over a kind-typed param the kind's
    // label; every other position (attrs, match subjects) binds the id below.
    let names = display_args(def, &args, components.cast, components.domains);
    // dsl 0.26.0 §3.1/§3.2: a line speaking as a `speaker` param (`@@who:`)
    // speaks as the member its argument names, `as=@who` shows that member's
    // name as the text does, and a `{{@p}}` in a line attribute string is
    // interpolated.
    visit_lines(&mut body, &mut |l| bind_line_head(l, &args, &names));
    // 0.52.0 §3.1: the first spliced `E-INTERP-BRACE`, reported once at the
    // outermost `::use` (a nested one's arguments come from this one's).
    let site = components.site.unwrap_or(d.span);
    let mut brace = None;
    if !names.is_empty() {
        visit_lines(&mut body, &mut |l| {
            if let Some(found) = bind_text(l, &names) {
                brace.get_or_insert(found);
            }
        });
    }
    bind_component_body(&mut body, &args, &def.params, &mut |l| {
        if let Some(found) = bind_text(l, &args) {
            brace.get_or_insert(found);
        }
    });
    if let Some(found) = brace {
        diags.push(Diagnostic {
            span: site,
            ..found
        });
    }
    // 0.51.0 §5.4: a `text` attribute's `{{@p}}` binds as a line's text
    // does, before lowering makes its placeholders.
    bind_text_attrs(&mut body, components.snapshot, &args, &names);
    // Nested `::use` in the body expands recursively (acyclic per checker);
    // this expansion is the nested uses' host, so they count from 1 afresh.
    normalize_nodes(
        &mut body,
        &Components {
            site: Some(site),
            ..*components
        },
        schema,
        &mut UseIdentityState::default(),
        diags,
    );
    // §6.4: static selection / residual dispatch for any param-scoped
    // `<match>` in the bound body — runs ONLY here, on this clone (B2).
    fold_component_matches(&mut body, schema);

    let scope = if let Some(instance) = instance {
        format!("{name}#{instance}")
    } else {
        let ordinal = uses.fallback_ordinals.entry(name.clone()).or_insert(0);
        *ordinal += 1;
        format!("{name}#{ordinal}")
    };
    let span = d.span;
    let attr = |key: &str, value: String| Attr {
        key: key.to_string(),
        value: AttrValue::Str(value),
        value_span: span,
        span,
    };
    // dsl 0.26.0 §4: a guarded `::use` rides its guard on the begin sentinel;
    // `expand` wraps begin…end in the one-arm match once the enclosing `$`
    // has expanded ([`guard_match`]).
    let mut attrs = vec![
        attr("component", name),
        attr(COMPONENT_SCOPE_ATTR, scope),
        attr(COMPONENT_STABLE_ATTR, stable.to_string()),
    ];
    if d.when.is_some() {
        attrs.push(attr(
            AUTHORED_ATTR,
            crate::lower::authored_directive(d, None),
        ));
    }
    let begin = Node::Directive(Directive {
        tag: COMPONENT_BEGIN.to_string(),
        attrs,
        when: d.when.clone(),
        span,
    });
    let end = Node::Directive(Directive {
        tag: COMPONENT_END.to_string(),
        attrs: Vec::new(),
        when: None,
        span,
    });
    let mut out = Vec::with_capacity(body.len() + 2);
    out.push(begin);
    out.append(&mut body);
    out.push(end);
    out
}

/// dsl §13 / 0.21.1 T1-3: bind a component body line's `{{@param}}`
/// interpolations to the `::use` args. A param is a compile-time constant, so
/// a literal arg is spliced into `text` verbatim and its interp dropped — each
/// expansion ships its OWN text (`Outside: grey.` / `Outside: still.`), never
/// a ref to a param that no longer exists. A `@ref` arg (a caller-side def)
/// stays an interpolation, rebound to the caller's ref text (`{{@wdef}}`), so
/// it renders through the ordinary def-placeholder path.
///
/// Markers are walked with the line-text rule the parser reads them by
/// ([`lute_syntax::line_text::interp_sites`]: an odd backslash run before
/// `{{` makes it literal), so the k-th marker IS `l.interps[k]`.
///
/// dsl 0.24.0 T1-12: every surviving interp's `span` is recomputed against
/// the REWRITTEN `text` (base `l.text_span`), since a rebound `{{@def}}` and a
/// spliced literal change the text's length — consumers slice `l.text` by
/// `interp.span - text_span.byte_start` (trace's `render_line_text`).
///
/// 0.52.0 §3.1: returns the `E-INTERP-BRACE` the bound text has (a spliced
/// argument ending in an odd run of `{` directly before a marker,
/// [`spliced_brace`]); the caller reports it at the `::use`.
fn bind_text(l: &mut Line, args: &BTreeMap<String, AttrValue>) -> Option<Diagnostic> {
    let bound = |interp: &Interp| -> Option<&AttrValue> {
        (interp.kind == InterpKind::Ref)
            .then(|| interp.raw.strip_prefix('@'))
            .flatten()
            .and_then(|name| args.get(name))
    };
    if !l.interps.iter().any(|i| bound(i).is_some()) {
        return None;
    }
    let base = l.text_span.byte_start;
    let text = &l.text;
    let mut out = String::with_capacity(text.len());
    // Each kept interp with its `[start, end)` in `out`.
    let mut kept: Vec<(Interp, usize, usize)> = Vec::with_capacity(l.interps.len());
    // The `[start, end)` of each spliced literal argument in `out`.
    let mut spliced: Vec<(usize, usize)> = Vec::new();
    let mut interps = std::mem::take(&mut l.interps).into_iter();
    let mut copied = 0;
    for site in lute_syntax::line_text::interp_sites(text) {
        let (j, end) = match site {
            InterpSite::Marker { start, end, .. } => (start, end),
            InterpSite::Escaped { .. } => continue,
            InterpSite::Unterminated { .. } => break,
        };
        let Some(mut interp) = interps.next() else {
            break;
        };
        out.push_str(&text[copied..j]);
        copied = end;
        let at = out.len();
        match bound(&interp).cloned() {
            Some(AttrValue::Ref(slot)) => {
                // dsl 0.24.0 §4: the rebound marker keeps its hint.
                out.push_str(&rebound_marker(&slot.raw, &interp));
                interp.kind = classify_interp(&slot.raw);
                interp.raw = slot.raw;
                kept.push((interp, at, out.len()));
            }
            Some(AttrValue::Str(s)) => {
                // dsl 0.37.0 §3.6: an argument is literal text — its
                // inline punctuation is escaped so it can never become
                // modifier syntax (or close an authored span).
                let lit = escape_inline_literal(&literal_text(&interp, &s));
                out.push_str(&lit);
                spliced.push((at, out.len()));
                // dsl 0.26.0 §3.1: a `{{…}}` inside a string argument is
                // an interpolation exactly as in direct text — it keeps
                // its placeholder record.
                for (s0, e0) in interp_markers(&lit) {
                    let inner = &lit[s0 + 2..e0 - 2];
                    kept.push((interp_from_inner(inner, l.text_span), at + s0, at + e0));
                }
            }
            Some(AttrValue::BoolTrue) => out.push_str("true"),
            None => {
                out.push_str(&text[j..end]);
                kept.push((interp, at, out.len()));
            }
        }
    }
    // Markers the scan never reached keep their offset past `copied`, shifted
    // by the length change so far (the parser only emits well-formed pairs,
    // so this is defensive).
    let shift = |at: usize| (at + out.len()).saturating_sub(copied);
    for interp in interps {
        let (s, e) = (interp.span.byte_start, interp.span.byte_end);
        let (s, e) = (shift(s.saturating_sub(base)), shift(e.saturating_sub(base)));
        kept.push((interp, s, e));
    }
    out.push_str(&text[copied..]);
    l.interps = kept
        .into_iter()
        .map(|(mut interp, start, end)| {
            interp.span = text_sub_span(l.text_span, &out, start, end);
            interp
        })
        .collect();
    // The spliced text re-runs the inline grammar (dsl 0.37.0 §3.6), so the
    // lowered plain text and segments follow the bound text.
    l.inline = lute_syntax::parse_inline_text(&out).0;
    let brace = spliced_brace(&out, &l.inline, &spliced);
    l.text = out;
    brace
}

/// 0.52.0 §3.1: the `E-INTERP-BRACE` of bound text `out` (parsed as
/// `written`), judged with each spliced literal argument (`spliced`, ranges
/// of `out`) fenced by an empty leaf modifier on both sides (`:x{}`). A
/// literal argument ending in `{` is written `\{`, which fuses with a `{{`
/// after it (`\{{{run.a}}` reads as a literal `{{` and no marker); the fence
/// keeps the two apart, and since a modifier is no text, the fenced parse
/// is the text the expansion means. A leaf, not a span: a `{` right after a
/// span's `]` opens its attributes.
///
/// - An odd run of `{` before a marker in the meant text is the line-text
///   fault ([`lute_syntax::line_text::brace_before_marker`]).
/// - An even run cannot be written by a plain argument either: a plain `{{`
///   in an argument is an opener without its `}}` (dsl 0.26.0 §3.1), and its
///   `\{\{` fuses with the marker after it, which `written` then lacks
///   (#221). The one spelling of a literal `{{` in an argument is `\\{{`
///   (lute 0.47.1), which never fuses.
fn spliced_brace(
    out: &str,
    written: &[InlineNode],
    spliced: &[(usize, usize)],
) -> Option<Diagnostic> {
    const FENCE: &str = ":x{}";
    if spliced.is_empty() {
        return None;
    }
    let mut probe = String::with_capacity(out.len() + 2 * FENCE.len() * spliced.len());
    let mut copied = 0;
    for &(start, end) in spliced {
        probe.push_str(&out[copied..start]);
        probe.push_str(FENCE);
        probe.push_str(&out[start..end]);
        probe.push_str(FENCE);
        copied = end;
    }
    probe.push_str(&out[copied..]);
    let (meant, diags) = lute_syntax::parse_inline_text(&probe);
    if let Some(found) = diags
        .into_iter()
        .find(|d| d.code == lute_syntax::parser::E_INTERP_BRACE)
    {
        return Some(found);
    }
    let (mut meant_markers, mut written_markers) = (Vec::new(), Vec::new());
    markers(&meant, &mut meant_markers);
    markers(written, &mut written_markers);
    let lost = meant_markers
        .iter()
        .zip(&written_markers)
        .find(|(m, w)| m.source != w.source)
        .map(|(m, _)| *m)
        .or_else(|| meant_markers.get(written_markers.len()).copied())?;
    Some(Diagnostic {
        code: lute_syntax::parser::E_INTERP_BRACE.to_string(),
        severity: Severity::Error,
        message: format!(
            "a `::use` argument ending in a plain `{{{{` merges with the `{{{{{}}}}}` spliced after \
             it, and the marker is lost: pass a literal `{{{{` in an argument as `\\\\{{{{` (lute \
             0.47.1)",
            lost.source
        ),
        evidence: None,
        span: lost.span,
        layer: Layer::Content,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    })
}

/// Every `{{…}}` marker of `nodes`, in order, modifier spans included.
fn markers<'a>(nodes: &'a [InlineNode], out: &mut Vec<&'a Interp>) {
    for node in nodes {
        match node {
            InlineNode::Interpolation(i) => out.push(i),
            InlineNode::Modifier(m) => markers(&m.children, out),
            InlineNode::Text { .. } => {}
        }
    }
}

/// A `::use` string argument (kept with its `\\` pairs by the attribute
/// parser) with every backslash run directly before a `{{` decoded as dsl
/// §4.4 reads a String: each `\\` pair is one backslash (a lone trailing `\`
/// stays). The line-text rule then judges the `{{` on what is spliced, so
/// `p="\\{{x}}"` passes a literal `{{x}}` and `p="\\\\{{x}}"` a backslash
/// and the marker (lute 0.47.1 §3). Backslashes elsewhere are left as
/// written, as before.
fn decode_opener_runs(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let (mut copied, mut at) = (0, 0);
    while let Some(rel) = raw[at..].find("{{") {
        let open = at + rel;
        let mut run = open;
        while run > copied && b[run - 1] == b'\\' {
            run -= 1;
        }
        let n = open - run;
        out.push_str(&raw[copied..run]);
        for _ in 0..n / 2 + n % 2 {
            out.push('\\');
        }
        out.push_str("{{");
        copied = open + 2;
        at = copied;
    }
    out.push_str(&raw[copied..]);
    out
}

/// `lit` with its inline-grammar punctuation (`: [ ] { }`, dsl 0.37.0 §3.6)
/// escaped OUTSIDE its `{{…}}` markers and `\{{` literal escapes — each with
/// the backslash run before it, read by the line-text rule
/// ([`lute_syntax::line_text::interp_sites`]) — which stay verbatim: spliced
/// argument text re-parses to exactly its own characters plus its
/// interpolations, never to a modifier. A backslash is doubled only where it
/// would otherwise escape something (before punctuation, or last), so a stray
/// `\` reads as itself.
fn escape_inline_literal(lit: &str) -> String {
    fn copy_escaped(chunk: &str, out: &mut String) {
        let mut chars = chunk.chars().peekable();
        while let Some(ch) = chars.next() {
            let escape = match ch {
                ':' | '[' | ']' | '{' | '}' => true,
                '\\' => chars
                    .peek()
                    .is_none_or(|n| matches!(n, '\\' | ':' | '[' | ']' | '{' | '}')),
                _ => false,
            };
            if escape {
                out.push('\\');
            }
            out.push(ch);
        }
    }
    let mut out = String::with_capacity(lit.len());
    let mut at = 0;
    for site in lute_syntax::line_text::interp_sites(lit) {
        let (run, end) = match site {
            InterpSite::Escaped { run, end } | InterpSite::Marker { run, end, .. } => (run, end),
            InterpSite::Unterminated { .. } => break,
        };
        copy_escaped(&lit[at..run], &mut out);
        out.push_str(&lit[run..end]);
        at = end;
    }
    copy_escaped(&lit[at..], &mut out);
    out
}

/// dsl 0.26.0 §3.1/§3.2: bind the head of a component body line to its
/// `::use`. `@@who:` speaks as the cast member the `speaker` param's
/// argument names; `as=@who` over a `speaker` param shows that member's
/// display name (`names`, [`speaker_display_args`]) exactly as `{{@who}}` in
/// the text does; and a `{{@p}}` inside a line attribute string renders as
/// it would in the text — a speaker param's name, a literal argument
/// verbatim. Every other attribute position keeps binding the id
/// ([`bind_component_body`]).
fn bind_line_head(
    l: &mut Line,
    args: &BTreeMap<String, AttrValue>,
    names: &BTreeMap<String, AttrValue>,
) {
    if let Some(AttrValue::Str(id)) = l.speaker.strip_prefix('@').and_then(|p| args.get(p)) {
        l.speaker = id.clone();
    }
    for a in &mut l.attrs {
        let bound = match &a.value {
            AttrValue::Ref(slot) if a.key == "as" => slot
                .raw
                .trim()
                .strip_prefix('@')
                .and_then(|p| names.get(p))
                .cloned(),
            AttrValue::Str(s) if s.contains("{{") => {
                Some(AttrValue::Str(interpolate_params(s, args, names)))
            }
            _ => None,
        };
        if let Some(v) = bound {
            a.value = v;
        }
    }
}

/// Replace each `{{@p}}` marker of `text` that names a param bound to a
/// literal: a speaker param by its display name (`names`), any other by its
/// literal argument. Every other marker is kept verbatim.
fn interpolate_params(
    text: &str,
    args: &BTreeMap<String, AttrValue>,
    names: &BTreeMap<String, AttrValue>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (s, e) in interp_markers(text) {
        let inner = text[s + 2..e - 2].trim();
        let value = inner
            .strip_prefix('@')
            .and_then(|p| names.get(p).or_else(|| args.get(p)));
        let lit = match value {
            Some(AttrValue::Str(v)) => v.as_str(),
            Some(AttrValue::BoolTrue) => "true",
            _ => continue,
        };
        out.push_str(&text[copied..s]);
        out.push_str(lit);
        copied = e;
    }
    out.push_str(&text[copied..]);
    out
}

/// The span of `text[start..end]` for a line text beginning at `text_span`
/// (single-line: `line` is the text's, the character column and UTF-16
/// offset advance by the prefix's own counts).
#[expect(
    clippy::cast_possible_truncation,
    reason = "a position within one source text: `Span` positions are `u32`, and a text over 4 GiB wraps, as before"
)]
fn text_sub_span(text_span: Span, text: &str, start: usize, end: usize) -> Span {
    let (start, end) = (start.min(text.len()), end.min(text.len()));
    let u16_len = |s: &str| {
        s.chars()
            .map(|c| u32::try_from(c.len_utf16()).expect("a char is 1 or 2 UTF-16 units"))
            .sum::<u32>()
    };
    let prefix = text.get(..start).unwrap_or("");
    let u16_start = text_span.utf16_range.0 + u16_len(prefix);
    Span {
        byte_start: text_span.byte_start + start,
        byte_end: text_span.byte_start + end,
        line: text_span.line,
        column: text_span.column + prefix.chars().count() as u32,
        utf16_range: (
            u16_start,
            u16_start + u16_len(text.get(start..end).unwrap_or("")),
        ),
    }
}

/// `<choice … into="run.<path>" [value="<lit>"]>` → `Node::Set(run.<path> =
/// <value>)` placed **first** in the arm (dsl 0.6.0 §2.1; 0.49.0 §5.1): the
/// record is written before the arm body, so an arm ending in `::jump` or
/// `::end` still records the pick. The record sugar is triggered by the
/// presence of a well-formed `into=` alone — `persist=` was removed from the
/// language (a `persist=`-carrying doc is gated out by E-PERSIST-REMOVED
/// before compile ever runs). Well-formedness is gate-proven (0.6.0 §2.2:
/// `E-INTO-*`); anything unresolvable here is skipped, total.
fn synth_into(choice: &mut Choice, schema: &lute_check::StateView) {
    let find = |k: &str| choice.attrs.iter().find(|a| a.key == k);
    let Some(AttrValue::Str(into_path)) = find("into").map(|a| &a.value) else {
        return; // no `into=` → not the record sugar
    };
    let into_path = into_path.clone();
    let Some(decl) = schema.get(into_path.as_str()) else {
        return; // gate: E-INTO-TARGET / E-INTO-UNDECLARED
    };
    let value = find("value").and_then(|a| match &a.value {
        AttrValue::Str(s) => Some(s.clone()),
        AttrValue::BoolTrue => Some("true".to_string()),
        AttrValue::Ref(_) => None, // gate: E-INTO-VALUE
    });
    let cel = into_value_cel(&decl.ty, value.as_deref());
    let span = find("into").map_or(choice.span, |a| a.span);
    choice.body.insert(
        0,
        Node::Set(Set {
            path: into_path,
            path_span: span,
            op: "=".to_string(),
            expr: CelSlot::raw(CelKind::SetExpr, cel, span),
            span,
            when: None,
        }),
    );
}

/// dsl §11.1.1 rule 4: bool target's value is optional (defaults `true`);
/// numeric targets stay bare; everything else is a CEL string literal.
fn into_value_cel(ty: &Type, value: Option<&str>) -> String {
    match ty {
        Type::Bool => value.unwrap_or("true").to_string(),
        Type::Int | Type::Double => value.unwrap_or("0").to_string(),
        _ => cel_string_literal(value.unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use lute_check::meta::{Namespace, StateDecl, StateSchema};
    use lute_check::resolve_components;
    use lute_manifest::types::Literal;

    use super::*;

    fn parse_clean(src: &str) -> lute_syntax::ast::Document {
        let (doc, diags) = lute_syntax::parse(src);
        assert!(
            diags.iter().all(|d| d.severity != Severity::Error),
            "{diags:#?}"
        );
        doc
    }

    /// 0.52.0 §3.1: a spliced literal ending in an odd run of `{` before a
    /// marker is found although its `\{` fuses with the `{{` in `out`; so is
    /// a plain `{{` whose `\{\{` swallows the marker after it (#221). The
    /// `\\{{` spelling, a separated brace and a run before plain text are
    /// clean.
    #[test]
    fn spliced_brace_reads_the_meant_text() {
        let splice = |before: &str, arg: &str, after: &str| {
            let lit = escape_inline_literal(arg);
            let out = format!("{before}{lit}{after}");
            let written = lute_syntax::parse_inline_text(&out).0;
            spliced_brace(&out, &written, &[(before.len(), before.len() + lit.len())])
                .map(|d| (d.code, d.message))
        };
        let odd = |arg: &str, after: &str, braces: &str| {
            let (code, message) = splice("S ", arg, after).expect("an odd run");
            assert_eq!(code, "E-INTERP-BRACE");
            assert!(
                message.starts_with(&format!(
                    "a literal `{braces}` directly before `{{{{run.a}}}}`"
                )),
                "{message}"
            );
        };
        odd("{", "{{run.a}} E", "{");
        odd("x{", "{{run.a}}", "{");
        odd("{\\{{", "{{run.a}}", "{{{");
        // The marker inside the argument itself.
        odd("{\\{{{{run.a}}", " E", "{{{");
        for arg in ["{{", "x{{", "{{{{"] {
            let (code, message) = splice("S ", arg, "{{run.a}} E").expect("a swallowed marker");
            assert_eq!(code, "E-INTERP-BRACE");
            assert_eq!(
                message,
                "a `::use` argument ending in a plain `{{` merges with the `{{run.a}}` spliced \
                 after it, and the marker is lost: pass a literal `{{` in an argument as `\\\\{{` \
                 (lute 0.47.1)"
            );
        }
        assert_eq!(splice("S ", "{ ", "{{run.a}}"), None);
        assert_eq!(splice("S ", "\\{{", "{{run.a}}"), None);
        assert_eq!(splice("S ", "{", "x{{run.a}}"), None);
        assert_eq!(splice("S ", "{{", " x"), None);
        assert_eq!(splice("S ", "a\\", "{{run.a}}"), None);
    }

    #[test]
    fn use_expands_component_inline_with_bound_params_and_sentinels() {
        // Real fixture: docs/examples/components/greet.component.lute declares
        // `component: greet`, `params: { who: string }`, body =
        // `::actor{character=@who action="fadeInUp"}` + a narrator line.
        let base = Path::new("../../docs/examples/components");
        let scene = std::fs::read_to_string(base.join("scene.lute")).unwrap();
        let mut doc = parse_clean(&scene);
        let comps = resolve_components(base, &["greet.component.lute".to_string()], doc.meta.span);
        assert!(comps.diags.is_empty(), "{:#?}", comps.diags);
        let diags = normalize_document(
            &mut doc,
            &comps,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &lute_check::StateView::default(),
            &Default::default(),
        );
        assert!(diags.is_empty(), "{diags:#?}");

        let body = &doc.sections[0].body;
        // ::use replaced by: begin sentinel, ::actor (param bound), line, end sentinel, then the scene's own line.
        let tags: Vec<String> = body
            .iter()
            .map(|n| match n {
                Node::Directive(d) => format!("::{}", d.tag),
                Node::Line(l) => format!("@{}", l.speaker),
                _ => "other".to_string(),
            })
            .collect();
        assert_eq!(
            tags,
            vec![
                format!("::{COMPONENT_BEGIN}"),
                "::actor".to_string(),
                "@narrator".to_string(),
                format!("::{COMPONENT_END}"),
                "@narrator".to_string(),
            ]
        );
        // `character=@who` became the VALUE-LEVEL string arg (whole-slot bind).
        let Node::Directive(auto) = &body[1] else {
            panic!("auto")
        };
        let ch = auto.attrs.iter().find(|a| a.key == "character").unwrap();
        assert!(
            matches!(&ch.value, AttrValue::Str(s) if s == "marina"),
            "{ch:?}"
        );
        // No `::use` survives normalization (D8).
        assert!(body
            .iter()
            .all(|n| !matches!(n, Node::Directive(d) if d.tag == "use")));
    }

    #[test]
    fn use_inside_a_timeline_clip_fails_loud() {
        // A `::use` clip cannot be inline-expanded (a ClipNode is Directive|Set),
        // so normalization emits E-COMPILE-COMPONENT rather than dropping it
        // silently (spec-gap note 9); compile() then aborts at the §5 diag gate,
        // so no artifact is produced. RED before the Timeline arm in normalize_nodes.
        let src = r#"---
kind: scene
character: x
season: 1
episode: 1
---
## Shot 1.
<timeline>
  <track channel="fg">
    ::use{component="greet"}
  </track>
</timeline>
"#;
        let mut doc = parse_clean(src);
        let comps = resolve_components(Path::new("."), &[], doc.meta.span);
        let diags = normalize_document(
            &mut doc,
            &comps,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &lute_check::StateView::default(),
            &Default::default(),
        );
        assert!(
            diags.iter().any(|d| d.code == "E-COMPILE-COMPONENT"),
            "expected E-COMPILE-COMPONENT for a ::use timeline clip, got {diags:#?}"
        );
    }

    #[test]
    fn use_with_mismatched_args_fails_loud_no_unbound_param_leaks() {
        // Defensive backstop for the checker's E-COMPONENT-ARG: greet declares
        // `params: { who: string }`, but this `::use` supplies no `who` and an
        // unknown `extra` arg. Normalization must degrade to E-COMPILE-COMPONENT
        // rather than expand the body with an unbound `@who` — no component
        // sentinels, no spliced `::actor`, no residual `::use`.
        let base = Path::new("../../docs/examples/components");
        let src = r#"---
kind: scene
character: demo
season: 1
episode: 1
components: [greet.component.lute]
---

## Shot 1.

::use{component="greet" extra="oops"}
@narrator: And the scene carries on.
"#;
        let mut doc = parse_clean(src);
        let comps = resolve_components(base, &["greet.component.lute".to_string()], doc.meta.span);
        assert!(comps.diags.is_empty(), "{:#?}", comps.diags);
        let diags = normalize_document(
            &mut doc,
            &comps,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &lute_check::StateView::default(),
            &Default::default(),
        );
        let arg_err = diags
            .iter()
            .find(|d| d.code == "E-COMPILE-COMPONENT" && d.severity == Severity::Error);
        assert!(
            arg_err.is_some(),
            "expected E-COMPILE-COMPONENT for mismatched ::use args, got {diags:#?}"
        );
        // Message names the component and both the missing and the extra arg.
        let msg = &arg_err.unwrap().message;
        assert!(
            msg.contains("greet") && msg.contains("who") && msg.contains("extra"),
            "diagnostic should name component + mismatched params: {msg:?}"
        );
        // No expansion leaked: no sentinels, no `::actor` body, no `::use` remnant.
        let body = &doc.sections[0].body;
        assert!(
            body.iter().all(|n| !matches!(n, Node::Directive(d)
                if d.tag == COMPONENT_BEGIN
                    || d.tag == COMPONENT_END
                    || d.tag == lute_manifest::core::ACTOR_DIRECTIVE
                    || d.tag == "use")),
            "no component body should splice in on arg mismatch: {body:#?}"
        );
    }

    #[test]
    fn into_synthesizes_leading_set_nodes() {
        let src = r#"---
kind: scene
character: elena
season: 1
episode: 1
---

## Shot 1.

<branch id="sofaHelp">
  <choice id="help" text="Help her up" into="run.metHelpfully">
    @elena: Thank you.
  </choice>
  <choice id="warmly" text="Stay a while" into="run.outcome" value="warm">
    @elena: Kind.
  </choice>
  <choice id="tip" text="Leave a tip" into="run.tip" value="5">
    @elena: Oh.
  </choice>
</branch>
"#;
        let mut doc = parse_clean(src);
        let mut schema = StateSchema::default();
        schema.decls.insert(
            "run.metHelpfully".to_string(),
            StateDecl {
                ty: Type::Bool,
                default: Some(Literal::Bool(false)),
                namespace: Namespace::Run,
                owner: None,
            },
        );
        schema.decls.insert(
            "run.outcome".to_string(),
            StateDecl {
                ty: Type::Enum(vec!["warm".into(), "cold".into()]),
                default: None,
                namespace: Namespace::Run,
                owner: None,
            },
        );
        schema.decls.insert(
            "run.tip".to_string(),
            StateDecl {
                ty: Type::Int,
                default: None,
                namespace: Namespace::Run,
                owner: None,
            },
        );
        let diags = normalize_document(
            &mut doc,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &lute_check::StateView::from(schema),
            &Default::default(),
        );
        assert!(diags.is_empty(), "{diags:#?}");

        let Node::Branch(b) = &doc.sections[0].body[0] else {
            panic!("branch")
        };
        // 0.49.0 §5.1: the record is the arm's FIRST node, ahead of the body.
        let first_set = |i: usize| -> (&str, &str, &str) {
            let Some(Node::Set(s)) = b.choices[i].body.first() else {
                panic!("choice {i} starts with a synthesized Set");
            };
            (s.path.as_str(), s.op.as_str(), s.expr.raw.as_str())
        };
        // bool target, no value => `= true` (dsl §11.1.1 rule 4).
        assert_eq!(first_set(0), ("run.metHelpfully", "=", "true"));
        // enum target => quoted CEL string literal.
        assert_eq!(first_set(1), ("run.outcome", "=", "'warm'"));
        // number target => bare numeric literal.
        assert_eq!(first_set(2), ("run.tip", "=", "5"));
        // Exactly one synthesized Set per recording choice, then the authored line.
        assert_eq!(b.choices[0].body.len(), 2);
        assert!(matches!(b.choices[0].body[1], Node::Line(_)));
    }

    fn tag_of(n: &Node) -> String {
        match n {
            Node::Directive(d) => format!("::{}", d.tag),
            Node::Line(l) => format!("@{}", l.speaker),
            Node::Objective(_) => "objective".to_string(),
            Node::On(_) => "on".to_string(),
            _ => "other".to_string(),
        }
    }

    /// No `::use` survives normalization anywhere, including nested
    /// `<on>`/`<objective>` bodies.
    fn no_use_directive(nodes: &[Node]) -> bool {
        nodes.iter().all(|n| match n {
            Node::Directive(d) => d.tag != "use",
            Node::On(o) => no_use_directive(&o.body),
            Node::Objective(o) => no_use_directive(&o.body),
            _ => true,
        })
    }

    // Plan D review (Important finding 1): `normalize_nodes` fell into
    // `_ => {}` for `Node::On`/`Node::Objective`, so a `::use` inside an
    // `<on>`/`<objective>` body was never inline-expanded — it survived as a
    // literal `::use` directive, which `lower_directive` silently drops at
    // lowering time (the component's content never reaches the artifact).
    #[test]
    fn normalize_document_traverses_quest_bodies_expanding_use_in_on_and_objective() {
        let base = Path::new("../../docs/examples/components");
        let src = r#"---
kind: quest
components: [greet.component.lute]
---

<quest id="q1">
<objective id="o1" done="true"/>

::use{component="greet" who="marina"}

<on event="questComplete">
::use{component="greet" who="halsin"}
</on>
</quest>
"#;
        let mut doc = parse_clean(src);
        assert_eq!(doc.quests.len(), 1, "fixture must parse one <quest>");
        let comps = resolve_components(base, &["greet.component.lute".to_string()], doc.meta.span);
        assert!(comps.diags.is_empty(), "{:#?}", comps.diags);
        let diags = normalize_document(
            &mut doc,
            &comps,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &lute_check::StateView::default(),
            &Default::default(),
        );
        assert!(diags.is_empty(), "{diags:#?}");

        let quest = &doc.quests[0];
        let tags: Vec<String> = quest.body.iter().map(tag_of).collect();
        assert_eq!(
            tags,
            vec![
                "objective".to_string(),
                format!("::{COMPONENT_BEGIN}"),
                "::actor".to_string(),
                "@narrator".to_string(),
                format!("::{COMPONENT_END}"),
                "on".to_string(),
            ]
        );
        let Node::On(on) = &quest.body[5] else {
            panic!("expected on, got {:?}", quest.body.get(5));
        };
        let on_tags: Vec<String> = on.body.iter().map(tag_of).collect();
        assert_eq!(
            on_tags,
            vec![
                format!("::{COMPONENT_BEGIN}"),
                "::actor".to_string(),
                "@narrator".to_string(),
                format!("::{COMPONENT_END}"),
            ],
            "the ::use inside <on> must expand, not be dropped silently"
        );
        assert!(no_use_directive(&quest.body));
    }

    // Plan D review (Important finding 1, `bind_params`): line 270 was
    // `Node::On(_) | Node::Objective(_) => {}`, so a component whose OWN
    // body declares an `<on>`/`<objective>` guarded by `@param` leaked the
    // unbound `@param` into the spliced quest content instead of the
    // resolved `::use` arg.
    #[test]
    fn use_binds_params_inside_component_on_and_objective_bodies() {
        let component_src = r#"---
component: reactor
params:
  n: number
---

## Scene 1.

<on event="questComplete" when="@n > 0" foo=@n>
::set{run.score = run.score + @n}
</on>
<objective id="bonus" done="@n > 3" visibleWhen="@n > 1">
::set{run.bonus = @n}
</objective>
"#;
        let comp_doc = parse_clean(component_src);
        let mut table = BTreeMap::new();
        table.insert(
            "reactor".to_string(),
            lute_check::ComponentDef {
                params: vec![("n".to_string(), Type::Int)],
                speakers: Vec::new(),
                defaults: BTreeMap::new(),
                effects: false,
                beat: None,
                body: comp_doc,
                src: std::path::PathBuf::from("test://reactor"),
                text: String::new(),
            },
        );
        let comps = ComponentSet {
            table,
            diags: Vec::new(),
        };

        let src = r#"---
kind: quest
---

<quest id="q1">
<objective id="o1" done="true"/>

::use{component="reactor" n=5}
</quest>
"#;
        let mut doc = parse_clean(src);
        let diags = normalize_document(
            &mut doc,
            &comps,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &lute_check::StateView::default(),
            &Default::default(),
        );
        assert!(diags.is_empty(), "{diags:#?}");

        let quest = &doc.quests[0];
        let Node::On(on) = &quest.body[2] else {
            panic!("expected on, got {:?}", quest.body.get(2));
        };
        let when = on.when.as_ref().expect("on.when");
        assert_eq!(when.raw, "5 > 0");
        assert!(!when.raw.contains('@'));
        let foo = on.attrs.iter().find(|a| a.key == "foo").expect("foo attr");
        assert!(
            matches!(&foo.value, AttrValue::Str(s) if s == "5"),
            "{foo:?}"
        );
        let Node::Set(s) = &on.body[0] else {
            panic!("expected set, got {:?}", on.body.first());
        };
        assert_eq!(s.expr.raw, "run.score + 5");

        let Node::Objective(obj) = &quest.body[3] else {
            panic!("expected objective, got {:?}", quest.body.get(3));
        };
        assert_eq!(obj.done.raw, "5 > 3");
        assert!(!obj.done.raw.contains('@'));
        let owhen = obj.visible_when.as_ref().expect("objective.visible_when");
        assert_eq!(owhen.raw, "5 > 1");
        let Node::Set(s2) = &obj.body[0] else {
            panic!("expected set, got {:?}", obj.body.first());
        };
        assert_eq!(s2.expr.raw, "5");
    }

    fn normalize_quests(src: &str) -> lute_syntax::ast::Document {
        let mut doc = parse_clean(src);
        let comps = resolve_components(Path::new("."), &[], doc.meta.span);
        assert!(comps.diags.is_empty(), "{:#?}", comps.diags);
        let diags = normalize_document(
            &mut doc,
            &comps,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &lute_check::StateView::default(),
            &Default::default(),
        );
        // Subquest synthesis is pure text: it never produces diagnostics of
        // its own (structural / cross-doc violations are the checker's job).
        assert!(diags.is_empty(), "{diags:#?}");
        doc
    }

    fn quest_by_id<'a>(
        doc: &'a lute_syntax::ast::Document,
        id: &str,
    ) -> &'a lute_syntax::ast::Quest {
        doc.quests
            .iter()
            .find(|q| q.id == id)
            .expect("quest present")
    }

    fn objective_by_id<'a>(
        quest: &'a lute_syntax::ast::Quest,
        id: &str,
    ) -> &'a lute_syntax::ast::Objective {
        quest
            .body
            .iter()
            .find_map(|n| match n {
                Node::Objective(o) if o.id == id => Some(o),
                _ => None,
            })
            .expect("objective present")
    }

    /// §2.1: an empty-`done` `<objective quest="c"/>` receives the exact
    /// synthesized completion predicate (single-quoted, no whitespace
    /// variation) so `lute-trace` and any engine reading the wire text see
    /// the identical bytes the plan pins.
    #[test]
    fn subquest_done_raw_is_synthesized_verbatim() {
        let src = r#"---
kind: quest
luteVersion: "0.14.0"
---
<quest id="parent" title="Parent">
  <objective id="findChild" quest="child"/>
</quest>
<quest id="child" title="Child">
  <objective id="reach" done="true"/>
</quest>
"#;
        let doc = normalize_quests(src);
        let obj = objective_by_id(quest_by_id(&doc, "parent"), "findChild");
        assert_eq!(obj.done.raw, "quest.child.state == 'complete'");
        assert_eq!(obj.quest.as_deref(), Some("child"));
    }

    /// §2.2 no-authored-fail case: a required subquest child materializes
    /// a brand-new `fail` slot carrying the bare disjunction (no wrapping
    /// parens — the whole slot IS the disjunction).
    #[test]
    fn subquest_fail_synthesizes_from_scratch_when_unauthored() {
        let src = r#"---
kind: quest
luteVersion: "0.14.0"
---
<quest id="parent">
  <objective id="a" quest="c1"/>
  <objective id="b" quest="c2"/>
</quest>
<quest id="c1">
  <objective id="x" done="true"/>
</quest>
<quest id="c2">
  <objective id="y" done="true"/>
</quest>
"#;
        let doc = normalize_quests(src);
        let parent = quest_by_id(&doc, "parent");
        let fail = parent.fail.as_ref().expect("fail synthesized");
        assert_eq!(
            fail.raw,
            "quest.c1.state == 'failed' || quest.c2.state == 'failed'"
        );
    }

    /// §2.2 authored-fail case: authored text is wrapped in parens, then
    /// the required-child disjunction is appended in document order.
    /// Optional children contribute nothing.
    #[test]
    fn subquest_fail_wraps_authored_and_appends_required_children_only() {
        let src = r#"---
kind: quest
luteVersion: "0.14.0"
state:
  run.dead: { type: bool, default: false }
---
<quest id="parent" fail="run.dead">
  <objective id="a" quest="c1"/>
  <objective id="opt" quest="c2" optional/>
  <objective id="b" quest="c3"/>
</quest>
<quest id="c1">
  <objective id="x" done="true"/>
</quest>
<quest id="c2">
  <objective id="y" done="true"/>
</quest>
<quest id="c3">
  <objective id="z" done="true"/>
</quest>
"#;
        let doc = normalize_quests(src);
        let parent = quest_by_id(&doc, "parent");
        let fail = parent.fail.as_ref().expect("fail present");
        // Optional child (`c2`) does NOT appear; required siblings appear
        // in document order (`c1` then `c3`).
        assert_eq!(
            fail.raw,
            "(run.dead) || quest.c1.state == 'failed' || quest.c3.state == 'failed'"
        );
    }

    /// A quest whose only subquest child is `optional` gets no fail
    /// synthesis (optional failure does not gate parent completion, §2.1
    /// tail note, §2.2 required-only rule).
    #[test]
    fn subquest_optional_only_child_leaves_fail_untouched() {
        let src = r#"---
kind: quest
luteVersion: "0.14.0"
---
<quest id="parent">
  <objective id="opt" quest="c1" optional/>
</quest>
<quest id="c1">
  <objective id="x" done="true"/>
</quest>
"#;
        let doc = normalize_quests(src);
        assert!(quest_by_id(&doc, "parent").fail.is_none());
    }

    /// A quest with no subquest objectives at all is byte-identical to
    /// pre-subquest normalization: no `fail` synthesized, no `done`
    /// rewrites — the byte-stability guarantee of §3 in the design doc.
    #[test]
    fn quests_without_subquest_children_untouched() {
        let src = r#"---
kind: quest
luteVersion: "0.14.0"
state:
  run.here: { type: bool, default: false }
---
<quest id="plain">
  <objective id="a" done="run.here"/>
</quest>
"#;
        let doc = normalize_quests(src);
        let q = quest_by_id(&doc, "plain");
        assert!(q.fail.is_none());
        let obj = objective_by_id(q, "a");
        assert_eq!(obj.done.raw, "run.here");
        assert!(obj.quest.is_none());
    }

    /// A non-empty authored `done` on a `quest=` objective is the
    /// `E-OBJECTIVE-QUEST-DONE` collision — the checker owns it, and this
    /// pass MUST NOT clobber the authored text (would erase the collision
    /// for downstream tools re-running lower stages on the same AST).
    #[test]
    fn subquest_leaves_authored_done_untouched() {
        let src = r#"---
kind: quest
luteVersion: "0.14.0"
state:
  run.override: { type: bool, default: false }
---
<quest id="parent">
  <objective id="a" quest="c1" done="run.override"/>
</quest>
<quest id="c1">
  <objective id="x" done="true"/>
</quest>
"#;
        let doc = normalize_quests(src);
        let obj = objective_by_id(quest_by_id(&doc, "parent"), "a");
        assert_eq!(obj.done.raw, "run.override");
    }
}
