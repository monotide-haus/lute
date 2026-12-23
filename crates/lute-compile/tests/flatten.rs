//! Flatten-shape goldens (§7): header/arm/jump/converge order, symbolic
//! label binding, the §7.2 nesting rule, empty arms, end-of-shot converges,
//! and component-sentinel consumption.

use lute_check::StageState;
use lute_check::ctx::Env;
use lute_compile::Command;
use lute_compile::cfg::{Emitter, Label, Rec};
use lute_compile::stage::{WalkCx, walk_seq};
use lute_core_span::Severity;

fn flatten(body: &str) -> (Vec<Rec>, Vec<Label>) {
    let src = format!(
        "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\n---\n\n## Shot 1.\n\n{body}\n"
    );
    let (doc, diags) = lute_syntax::parse(&src);
    assert!(
        diags.iter().all(|d| d.severity != Severity::Error),
        "{diags:#?}"
    );
    let snapshot = lute_test_vocab::vocab_snapshot();
    // The walker reads member-level vocabulary off `Env.domains` (the `anchor`
    // domain's `default:`, the `action` domain's `exits:`), so the env must
    // declare the same vocabulary the snapshot does.
    let env = Env {
        domains: std::sync::Arc::new(lute_test_vocab::test_domains()),
        ..Default::default()
    };
    let labels = lute_check::next_labels::LabelPass::default();
    let mut cx = WalkCx::new(
        &snapshot,
        &env,
        &labels,
        lute_check::SubjectScope::bare(&env.state),
        None,
    );
    let mut em = Emitter::default();
    let _ = walk_seq(
        &mut em,
        &doc.sections[0].body,
        StageState::default(),
        &mut cx,
        &[],
        &mut Vec::new(),
    );
    let lute_compile::cfg::Finished { recs, trailing, .. } = em.finish();
    (recs, trailing)
}

fn kind(cmd: &Command) -> &'static str {
    cmd.kind()
}

const BRANCH: &str = r#"<branch id="number">
  <choice id="blunt" text="Just ask, flatly">
    @fixer{code="0050"}: Marina. Your number.
  </choice>
  <choice id="soft" text="Ask gently">
    ::set{scene.affect.marina += 1}
  </choice>
</branch>
@narrator: She answers."#;

#[test]
fn branch_flattens_to_header_arms_jumps_converge() {
    let (recs, trailing) = flatten(BRANCH);
    let kinds: Vec<_> = recs.iter().map(|r| kind(&r.cmd)).collect();
    assert_eq!(kinds, vec!["choice", "line", "jump", "set", "jump", "line"]);
    assert!(trailing.is_empty());

    let Command::Choice(c) = &recs[0].cmd else {
        panic!()
    };
    assert_eq!(c.branch_id, "number");
    assert_eq!(c.selection_key, "scene.choices.number");
    // Option targets point at each arm's first record's label.
    assert_eq!(c.options[0].target, recs[1].labels[0].sym());
    assert_eq!(c.options[1].target, recs[3].labels[0].sym());
    // Converge label binds on the narrator line after the block.
    assert_eq!(c.converge, recs[5].labels[0].sym());
    // Both arm-trailing jumps return to the converge.
    for i in [2usize, 4] {
        let Command::Jump(j) = &recs[i].cmd else {
            panic!()
        };
        assert_eq!(j.target, c.converge);
    }
}

#[test]
fn match_flattens_with_otherwise_and_omits_it_when_absent() {
    let m = r#"<match subject="scene.flags.saw_beam">
  <when test="$ == true">
    @fixer{mono}: saw
  </when>
  <otherwise>
    @fixer{mono}: not
  </otherwise>
</match>
@narrator: on."#;
    let (recs, _) = flatten(m);
    let kinds: Vec<_> = recs.iter().map(|r| kind(&r.cmd)).collect();
    assert_eq!(kinds, vec!["match", "line", "jump", "line", "jump", "line"]);
    let Command::Match(mc) = &recs[0].cmd else {
        panic!()
    };
    assert_eq!(mc.subject.as_ref().unwrap().raw, "scene.flags.saw_beam");
    assert_eq!(mc.arms.len(), 1);
    assert_eq!(mc.arms[0].target, recs[1].labels[0].sym());
    assert_eq!(
        mc.otherwise.as_deref(),
        Some(recs[3].labels[0].sym().as_str())
    );
    assert_eq!(mc.converge, recs[5].labels[0].sym());

    // No <otherwise> arm (gate-proven covered) => field omitted (§11.2).
    let covered = r#"<match subject="scene.flags.saw_beam">
  <when test="$ == true">
    @fixer{mono}: t
  </when>
  <when test="$ == false">
    @fixer{mono}: f
  </when>
</match>
@narrator: on."#;
    let (recs, _) = flatten(covered);
    let Command::Match(mc) = &recs[0].cmd else {
        panic!()
    };
    assert!(mc.otherwise.is_none());
}

#[test]
fn nested_block_lays_inner_convergence_before_outer_jump() {
    let nested = r#"<branch id="outer">
  <choice id="a" text="A">
    <match subject="scene.flags.saw_beam">
      <when test="$ == true">
        @fixer{mono}: saw
      </when>
      <otherwise>
        @fixer{mono}: not
      </otherwise>
    </match>
  </choice>
  <choice id="b" text="B">
    @fixer{code="0010"}: b
  </choice>
</branch>
@narrator: end."#;
    let (recs, _) = flatten(nested);
    let kinds: Vec<_> = recs.iter().map(|r| kind(&r.cmd)).collect();
    assert_eq!(
        kinds,
        vec![
            "choice", "match", "line", "jump", "line", "jump", "jump", "line", "jump", "line"
        ]
    );
    // §7.2: the INNER convergence label binds on the OUTER arm-a trailing jump
    // (recs[6]), so control reaches the outer converge through it.
    let Command::Match(mc) = &recs[1].cmd else {
        panic!()
    };
    assert_eq!(mc.converge, recs[6].labels[0].sym());
    let Command::Choice(c) = &recs[0].cmd else {
        panic!()
    };
    let Command::Jump(outer_a) = &recs[6].cmd else {
        panic!()
    };
    assert_eq!(outer_a.target, c.converge);
    // Inner arm jumps return to the inner converge, not the outer one.
    for i in [3usize, 5] {
        let Command::Jump(j) = &recs[i].cmd else {
            panic!()
        };
        assert_eq!(j.target, mc.converge);
    }
    assert_eq!(c.converge, recs[9].labels[0].sym());
}

#[test]
fn empty_arm_is_a_bare_labeled_jump_and_last_block_converges_past_end() {
    let b = r#"<branch id="tail">
  <choice id="go" text="Go">
  </choice>
</branch>"#;
    let (recs, trailing) = flatten(b);
    let kinds: Vec<_> = recs.iter().map(|r| kind(&r.cmd)).collect();
    assert_eq!(kinds, vec!["choice", "jump"]);
    let Command::Choice(c) = &recs[0].cmd else {
        panic!()
    };
    // Empty arm: the arm label sits ON the bare jump (§7.2).
    assert_eq!(c.options[0].target, recs[1].labels[0].sym());
    // Branch is the LAST node: converge label is left trailing for Task 11's
    // one-past-end addr (plan spec-gap note 2).
    assert_eq!(trailing.len(), 1);
    assert_eq!(c.converge, trailing[0].sym());
}

#[test]
fn component_sentinels_stamp_source_and_emit_nothing() {
    let src = r#"::__component-begin{component="greet"}
::actor{character="marina" anchor="center" action="fadeInUp"}
::__component-end
@narrator: after."#;
    let (recs, _) = flatten(src);
    let kinds: Vec<_> = recs.iter().map(|r| kind(&r.cmd)).collect();
    assert_eq!(kinds, vec!["actor", "line"]);
    let Command::Actor(s) = &recs[0].cmd else {
        panic!()
    };
    assert_eq!(
        s.stamp.source.as_ref().map(|s| s.component.as_str()),
        Some("greet")
    );
    let Command::Line(l) = &recs[1].cmd else {
        panic!()
    };
    assert!(l.stamp.source.is_none());
}

/// dsl 0.11.0 (branch prompt/timeout): `<branch prompt=… timeout=…>` flows
/// through `walk_branch`'s residual-attr extraction into `ChoiceCmd`'s two
/// new fields, and both survive into the serialized IR under their camelCase
/// wire names (`prompt`/`timeout`) — the JSON a `lute compile` invocation
/// actually emits.
#[test]
fn branch_prompt_and_timeout_flow_into_choice_cmd() {
    let b = r#"<branch id="firstMove" prompt="What do you do first?" timeout="10">
  <choice id="go" text="Go">
    @narrator: went.
  </choice>
</branch>"#;
    let (recs, _) = flatten(b);
    let Command::Choice(c) = &recs[0].cmd else {
        panic!()
    };
    assert_eq!(c.prompt.as_deref(), Some("What do you do first?"));
    assert_eq!(c.timeout, Some(10));
    let json = serde_json::to_string(&Command::Choice(c.clone())).unwrap();
    assert!(
        json.contains(r#""prompt":"What do you do first?""#),
        "{json}"
    );
    assert!(json.contains(r#""timeout":10"#), "{json}");
}

/// The counterpart: a `<branch>` without `prompt`/`timeout` leaves both
/// fields `None`, and `skip_serializing_if` drops them from the wire — no
/// regression on the corpus's existing untimed branches.
#[test]
fn branch_without_prompt_or_timeout_omits_both_fields() {
    let (recs, _) = flatten(BRANCH);
    let Command::Choice(c) = &recs[0].cmd else {
        panic!()
    };
    assert!(c.prompt.is_none());
    assert!(c.timeout.is_none());
    let json = serde_json::to_string(&Command::Choice(c.clone())).unwrap();
    assert!(!json.contains("prompt"), "{json}");
    assert!(!json.contains("timeout"), "{json}");
}
