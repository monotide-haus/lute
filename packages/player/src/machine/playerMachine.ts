/** Pure interaction statechart for the Lute player. */

import type { PlayerMachineContext, PlayerView } from "../model.js";
import { flow } from "./flow.js";
import { mode } from "./mode.js";
import { overlay } from "./overlay.js";
import { initialContext, initial } from "./setup.js";
import { story } from "./story.js";

// Part of the package's `Machine` namespace; code inside the package imports it from `./slots.js`.
export { isResumable } from "./slots.js";

/** The pure player progression statechart. */
export const playerMachine = initial.createMachine({
  id: "player",
  type: "parallel",
  context: initialContext,
  states: {
    flow,
    story,
    mode,
    overlay,
  },
});

type PlayerStateValue = {
  readonly flow: unknown;
  readonly story: unknown;
  readonly mode: unknown;
  readonly overlay: unknown;
};

const leaf = (value: unknown): string | undefined =>
  typeof value === "string" ? value : undefined;

const storyLeaf = (value: unknown): string | undefined => {
  const direct = leaf(value);
  if (direct !== undefined) return direct;
  if (typeof value === "object" && value !== null && "choice" in value) return "choice";
  return undefined;
};

const modeLeaf = (value: unknown): string | undefined => {
  const direct = leaf(value);
  if (direct !== undefined) return direct;
  if (typeof value === "object" && value !== null && "skip" in value) return "skip";
  return undefined;
};

const overlayLeaf = (value: unknown): PlayerView["overlay"] | undefined => {
  const direct = leaf(value);
  if (
    direct === "menu" ||
    direct === "backlog" ||
    direct === "settings" ||
    direct === "confirm" ||
    direct === "hidden"
  )
    return direct;
  if (direct === "saveLoad") return "saveLoad";
  if (typeof value === "object" && value !== null && "saveLoad" in value) return "saveLoad";
  return undefined;
};

/** Derive the small immutable view consumed by a director or HUD. */
export const derivePlayerView = (snapshot: {
  readonly value: unknown;
  readonly context: PlayerMachineContext;
}): PlayerView => {
  const value = snapshot.value;
  const regions: PlayerStateValue =
    typeof value === "object" &&
    value !== null &&
    "flow" in value &&
    "story" in value &&
    "mode" in value &&
    "overlay" in value
      ? value
      : { flow: undefined, story: undefined, mode: undefined, overlay: undefined };
  const flowValue = leaf(regions.flow);
  const storyValue = storyLeaf(regions.story);
  const modeValue = modeLeaf(regions.mode);
  const overlayValue = overlayLeaf(regions.overlay);
  return {
    flow:
      flowValue === "title" ||
      flowValue === "loading" ||
      flowValue === "playing" ||
      flowValue === "ended" ||
      flowValue === "error"
        ? flowValue
        : "boot",
    story: storyValue ?? "running",
    mode: modeValue === "auto" || modeValue === "skip" ? modeValue : snapshot.context.mode,
    overlay: overlayValue ?? (snapshot.context.overlayStack.length > 0 ? "saveLoad" : "none"),
    countdownRemaining: snapshot.context.countdownRemaining,
    uiHidden: snapshot.context.uiHidden,
  };
};

/** Alias retained for callers that name the projection as `playerView`. */
export const playerView = derivePlayerView;

/** Public snapshot shape accepted by view derivation. */
export interface PlayerMachineSnapshot {
  readonly value: unknown;
  readonly context: PlayerMachineContext;
}

/** The concrete machine type for actor consumers. */
export type PlayerMachine = typeof playerMachine;
