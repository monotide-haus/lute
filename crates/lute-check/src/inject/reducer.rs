//! The pure per-node reducer, its named injection rules and the commands they emit.

use std::collections::BTreeMap;

use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_syntax::ast::{Attr, AttrValue, Directive, Line, Node};

use super::diagnostics::{Staged, exit_inert_diag, missing_anchor_domain_diag, stage_absent_diag};
#[cfg(doc)]
use crate::inject::W_EXIT_INERT;
use crate::inject::{
    Departure, ResolvedRecordField, ResolvedRecordFields, SpriteState, StageKind, StageState,
    classify_node,
};

/// Provenance stamp on every injected command (arch doc §5): *which* named rule
/// inserted it and *why*. Surfaced in the resolved/injection view so injection
/// is visible, not silent magic.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Provenance {
    /// The named rule responsible (e.g. `"auto-anchor-on-show"`).
    pub by: String,
    /// Human-readable justification, surfaced in the LSP injection view.
    /// Named `explanation`, not `reason`: `end.reason` is an opaque author
    /// token a host dispatches on, and these two share no contract (#36, D-AE).
    pub explanation: String,
}

/// The concrete implicit command a rule injects.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum InjectKind {
    /// Position a freshly shown character at `anchor`.
    Anchor { character: String, anchor: String },
    /// Reset a dirty character's pose to neutral before a plain line.
    PosReset { character: String },
    /// Pre-load a character's entrance sprite at the emotion seen ahead.
    SpriteLoad { character: String, emotion: String },
    /// Auto-hide a character left on stage across a scene change.
    Hide { character: String },
}

/// One implicit command the resolver inserted, with its provenance.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct InjectedCommand {
    pub kind: InjectKind,
    pub provenance: Provenance,
}

/// Pure reducer core (arch doc §2): fold one `node` through the `state`, using
/// `lookahead` (the following sibling nodes) for entry-emotion resolution, and
/// return the next state + the commands injected for this node.
///
/// Deterministic and side-effect-free: same `(state, node, lookahead, domains)`
/// ⇒ same `(state', emit)`. The named rules run in the arch doc's order per node
/// kind. Nested nodes (`<branch>`/`<match>`/`<timeline>` bodies) are walked by
/// the caller (T4.9); this reducer resolves one flat node at a time.
///
/// `domains` is the resolved vocabulary (dsl 0.9.0 D-D): the member-level facts
/// this reducer needs — the `anchor` domain's `default:` and the `action`
/// domain's `exits:` — are DECLARED there, never compiled in.
///
/// Core-only compatibility wrapper used by reducer unit tests and callers that
/// have no capability snapshot. Pipeline/compiler callers use
/// [`lower_node_with_snapshot`] so plugin record lowerings are visible.
pub fn lower_node(
    state: StageState,
    node: &Node,
    lookahead: &[Node],
    domains: &BTreeMap<String, Domain>,
) -> (StageState, Vec<InjectedCommand>) {
    lower_node_with_snapshot(
        state,
        node,
        lookahead,
        domains,
        &CapabilitySnapshot::default(),
    )
}

/// Pure reducer step with the resolved capability snapshot used to classify
/// declarative plugin directives by their lowered record kind and fields.
pub fn lower_node_with_snapshot(
    mut state: StageState,
    node: &Node,
    lookahead: &[Node],
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
) -> (StageState, Vec<InjectedCommand>) {
    let mut emit = Vec::new();
    match classify_node(node, snapshot) {
        StageKind::Actor { fields, core } => lower_actor(
            &mut state,
            node_directive(node),
            &fields,
            core,
            lookahead,
            &mut emit,
            domains,
        ),
        StageKind::Bg { fields, .. } => {
            stage_bookkeeping_bg(&mut state, node_directive(node), &fields, &mut emit);
        }
        StageKind::Clear => stage_clear(&mut state, node_directive(node), &mut emit),
        StageKind::Music { fields, .. } => {
            state.music = field_str(&fields, "mood").or_else(|| field_str(&fields, "playback"));
        }
        StageKind::Other => {
            if let Node::Line(line) = node {
                lower_line(&mut state, line, lookahead, &mut emit, domains, snapshot);
            }
        }
    }
    (state, emit)
}

fn node_directive(node: &Node) -> &Directive {
    match node {
        Node::Directive(directive) => directive,
        _ => unreachable!("stage classification only returns directive kinds"),
    }
}

fn field_str(fields: &ResolvedRecordFields, key: &str) -> Option<String> {
    fields
        .get(key)
        .and_then(ResolvedRecordField::as_str)
        .map(str::to_owned)
}

fn field_bool(fields: &ResolvedRecordFields, key: &str) -> Option<bool> {
    fields.get(key).and_then(ResolvedRecordField::as_bool)
}

/// Lower an `::actor` directive — the character entrance / exit / pose node.
/// Runs the show rules in arch-doc order: `auto-anchor-on-show`, then
/// `entry-emotion-lookahead`, then `stage-bookkeeping`. An authored `emotion`
/// updates the stage emotion like a line's (dsl 0.37.0 §5.1) and makes the
/// entrance lookahead unnecessary.
fn lower_actor(
    state: &mut StageState,
    d: &Directive,
    fields: &ResolvedRecordFields,
    core: bool,
    lookahead: &[Node],
    emit: &mut Vec<InjectedCommand>,
    domains: &BTreeMap<String, Domain>,
) {
    let Some(character) = field_str(fields, "character") else {
        return;
    };
    let action = field_str(fields, "action");
    let authored_emotion = field_str(fields, "emotion");
    let is_exit = if core {
        action
            .as_deref()
            .is_some_and(|a| is_declared_exit(a, domains))
    } else {
        field_bool(fields, "exit") == Some(true)
    };

    // Exit: the `actor` record IS the hide command — bookkeeping just frees the slot.
    if is_exit {
        if let Some(how) = state.exited.get(&character).cloned() {
            state
                .diags
                .push(stage_absent_diag(&character, how, Staged::Exit, d.span));
        }
        state.on_stage.remove(&character);
        state.maybe_on_stage.remove(&character);
        state.dirty.remove(&character);
        state
            .exited
            .insert(character, Departure::Exit { line: d.span.line });
        return;
    }

    // Already on stage ⇒ reposition / pose change, not a fresh show — unless
    // the routes here disagree on the sprite (#222): then the `::actor`
    // injects what a fresh show does, and settles the sprite.
    if state.on_stage.get(&character).is_some_and(|sp| !sp.unknown) {
        let mut mark_dirty = false;
        if let Some(sp) = state.on_stage.get_mut(&character) {
            if let Some(a) = field_str(fields, "anchor") {
                sp.anchor = Some(a);
            }
            if let Some(p) = &action {
                sp.pose = Some(p.clone());
                mark_dirty = true;
            }
            if let Some(e) = &authored_emotion {
                sp.emotion = Some(e.clone());
                mark_dirty = true;
            }
        }
        if mark_dirty {
            state.dirty.insert(character);
        }
        return;
    }

    auto_anchor_on_show(
        state,
        d,
        &character,
        field_str(fields, "anchor"),
        emit,
        domains,
    );
    let emotion = match authored_emotion {
        Some(e) => Some(e),
        None => entry_emotion_lookahead(&character, lookahead, emit),
    };
    stage_bookkeeping_show(
        state,
        &character,
        field_str(fields, "anchor"),
        emotion,
        domains,
    );
}

/// Rule `auto-anchor-on-show`: a character shown with **no** explicit anchor
/// gets an injected anchor command, at the `anchor` domain's DECLARED
/// `default:`. An anchor the author DID write is honoured verbatim and nothing
/// is injected.
///
/// 0.10.0 §12.3 (**D-U**) removed `W-INJECT-CONFLICT` from the explicit arm.
/// Injection happens only in the no-attribute arm below, so "the author wrote
/// X and the rule would have injected Y ≠ X" cannot arise; the code's only
/// emission condition was the author writing a value EQUAL to the default —
/// agreement, never a conflict. `--deny-warnings` in CI could not express
/// "centre, on purpose" (`0.6.1 §6` refuses an `--allow`, and that refusal is
/// untouched), so the code was removed rather than narrowed.
///
/// **The information is dropped, not migrated** (**D-AA**). This was the only
/// record anywhere in the toolchain that an author wrote what a rule would have
/// injected. There is no `injected: false` provenance entry and none is built:
/// `lute-compile`'s `inject_cmd` turns every `InjectedCommand` into a `sprite`
/// record, so one would plant a spurious anchor command in the artifact beside
/// the author's own.
///
/// The no-attribute arm makes the `anchor` domain an **implicit dependency of
/// the `::actor` itself**, and therefore a CHECKED one: see
/// [`missing_anchor_domain_diag`].
fn auto_anchor_on_show(
    state: &mut StageState,
    d: &Directive,
    character: &str,
    anchor: Option<String>,
    emit: &mut Vec<InjectedCommand>,
    domains: &BTreeMap<String, Domain>,
) {
    // A resolved authored anchor (including a plugin field binding) is honored.
    if anchor.is_some() {
        return;
    }
    match default_anchor(domains) {
        Some(default) => emit.push(InjectedCommand {
            kind: InjectKind::Anchor {
                character: character.to_string(),
                anchor: default.to_string(),
            },
            provenance: Provenance {
                by: "auto-anchor-on-show".to_string(),
                explanation: format!(
                    "`{character}` shown without an explicit anchor; defaulting to `{default}`"
                ),
            },
        }),
        // No `anchor` domain at all: the implicit read has nothing to read,
        // and nobody else will say so (see `missing_anchor_domain_diag`).
        None if !domains.contains_key("anchor") => state
            .diags
            .push(missing_anchor_domain_diag(character, d.span, domains)),
        // DECLARED but with no `default:` — already `E-ENUM-MISSING-SEMANTICS`
        // at the declaration (dsl 0.9.0 D-D makes `default:` mandatory for
        // the `anchor` slot), so this arm stays silent instead of piling a
        // second diagnostic onto one mistake.
        None => {}
    }
}

/// Rule `entry-emotion-lookahead`: on a character's entrance, scan the lookahead
/// slice for that character's first spoken line carrying an `emotion` attr and
/// pre-load the sprite at that emotion, so the entrance renders correctly.
/// Returns the emotion so bookkeeping can seed the sprite state.
fn entry_emotion_lookahead(
    character: &str,
    lookahead: &[Node],
    emit: &mut Vec<InjectedCommand>,
) -> Option<String> {
    let emotion = first_emotion_for(character, lookahead)?;
    emit.push(InjectedCommand {
        kind: InjectKind::SpriteLoad {
            character: character.to_string(),
            emotion: emotion.clone(),
        },
        provenance: Provenance {
            by: "entry-emotion-lookahead".to_string(),
            explanation: format!(
                "pre-loading `{character}`'s first emotion `{emotion}` seen ahead of the entrance"
            ),
        },
    });
    Some(emotion)
}

/// Rule `auto-pose-reset`: a character marked `dirty` (pose changed) who speaks a
/// plain, non-stateful `:line` (no pose/emotion/variant override) gets an
/// injected `posReset` first, restoring the neutral pose; the dirty flag clears.
/// A stateful line instead applies its own sprite state and (re)marks dirty.
///
/// dsl 0.10.0 §11.2 (**D-X**): also the site of [`W_EXIT_INERT`]. The resolved
/// `action` domain is demonstrably in hand here — `content_line.rs` already
/// enumerates its members on this exact attribute for `E-BAD-ENUM` — and the
/// reducer already consults `exits:` one construct away, in [`lower_actor`]. The
/// missing piece was only ever a lookup.
fn lower_line(
    state: &mut StageState,
    line: &Line,
    lookahead: &[Node],
    emit: &mut Vec<InjectedCommand>,
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
) {
    let speaker = &line.speaker;
    let stateful = line_is_stateful(line);

    // §11.2: a content-line `action=` naming a declared exit member. The
    // attribute IS honoured as an action — the sprite's pose changes below —
    // and it does NOT remove the character from the stage; the artifact gets no
    // `exit` record. That gap is the whole finding. Silent when the author
    // already wrote the two-event form, which is remedy 1 (see
    // [`exit_is_written_next`]).
    if let Some(a) = line.attrs.iter().find(|a| a.key == "action")
        && let Some(action) = attr_value_str(&a.value)
        && is_declared_exit(&action, domains)
        && !exit_is_written_next(speaker, lookahead, domains, snapshot)
    {
        state
            .diags
            .push(exit_inert_diag(speaker, &action, a.value_span));
    }

    // §11.2 position 1 (**D-X**): a spoken line whose speaker was taken off
    // stage earlier in the walk — a declared exit or a `::bg` auto-hide
    // (dsl 0.22.0 §12) — with no intervening show.
    if let Some(how) = state.exited.get(speaker).cloned() {
        state
            .diags
            .push(stage_absent_diag(speaker, how, Staged::Line, line.span));
    }

    if !stateful && state.dirty.contains(speaker) && state.on_stage.contains_key(speaker) {
        emit.push(InjectedCommand {
            kind: InjectKind::PosReset {
                character: speaker.clone(),
            },
            provenance: Provenance {
                by: "auto-pose-reset".to_string(),
                explanation: format!(
                    "`{speaker}` had a dirty pose before a plain line; resetting to neutral"
                ),
            },
        });
        state.dirty.remove(speaker);
        if let Some(sp) = state.on_stage.get_mut(speaker) {
            sp.pose = None;
        }
    }

    if stateful {
        stage_bookkeeping_line(state, line);
    }
}

/// Rule `stage-bookkeeping` (scene-change arm): a `::bg` is a scene change, so
/// auto-hide every sprite left on stage — the one implicit command this rule
/// emits — then clear the stage and record the new background. An auto-hidden
/// character is recorded as exited (dsl 0.22.0 §12), so a later line by them
/// without a re-show is `W-STAGE-ABSENT` like one after a declared exit. A
/// character on stage on only SOME path here is hidden too (seven F7, dsl
/// 0.23.1): on the paths where they are, their sprite must not survive the cut.
fn stage_bookkeeping_bg(
    state: &mut StageState,
    d: &Directive,
    fields: &ResolvedRecordFields,
    emit: &mut Vec<InjectedCommand>,
) {
    hide_everyone(
        state,
        Departure::SceneChange {
            line: d.span.line,
            tag: d.tag.clone(),
        },
        "stage-bookkeeping",
        |character, some_paths| {
            if some_paths {
                format!(
                    "auto-hiding `{character}`, on stage on some paths to here, across a scene \
                     change"
                )
            } else {
                format!("auto-hiding `{character}` left on stage across a scene change")
            }
        },
        emit,
    );
    state.bg = field_str(fields, "location").or_else(|| field_str(fields, "assetId"));
}

/// Rule `stage-clear` (dsl 0.24.0 §4): `::clear` takes every character on
/// stage off it — exactly the `::bg` auto-hide without the scene change (the
/// background and music stay). Each character leaves as a `Hide`, the same
/// per-character exit record, and is recorded as exited, so a later line by
/// them without a re-show is `W-STAGE-ABSENT` naming the `::clear`. A
/// character on stage on only SOME path here leaves too, as at a `::bg`. An
/// empty stage emits nothing and says nothing: there is nobody to take off.
fn stage_clear(state: &mut StageState, d: &Directive, emit: &mut Vec<InjectedCommand>) {
    hide_everyone(
        state,
        Departure::Clear { line: d.span.line },
        "stage-clear",
        |character, some_paths| {
            if some_paths {
                format!("`::clear` takes `{character}`, on stage on some paths to here, off stage")
            } else {
                format!("`::clear` takes `{character}` off stage")
            }
        },
        emit,
    );
}

/// Take every character on stage off it — those provably on stage, then those
/// on stage on only some path here — as one `Hide` each, stamped `by` and
/// explained by `explain(character, on_some_paths_only)`, and record each as
/// exited `how`. A departure an earlier node already recorded on some path
/// stays the named cause. Shared by the `::bg` auto-hide and `::clear`.
fn hide_everyone(
    state: &mut StageState,
    how: Departure,
    by: &str,
    explain: impl Fn(&str, bool) -> String,
    emit: &mut Vec<InjectedCommand>,
) {
    let maybe = std::mem::take(&mut state.maybe_on_stage);
    let present = std::mem::take(&mut state.on_stage).into_keys();
    for (character, some_paths) in present
        .map(|c| (c, false))
        .chain(maybe.into_iter().map(|c| (c, true)))
    {
        emit.push(InjectedCommand {
            kind: InjectKind::Hide {
                character: character.clone(),
            },
            provenance: Provenance {
                by: by.to_string(),
                explanation: explain(&character, some_paths),
            },
        });
        state.exited.entry(character).or_insert_with(|| how.clone());
    }
    state.dirty.clear();
}

/// Rule `stage-bookkeeping` (show arm): record the entering character on stage
/// with its resolved anchor (explicit, else the `anchor` domain's declared
/// `default:`, else none) and looked-ahead emotion. Pure state update — the
fn stage_bookkeeping_show(
    state: &mut StageState,
    character: &str,
    anchor: Option<String>,
    emotion: Option<String>,
    domains: &BTreeMap<String, Domain>,
) {
    let anchor = anchor.or_else(|| default_anchor(domains).map(str::to_string));
    // A re-show ends the absence §11.2 warns about.
    state.exited.remove(character);
    state.maybe_on_stage.remove(character);
    state.on_stage.insert(
        character.to_string(),
        SpriteState {
            anchor,
            pose: None,
            emotion,
            unknown: false,
        },
    );
}

/// Rule `stage-bookkeeping` (line arm): a stateful line updates the speaker's
/// sprite (emotion/pose) and marks them dirty, so a later plain line triggers
/// `auto-pose-reset`.
fn stage_bookkeeping_line(state: &mut StageState, line: &Line) {
    if let Some(sp) = state.on_stage.get_mut(&line.speaker) {
        if let Some(e) = attr_str(&line.attrs, "emotion") {
            sp.emotion = Some(e);
        }
        if let Some(p) = attr_str(&line.attrs, "action") {
            sp.pose = Some(p);
        }
    }
    state.dirty.insert(line.speaker.clone());
}

/// A line is *stateful* when it carries any sprite-affecting attribute; such a
/// line changes the sprite (so it won't trigger a reset) and marks the speaker
/// dirty.
fn line_is_stateful(line: &Line) -> bool {
    line.attrs.iter().any(|a| {
        matches!(
            a.key.as_str(),
            "emotion" | "variant" | "action" | "dialogMotion"
        )
    })
}

/// The `anchor` domain's declared default, `None` when the project declares no
/// `anchor` vocabulary at all or declares it without a `default:` (dsl 0.9.0
/// D-D). Two very different shapes, so callers must distinguish them: the
/// second is already `E-ENUM-MISSING-SEMANTICS` at the declaration, the first is
/// diagnosed only where the read happens (see [`missing_anchor_domain_diag`]).
fn default_anchor(domains: &BTreeMap<String, Domain>) -> Option<&str> {
    domains.get("anchor")?.default.as_deref()
}

/// Whether `action` is a declared exit member of the resolved `action` domain
/// (dsl 0.9.0 D-D) — replaces the `fadeOut*`/`exit*`/`hide` prefix heuristic
/// that this crate and `lute-compile` each carried a hand-synced copy of.
/// Named for what it now asks (a lookup in declared data), not for the rule it
/// replaced.
///
/// `pub` so `lute-compile`'s lowerer asks the SAME function instead of
/// re-spelling the lookup: the point of moving this fact into the manifest is
/// that exactly one place reads it.
pub fn is_declared_exit(action: &str, domains: &BTreeMap<String, Domain>) -> bool {
    domains
        .get("action")
        .is_some_and(|d| d.exits.iter().any(|e| e == action))
}

/// First `emotion` attr on a spoken line by `character` in the lookahead slice.
fn first_emotion_for(character: &str, lookahead: &[Node]) -> Option<String> {
    lookahead.iter().find_map(|n| match n {
        Node::Line(l) if l.speaker == character => attr_str(&l.attrs, "emotion"),
        _ => None,
    })
}

/// Literal string value of an attribute by key (`@ref` → its raw CEL text).
pub(crate) fn attr_str(attrs: &[Attr], key: &str) -> Option<String> {
    attrs
        .iter()
        .find(|a| a.key == key)
        .and_then(|a| attr_value_str(&a.value))
}

/// Literal string of an [`AttrValue`]; a bare-`true` ident has no string form.
fn attr_value_str(value: &AttrValue) -> Option<String> {
    match value {
        AttrValue::Str(s) => Some(s.clone()),
        AttrValue::Ref(slot) => Some(slot.raw.clone()),
        AttrValue::BoolTrue => None,
    }
}

/// Whether the **two-event form** is written for `speaker` at this point:
/// scanning forward, the first node that concerns that character's stage
/// presence is an `::actor` whose `action` is a declared exit member.
///
/// This lookahead is not an optimisation. Spec §11.2 remedy 1 (**D-AD**) says
/// in as many words that writing the departure where it happens *discharges*
/// [`W_EXIT_INERT`] — so without this the message would name a remedy that does
/// not work, which is the exact defect §12.3 removes a code for. Anything else
/// the character does first (speaking again, being re-posed, or a `::bg` scene
/// change / `::clear` that takes the whole stage off) means the later exit is
/// not this line's departure, and the value on this line really is a pose.
fn exit_is_written_next(
    speaker: &str,
    lookahead: &[Node],
    domains: &BTreeMap<String, Domain>,
    snapshot: &CapabilitySnapshot,
) -> bool {
    for node in lookahead {
        match classify_node(node, snapshot) {
            StageKind::Clear | StageKind::Bg { .. } => return false,
            StageKind::Actor { fields, core } => {
                if field_str(&fields, "character").as_deref() == Some(speaker) {
                    return if core {
                        field_str(&fields, "action").is_some_and(|a| is_declared_exit(&a, domains))
                    } else {
                        field_bool(&fields, "exit") == Some(true)
                    };
                }
            }
            _ => {
                if let Node::Line(line) = node
                    && line.speaker == speaker
                {
                    return false;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inject::staged;
    use lute_core_span::{Layer, Severity, Span};
    use lute_manifest::schema::Lowering;

    fn span() -> Span {
        Span {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        }
    }

    fn attr(key: &str, val: &str) -> Attr {
        Attr {
            key: key.to_string(),
            value: AttrValue::Str(val.to_string()),
            value_span: span(),
            span: span(),
        }
    }

    fn auto(attrs: Vec<Attr>) -> Node {
        Node::Directive(Directive {
            tag: lute_manifest::core::ACTOR_DIRECTIVE.to_string(),
            attrs,
            when: None,
            span: span(),
        })
    }

    fn line(speaker: &str, attrs: Vec<Attr>) -> Node {
        Node::Line(Line {
            speaker: speaker.to_string(),
            attrs,
            when: None,
            text: "…".to_string(),
            text_span: span(),
            interps: Vec::new(),
            inline: Vec::new(),
            span: span(),
        })
    }

    // --- brief helpers ---
    fn show_marina_no_anchor() -> Node {
        auto(vec![attr("character", "marina")])
    }
    fn line_marina() -> Node {
        line("marina", vec![])
    }

    // --- rule 1: auto-anchor-on-show (brief) ---
    #[test]
    fn show_without_anchor_injects_anchor_with_provenance() {
        let doms = anchor_domain("center");
        let st = StageState::default();
        let (st2, injected) = lower_node(st, &show_marina_no_anchor(), &[], &doms);
        assert!(
            injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        assert!(
            injected.iter().any(
                |c| matches!(&c.kind, InjectKind::Anchor { anchor, .. } if anchor == "center")
            )
        );
        assert!(st2.on_stage.contains_key("marina"));
    }

    // --- rule 2: auto-pose-reset (brief) ---
    #[test]
    fn dirty_pose_before_nonstateful_line_injects_posreset() {
        let mut st = StageState::default();
        st.dirty.insert("marina".into());
        st.on_stage.insert("marina".into(), SpriteState::default());
        let (st2, injected) = lower_node(st, &line_marina(), &[], &anchor_domain("center"));
        assert!(
            injected
                .iter()
                .any(|c| c.provenance.by == "auto-pose-reset")
        );
        assert!(!st2.dirty.contains("marina"), "dirty flag should clear");
    }

    #[test]
    fn stateful_line_does_not_pose_reset_and_marks_dirty() {
        let mut st = StageState::default();
        st.on_stage.insert("marina".into(), SpriteState::default());
        let (st2, injected) = lower_node(
            st,
            &line("marina", vec![attr("emotion", "delighted")]),
            &[],
            &anchor_domain("center"),
        );
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-pose-reset")
        );
        assert!(st2.dirty.contains("marina"), "a stateful line marks dirty");
        assert_eq!(st2.on_stage["marina"].emotion.as_deref(), Some("delighted"));
    }

    /// `pose` is not a content-line attribute (`lute_manifest::core::
    /// LINE_ATTRS`), so `@x{pose="…"}` is E-UNKNOWN-ATTR and the reducer could
    /// never observe one. The reads were unreachable; this pins that the
    /// stateful set is exactly the four real sprite-affecting slots.
    #[test]
    fn stateful_set_has_no_unreachable_attrs() {
        // `line()` yields a `Node`; `line_is_stateful` takes the inner `Line`.
        let spoken = |attrs: Vec<Attr>| match line("marina", attrs) {
            Node::Line(l) => l,
            other => panic!("expected a Line, got {other:?}"),
        };
        for key in ["emotion", "variant", "action", "dialogMotion"] {
            assert!(
                line_is_stateful(&spoken(vec![attr(key, "x")])),
                "`{key}` must mark a line stateful"
            );
        }
        assert!(!line_is_stateful(&spoken(vec![attr("pose", "x")])));
    }

    // --- rule 3: entry-emotion-lookahead ---
    #[test]
    fn entry_emotion_lookahead_preloads_first_emotion() {
        let st = StageState::default();
        let look = [line("marina", vec![attr("emotion", "delighted")])];
        let (st2, injected) = lower_node(
            st,
            &show_marina_no_anchor(),
            &look,
            &anchor_domain("center"),
        );
        let load = injected
            .iter()
            .find(|c| c.provenance.by == "entry-emotion-lookahead")
            .expect("expected an emotion pre-load");
        assert!(
            matches!(&load.kind, InjectKind::SpriteLoad { emotion, .. } if emotion == "delighted")
        );
        assert_eq!(st2.on_stage["marina"].emotion.as_deref(), Some("delighted"));
    }

    // --- rule 4: stage-bookkeeping ---
    #[test]
    fn stage_bookkeeping_autohides_on_scene_change() {
        let mut st = StageState::default();
        st.on_stage.insert("marina".into(), SpriteState::default());
        st.dirty.insert("marina".into());
        let bg = Node::Directive(Directive {
            tag: "bg".to_string(),
            attrs: vec![attr("location", "cafe")],
            when: None,
            span: span(),
        });
        let (st2, injected) = lower_node(st, &bg, &[], &anchor_domain("center"));
        assert!(
            injected
                .iter()
                .any(|c| c.provenance.by == "stage-bookkeeping"
                    && matches!(c.kind, InjectKind::Hide { .. }))
        );
        assert!(st2.on_stage.is_empty(), "scene change clears the stage");
        assert!(st2.dirty.is_empty());
        assert_eq!(st2.bg.as_deref(), Some("cafe"));
    }

    // --- 0.10.0 §12.3 (D-U): an explicit anchor equal to the declared default
    // is SILENT. `auto-anchor-on-show` injects only in the no-attribute arm, so
    // "author wrote X, rule would inject Y ≠ X" cannot arise; the only shape the
    // removed `W-INJECT-CONFLICT` fired on was agreement. ---
    #[test]
    fn explicit_default_anchor_is_silent() {
        let doms = anchor_domain("center");
        let st = StageState::default();
        let show = auto(vec![attr("character", "marina"), attr("anchor", "center")]);
        let (st2, emitted) = lower_node(st, &show, &[], &doms);
        assert!(
            !emitted
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show"),
            "an explicit anchor injects nothing; got {emitted:?}"
        );
        assert!(
            st2.diags.is_empty(),
            "an explicit anchor equal to the declared default is silent as of 0.10.0 \
             §12.3 (D-U); got {:?}",
            st2.diags.iter().map(|d| &d.code).collect::<Vec<_>>()
        );
        assert_eq!(
            st2.on_stage.get("marina").and_then(|s| s.anchor.as_deref()),
            Some("center"),
            "the character is still staged, at the author's anchor"
        );
    }

    #[test]
    fn explicit_override_anchor_is_silent() {
        // A *different* explicit anchor is a deliberate override: no injection,
        // no conflict.
        let st = StageState::default();
        let show = auto(vec![attr("character", "marina"), attr("anchor", "left")]);
        let (st2, injected) = lower_node(st, &show, &[], &anchor_domain("center"));
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        assert!(st2.diags.is_empty());
        assert_eq!(st2.on_stage["marina"].anchor.as_deref(), Some("left"));
    }

    #[test]
    fn exit_action_frees_the_stage_slot() {
        let mut st = StageState::default();
        st.on_stage.insert("marina".into(), SpriteState::default());
        st.dirty.insert("marina".into());
        let exit = auto(vec![
            attr("character", "marina"),
            attr("action", "fadeOutDown"),
        ]);
        // The shipped test vocabulary declares `fadeOutDown` an exit, which is
        // what this test always meant by it.
        let (st2, injected) = lower_node(st, &exit, &[], &lute_test_vocab::test_domains());
        assert!(injected.is_empty(), "the ::actor is itself the hide");
        assert!(!st2.on_stage.contains_key("marina"));
        assert!(!st2.dirty.contains("marina"));
    }

    #[test]
    fn reducer_is_pure_same_inputs_same_outputs() {
        let build = || {
            let mut st = StageState::default();
            st.on_stage.insert("marina".into(), SpriteState::default());
            st.dirty.insert("marina".into());
            st
        };
        let look = [line("marina", vec![attr("emotion", "sad")])];
        let doms = anchor_domain("center");
        let (a_st, a_em) = lower_node(build(), &show_marina_no_anchor(), &look, &doms);
        let (b_st, b_em) = lower_node(build(), &show_marina_no_anchor(), &look, &doms);
        assert_eq!(a_em, b_em);
        assert_eq!(a_st.on_stage, b_st.on_stage);
        assert_eq!(a_st.dirty, b_st.dirty);
    }

    /// dsl 0.9.0 D-E: `exits:` must reproduce the deleted prefix heuristic's
    /// verdict on every member the shipped fixtures use, so the replacement is
    /// proven equivalent rather than assumed. Kept after deletion as the
    /// regression pin: the literal list below IS the old heuristic.
    #[test]
    fn declared_exits_match_the_former_heuristic() {
        fn former_heuristic(action: &str) -> bool {
            action.starts_with("fadeOut") || action.starts_with("exit") || action == "hide"
        }
        let members = [
            "fadeInUp",
            "fadeInSlow",
            "slideInLeft",
            "walkIn",
            "idle",
            "wave",
            "sway",
            "lean",
            "poseTurn",
            "poseLean",
            "fadeOut",
            "fadeOutDown",
            "fadeOutSlow",
            "hide",
        ];
        let declared_exits = ["fadeOut", "fadeOutDown", "fadeOutSlow", "hide"];
        for m in members {
            assert_eq!(
                declared_exits.contains(&m),
                former_heuristic(m),
                "`{m}`: declared exits disagree with the former heuristic"
            );
        }
        // The `exit*` arm of the heuristic matched nothing repo-wide, so no
        // `exit*` member exists to reproduce.
        assert!(!members.iter().any(|m| m.starts_with("exit")));
        // The literals above are the HISTORICAL rule, so they stay literal; tie
        // them to the vocabulary the fixtures actually declare, or the pin would
        // only compare a copy against itself.
        let action = &lute_test_vocab::test_domains()["action"];
        assert_eq!(action.members, members.map(str::to_string).to_vec());
        assert_eq!(action.exits, declared_exits.map(str::to_string).to_vec());
    }

    fn anchor_domain(default: &str) -> BTreeMap<String, Domain> {
        let mut d = BTreeMap::new();
        d.insert(
            "anchor".to_string(),
            Domain {
                members: vec!["left".into(), "middle".into(), "right".into()],
                open: false,
                default: Some(default.to_string()),
                exits: Vec::new(),
                stops: Vec::new(),
                labels: BTreeMap::new(),
            },
        );
        d.insert(
            "action".to_string(),
            Domain {
                members: vec!["vanish".into(), "arrive".into()],
                open: false,
                default: None,
                exits: vec!["vanish".into()],
                stops: Vec::new(),
                labels: BTreeMap::new(),
            },
        );
        d
    }

    /// The injected anchor is the DECLARED default, not a compiled-in `center`.
    #[test]
    fn injected_anchor_comes_from_the_domain() {
        let doms = anchor_domain("middle");
        let (st, injected) =
            lower_node(StageState::default(), &show_marina_no_anchor(), &[], &doms);
        assert!(
            injected.iter().any(
                |c| matches!(&c.kind, InjectKind::Anchor { anchor, .. } if anchor == "middle")
            )
        );
        assert_eq!(st.on_stage["marina"].anchor.as_deref(), Some("middle"));
    }

    /// Exit detection follows `exits:`, so a vocabulary that does not use the
    /// `fadeOut*` convention still works.
    #[test]
    fn exit_follows_declared_exits() {
        let doms = anchor_domain("middle");
        let mut st = StageState::default();
        st.on_stage.insert("marina".into(), SpriteState::default());
        let exit = auto(vec![attr("character", "marina"), attr("action", "vanish")]);
        let (st2, _) = lower_node(st, &exit, &[], &doms);
        assert!(!st2.on_stage.contains_key("marina"), "`vanish` must exit");
    }

    /// A DECLARED `anchor` that supplies no `default:` injects nothing: that
    /// shape is already `E-ENUM-MISSING-SEMANTICS` at the declaration (dsl
    /// 0.9.0 D-D makes `default:` mandatory for the `anchor` slot), so the
    /// reducer stays silent rather than reporting it a second time.
    #[test]
    fn declared_anchor_without_a_default_injects_nothing() {
        let mut doms = BTreeMap::new();
        doms.insert(
            "anchor".to_string(),
            Domain {
                members: vec!["left".into()],
                open: false,
                default: None,
                exits: Vec::new(),
                stops: Vec::new(),
                labels: BTreeMap::new(),
            },
        );
        let (st, injected) =
            lower_node(StageState::default(), &show_marina_no_anchor(), &[], &doms);
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        assert!(st.diags.is_empty(), "got {:?}", st.diags);
        assert_eq!(st.on_stage["marina"].anchor, None);
    }

    // --- the IMPLICIT `anchor` domain read (dsl 0.9.0 D-D) -------------------

    /// `action` declared in the 0.9.0 long form with `anchor` NOT declared —
    /// the project shape that silently dropped 0.8.0's default anchor.
    fn action_only_domain() -> BTreeMap<String, Domain> {
        let mut d = anchor_domain("center");
        d.remove("anchor");
        d
    }

    /// An `::actor` with no `anchor` attr READS the `anchor` domain's `default:`,
    /// so the domain is a dependency of the DIRECTIVE. Nothing authored the
    /// domain name, and directive validation walks AUTHORED attrs only — so
    /// unless the reducer reports it, 0.8.0's default-anchor command simply
    /// vanishes with zero diagnostics.
    #[test]
    fn implicit_anchor_read_without_a_declared_domain_errors() {
        let (st, injected) = lower_node(
            StageState::default(),
            &show_marina_no_anchor(),
            &[],
            &action_only_domain(),
        );
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        let unknown: Vec<_> = st
            .diags
            .iter()
            .filter(|d| d.code == "E-DOMAIN-UNKNOWN")
            .collect();
        assert_eq!(unknown.len(), 1, "one E-DOMAIN-UNKNOWN, got {:?}", st.diags);
        assert_eq!(unknown[0].severity, Severity::Error);
        assert_eq!(unknown[0].layer, Layer::Staging);
        assert_eq!(st.on_stage["marina"].anchor, None);
    }

    /// The regression guard for the fix: the WORKING path still works. Same
    /// document, `anchor` declared ⇒ the declared default is injected and
    /// nothing is reported.
    #[test]
    fn implicit_anchor_read_with_a_declared_domain_stays_clean() {
        let (st, injected) = lower_node(
            StageState::default(),
            &show_marina_no_anchor(),
            &[],
            &anchor_domain("center"),
        );
        assert!(
            injected.iter().any(
                |c| matches!(&c.kind, InjectKind::Anchor { anchor, .. } if anchor == "center")
            )
        );
        assert!(st.diags.is_empty(), "got {:?}", st.diags);
        assert_eq!(st.on_stage["marina"].anchor.as_deref(), Some("center"));
    }

    /// An EXPLICIT `anchor` with no declared `anchor` domain is the ATTRIBUTE
    /// path's error (`check_domain_member`), never the reducer's. Pinned so the
    /// two paths keep reporting once each and never twice for one `::actor`.
    #[test]
    fn explicit_anchor_without_a_declared_domain_is_the_attributes_error() {
        let show = auto(vec![attr("character", "marina"), attr("anchor", "center")]);
        let (st, injected) = lower_node(StageState::default(), &show, &[], &action_only_domain());
        assert!(
            !injected
                .iter()
                .any(|c| c.provenance.by == "auto-anchor-on-show")
        );
        assert!(
            st.diags.is_empty(),
            "the attribute check owns this one: {:?}",
            st.diags
        );
        assert_eq!(st.on_stage["marina"].anchor.as_deref(), Some("center"));
    }

    // --- 0.10.0 §11.2 (D-X): a declared-exit member in content-line `action=` ---

    fn action_domain_with_exits(exits: &[&str]) -> BTreeMap<String, Domain> {
        let mut m = BTreeMap::new();
        m.insert(
            "action".to_string(),
            Domain {
                members: vec!["brace".into(), "drift".into(), "goUnder".into()],
                open: false,
                default: None,
                exits: exits.iter().map(|s| (*s).to_string()).collect(),
                stops: Vec::new(),
                labels: BTreeMap::new(),
            },
        );
        m
    }

    fn line_with_action(speaker: &str, action: &str) -> Node {
        line(speaker, vec![attr("action", action)])
    }

    /// The attribute is honoured as an action and does NOT remove the character
    /// from the stage. The two-event form is what does.
    #[test]
    fn content_line_exit_action_warns_inert() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let line = line_with_action("vesna", "goUnder");
        let (st2, _emit) = lower_node(staged("vesna"), &line, &[], &doms);
        let d = st2
            .diags
            .iter()
            .find(|d| d.code == "W-EXIT-INERT")
            .unwrap_or_else(|| panic!("expected W-EXIT-INERT; got {:?}", st2.diags));
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.layer, Layer::Staging);
        assert!(
            st2.on_stage.contains_key("vesna"),
            "the attribute is honoured as an ACTION; it does not remove the character"
        );
    }

    /// **D-AD**: the message names BOTH remedies. A warning whose remedy exists
    /// but is undocumented is `W-UNPROVEN-RELATIONAL` again by another route,
    /// and §12.3 removes a code in this same release for exactly that defect.
    #[test]
    fn exit_inert_message_names_both_remedies() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let line = line_with_action("vesna", "goUnder");
        let (st2, _emit) = lower_node(staged("vesna"), &line, &[], &doms);
        let m = &st2
            .diags
            .iter()
            .find(|d| d.code == "W-EXIT-INERT")
            .unwrap()
            .message;
        assert!(
            m.contains("::actor{"),
            "remedy 1, the two-event form, must be written out; got {m}"
        );
        assert!(
            m.contains("exits:"),
            "remedy 2, stop declaring that member an exit, must be named; got {m}"
        );
    }

    /// An ordinary (non-exit) action member on a content line is silent — that
    /// is the overwhelmingly common case and it is not the finding.
    #[test]
    fn content_line_non_exit_action_is_silent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let line = line_with_action("vesna", "brace");
        let (st2, _emit) = lower_node(staged("vesna"), &line, &[], &doms);
        assert!(
            !st2.diags.iter().any(|d| d.code == "W-EXIT-INERT"),
            "`brace` is not in `exits:`; got {:?}",
            st2.diags
        );
    }

    /// A project that declares no `exits:` at all cannot produce this warning.
    #[test]
    fn no_declared_exits_means_no_warning() {
        let doms = action_domain_with_exits(&[]);
        let line = line_with_action("vesna", "goUnder");
        let (st2, _emit) = lower_node(staged("vesna"), &line, &[], &doms);
        assert!(st2.diags.is_empty(), "got {:?}", st2.diags);
    }

    /// **D-AD remedy 1**, which spec §11.2 says *discharges* the warning: keep
    /// the line and follow it with the `::actor` that actually leaves. The
    /// message names this remedy, so the remedy must work.
    #[test]
    fn exit_inert_discharged_by_the_two_event_form() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let look = [auto(vec![
            attr("character", "vesna"),
            attr("action", "goUnder"),
        ])];
        let (st2, _emit) = lower_node(
            staged("vesna"),
            &line_with_action("vesna", "goUnder"),
            &look,
            &doms,
        );
        assert!(
            st2.diags.is_empty(),
            "the two-event form discharges it (§11.2 remedy 1); got {:?}",
            st2.diags
        );
    }

    /// The pose case is still the finding: the character keeps speaking, so the
    /// exit written later is not this line's departure.
    #[test]
    fn exit_inert_still_fires_when_the_speaker_carries_on() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let look = [
            line("vesna", vec![]),
            auto(vec![attr("character", "vesna"), attr("action", "goUnder")]),
        ];
        let (st2, _emit) = lower_node(
            staged("vesna"),
            &line_with_action("vesna", "goUnder"),
            &look,
            &doms,
        );
        assert!(
            st2.diags.iter().any(|d| d.code == "W-EXIT-INERT"),
            "`goUnder` here is a pose, not a departure; got {:?}",
            st2.diags
        );
    }

    // --- 0.10.0 §11.2 (D-X): a staging event for a character the threaded
    // stage state records as OFF stage, after an explicit declared exit. ---

    fn auto_with_action(character: &str, action: &str) -> Node {
        auto(vec![attr("character", character), attr("action", action)])
    }

    fn plain_line(speaker: &str) -> Node {
        line(speaker, vec![])
    }

    /// Position 1: a spoken content line whose speaker was removed by a declared
    /// exit earlier in the walk, with no intervening show.
    #[test]
    fn line_after_a_declared_exit_warns_absent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, _) = lower_node(
            staged("vesna"),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        assert!(!st.on_stage.contains_key("vesna"), "the exit removed them");
        let (st2, _) = lower_node(st, &plain_line("vesna"), &[], &doms);
        assert!(
            st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "a line after a declared exit is impossible staging; got {:?}",
            st2.diags
        );
    }

    /// Position 2: an `::actor` whose `action` is a declared exit member, for a
    /// character already off stage — the double exit T2.4 measured.
    #[test]
    fn second_declared_exit_warns_absent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, _) = lower_node(
            staged("vesna"),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        let (st2, _) = lower_node(st, &auto_with_action("vesna", "goUnder"), &[], &doms);
        assert!(
            st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "two exits with nothing between them; got {:?}",
            st2.diags
        );
    }

    /// **D-X's restriction, and the reason `exited` exists.** A character who
    /// has simply not been shown yet is put on stage by their first line, as
    /// today. That is not the finding and MUST NOT warn — `on_stage` alone
    /// cannot tell the two absences apart.
    #[test]
    fn a_never_shown_character_speaking_is_silent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st2, _) = lower_node(StageState::default(), &plain_line("vesna"), &[], &doms);
        assert!(
            st2.diags.is_empty(),
            "a first line is an implicit entrance, not impossible staging; got {:?}",
            st2.diags
        );
    }

    /// The same restriction on the `::actor` half: a first-ever declared exit for
    /// a character nothing ever staged is absent-but-never-departed, so it is
    /// silent too. Only a SECOND exit is impossible.
    #[test]
    fn a_first_declared_exit_for_a_never_shown_character_is_silent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st2, _) = lower_node(
            StageState::default(),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        assert!(
            !st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "never shown is not the same as departed; got {:?}",
            st2.diags
        );
    }

    /// A re-show clears it: exit, show again, speak — silent.
    #[test]
    fn a_re_show_clears_the_exited_mark() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, _) = lower_node(
            staged("vesna"),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        let (st, _) = lower_node(st, &auto_with_action("vesna", "brace"), &[], &doms);
        let (st2, _) = lower_node(st, &plain_line("vesna"), &[], &doms);
        assert!(
            !st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "the character is back on stage; got {:?}",
            st2.diags
        );
    }

    fn bg(location: &str) -> Node {
        Node::Directive(Directive {
            tag: "bg".to_string(),
            attrs: vec![attr("location", location)],
            when: None,
            span: span(),
        })
    }

    /// dsl 0.22.0 §12: a `::bg` auto-hides whoever is on stage and records
    /// them as exited, so a later line by them — with no re-show — stages
    /// someone who is not there.
    #[test]
    fn a_line_after_a_scene_change_auto_hide_warns_absent() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, hid) = lower_node(staged("vesna"), &bg("hold"), &[], &doms);
        assert!(matches!(
            &*hid,
            [InjectedCommand {
                kind: InjectKind::Hide { .. },
                ..
            }]
        ));
        let (st2, _) = lower_node(st, &plain_line("vesna"), &[], &doms);
        let d = st2
            .diags
            .iter()
            .find(|d| d.code == "W-STAGE-ABSENT")
            .unwrap_or_else(|| panic!("auto-hidden then spoke; got {:?}", st2.diags));
        assert!(
            d.message.contains("auto-hidden by an earlier `::bg`"),
            "{}",
            d.message
        );
    }

    /// A scene change hides; it does not un-exit. A character who left on a
    /// declared exit is still off stage after the `::bg`, and a re-show after
    /// the auto-hide ends the absence as it always did.
    #[test]
    fn a_scene_change_keeps_the_exited_mark_and_a_re_show_clears_it() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let (st, _) = lower_node(
            staged("vesna"),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        let (st, _) = lower_node(st, &bg("hold"), &[], &doms);
        let (st2, _) = lower_node(st.clone(), &plain_line("vesna"), &[], &doms);
        assert!(
            st2.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "still gone after the scene change; got {:?}",
            st2.diags
        );
        let (st, _) = lower_node(st, &auto_with_action("vesna", "brace"), &[], &doms);
        let (st3, _) = lower_node(st, &plain_line("vesna"), &[], &doms);
        assert!(
            !st3.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"),
            "re-shown; got {:?}",
            st3.diags
        );
    }

    /// The convergence join claims only what holds on every arm: a character
    /// who left on one arm and stayed on the other is not present after it,
    /// and is recorded as exited (may-absent → warn).
    #[test]
    fn join_keeps_presence_only_when_every_arm_agrees_and_unions_exits() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let entry = staged("vesna");
        let (left, _) = lower_node(
            entry.clone(),
            &auto_with_action("vesna", "goUnder"),
            &[],
            &doms,
        );
        let stayed = entry.clone();
        let joined = StageState::join(&entry, vec![stayed.clone(), left]);
        assert!(!joined.on_stage.contains_key("vesna"));
        assert!(matches!(
            joined.exited.get("vesna"),
            Some(Departure::Exit { .. })
        ));
        let (after, _) = lower_node(joined, &plain_line("vesna"), &[], &doms);
        assert!(after.diags.iter().any(|d| d.code == "W-STAGE-ABSENT"));

        let both = StageState::join(&entry, vec![stayed.clone(), stayed]);
        assert!(both.on_stage.contains_key("vesna") && both.exited.is_empty());
        assert!(
            StageState::join(&entry, Vec::new())
                .on_stage
                .contains_key("vesna")
        );
    }

    /// seven F7 (dsl 0.23.1): on stage in only one arm, then a `::bg` — the
    /// scene change still hides her (the path where she stayed must not carry
    /// her sprite through the cut), and records the auto-hide.
    #[test]
    fn a_bg_after_a_partial_join_hides_the_maybe_present_character() {
        let doms = action_domain_with_exits(&["goUnder"]);
        let entry = StageState::default();
        let shown = staged("pell");
        let joined = StageState::join(&entry, vec![shown, entry.clone()]);
        assert!(!joined.on_stage.contains_key("pell"));
        assert!(joined.maybe_on_stage.contains("pell"));
        let (st, hid) = lower_node(joined, &bg("slipway"), &[], &doms);
        assert!(
            matches!(&*hid, [InjectedCommand { kind: InjectKind::Hide { character }, .. }] if character == "pell"),
            "{hid:?}"
        );
        assert!(st.maybe_on_stage.is_empty());
        assert!(matches!(
            st.exited.get("pell"),
            Some(Departure::SceneChange { .. })
        ));
    }
    #[test]
    fn plugin_bg_uses_record_kind_for_scene_change() {
        let mut snapshot = CapabilitySnapshot::default();
        snapshot.directives.insert(
            "backdrop".into(),
            lute_manifest::schema::DirectiveDecl {
                name: "backdrop".into(),
                attrs: vec![lute_manifest::schema::AttrDecl {
                    name: "location".into(),
                    required: true,
                    ty: lute_manifest::types::Type::Str,
                    default: None,
                }],
                lower: Lowering::Record {
                    record: "bg".into(),
                    fields: yaml_serde::from_str("{ location: { fromAttr: location } }").unwrap(),
                },
                layer: None,
                semantics: vec![],
                state: None,
                effects: None,
                bridge: None,
            },
        );
        let node = Node::Directive(Directive {
            tag: "backdrop".into(),
            attrs: vec![attr("location", "cafe")],
            when: None,
            span: span(),
        });
        let mut state = StageState::default();
        state
            .on_stage
            .insert("marina".into(), SpriteState::default());
        state.dirty.insert("marina".into());
        let (next, injected) =
            lower_node_with_snapshot(state, &node, &[], &anchor_domain("center"), &snapshot);
        assert!(injected.iter().any(|command| {
            command.provenance.by == "stage-bookkeeping"
                && matches!(command.kind, InjectKind::Hide { ref character } if character == "marina")
        }));
        assert!(next.on_stage.is_empty());
        assert_eq!(next.bg.as_deref(), Some("cafe"));
    }

    #[test]
    fn plugin_actor_uses_resolved_fields_for_entrance_and_exit() {
        let mut snapshot = CapabilitySnapshot::default();
        snapshot.directives.insert(
            "pose".into(),
            lute_manifest::schema::DirectiveDecl {
                name: "pose".into(),
                attrs: vec![
                    lute_manifest::schema::AttrDecl {
                        name: "who".into(),
                        required: true,
                        ty: lute_manifest::types::Type::Str,
                        default: None,
                    },
                    lute_manifest::schema::AttrDecl {
                        name: "gone".into(),
                        required: false,
                        ty: lute_manifest::types::Type::Bool,
                        default: None,
                    },
                ],
                lower: Lowering::Record {
                    record: "actor".into(),
                    fields: yaml_serde::from_str(
                        "{ character: { fromAttr: who }, exit: { fromAttr: gone } }",
                    )
                    .unwrap(),
                },
                layer: None,
                semantics: vec![],
                state: None,
                effects: None,
                bridge: None,
            },
        );
        let show = Node::Directive(Directive {
            tag: "pose".into(),
            attrs: vec![attr("who", "marina")],
            when: None,
            span: span(),
        });
        let (staged, injected) = lower_node_with_snapshot(
            StageState::default(),
            &show,
            &[],
            &anchor_domain("center"),
            &snapshot,
        );
        assert!(staged.on_stage.contains_key("marina"));
        assert!(
            injected
                .iter()
                .any(|command| command.provenance.by == "auto-anchor-on-show")
        );
        let exit = Node::Directive(Directive {
            tag: "pose".into(),
            attrs: vec![attr("who", "marina"), attr("gone", "true")],
            when: None,
            span: span(),
        });
        let (after, injected) =
            lower_node_with_snapshot(staged, &exit, &[], &anchor_domain("center"), &snapshot);
        assert!(injected.is_empty());
        assert!(!after.on_stage.contains_key("marina"));
        assert!(matches!(
            after.exited.get("marina"),
            Some(Departure::Exit { .. })
        ));
    }
}
