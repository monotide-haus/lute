import type { Container } from "pixi.js";
import type { Behaviour, WorldShape } from "./types.js";
import { quadIn, quadOut, type Easing } from "./easing.js";
import { tween } from "./behaviours.js";

/**
 * Presence: the default way things the player draws arrive and leave. A
 * thing that arrives fades in (and may slide a little); one that leaves
 * fades out and is only then hidden or removed. Durations come from
 * `../motion.ts`; these helpers know none.
 */

/** Run `behaviour` on `target` without waiting for it; the world steps it each frame. */
export const launch = (world: WorldShape, target: Container, behaviour: Behaviour): void => {
  world.launch(target, behaviour);
};

/**
 * Wrap `inner` so `onEnd` runs after it ended (by itself or finished early),
 * and not when it was cancelled. The world disposes a behaviour either way;
 * this is how a leaving thing learns it is gone, whether or not anyone
 * awaits the run.
 */
export const ending = (inner: Behaviour, onEnd: () => void): Behaviour => {
  let ended = false;
  return {
    update: (dt) => {
      const state = inner.update(dt);
      if (state === "done") ended = true;
      return state;
    },
    finish: () => {
      inner.finish();
      ended = true;
    },
    dispose: () => {
      inner.dispose();
      if (ended) {
        ended = false;
        onEnd();
      }
    },
  };
};

/** Start `inner` after `seconds`. */
export const delayed = (seconds: number, inner: Behaviour): Behaviour => {
  let wait = Math.max(0, seconds);
  return {
    update: (dt) => {
      let step = dt;
      if (wait > 0) {
        wait -= dt;
        if (wait > 0) return "running";
        step = -wait;
        wait = 0;
      }
      return inner.update(step);
    },
    finish: () => {
      wait = 0;
      inner.finish();
    },
    dispose: () => inner.dispose(),
  };
};

export interface AppearOptions {
  readonly duration: number;
  /** Design pixels the target starts below its rest position (0: fade in place). */
  readonly slide?: number;
  /** Rest position the target arrives at; defaults to where it is. */
  readonly restY?: number;
  readonly easing?: Easing;
  /** Continue from where `target` is (it was on its way out) instead of from nothing. */
  readonly resume?: boolean;
}

/** Fade (and slide) `target` in from nothing to its rest state. */
export const appear = (target: Container, options: AppearOptions): Behaviour => {
  const restY = options.restY ?? target.y;
  const slide = options.slide ?? 0;
  if (options.resume !== true) {
    target.alpha = 0;
    target.y = restY + slide;
  }
  return tween(
    target,
    { alpha: 0, y: restY },
    { alpha: 1, y: restY },
    options.duration,
    options.easing ?? quadOut,
  );
};

export interface VanishOptions {
  readonly duration: number;
  readonly slide?: number;
  readonly restY?: number;
  readonly easing?: Easing;
  /** Runs once it is gone (hide it, remove it, reset its rest state). */
  readonly onGone: () => void;
}

/** Fade (and slide) `target` out; `onGone` runs after it has left. */
export const vanish = (target: Container, options: VanishOptions): Behaviour => {
  const restY = options.restY ?? target.y;
  const slide = options.slide ?? 0;
  return ending(
    tween(
      target,
      { alpha: target.alpha, y: target.y },
      { alpha: 0, y: restY + slide },
      options.duration,
      options.easing ?? quadIn,
    ),
    options.onGone,
  );
};
