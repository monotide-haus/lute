//! Expanding one `::use` into its bound component body.

use lute_check::component_effects::{
    bind_component_body, display_args, fold_component_matches, use_args_for,
};
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_syntax::ast::{Attr, AttrValue, Directive, Node};

use super::component_codes::{backfill_component_codes, backfill_component_directive_codes};
use super::sentinel::{COMPONENT_SCOPE_ATTR, COMPONENT_STABLE_ATTR};
use super::text_bind::{bind_line_head, bind_text, bind_text_attrs};
use super::visit::visit_lines;
use super::{
    AUTHORED_ATTR, COMPONENT_BEGIN, COMPONENT_END, Components, UseIdentityState, normalize_nodes,
};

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
pub(crate) fn expand_use(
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use lute_check::{ComponentSet, resolve_components};
    use lute_core_span::Severity;
    use lute_manifest::types::Type;
    use lute_syntax::ast::{AttrValue, Node};

    use crate::normalize::{COMPONENT_BEGIN, COMPONENT_END, normalize_document, parse_clean};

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
        assert!(
            body.iter()
                .all(|n| !matches!(n, Node::Directive(d) if d.tag == "use"))
        );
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
                height: 0,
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
}
