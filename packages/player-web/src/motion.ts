/**
 * Motion of the web player: the ONE place its default durations live.
 *
 * Rule: nothing the player draws appears or disappears in a single frame.
 * Every enter has an exit, the exit is shorter than the enter, and a thing
 * that moves animates the move. These are DEFAULTS for what the player
 * changes with no author action: an authored action (`fadeIn`, `slideOut`, a
 * transition, a camera move, an explicit duration, `cut`/`none`) always
 * decides for itself and never reads this file.
 *
 * Reduced motion (`prefers-reduced-motion: reduce`): nothing slides, scales or
 * travels; the same changes are short fades.
 *
 * All durations are seconds; `slide` is design pixels.
 */
export const MOTION = Object.freeze({
  /** UI chrome arriving: dialogue window, name plate, choice menu, screens, HUD. */
  uiEnter: 0.28,
  /** UI chrome leaving. */
  uiExit: 0.16,
  /** Scene content arriving with no author action: sprite, background, CG, video, camera framing. */
  sceneEnter: 0.4,
  /** Scene content leaving with no author action. */
  sceneExit: 0.24,
  /** A sprite or line of text replaced in place: the new one arrives... */
  swapEnter: 0.2,
  /** ...while the old one leaves. */
  swapExit: 0.12,
  /** Travel of a UI slide, in design pixels. */
  slide: 16,
  /** Reduced motion: every enter. */
  reducedEnter: 0.12,
  /** Reduced motion: every exit. */
  reducedExit: 0.08,
  /** How long a notice stays: one short sentence or two, read at leisure. Not a motion. */
  noticeHold: 5,
});

/** Whether the reader asked for less movement; read each time, so a change applies at once. */
export const reducedMotion = (): boolean =>
  typeof globalThis.matchMedia === "function" &&
  globalThis.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** The durations and travel of one kind of change, for the current reduced-motion setting. */
export interface Motion {
  readonly enter: number;
  readonly exit: number;
  /** Design pixels the change travels; 0 means it fades in place. */
  readonly slide: number;
}

const pick = (enter: number, exit: number, slide: number): Motion =>
  reducedMotion()
    ? { enter: MOTION.reducedEnter, exit: MOTION.reducedExit, slide: 0 }
    : { enter, exit, slide };

/** UI chrome: slides a little and fades. */
export const uiMotion = (): Motion => pick(MOTION.uiEnter, MOTION.uiExit, MOTION.slide);
/** Scene content: fades in place. */
export const sceneMotion = (): Motion => pick(MOTION.sceneEnter, MOTION.sceneExit, 0);
/** A replacement in place: fades in place. */
export const swapMotion = (): Motion => pick(MOTION.swapEnter, MOTION.swapExit, 0);
