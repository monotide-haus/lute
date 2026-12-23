//! `fold_env` accessor (compile-spec §11 reuse-input exposure): the FOLDED
//! state schema (inline + implicit `scene.choices.*`) and the merged def
//! tables (types, params, CEL bodies) surface through one public call.

use lute_check::{CheckInput, Mode, fold_env};
use lute_core_span::Severity;
use lute_manifest::types::Type;

const SCENE: &str = r#"---
kind: scene
character: marina
season: 1
episode: 2
state:
  scene.affect.marina: { type: int, default: 0 }
defs:
  fond: { type: bool, cel: "scene.affect.marina >= 1" }
---

## Shot 1.

<branch id="number">
  <choice id="blunt" text="Flat">
    @fixer: a
  </choice>
  <choice id="soft" text="Gentle">
    @fixer: b
  </choice>
</branch>
"#;

#[test]
fn fold_env_exposes_folded_schema_and_def_bodies() {
    let input = CheckInput::new(
        SCENE.to_string(),
        "t".into(),
        Mode::Ci,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
        ),
    );
    let (doc, _) = lute_syntax::parse(&input.text);
    let (folded, fold_diags, state_merge_diags) = fold_env(&doc, &input);
    assert!(
        fold_diags
            .iter()
            .chain(&state_merge_diags)
            .all(|d| d.severity != Severity::Error),
        "{fold_diags:#?}\n{state_merge_diags:#?}"
    );
    // Inline decl folded.
    assert!(folded.env.state.contains("scene.affect.marina"));
    // Implicit branch decl folded (§11.1).
    let choice = folded
        .env
        .state
        .get("scene.choices.number")
        .expect("implicit branch decl folded");
    assert_eq!(
        choice.ty,
        Type::Enum(vec!["blunt".to_string(), "soft".to_string()])
    );
    // Def body exposed for the D4 expander.
    assert_eq!(
        folded.def_bodies.get("fond").map(String::as_str),
        Some("scene.affect.marina >= 1")
    );
    assert_eq!(folded.env.def_types.get("fond"), Some(&Type::Bool));
    // Typed frontmatter rides along for the envelope.
    assert_eq!(folded.typed.character.as_deref(), Some("marina"));
    assert_eq!(folded.typed.season, Some(1));
    assert_eq!(folded.typed.episode, Some(2));
}
