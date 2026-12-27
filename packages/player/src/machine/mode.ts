/** The line pacing region of the player statechart. */

import { emit, initial } from "./setup.js";
import type { Transition } from "./setup.js";

/** A batch that settles at any await ends a skip. */
const settledEndsSkip: Transition = (_args, enq) => {
  emit(enq, { type: "mode.changed", mode: "normal" });
  return { target: "#playerModeNormal", context: { mode: "normal" } };
};

/** How lines pass: by the reader, on the auto timer, or skipped. */
export const mode = initial.createStateConfig({
  initial: "normal",
  states: {
    normal: {
      id: "playerModeNormal",
      on: {
        toggleAuto: ({ context }, enq) => {
          if (context.uiHidden) return;
          emit(enq, { type: "mode.changed", mode: "auto" });
          if (context.line === "shown")
            emit(enq, { type: "auto.start", waitVoice: context.hasVoice });
          return {
            target: "#playerModeAuto",
            context: { mode: "auto", autoPending: context.line === "shown" },
          };
        },
        toggleSkip: ({ context }, enq) => {
          if (context.uiHidden) return;
          const hasCurrentLine = context.line !== undefined;
          if (context.skipMode === "read" && hasCurrentLine && !context.lastLineRead) {
            return { target: "#playerModeNormal", context: { mode: "normal" } };
          }
          emit(enq, { type: "mode.changed", mode: "skip" });
          if (hasCurrentLine) emit(enq, { type: "line.release" });
          return {
            target: context.skipMode === "all" ? "#playerModeSkipAll" : "#playerModeSkipRead",
            context: { mode: "skip" },
          };
        },
        skipHold: ({ context, event }, enq) => {
          if (context.uiHidden || !event.held) return;
          emit(enq, { type: "mode.changed", mode: "skip" });
          return { target: "#playerModeSkipHold", context: { mode: "skip" } };
        },
      },
    },
    auto: {
      id: "playerModeAuto",
      on: {
        toggleAuto: ({ context }, enq) => {
          if (context.uiHidden) return;
          emit(enq, { type: "auto.cancel" });
          emit(enq, { type: "mode.changed", mode: "normal" });
          return {
            target: "#playerModeNormal",
            context: { mode: "normal", autoPending: false },
          };
        },
        toggleSkip: ({ context }, enq) => {
          if (context.uiHidden) return;
          emit(enq, { type: "auto.cancel" });
          const hasCurrentLine = context.line !== undefined;
          if (context.skipMode === "read" && hasCurrentLine && !context.lastLineRead) {
            emit(enq, { type: "mode.changed", mode: "normal" });
            return {
              target: "#playerModeNormal",
              context: { mode: "normal", autoPending: false },
            };
          }
          emit(enq, { type: "mode.changed", mode: "skip" });
          if (hasCurrentLine) emit(enq, { type: "line.release" });
          return {
            target: context.skipMode === "all" ? "#playerModeSkipAll" : "#playerModeSkipRead",
            context: { mode: "skip", autoPending: false },
          };
        },
        "line.shown": ({ context, event }, enq) => {
          // A buffered confirm releases the line at once (story region, same event): no auto timer.
          if (context.advanceBuffered)
            return { context: { lastLineRead: event.read, hasVoice: event.hasVoice } };
          emit(enq, { type: "auto.start", waitVoice: event.hasVoice });
          return {
            context: { autoPending: true, lastLineRead: event.read, hasVoice: event.hasVoice },
          };
        },
        "auto.elapsed": ({ context }) =>
          context.autoPending ? { context: { autoPending: false } } : undefined,
        // The load's confirm cancelled the timer of the line that stays.
        "load.failed": ({ context }, enq) => {
          if (context.line !== "shown" || context.overlayStack.length > 0) return;
          emit(enq, { type: "auto.start", waitVoice: context.hasVoice });
          return { context: { autoPending: true } };
        },
        "load.done": ({ context }, enq) => {
          if (context.autoPending) emit(enq, { type: "auto.cancel" });
          emit(enq, { type: "mode.changed", mode: "normal" });
          return {
            target: "#playerModeNormal",
            context: { mode: "normal", autoPending: false },
          };
        },
        "*": ({ context, event }, enq) => {
          // A rollback may find no earlier point and change nothing; one
          // that restores a point ends the mode at `load.done`.
          if (
            context.uiHidden ||
            !context.autoPending ||
            event.type === "rollback" ||
            event.type === "setSettings"
          )
            return;
          emit(enq, { type: "auto.cancel" });
          return { context: { autoPending: false } };
        },
      },
    },
    skip: {
      initial: "read",
      states: {
        read: {
          id: "playerModeSkipRead",
          on: {
            "line.shown": ({ event }, enq) => {
              if (event.read) {
                emit(enq, { type: "line.release" });
                return { context: { lastLineRead: true, line: "shown" } };
              }
              emit(enq, { type: "mode.changed", mode: "normal" });
              return {
                target: "#playerModeNormal",
                context: { mode: "normal", lastLineRead: false },
              };
            },
          },
        },
        all: {
          id: "playerModeSkipAll",
          on: {
            "line.shown": ({ event }, enq) => {
              emit(enq, { type: "line.release" });
              return { context: { lastLineRead: event.read, line: "shown" } };
            },
          },
        },
      },
      on: {
        toggleSkip: (_args, enq) => {
          emit(enq, { type: "mode.changed", mode: "normal" });
          return { target: "#playerModeNormal", context: { mode: "normal" } };
        },
        "batch.settled": settledEndsSkip,
      },
    },
    skipHold: {
      id: "playerModeSkipHold",
      on: {
        skipHold: ({ event }, enq) => {
          if (event.held) return;
          emit(enq, { type: "mode.changed", mode: "normal" });
          return { target: "#playerModeNormal", context: { mode: "normal" } };
        },
        "line.shown": ({ event }, enq) => {
          emit(enq, { type: "line.release" });
          return { context: { lastLineRead: event.read, line: "shown" } };
        },
        "batch.settled": settledEndsSkip,
      },
    },
  },
  on: {
    setSettings: ({ context, event }, enq) => {
      emit(enq, { type: "settings.apply", settings: event.settings });
      return { context: { skipMode: event.settings.skipMode ?? context.skipMode } };
    },
    "load.done": (_args, enq) => {
      emit(enq, { type: "mode.changed", mode: "normal" });
      return { target: "#playerModeNormal", context: { mode: "normal", autoPending: false } };
    },
  },
});
