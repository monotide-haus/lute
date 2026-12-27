//! The `<choice into=…>` record sugar: a synthesized leading `::set`.

use lute_check::component_effects::cel_string_literal;
use lute_manifest::types::Type;
use lute_syntax::ast::{AttrValue, CelKind, CelSlot, Choice, Node, Set};

/// `<choice … into="run.<path>" [value="<lit>"]>` → `Node::Set(run.<path> =
/// <value>)` placed **first** in the arm (dsl 0.6.0 §2.1; 0.49.0 §5.1): the
/// record is written before the arm body, so an arm ending in `::jump` or
/// `::end` still records the pick. The record sugar is triggered by the
/// presence of a well-formed `into=` alone — `persist=` was removed from the
/// language (a `persist=`-carrying doc is gated out by E-PERSIST-REMOVED
/// before compile ever runs). Well-formedness is gate-proven (0.6.0 §2.2:
/// `E-INTO-*`); anything unresolvable here is skipped, total.
pub(crate) fn synth_into(choice: &mut Choice, schema: &lute_check::StateView) {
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
    use lute_check::meta::{Namespace, StateDecl, StateSchema};
    use lute_manifest::types::{Literal, Type};
    use lute_syntax::ast::Node;

    use crate::normalize::{normalize_document, parse_clean};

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
}
