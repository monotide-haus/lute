/** The overlay region of the player statechart. */

import { matchesState } from "xstate";
import type { ConfirmAction, MachineEvent, PlayerMachineContext } from "../model.js";
import { emit, initial } from "./setup.js";
import type { Enqueuer, TransitionResult, Transition } from "./setup.js";
import { slotsAfter, resumableAfter } from "./slots.js";

const overlayTarget = (
  stack: ReadonlyArray<PlayerMachineContext["overlayStack"][number]>,
): string => {
  const top = stack[stack.length - 1];
  if (top === undefined) return "#playerOverlayNone";
  if (top === "save" || top === "load")
    return top === "save" ? "#playerOverlaySave" : "#playerOverlayLoad";
  return `#playerOverlay${top.slice(0, 1).toUpperCase()}${top.slice(1)}`;
};

const overlayOpen =
  (name: PlayerMachineContext["overlayStack"][number]): Transition =>
  ({ context }, enq) => {
    const stack = [...context.overlayStack, name];
    if (context.countdownRemaining !== undefined) emit(enq, { type: "countdown.pause" });
    emit(enq, { type: "overlay.show", overlay: name, confirm: undefined });
    return {
      target: overlayTarget(stack),
      context: { overlayStack: stack },
    };
  };

/** A countdown the overlays paused runs on once none is left. */
const resumeCountdown = (
  context: PlayerMachineContext,
  stack: PlayerMachineContext["overlayStack"],
  enq: Enqueuer,
): void => {
  if (stack.length === 0 && context.countdownRemaining !== undefined)
    emit(enq, { type: "countdown.resume" });
};

const overlayClose: Transition = ({ context }, enq) => {
  const stack = context.overlayStack.slice(0, -1);
  const top = stack.at(-1);
  emit(
    enq,
    top === undefined
      ? { type: "overlay.hide" }
      : { type: "overlay.show", overlay: top, confirm: undefined },
  );
  resumeCountdown(context, stack, enq);
  return {
    target: overlayTarget(stack),
    context: { overlayStack: stack, pendingConfirm: undefined },
  };
};

/** The reader's inputs: each shows a hidden UI again. */
const readerInputs: Partial<Record<MachineEvent["type"], true>> = {
  advance: true,
  toggleAuto: true,
  toggleSkip: true,
  skipHold: true,
  rollback: true,
  openBacklog: true,
  openMenu: true,
  openSave: true,
  openLoad: true,
  openSettings: true,
  quickSave: true,
  quickLoad: true,
  hideUI: true,
  choose: true,
  close: true,
  newGame: true,
  continue: true,
  toTitle: true,
  saveSlot: true,
  loadSlot: true,
  deleteSlot: true,
  confirm: true,
};

const showUi: Transition = ({ context }, enq) => {
  if (!context.uiHidden) return;
  emit(enq, { type: "ui.hidden", hidden: false });
  return { target: "#playerOverlayNone", context: { uiHidden: false } };
};

/**
 * While the UI is hidden. What the story reports (a line, a tick, a save)
 * leaves it hidden; releasing a held skip is not an input of its own.
 */
const hiddenInput: Transition = (args, enq) => {
  const { event } = args;
  if (!readerInputs[event.type] || (event.type === "skipHold" && !event.held)) return;
  return showUi(args, enq);
};

/** An error is not left behind a hidden UI. */
const showUiOnHalt: Transition = (args, enq) => {
  if (args.event.type !== "batch.settled" || args.event.await.type !== "halted") return;
  return showUi(args, enq);
};

const confirmFor =
  (action: ConfirmAction): Transition =>
  ({ context }, enq) => {
    if (context.autoPending) emit(enq, { type: "auto.cancel" });
    if (context.countdownRemaining !== undefined && context.overlayStack.length === 0)
      emit(enq, { type: "countdown.pause" });
    emit(enq, { type: "overlay.show", overlay: "confirm", confirm: action });
    return {
      target: "#playerOverlayConfirm",
      context: {
        overlayStack: [...context.overlayStack, "confirm"],
        pendingConfirm: action,
        autoPending: false,
      },
    };
  };

/** The screens opened over the game, the confirm, and the hidden UI. */
export const overlay = initial.createStateConfig({
  initial: "none",
  states: {
    none: {
      id: "playerOverlayNone",
      on: {
        openMenu: overlayOpen("menu"),
        openBacklog: overlayOpen("backlog"),
        openSave: overlayOpen("save"),
        openLoad: overlayOpen("load"),
        openSettings: overlayOpen("settings"),
        quickSave: (_args, enq) => {
          emit(enq, { type: "save", slot: "quick" });
        },
        quickLoad: ({ context }, enq) => {
          if (context.overlayStack.length > 0) return;
          return confirmFor({ type: "load", slot: "quick" })(
            { context, event: { type: "quickLoad" } },
            enq,
          );
        },
        hideUI: ({ context }, enq) => {
          const hidden = !context.uiHidden;
          emit(enq, { type: "ui.hidden", hidden });
          return {
            target: hidden ? "#playerOverlayHidden" : "#playerOverlayNone",
            context: { uiHidden: hidden },
          };
        },
        toTitle: ({ context, value }, enq) => {
          // At `ended` the flow leaves for the title without a confirm (spec 0.47.0 §2.5).
          if (context.overlayStack.length !== 0) return;
          if (context.await?.type === "ended" && !matchesState("flow.error", value)) return;
          return confirmFor({ type: "toTitle" })({ context, event: { type: "toTitle" } }, enq);
        },
      },
    },
    menu: {
      id: "playerOverlayMenu",
      on: {
        close: overlayClose,
        toTitle: ({ context }, enq) =>
          confirmFor({ type: "toTitle" })({ context, event: { type: "toTitle" } }, enq),
        openBacklog: overlayOpen("backlog"),
        openSave: overlayOpen("save"),
        openLoad: overlayOpen("load"),
        openSettings: overlayOpen("settings"),
      },
    },
    backlog: {
      id: "playerOverlayBacklog",
      on: { close: overlayClose, openMenu: overlayOpen("menu") },
    },
    saveLoad: {
      initial: "save",
      states: {
        save: {
          id: "playerOverlaySave",
          on: {
            close: overlayClose,
            openLoad: overlayOpen("load"),
            openSettings: overlayOpen("settings"),
          },
        },
        load: {
          id: "playerOverlayLoad",
          on: {
            close: overlayClose,
            openSave: overlayOpen("save"),
            openSettings: overlayOpen("settings"),
          },
        },
      },
      on: {
        saveSlot: ({ context, event }, enq) =>
          context.occupiedSlots.includes(event.slot)
            ? confirmFor({ type: "overwrite", slot: event.slot })({ context, event }, enq)
            : (emit(enq, { type: "save", slot: event.slot }), undefined),
        loadSlot: ({ context, event }, enq) =>
          confirmFor({ type: "load", slot: event.slot })({ context, event }, enq),
        deleteSlot: ({ context, event }, enq) =>
          confirmFor({ type: "delete", slot: event.slot })({ context, event }, enq),
        "slots.listed": () => undefined,
      },
    },
    settings: {
      id: "playerOverlaySettings",
      on: { close: overlayClose, openMenu: overlayOpen("menu") },
    },
    confirm: {
      id: "playerOverlayConfirm",
      on: {
        close: overlayClose,
        confirm: ({ context, event }, enq) => {
          const action = context.pendingConfirm;
          if (!event.yes || action === undefined) return overlayClose({ context, event }, enq);
          emit(enq, { type: "overlay.hide" });
          if (action.type === "overwrite") emit(enq, { type: "save", slot: action.slot });
          else if (action.type === "load") emit(enq, { type: "load", slot: action.slot });
          else if (action.type === "delete") emit(enq, { type: "delete", slot: action.slot });
          else if (action.type === "toTitle") {
            emit(enq, { type: "toTitle" });
            emit(enq, {
              type: "screen.show",
              screen: {
                _tag: "Title",
                canContinue: context.canContinue,
                background: undefined,
              },
            });
          } else action satisfies never;
          // The story goes on where it was; a load or the title replaces the countdown, and a
          // load that fails runs it on (`load.failed`).
          if (action.type === "overwrite" || action.type === "delete")
            resumeCountdown(context, [], enq);
          return {
            target: "#playerOverlayNone",
            context: { overlayStack: [], pendingConfirm: undefined },
          };
        },
      },
    },
    hidden: {
      id: "playerOverlayHidden",
      on: { "*": hiddenInput },
    },
  },
  on: {
    // Where the flow has stopped, any open overlay asks the confirm. Asked here and not by the
    // flow: a transition that targets another region restarts every region.
    toTitle: ({ context, value }, enq) => {
      if (context.overlayStack.length === 0 || context.pendingConfirm !== undefined) return;
      if (!matchesState("flow.ended", value) && !matchesState("flow.error", value)) return;
      return confirmFor({ type: "toTitle" })({ context, event: { type: "toTitle" } }, enq);
    },
    "slot.occupied": ({ context, event }, enq) => {
      // An open save or load screen is shown again with what the slots hold now.
      const top = context.overlayStack.at(-1);
      if (top === "save" || top === "load")
        emit(enq, { type: "overlay.show", overlay: top, confirm: undefined });
      const resumableSlots = resumableAfter(context.resumableSlots, event);
      return {
        context: {
          occupiedSlots: slotsAfter(context.occupiedSlots, event),
          resumableSlots,
          canContinue: resumableSlots.length > 0,
        },
      };
    },
    "load.failed": ({ context }, enq) => resumeCountdown(context, context.overlayStack, enq),
    "load.done": ({ context, event }, enq): TransitionResult => {
      if (context.uiHidden) emit(enq, { type: "ui.hidden", hidden: false });
      return {
        target: "#playerOverlayNone",
        context: {
          await: event.await,
          mode: "normal",
          overlayStack: [],
          uiHidden: false,
          line: undefined,
          countdownRemaining:
            event.await.type === "awaitChoice"
              ? (event.await.menu.timeout ?? undefined)
              : undefined,
          autoPending: false,
          pendingConfirm: undefined,
        },
      };
    },
    failed: showUi,
    // The Halted screen replaced the overlay's: closing that one must not hide it.
    halted: {
      target: "#playerOverlayNone",
      context: { overlayStack: [], pendingConfirm: undefined },
    },
    "bridge.unhandled": showUi,
    "batch.settled": showUiOnHalt,
  },
});
