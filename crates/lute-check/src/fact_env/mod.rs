//! Fact envelopes (dsl 0.20.0 §2–§5): the two sets that decide a relational
//! query (`holds('rel', [args])` / `count('rel', [args])`) at a guard slot.
//!
//! - [`MaySet`] (§3) over-approximates every ground fact that can be live at
//!   any point of any run of one project root: the least fixpoint of the
//!   `facts:` seeds, every `::assert` whose hosting node is not proven
//!   unreachable ([`crate::connectivity::live_assert_sites`]), the reserved
//!   and unbounded relations, and the derived relations' rules evaluated over
//!   `May` itself. It is flow-insensitive: it says *whether* some route can
//!   produce a fact, never *when*.
//! - [`MustMap`] (§4) under-approximates, per guard slot, the facts live on
//!   **every** route reaching it, each with the assert site that establishes
//!   it ([`Provenance`]).
//!
//! [`FactEnv`] pairs the two, and [`FactScope`] binds it to one slot so that
//! `decide()` (`crate::decide`) can resolve a relational call to a constant:
//! `holds(P)` is `false` when no `May` fact matches `P`, `true` when a `Must`
//! fact at the slot matches it, and undecided otherwise; `count(P)` lies in
//! the interval `[|Must ∩ P|, |May ∩ P|]` (an unbounded relation's upper end
//! is ∞).
//!
//! The must set is filled by [`crate::fact_must`] (the forward dataflow of
//! §4); each slot's entry already includes the derived facts its rules
//! produce over the slot's guaranteed base facts ([`derive_guaranteed`]).
//!
//! D1 holds: nothing here runs the engine's Datalog. The may-set rule pass
//! is an over-approximating closure over declared structure — negated atoms
//! are read as satisfiable and a rule-body CEL guard as satisfiable unless
//! `decide()` proves it false (§3 rule 4); [`derive_guaranteed`] is its
//! under-approximating twin (a negated atom holds only outside `May`, a CEL
//! guard only when it decides true).

mod binding;
mod derive;
mod env;
mod may;
mod must;
mod query;
mod vocab;

pub use binding::bind_equalities;
pub(crate) use binding::guard_decides;
pub use derive::{MustClosure, derive_guaranteed};
pub use env::{CountInterval, FactEnv, FactScope, HoldsVerdict};
pub use may::MaySet;
pub use must::{MustFact, MustMap, Provenance};
pub use query::{
    GroundFact, QueryPattern, count_query, reads_unbound_target, some_member_text, subject_text,
};
pub use vocab::{RootVocab, root_member_probe_count};
