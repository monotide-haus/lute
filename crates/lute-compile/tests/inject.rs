//! Injection goldens (arch #10): the four rules as SEPARATE sprite records
//! with provenance, placement relative to the authored record, and the D9
//! branch fork/join case.

use lute_check::ctx::Env;
use lute_check::{SpriteState, StageState};
use lute_compile::Command;
use lute_compile::cfg::{Emitter, Rec};
use lute_compile::stage::{WalkCx, walk_seq};
use lute_core_span::Severity;

fn walk(body: &str) -> (Vec<Rec>, StageState) {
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
    let state = walk_seq(
        &mut em,
        &doc.sections[0].body,
        StageState::default(),
        &mut cx,
        &[],
        &mut Vec::new(),
    );
    let recs = em.finish().recs;
    (recs, state)
}

fn sprite_desc(cmd: &Command) -> Option<String> {
    let Command::Actor(s) = cmd else { return None };
    let by = s
        .stamp
        .provenance
        .as_ref()
        .map_or("authored", |p| p.by.as_str());
    let what = if s.pos_reset == Some(true) {
        "posReset"
    } else if s.preload == Some(true) {
        "preload"
    } else if s.exit == Some(true) {
        "exit"
    } else if s.anchor.is_some() && s.action.is_none() && s.stamp.provenance.is_some() {
        "anchor"
    } else {
        "show"
    };
    Some(format!("{}:{}:{}", s.character, what, by))
}

#[test]
fn anchor_and_preload_inject_after_authored_auto() {
    // No explicit anchor + a first emotion ahead => auto-anchor-on-show and
    // entry-emotion-lookahead, each a separate record AFTER the authored
    // sprite (§4.5 worked example).
    let (recs, _) = walk(
        "::actor{character=\"marina\" action=\"fadeInUp\"}\n@marina{emotion=\"surprised\"}: Oh!",
    );
    let sprites: Vec<String> = recs.iter().filter_map(|r| sprite_desc(&r.cmd)).collect();
    assert_eq!(
        sprites,
        vec![
            "marina:show:authored".to_string(),
            "marina:anchor:auto-anchor-on-show".to_string(),
            "marina:preload:entry-emotion-lookahead".to_string(),
        ]
    );
    // The injected anchor record carries the default anchor.
    let Command::Actor(anchor) = &recs[1].cmd else {
        panic!()
    };
    assert_eq!(anchor.anchor.as_deref(), Some("center"));
    assert!(
        anchor.stamp.provenance.is_some(),
        "an injected record carries provenance"
    );
}

#[test]
fn pos_reset_injects_before_the_plain_line() {
    let body = "::actor{character=\"marina\" anchor=\"center\" action=\"fadeInUp\"}\n\
@marina{emotion=\"delighted\" action=\"poseLean\"}: A!\n\
@marina: B.";
    let (recs, _) = walk(body);
    let kinds: Vec<&str> = recs
        .iter()
        .map(|r| match &r.cmd {
            Command::Actor(s) if s.pos_reset == Some(true) => "posReset",
            Command::Actor(_) => "actor",
            Command::Line(_) => "line",
            _ => "other",
        })
        .collect();
    // preload for the stateful first line, then: line A, posReset BEFORE line B.
    assert_eq!(kinds, vec!["actor", "actor", "line", "posReset", "line"]);
    let Command::Actor(pr) = &recs[3].cmd else {
        panic!()
    };
    assert_eq!(
        pr.stamp.provenance.as_ref().map(|p| p.by.as_str()),
        Some("auto-pose-reset")
    );
}

#[test]
fn scene_change_hides_lingering_sprites_before_the_bg() {
    let body = "::actor{character=\"marina\" anchor=\"center\" action=\"fadeInUp\"}\n\
::bg{location=\"street\" time=\"evening\"}";
    let (recs, state) = walk(body);
    let kinds: Vec<&str> = recs
        .iter()
        .map(|r| match &r.cmd {
            Command::Actor(s) if s.exit == Some(true) => "hide",
            Command::Actor(_) => "actor",
            Command::Bg(_) => "bg",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, vec!["actor", "hide", "bg"]);
    let Command::Actor(h) = &recs[1].cmd else {
        panic!()
    };
    assert_eq!(
        h.stamp.provenance.as_ref().map(|p| p.by.as_str()),
        Some("stage-bookkeeping")
    );
    assert!(
        state.on_stage.is_empty(),
        "stage cleared after scene change"
    );
}

#[test]
fn branch_arms_fork_from_entry_state_and_join_conservatively() {
    // D9 fork/join golden (spec §8): BOTH arms show marina fresh (each gets
    // its own anchor injection — nothing leaks from arm 1 into arm 2), and
    // the post-join ::actor is a fresh show again (differing arm emotions =>
    // the join drops marina).
    let body = r#"<branch id="fork">
  <choice id="a" text="A">
    ::actor{character="marina" action="fadeInUp"}
    @marina{emotion="surprised"}: Oh!
  </choice>
  <choice id="b" text="B">
    ::actor{character="marina" action="fadeInUp"}
    @marina{emotion="delighted"}: Ha!
  </choice>
</branch>
::actor{character="marina" action="fadeInUp"}"#;
    let (recs, _) = walk(body);
    let anchors: Vec<usize> = recs
        .iter()
        .enumerate()
        .filter(
            |(_, r)| matches!(sprite_desc(&r.cmd).as_deref(), Some(d) if d.contains(":anchor:")),
        )
        .map(|(i, _)| i)
        .collect();
    // Three anchor injections: one per arm + one after the join.
    assert_eq!(anchors.len(), 3, "{recs:#?}");
}

#[test]
fn arm_end_entrance_preloads_post_convergence_emotion() {
    // D9 continuation threading: each arm ENDS with a fresh `::actor` entrance
    // for `marina`, and her first emotion line sits AFTER `</branch>` — a
    // post-convergence, CFG-reachable successor, not inside any arm.
    // entry-emotion-lookahead must find `surprised` through the threaded
    // continuation, so BOTH arm entrances preload it, while sibling arms are
    // never consulted.
    let body = r#"<branch id="fork">
  <choice id="a" text="A">
    ::actor{character="marina" action="fadeInUp"}
  </choice>
  <choice id="b" text="B">
    ::actor{character="marina" action="fadeInUp"}
  </choice>
</branch>
@marina{emotion="surprised"}: Oh!"#;
    let (recs, _) = walk(body);
    let preloads: Vec<String> = recs
        .iter()
        .filter_map(|r| match &r.cmd {
            Command::Actor(s) if s.preload == Some(true) => {
                assert_eq!(
                    s.stamp.provenance.as_ref().map(|p| p.by.as_str()),
                    Some("entry-emotion-lookahead"),
                    "post-convergence preload must be provenance'd to the lookahead rule"
                );
                Some(s.emotion.clone().unwrap_or_default())
            }
            _ => None,
        })
        .collect();
    // One preload per arm entrance, each pre-loading the post-convergence
    // emotion found only via the threaded continuation.
    assert_eq!(
        preloads,
        vec!["surprised".to_string(), "surprised".to_string()],
        "{recs:#?}"
    );
}

#[test]
fn join_states_unit_semantics() {
    let sprite = |emotion: &str| SpriteState {
        anchor: Some("center".to_string()),
        emotion: Some(emotion.to_string()),
        ..SpriteState::default()
    };
    let mut a = StageState::default();
    a.on_stage.insert("marina".into(), sprite("surprised"));
    a.on_stage.insert("kenshi".into(), sprite("neutral"));
    a.dirty.insert("kenshi".into());
    a.bg = Some("street".into());
    let mut b = StageState::default();
    b.on_stage.insert("marina".into(), sprite("delighted"));
    b.on_stage.insert("kenshi".into(), sprite("neutral"));
    b.dirty.insert("kenshi".into());
    b.bg = Some("cafe".into());

    let joined = StageState::join(&StageState::default(), vec![a, b]);
    // Differing emotion => marina still on stage (every arm has her), her
    // sprite unknown (#222; dropped to maybe-on-stage before 0.52).
    assert_eq!(
        joined.on_stage.get("marina"),
        Some(&SpriteState {
            unknown: true,
            ..SpriteState::default()
        })
    );
    // Identical in every arm => carried, dirty intersection kept.
    assert!(joined.on_stage.contains_key("kenshi"));
    assert!(!joined.on_stage["kenshi"].unknown);
    assert!(joined.dirty.contains("kenshi"));
    // Differing bg => Unknown (None).
    assert!(joined.bg.is_none());
    // Empty exits degrade to the entry state.
    let entry = StageState::default();
    assert!(StageState::join(&entry, Vec::new()).on_stage.is_empty());
}

#[test]
fn dirty_survives_join_when_only_one_arm_dirties_the_speaker() {
    // Regression (dirty-join under-injection): a `variant`-only stateful line
    // marks the speaker `dirty` WITHOUT changing `SpriteState`. When one arm
    // dirties marina and the other doesn't, but BOTH keep the same SpriteState,
    // the join must carry marina AND union her dirty flag — so the next plain
    // line still fires `auto-pose-reset`. Under the old intersection merge the
    // flag was dropped and the reset silently lost.
    let body = r#"::actor{character="marina" anchor="left" action="fadeInUp"}
<branch id="fork">
  <choice id="a" text="A">
    @marina{variant="1"}: Hm.
  </choice>
  <choice id="b" text="B">
    @marina: Yo.
  </choice>
</branch>
@marina: Well."#;
    let (recs, _) = walk(body);
    let pos_resets: Vec<&str> = recs
        .iter()
        .filter_map(|r| match &r.cmd {
            Command::Actor(s) if s.pos_reset == Some(true) => {
                Some(s.stamp.provenance.as_ref().map_or("", |p| p.by.as_str()))
            }
            _ => None,
        })
        .collect();
    // Exactly one posReset — the post-convergence plain line — provenance'd to
    // the auto-pose-reset rule. (Absent entirely before the union fix.)
    assert_eq!(pos_resets, vec!["auto-pose-reset"], "{recs:#?}");
}

/// dsl 0.24.0 §4: `::clear` lowers to one `sprite` exit per character on
/// stage — no record of its own, no background change — and clears the
/// stage. The first exit carries `::clear` as authored (what `lute play`
/// prints); the IR itself is the exits alone.
#[test]
fn clear_lowers_to_one_exit_per_character_on_stage() {
    let body = "::actor{character=\"marina\" anchor=\"left\" action=\"fadeInUp\"}\n\
::actor{character=\"kenshi\" anchor=\"right\" action=\"fadeInUp\"}\n\
@marina: Both of us.\n\
::clear\n\
@narrator: Empty.";
    let (recs, state) = walk(body);
    let sprites: Vec<String> = recs.iter().filter_map(|r| sprite_desc(&r.cmd)).collect();
    assert_eq!(
        sprites,
        [
            "marina:show:authored",
            "kenshi:show:authored",
            "kenshi:exit:stage-clear",
            "marina:exit:stage-clear",
        ],
        "{recs:#?}"
    );
    let kinds: Vec<&str> = recs
        .iter()
        .map(|r| match &r.cmd {
            Command::Actor(_) => "actor",
            Command::Line(_) => "line",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["actor", "actor", "line", "actor", "actor", "line"]);
    let authored: Vec<Option<&str>> = recs[3..5]
        .iter()
        .map(|r| r.cmd.authored().map(|(_, text)| text))
        .collect();
    assert_eq!(authored, [Some("::clear"), None]);
    assert!(state.on_stage.is_empty(), "{state:#?}");
    // Nobody on stage: `::clear` emits nothing at all.
    let (recs, _) = walk("::clear\n@narrator: Nothing.");
    assert!(
        recs.iter().all(|r| !matches!(r.cmd, Command::Actor(_))),
        "{recs:#?}"
    );
}

#[test]
fn join_unions_dirty_over_characters_present_in_every_arm() {
    let sprite = |pose: Option<&str>| SpriteState {
        anchor: Some("center".to_string()),
        pose: pose.map(str::to_string),
        emotion: Some("neutral".to_string()),
        ..SpriteState::default()
    };
    // Same SpriteState in every arm => carried; dirty in ANY arm => dirty.
    let mut a = StageState::default();
    a.on_stage.insert("marina".into(), sprite(None));
    a.dirty.insert("marina".into());
    let mut b = StageState::default();
    b.on_stage.insert("marina".into(), sprite(None));
    // #222: a char on stage in every arm with differing SpriteState is
    // carried with an unknown sprite, and keeps the dirty flag an arm set,
    // so a later plain line still resets the pose.
    a.on_stage.insert("kenshi".into(), sprite(Some("poseLean")));
    a.dirty.insert("kenshi".into());
    b.on_stage.insert("kenshi".into(), sprite(None));
    // On stage in one arm only: maybe on stage, never dirty.
    a.on_stage.insert("pell".into(), sprite(None));
    a.dirty.insert("pell".into());

    let joined = StageState::join(&StageState::default(), vec![a, b]);
    assert!(joined.on_stage.contains_key("marina"));
    assert!(joined.dirty.contains("marina"));
    assert!(joined.on_stage["kenshi"].unknown);
    assert!(joined.dirty.contains("kenshi"));
    assert!(!joined.on_stage.contains_key("pell"));
    assert!(joined.maybe_on_stage.contains("pell"));
    assert!(!joined.dirty.contains("pell"));
}

/// #222: on stage on every route with a differing emotion, a plain line
/// after the join still resets the pose (v0.51.0: none, the join dropped
/// her), and an `::actor` there injects like a fresh show (anchor), as on
/// v0.51.0.
#[test]
fn a_character_on_every_route_with_differing_emotions_keeps_her_pose_reset() {
    let body = r#"::actor{character="marina"}
@marina{emotion="surprised"}: Morning.
<branch id="fork">
  <choice id="a" text="A">
    @marina{emotion="delighted"}: Nice.
  </choice>
  <choice id="b" text="B">
    @narrator: Quiet.
  </choice>
</branch>
@marina: Bye.
::actor{character="marina"}"#;
    let (recs, _) = walk(body);
    let by: Vec<&str> = recs
        .iter()
        .filter_map(|r| match &r.cmd {
            Command::Actor(s) => s.stamp.provenance.as_ref().map(|p| p.by.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        by,
        [
            "auto-anchor-on-show",
            "entry-emotion-lookahead",
            "auto-pose-reset",
            "auto-anchor-on-show"
        ],
        "{recs:#?}"
    );
}

/// IR 0.10.0 (#36, D-AE): the human-readable justification serializes as
/// `explanation`. `reason` is `end.reason`'s key — an opaque author token a
/// host dispatches on — and the two share no contract.
#[test]
fn provenance_serializes_explanation_not_reason() {
    let p = lute_check::Provenance {
        by: "auto-pose-reset".into(),
        explanation: "resetting to neutral".into(),
    };
    let v = serde_json::to_value(&p).expect("provenance serializes");
    assert_eq!(
        v["explanation"], "resetting to neutral",
        "the human-readable justification is `explanation` as of IR 0.10.0 (#36, D-AE)"
    );
    assert!(
        v.get("reason").is_none(),
        "`reason` is `end.reason`'s key and must not appear on provenance: {v:#?}"
    );
}
