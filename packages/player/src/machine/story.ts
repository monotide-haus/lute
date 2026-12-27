/** The story region of the player statechart. */

import type { Await } from "../model.js";
import { emit, noOverlay, initialContext, showHalted, showEnded, initial } from "./setup.js";
import type { TransitionResult, Transition } from "./setup.js";

const awaitStoryTarget = (await_: Await): string => {
  if (await_.type === "awaitChoice")
    return await_.menu.timeout === undefined || await_.menu.timeout === null
      ? "#playerStoryChoiceOpen"
      : "#playerStoryChoiceTimed";
  if (await_.type === "awaitBridge") return "#playerStoryBridge";
  if (await_.type === "idle") return "#playerStoryIdle";
  if (await_.type === "ended") return "#playerStoryEnded";
  await_.type satisfies "halted";
  return "#playerStoryHalted";
};

const choiceSettled: Transition = ({ context, event }, enq) => {
  if (event.type !== "batch.settled" || event.await.type !== "awaitChoice") return;
  const timed = event.await.menu.timeout !== undefined && event.await.menu.timeout !== null;
  emit(enq, { type: "choice.show", await: event.await });
  if (timed) emit(enq, { type: "countdown.start", seconds: event.await.menu.timeout ?? 0 });
  return {
    target: timed ? "#playerStoryChoiceTimed" : "#playerStoryChoiceOpen",
    context: {
      await: event.await,
      countdownRemaining: timed ? (event.await.menu.timeout ?? 0) : undefined,
    },
  };
};

const settled: Transition = ({ event }, enq) => {
  if (event.type !== "batch.settled") return;
  const await_ = event.await;
  if (await_.type === "awaitChoice") return choiceSettled({ context: initialContext, event }, enq);
  if (await_.type === "awaitBridge") {
    emit(enq, { type: "bridge.call", await: await_ });
    return { target: "#playerStoryBridge", context: { await: await_ } };
  }
  if (await_.type === "idle") {
    emit(enq, { type: "idle.flow", await: await_ });
    return { target: "#playerStoryIdle", context: { await: await_ } };
  }
  if (await_.type === "ended") {
    emit(enq, { type: "screen.show", screen: showEnded(await_.reason) });
    return { target: "#playerStoryEnded", context: { await: await_ } };
  }
  emit(enq, { type: "screen.show", screen: showHalted(await_.message) });
  return {
    target: "#playerStoryHalted",
    context: { await: await_, haltedMessage: await_.message },
  };
};

const readerRollback: Transition = (args, enq) => {
  if (noOverlay(args)) emit(enq, { type: "rollback" });
};

/** Left for the title: no choice, countdown or line of the run stays. */
const leftForTitle: Transition = ({ context, event }) => {
  if (event.type !== "confirm" || !event.yes || context.pendingConfirm?.type !== "toTitle") return;
  return {
    target: "#playerStoryRunning",
    context: { await: undefined, line: undefined, countdownRemaining: undefined },
  };
};

const releaseShown: Transition = (args, enq) => {
  if (!noOverlay(args)) return;
  emit(enq, { type: "line.release" });
  return { target: "#playerStoryRunning", context: { line: undefined, autoPending: false } };
};

/** What the story waits for: a line, a choice, a bridge, idle, or nothing more. */
export const story = initial.createStateConfig({
  initial: "running",
  states: {
    running: {
      id: "playerStoryRunning",
      on: {
        // A new batch leaves the previous await (an `ended` must not outlive it).
        "batch.started": () => ({
          target: "#playerStoryRunning",
          context: { advanceBuffered: false, await: undefined },
        }),
        "line.typing": ({ event }) => ({
          target: "#playerStoryTyping",
          context: {
            line: "typing",
            lastLineRead: event.read,
            hasVoice: event.hasVoice,
            advanceBuffered: false,
          },
        }),
        "line.shown": ({ event }) => ({
          target: "#playerStoryShown",
          context: { line: "shown", lastLineRead: event.read, hasVoice: event.hasVoice },
        }),
        "batch.settled": settled,
      },
    },
    typing: {
      id: "playerStoryTyping",
      on: {
        advance: ({ context }, enq) => {
          if (context.overlayStack.length !== 0 || context.uiHidden) return;
          // A presenter that confirms lines itself: keep the confirm for the release.
          if (context.confirmsLines) return { context: { advanceBuffered: true } };
          emit(enq, { type: "line.reveal" });
          return { target: "#playerStoryShown" };
        },
        "auto.elapsed": ({ context }, enq) => {
          if (context.overlayStack.length !== 0 || context.uiHidden) return;
          emit(enq, { type: "line.release" });
          return {
            target: "#playerStoryRunning",
            context: { line: undefined, autoPending: false },
          };
        },
        rollback: readerRollback,
        "line.shown": ({ context, event }, enq) => {
          if (context.advanceBuffered && context.mode !== "skip") {
            emit(enq, { type: "line.release" });
            return {
              target: "#playerStoryRunning",
              context: {
                line: undefined,
                autoPending: false,
                advanceBuffered: false,
                lastLineRead: event.read,
                hasVoice: event.hasVoice,
              },
            };
          }
          return {
            target: "#playerStoryShown",
            context: {
              line: "shown",
              lastLineRead: event.read,
              hasVoice: event.hasVoice,
              advanceBuffered: false,
            },
          };
        },
      },
    },
    shown: {
      id: "playerStoryShown",
      on: {
        advance: releaseShown,
        "auto.elapsed": releaseShown,
        "line.released": ({ context }) => ({
          target: "#playerStoryRunning",
          context: { line: undefined, autoPending: false },
        }),
        rollback: readerRollback,
      },
    },
    choice: {
      initial: "open",
      states: {
        open: { id: "playerStoryChoiceOpen", on: {} },
        timed: {
          id: "playerStoryChoiceTimed",
          on: {
            "countdown.tick": ({ event }) => ({
              context: { countdownRemaining: event.remaining },
            }),
            "countdown.expired": ({ context }, enq) => {
              if (context.await?.type !== "awaitChoice") return;
              emit(enq, { type: "countdown.cancel" });
              emit(enq, { type: "choice.hide" });
              emit(enq, {
                type: "session.send",
                input: { type: "timeout", request: context.await.request },
              });
              return {
                target: "#playerStoryRunning",
                context: { countdownRemaining: undefined, await: undefined },
              };
            },
          },
        },
      },
      on: {
        // Also with the UI hidden: the menu stays on screen and answers once.
        choose: ({ context, event }, enq) => {
          if (context.overlayStack.length !== 0 || context.await?.type !== "awaitChoice") return;
          if (context.countdownRemaining !== undefined) emit(enq, { type: "countdown.cancel" });
          emit(enq, { type: "choice.hide" });
          emit(enq, {
            type: "session.send",
            input: { type: "choose", option: event.option, request: context.await.request },
          });
          return {
            target: "#playerStoryRunning",
            context: { await: undefined, countdownRemaining: undefined },
          };
        },
        rollback: readerRollback,
      },
    },
    bridge: {
      id: "playerStoryBridge",
      on: {
        "bridge.answered": { target: "#playerStoryRunning" },
        "bridge.unhandled": ({ event }, enq) => {
          emit(enq, {
            type: "screen.show",
            screen: showHalted(`Bridge '${event.tag}' is unhandled`),
          });
          return {
            target: "#playerStoryHalted",
            context: { haltedMessage: `Bridge '${event.tag}' is unhandled` },
          };
        },
      },
    },
    idle: {
      id: "playerStoryIdle",
      on: {
        "batch.settled": settled,
        rollback: readerRollback,
      },
    },
    ended: {
      id: "playerStoryEnded",
      on: {
        toTitle: { target: "#playerStoryRunning" },
        confirm: { target: "#playerStoryRunning" },
      },
    },
    halted: {
      id: "playerStoryHalted",
      on: {
        toTitle: { target: "#playerStoryRunning" },
        confirm: { target: "#playerStoryRunning" },
      },
    },
  },
  on: {
    "batch.started": () => ({
      target: "#playerStoryRunning",
      context: { advanceBuffered: false, await: undefined },
    }),
    // Acknowledgements the director sends in every state; only some states act on them.
    "line.released": () => undefined,
    "save.done": () => undefined,
    "batch.settled": settled,
    confirm: leftForTitle,
    // A `failed` reaches only the flow; this takes the story with it.
    halted: {
      target: "#playerStoryHalted",
      context: { line: undefined, countdownRemaining: undefined },
    },
    "load.done": ({ event }, enq): TransitionResult => {
      const await_ = event.await;
      if (await_.type === "awaitChoice") {
        emit(enq, { type: "choice.show", await: await_ });
        if (await_.menu.timeout !== undefined && await_.menu.timeout !== null)
          emit(enq, { type: "countdown.start", seconds: await_.menu.timeout });
      } else if (await_.type === "awaitBridge") emit(enq, { type: "bridge.call", await: await_ });
      else if (await_.type === "idle") emit(enq, { type: "idle.flow", await: await_ });
      else if (await_.type === "ended")
        emit(enq, { type: "screen.show", screen: showEnded(await_.reason) });
      else if (await_.type === "halted")
        emit(enq, { type: "screen.show", screen: showHalted(await_.message) });
      else await_ satisfies never;
      return {
        target: awaitStoryTarget(await_),
        context: {
          await: await_,
          line: undefined,
          countdownRemaining:
            await_.type === "awaitChoice" ? (await_.menu.timeout ?? undefined) : undefined,
          autoPending: false,
          advanceBuffered: false,
          haltedMessage: await_.type === "halted" ? await_.message : undefined,
        },
      };
    },
  },
});
