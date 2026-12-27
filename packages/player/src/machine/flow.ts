/** The flow region of the player statechart. */

import type { MachineEvent } from "../model.js";
import { confirmFor } from "./overlay.js";
import { emit, showHalted, initial } from "./setup.js";
import type { Transition } from "./setup.js";
import { resumableAfter } from "./slots.js";

/** The flow after a load, rollback or host `restore`, by the restored await. */
const flowLoadDone: Transition = ({ event }) => {
  if (event.type !== "load.done") return;
  if (event.await.type === "ended") return { target: "#playerFlowEnded" };
  if (event.await.type === "halted") return { target: "#playerFlowError" };
  return { target: "#playerFlowPlaying" };
};

/** A `failed` before the run ended shows the Halted screen. */
const flowFailed: Transition = ({ event }, enq) => {
  if (event.type !== "failed") return;
  emit(enq, { type: "screen.show", screen: showHalted(event.message) });
  return { target: "#playerFlowError", context: { haltedMessage: event.message } };
};

/** The confirm that leaves for the title, where the flow has stopped. */
const confirmTitle: Transition = ({ context, event }, enq) => {
  if (event.type !== "confirm" || !event.yes || context.pendingConfirm?.type !== "toTitle") return;
  emit(enq, {
    type: "screen.show",
    screen: { _tag: "Title", canContinue: context.canContinue, background: undefined },
  });
  return { target: "#playerFlowTitle", context: { pendingConfirm: undefined, overlayStack: [] } };
};

/** Where the player is between boot, the title, a running story, its end and an error. */
export const flow = initial.createStateConfig({
  initial: "boot",
  states: {
    boot: {
      on: {
        "boot.ready": ({ event }, enq) => {
          const canContinue = event.resumableSlots.length > 0;
          emit(enq, {
            type: "screen.show",
            screen: { _tag: "Title", canContinue, background: undefined },
          });
          return {
            target: "title",
            context: {
              canContinue,
              occupiedSlots: event.occupiedSlots,
              resumableSlots: event.resumableSlots,
              confirmsLines: event.confirmsLines === true,
              skipMode: event.skipMode,
            },
          };
        },
        failed: flowFailed,
      },
    },
    title: {
      id: "playerFlowTitle",
      on: {
        newGame: ({ context }, enq) => {
          if (context.uiHidden) return;
          emit(enq, { type: "session.newGame" });
          return { target: "loading" };
        },
        continue: ({ context }, enq) => {
          if (context.uiHidden) return;
          emit(enq, { type: "session.continue" });
          return { target: "loading" };
        },
        failed: flowFailed,
        // A save deleted from the title's load screen may be the last one Continue had.
        "slot.occupied": ({ context, event }, enq) => {
          const canContinue = resumableAfter(context.resumableSlots, event).length > 0;
          if (canContinue === context.canContinue) return;
          emit(enq, {
            type: "screen.show",
            screen: { _tag: "Title", canContinue, background: undefined },
          });
        },
        // A host `restore` from the title screen (spec 0.41.0 §7.4).
        "load.done": flowLoadDone,
      },
    },
    loading: {
      on: {
        "batch.started": { target: "playing" },
        "load.done": flowLoadDone,
        // Continue that could not read its save stays at the title.
        "load.failed": { target: "title" },
        failed: flowFailed,
      },
    },
    playing: {
      id: "playerFlowPlaying",
      on: {
        confirm: ({ context, event }) =>
          event.yes && context.pendingConfirm?.type === "toTitle" ? { target: "title" } : undefined,
        "batch.settled": ({ event }: { readonly event: MachineEvent }) => {
          if (event.type !== "batch.settled") return;
          if (event.await.type === "ended") return { target: "ended" };
          if (event.await.type === "halted") return { target: "error" };
        },
        "load.done": flowLoadDone,
        failed: flowFailed,
      },
    },
    ended: {
      id: "playerFlowEnded",
      on: {
        // An input the host sends at `ended` (`newRun`, an outside-run raise) plays on.
        "batch.started": { target: "playing" },
        "load.done": flowLoadDone,
        confirm: confirmTitle,
        // Spec 0.47.0 §2.5: leaving an ended run discards nothing — no confirm.
        // An open overlay (the in-game menu) keeps its confirm.
        toTitle: ({ context }, enq) => {
          if (context.pendingConfirm !== undefined) return;
          if (context.overlayStack.length > 0)
            return confirmFor({ type: "toTitle" })({ context, event: { type: "toTitle" } }, enq);
          emit(enq, { type: "toTitle" });
          emit(enq, {
            type: "screen.show",
            screen: { _tag: "Title", canContinue: context.canContinue, background: undefined },
          });
          return { target: "title" };
        },
      },
    },
    error: {
      id: "playerFlowError",
      on: {
        "load.done": flowLoadDone,
        confirm: confirmTitle,
        // With the UI hidden this input only shows it again.
        toTitle: ({ context }, enq) =>
          context.pendingConfirm === undefined && !context.uiHidden
            ? confirmFor({ type: "toTitle" })({ context, event: { type: "toTitle" } }, enq)
            : undefined,
      },
    },
  },
});
