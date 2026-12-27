//! Desugaring a `when=` guard to a one-arm `<match>`.

use lute_core_span::Span;
use lute_syntax::ast::{Arm, CelKind, CelSlot, Directive, Line, Match, Node, Set};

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
pub(crate) fn synth_when_match(mut line: Line) -> Node {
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
pub(crate) fn synth_when_next_match(mut d: Directive) -> Node {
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
/// [`normalize_nodes`](super::normalize_nodes): a `::set` RHS may read an enclosing `<match>`'s `$`,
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
