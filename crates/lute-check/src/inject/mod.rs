//! Stage-state injection reducer + provenance (architecture.md §"Compiler —
//! stateful resolution (auto-injection)").
//!
//! Lowering a `.lute` node stream is **not** a pure 1:1 map: the compiler carries
//! scene state while it walks and *injects* the implicit commands the author
//! never wrote (auto-anchor a fresh entrance, `posReset` a dirty pose, pre-load a
//! sprite's first emotion, auto-hide lingering sprites on a scene change). The
//! arch doc frames this as a **deterministic compile-time GC** for stage
//! entities: the named rules are the collector and [`Provenance`] is the visible
//! free-list. An explicit value the author wrote always wins and is never
//! double-injected (0.10.0 §12.3, D-U).
//!
//! This module implements that as the arch doc prescribes:
//! 1. an explicit typed [`StageState`] threaded through — *one value passed
//!    through, not scattered loop-local sets*;
//! 2. lowering as a **pure reducer** — [`lower_node`] takes `state` by value and
//!    a read-only `node` + `lookahead` slice + the resolved `domains` vocabulary
//!    and returns `(state', emit)`. No globals, no I/O, deterministic — testable
//!    by feeding a node + state and asserting the emitted commands + the next
//!    state;
//! 3. the injection ruleset as **named, ordered, pure** functions, each
//!    unit-testable:
//!    - [`auto_anchor_on_show`] — a show/stage with no explicit anchor → inject
//!      an anchor (`by = "auto-anchor-on-show"`);
//!    - [`auto_pose_reset`] — a dirty (pose-changed) character speaking a plain,
//!      non-stateful line → inject a `posReset` (`by = "auto-pose-reset"`);
//!    - [`entry_emotion_lookahead`] — on entrance, look ahead for the character's
//!      first emotion and pre-load that sprite (`by = "entry-emotion-lookahead"`);
//!    - [`stage_bookkeeping`] — thread `on_stage`/`dirty`/`bg`/`music`, and
//!      auto-hide sprites left on stage across a scene change (`::bg`), the one
//!      implicit command this rule emits (`by = "stage-bookkeeping"`);
//!    - [`stage_clear`] — `::clear` (dsl 0.24.0 §4) takes every character on
//!      stage off it, one hide per character (`by = "stage-clear"`);
//! 4. [`Provenance`] `{ injected, by, explanation }` on every injected command.
//!
//! ## Implicit vocabulary reads are CHECKED reads
//! A rule that consults a domain's declared semantics when the corresponding
//! attribute is ABSENT owns the diagnostic for that domain being undeclared:
//! `check_directive` validates AUTHORED attrs only, so on the absent-attribute
//! path no other pass ever names the domain. `auto_anchor_on_show`'s read of
//! `anchor`'s `default:` is the one such read in this ruleset, and it reports
//! `E-DOMAIN-UNKNOWN` (see [`missing_anchor_domain_diag`]). Every other rule
//! either reads no vocabulary at all (`auto_pose_reset`, `entry_emotion_lookahead`,
//! `stage_bookkeeping`'s scene-change arm) or reads it only from an attribute the
//! author WROTE (`is_declared_exit` on `::actor`'s `action`), which the attribute
//! check already covers. A new rule of the first shape must diagnose, not
//! silently skip: skipping turns an undeclared slot into a behavior change.
//!
//! ## Data-vs-code boundary
//! The reducer classifies a node by the staging record it lowers to: core
//! directives use their own lowering, while a declarative plugin directive is
//! resolved through `lower: { record, fields }` and then dispatched by that
//! record kind. The field bindings use the same resolver as compilation.
//! Builtin hooks are canonicalized to core tags before the compiler/trace walk;
//! `semantics:` flags still do not drive staging.
//!
//! ## Diagnostic channel
//! The fixed reducer signature returns only `(StageState, Vec<InjectedCommand>)`,
//! so a [`Diagnostic`] rides on the threaded state's [`StageState::diags`]
//! accumulator — the pure-reducer analogue of a third return value. The four
//! semantic fields the contract lists (`on_stage`, `dirty`, `bg`, `music`) are
//! present verbatim; `diags` is the additive diagnostic channel the T4.9
//! `Resolved` view reads alongside the injections. It carries
//! `E-DOMAIN-UNKNOWN` from [`missing_anchor_domain_diag`] and, as of 0.10.0
//! §11.2, [`W_EXIT_INERT`] from [`exit_inert_diag`] and [`W_STAGE_ABSENT`] from
//! [`stage_absent_diag`].

mod classify;
mod diagnostics;
mod flow;
mod reducer;
mod state;
#[cfg(doc)]
use diagnostics::{exit_inert_diag, missing_anchor_domain_diag, stage_absent_diag};
#[cfg(doc)]
use lute_core_span::Diagnostic;

pub use classify::{
    ResolvedRecordField, ResolvedRecordFields, StageKind, classify_node, resolve_record_fields,
};
pub use diagnostics::{W_EXIT_INERT, W_STAGE_ABSENT};
pub(crate) use flow::Sections;
pub use flow::{StageFlow, StageLabel, record_stage_labels, take_stage_labels};
pub use reducer::{
    InjectKind, InjectedCommand, Provenance, is_declared_exit, lower_node, lower_node_with_snapshot,
};
pub use state::{Departure, SpriteState, StageState};

#[cfg(test)]
fn staged(character: &str) -> StageState {
    let mut st = StageState::default();
    st.on_stage
        .insert(character.to_string(), SpriteState::default());
    st
}
