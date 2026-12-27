//! The starter vocabulary schema every template writes.

/// The starter content vocabulary shared by every template (dsl 0.9.0 D-F).
///
/// The compiler declares the seven vocabulary SLOTS and ships NO members
/// (`lute_manifest::core::load_core_snapshot`), so using any of them is
/// `E-DOMAIN-UNKNOWN` until a project declares its own. That default has to
/// live SOMEWHERE for a fresh project to check clean, and here — in a
/// scaffolded file the author owns — is the only place it can live without
/// baking a genre into the binary: editing this file is an edit, whereas
/// repudiating a compiled-in member list is a fight.
///
/// All seven slots are filled, not just the ones the starter scene happens to
/// use: a half-filled vocabulary would hand a fresh project an
/// `E-DOMAIN-UNKNOWN` the first time an author reached for `::music` or
/// `::vfx`, which is exactly the first contact this file exists to prevent.
pub(crate) fn vocabulary_schema() -> String {
    "\
# Your project's content vocabulary.
#
# Lute's compiler ships NO members — a general authoring tool should not decide
# what emotions your characters have. This file is yours to edit; the starter
# set below is a convention, not a rule.
#
# `action` must declare `exits:` (which members end a character's presence on
# stage) and `anchor` must declare `default:` (the member used when a `::actor`
# omits it). The compiler reads those instead of guessing from names.
enums:
  emotion: [neutral, surprised, delighted, shy, content, angry, sad]
  anchor:
    members: [left, center, right]
    default: center
  action:
    members: [fadeInUp, sway, lean, idle, fadeOut, hide]
    exits: [fadeOut, hide]
  # The four remaining slots, typed by the staging directives (`::music`,
  # `::vfx`, `::actor`). Declared up front so reaching for one is an edit to
  # THIS list rather than an `E-DOMAIN-UNKNOWN`.
  mood: [peaceful, tense, romantic, sad, upbeat]
  volume: [silent, quiet, normal, loud, full]
  musicPlayback: [start, change, stop, resume, fadeOut]
  vfxType: [whiteOut, blackOut, rain, snow, leaves, petals, raindrop]
"
    .to_string()
}
