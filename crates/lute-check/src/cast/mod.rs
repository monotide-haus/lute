//! Cast (dsl 0.23.0 §7): a plugin (`cast/*.yaml`) or a schema document
//! (`cast:`) MAY declare the speaker ids a project uses. Once any cast is
//! declared, a content line whose speaker is outside it is
//! [`E_CAST_UNKNOWN`] with a did-you-mean; without one, speakers stay
//! shape-only. `narrator` is always a speaker. Since dsl 0.24.0 §4 the
//! character a staging directive names — `::actor{character}` and
//! `::camera{focus}` — is held to the same cast.

use crate::cel_expand::{DefTable, expand_cel, subject_text};
use crate::check::FoldedEnv;
use crate::decide::{DecideCtx, Decided, decide, stated};
use crate::fact_env::{FactEnv, FactScope};
use crate::match_check::DomainInfo;
use crate::rel_schema::RelVocab;
use cel_parser::ast::{CallExpr, Expr, IdedExpr, operators as op};
use cel_parser::reference::Val;
use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_ir::BeatOnce;
use lute_manifest::fact::{FactPattern, FactTerm, is_anonymous_var};
use lute_manifest::relations::KindShape;
use lute_syntax::ast::{Arm, CelSlot, ClipNode, Directive, Document, Line, Match, Node};
use lute_syntax::datalog::{BodyLiteral, RuleTerm};
use lute_syntax::is_pattern::{IsLiteral, classify_is_literal, is_alternatives};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
mod emotion;
mod facts;
mod presence;
mod speaker;

/// A content line's speaker is not in the declared cast (dsl 0.23.0 §7).
pub const E_CAST_UNKNOWN: &str = "E-CAST-UNKNOWN";

pub use emotion::{W_CAST_ABSENT, check_emotions};
pub use facts::{FactProducerSite, FactProducers, fact_producers, occasions_before};
pub use presence::{
    PresenceProject, UnitGuard, check_presence, judge_speaker_lines, reconcile_presence,
};
pub use speaker::{check_speakers, declared_cast};

pub(crate) use emotion::{
    cast_diag, doc_bodies, literal_attr, present_faults, validate_member, visit,
};
pub(crate) use facts::{FactWrite, fact_writes, pattern_args, unit_facts, unwritten_scene_facts};
pub(crate) use presence::{Atom, Effect, Pol, write_effects};
pub(crate) use speaker::unknown;
