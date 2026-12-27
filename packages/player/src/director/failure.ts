/** What the director's loop does with a failure nothing else handles. */

import { Effect } from "effect";
import type { MachineEvent } from "../model.js";

export const makeReport = (tell: (event: MachineEvent) => Effect.Effect<void>) => {
  // failure-policy: logged; the Halted screen follows only from boot, title, loading and playing.
  const reportFailure = (message: string) =>
    Effect.catchCause((cause) =>
      Effect.logError(message, cause).pipe(Effect.andThen(tell({ type: "failed", message }))),
    );
  return reportFailure;
};
