import { Effect } from "effect";
import type { Behaviour, WorldShape } from "../../src/engine/types.js";

/**
 * A world whose behaviours run to their end the moment they start: motion
 * completes within the call, so a test can read the state a change settles in
 * without stepping frames. The motion itself is covered against a real world.
 */
export const instantWorld = (): WorldShape => {
  const running = new Set<Behaviour>();
  const launch: WorldShape["launch"] = (_target, behaviour) => {
    running.add(behaviour);
    behaviour.finish();
    behaviour.dispose();
    running.delete(behaviour);
  };
  return {
    run: (target, behaviour) => Effect.sync(() => launch(target, behaviour)),
    launch,
    finishAll: () => Effect.void,
    cancel: () => Effect.void,
    cancelNow: () => {},
    size: Effect.sync(() => running.size),
  };
};
