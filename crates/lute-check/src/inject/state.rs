//! The typed stage state: sprites, departures and the join of parallel arms.

use std::collections::{BTreeMap, BTreeSet};

use lute_core_span::Diagnostic;

/// Per-character stage entity: where the sprite stands and its current
/// pose/emotion. `Default` = an as-yet-unpositioned sprite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpriteState {
    /// Resolved anchor (`left|center|right`), explicit or injected.
    pub anchor: Option<String>,
    /// Current pose/action id (`pose-*`, `sway`, …); `Some` ⇒ potentially dirty.
    pub pose: Option<String>,
    /// Current emotion sprite (`delighted`, `neutral`, …).
    pub emotion: Option<String>,
    /// On stage on every route to here, with a sprite the routes disagree on
    /// ([`StageState::join`], #222): the other fields are `None`, and an
    /// `::actor` here injects what a fresh show does (anchor, preload).
    pub unknown: bool,
}

impl SpriteState {
    /// The sprite of a character present on every joined route: the one
    /// they all agree on, else [`Self::unknown`].
    fn merge<'s>(mut sprites: impl Iterator<Item = &'s SpriteState>) -> SpriteState {
        let Some(first) = sprites.next() else {
            return SpriteState::default();
        };
        if sprites.all(|s| s == first) {
            first.clone()
        } else {
            SpriteState {
                unknown: true,
                ..SpriteState::default()
            }
        }
    }
}

/// Explicit, typed scene state threaded through the reducer — the arch doc's
/// "one value passed through, not scattered loop-local sets". Feeds the T4.9
/// `Resolved` view (`resolved.commands` + `resolved.injections`).
#[derive(Clone, Debug, Default)]
pub struct StageState {
    /// Characters currently on stage → their sprite state.
    pub on_stage: BTreeMap<String, SpriteState>,
    /// Characters whose pose changed and hasn't been reset yet.
    pub dirty: BTreeSet<String>,
    /// Characters taken off stage — by an **explicit declared exit** (dsl
    /// 0.10.0 §11.2, **D-X**), by a `::bg` scene change's auto-hide (dsl
    /// 0.22.0 §12) or by a `::clear` (dsl 0.24.0 §4) — and not re-shown since,
    /// with how they left.
    ///
    /// `on_stage` cannot answer this on its own: a character who has never been
    /// shown and one who has left are both simply absent from it, and only the
    /// second is a staging impossibility. `W-STAGE-ABSENT` fires only for a
    /// member of this set, which is what keeps a character's FIRST line — an
    /// implicit entrance, and the overwhelmingly common shape — silent.
    ///
    /// Cleared per character on a re-show ([`stage_bookkeeping_show`]). At a
    /// convergence it is the UNION over the incoming arms ([`StageState::join`]).
    pub exited: BTreeMap<String, Departure>,
    /// Characters on stage on SOME path to here but not provably on every
    /// one — shown in only some arms of a `<match>` / `<branch>`, or in every
    /// arm with differing sprite state (seven F7). A `::bg` scene change hides
    /// them too, so no path carries a sprite through the cut (dsl 0.23.1).
    pub maybe_on_stage: BTreeSet<String>,
    /// Current background (`::bg` location / assetId).
    pub bg: Option<String>,
    /// Current music (`::music` mood / action).
    pub music: Option<String>,
    /// Conflict diagnostics accumulated while folding (see module docs on the
    /// conflict channel). Not scene state proper — the reducer's diagnostic
    /// out-channel, since the fixed `lower_node` return can't carry a third slot.
    pub diags: Vec<Diagnostic>,
}

/// How a character in [`StageState::exited`] left the stage — names the cause
/// in `W-STAGE-ABSENT`, with the 1-based line of the exit / `::bg` / `::clear`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Departure {
    /// An `::actor` whose `action` is a declared exit member.
    Exit { line: u32 },
    /// Auto-hidden by a scene-change record while on stage.
    SceneChange { line: u32, tag: String },
    /// Taken off stage by a `::clear` (dsl 0.24.0 §4).
    Clear { line: u32 },
}

impl StageState {
    /// The state at a convergence of parallel arms (choice / match / hub
    /// arms; dsl 0.22.0 §12), with the fact must-set discipline: the join
    /// claims only what holds on EVERY incoming path.
    ///
    /// * `on_stage`: a character is present only if present in every arm.
    ///   Identical sprites carry; differing ones merge to an unknown sprite
    ///   ([`SpriteState::unknown`], #222): presence-driven injections
    ///   (`auto-pose-reset`) still follow, and a later `::actor` injects
    ///   like a fresh show (anchor + preload), the conservative side.
    /// * `dirty` survives for a carried character if ANY arm marks it (a
    ///   redundant posReset beats a missing one — a `variant`/`dialogMotion`-
    ///   only line dirties without changing `SpriteState`).
    /// * `exited` is the UNION: a character who left on some path is not
    ///   must-present, so staging them after the join warns (may-absent →
    ///   `W-STAGE-ABSENT`), exactly as a fact asserted on only some arms is
    ///   not must-set. The first arm's departure names the cause.
    /// * `maybe_on_stage`: every character on stage (or maybe on stage) in
    ///   some arm that the join does not carry as present (dsl 0.23.1).
    /// * `bg`/`music` carry only when identical across arms.
    ///
    /// Arms' diagnostics concatenate in arm order. No arms → `entry`.
    pub fn join(entry: &StageState, mut exits: Vec<StageState>) -> StageState {
        let Some(first) = exits.first().cloned() else {
            return entry.clone();
        };
        let mut joined = StageState::default();
        for e in &mut exits {
            joined.diags.append(&mut e.diags);
        }
        'chars: for ch in first.on_stage.keys() {
            for e in &exits[1..] {
                if !e.on_stage.contains_key(ch) {
                    continue 'chars;
                }
            }
            let sprite = SpriteState::merge(exits.iter().filter_map(|e| e.on_stage.get(ch)));
            joined.on_stage.insert(ch.clone(), sprite);
        }
        let kept: Vec<String> = joined.on_stage.keys().cloned().collect();
        for ch in kept {
            if exits.iter().any(|e| e.dirty.contains(&ch)) {
                joined.dirty.insert(ch);
            }
        }
        for e in &exits {
            for (ch, how) in &e.exited {
                joined
                    .exited
                    .entry(ch.clone())
                    .or_insert_with(|| how.clone());
            }
        }
        for e in &exits {
            for ch in e.on_stage.keys().chain(&e.maybe_on_stage) {
                if !joined.on_stage.contains_key(ch) {
                    joined.maybe_on_stage.insert(ch.clone());
                }
            }
        }
        joined.bg = if exits.iter().all(|e| e.bg == first.bg) {
            first.bg.clone()
        } else {
            None
        };
        joined.music = if exits.iter().all(|e| e.music == first.music) {
            first.music
        } else {
            None
        };
        joined
    }

    /// This state without its diagnostics: a copy one route carries to a
    /// label (the diagnostics stay with the walk that raised them).
    pub(crate) fn bare(&self) -> StageState {
        StageState {
            on_stage: self.on_stage.clone(),
            dirty: self.dirty.clone(),
            exited: self.exited.clone(),
            maybe_on_stage: self.maybe_on_stage.clone(),
            bg: self.bg.clone(),
            music: self.music.clone(),
            diags: Vec::new(),
        }
    }

    /// The same stage (diagnostics ignored): the head iteration's
    /// convergence test.
    pub(crate) fn same_stage(&self, other: &StageState) -> bool {
        self.on_stage == other.on_stage
            && self.dirty == other.dirty
            && self.exited == other.exited
            && self.maybe_on_stage == other.maybe_on_stage
            && self.bg == other.bg
            && self.music == other.music
    }
}
