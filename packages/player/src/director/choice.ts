/** What runs for one open choice: its menu and, on a timed one, its countdown. */
import { Effect, Fiber, Schedule, Semaphore, Stream, SubscriptionRef } from "effect";
import type { MachineEvent } from "../model.js";
import type { ChoiceView, Presenter } from "../ports/index.js";

const failure = "choice menu failed";
/** How long the next menu waits for the one before it to end before that is logged. */
const slow = "3 seconds";
/** How often a timed choice counts down, and its menu is told what is left. */
const tick = "100 millis";

/**
 * The menu of the open choice. One shows at a time, and closing a choice voids
 * what its menu or countdown had queued for it.
 */
export const makeChoiceMenu = Effect.fn("Lute.Player.Director.makeChoiceMenu")(function* (
  presenter: Presenter,
  queue: (event: MachineEvent, current: () => boolean) => Effect.Effect<void>,
) {
  let fiber: Fiber.Fiber<void> | undefined;
  let generation = 0;
  // A closed menu has cleaned up before the next one is shown.
  const turn = yield* Semaphore.make(1);
  let holder = { id: "", reported: false };
  /** Run `shown`, the menu `id`, once the one before it has ended; a long wait is logged once. */
  const inTurn = <A>(id: string, shown: Effect.Effect<A>): Effect.Effect<A> =>
    Effect.gen(function* () {
      const warn = Effect.suspend(() => {
        if (holder.reported) return Effect.void;
        holder.reported = true;
        return Effect.logWarning(
          `choice menu "${id}" has waited ${slow} for menu "${holder.id}" to end: ` +
            "a menu must end once it is interrupted or hideChoice runs",
        );
      });
      const waiting = yield* Effect.forkChild(Effect.andThen(Effect.sleep(slow), warn));
      const run = Effect.suspend(() => {
        holder = { id, reported: false };
        return Effect.andThen(Fiber.interrupt(waiting), shown);
      });
      return yield* turn.withPermit(run);
    });
  /** An `offer` for the choice open now: what it queues is dropped once that one is closed. */
  const opened = () => {
    const at = generation;
    const current = () => at === generation;
    return { current, offer: (event: MachineEvent) => queue(event, current) };
  };
  let timer: Fiber.Fiber<void, never> | undefined;
  const remaining = yield* SubscriptionRef.make<number>(0);
  let paused = false;
  return {
    show: (view: () => ChoiceView) =>
      Effect.gen(function* () {
        const { current, offer } = opened();
        const seconds = SubscriptionRef.get(remaining);
        const asked = askMenu(presenter, view, seconds, offer, current, inTurn);
        fiber = yield* Effect.forkScoped(asked);
      }),
    close: Effect.suspend(() => {
      generation++;
      // Not awaited: a menu that only `hideChoice` releases would hold the director for ever.
      fiber?.interruptUnsafe();
      fiber = undefined;
      return presenter.hideChoice;
    }),
    startCountdown: (from: number) =>
      Effect.gen(function* () {
        if (timer !== undefined) yield* Fiber.interrupt(timer);
        paused = false;
        const offer = opened().offer;
        timer = yield* Effect.forkScoped(countdown(from, remaining, () => paused, offer));
      }),
    pauseCountdown: Effect.sync(() => {
      paused = true;
    }),
    resumeCountdown: Effect.sync(() => {
      paused = false;
    }),
    cancelCountdown: Effect.suspend(() =>
      timer === undefined
        ? Effect.void
        : Fiber.interrupt(timer).pipe(
            Effect.andThen(
              Effect.sync(() => {
                timer = undefined;
              }),
            ),
          ),
    ),
    /** The countdown's part of stopping every timer. */
    stopCountdown: Effect.gen(function* () {
      if (timer !== undefined) yield* Fiber.interrupt(timer);
      timer = undefined;
      paused = false;
    }),
  };
});

/**
 * Show one menu and offer its answer to the machine. A menu that fails, ends
 * itself, or answers an id it does not have, halts the player: the same
 * presenter would answer the same again.
 */
const askMenu = (
  presenter: Presenter,
  view: () => ChoiceView,
  seconds: Effect.Effect<number>,
  offer: (event: MachineEvent) => Effect.Effect<void>,
  current: () => boolean,
  inTurn: <A>(id: string, shown: Effect.Effect<A>) => Effect.Effect<A>,
): Effect.Effect<void> => {
  const remaining = Stream.fromEffectRepeat(Effect.andThen(Effect.sleep(tick), seconds));
  return Effect.suspend(() => {
    const menu = view();
    const shown = presenter.showChoice(menu, remaining).pipe(
      Effect.tap((option) => {
        if (menu.options.some(({ id }) => id === option)) return Effect.void;
        const ids = menu.options.map(({ id }) => id).join(", ");
        return Effect.die(new Error(`menu "${menu.id}" has no option "${option}"; it has: ${ids}`));
      }),
      Effect.flatMap((option) => offer({ type: "choose", option })),
    );
    return inTurn(menu.id, shown);
  }).pipe(
    // failure-policy: logged, and the player halts. Closing a menu interrupts it from outside,
    // which this does not catch; whatever a closed one does after that is not a failure.
    Effect.catchCause((cause) =>
      current()
        ? Effect.logError(failure, cause).pipe(
            Effect.andThen(
              offer({
                type: "batch.settled",
                await: { type: "halted", kind: "presenter", message: failure },
              }),
            ),
          )
        : Effect.void,
    ),
  );
};

/** Count a timed choice down in tenths of a second, then offer its expiry. */
const countdown = (
  from: number,
  seconds: SubscriptionRef.SubscriptionRef<number>,
  paused: () => boolean,
  offer: (event: MachineEvent) => Effect.Effect<void>,
): Effect.Effect<void> =>
  Effect.gen(function* () {
    let remaining = from;
    yield* SubscriptionRef.set(seconds, remaining);
    if (remaining > 0) {
      const step = Effect.gen(function* () {
        if (paused()) return remaining;
        remaining = Math.max(0, Math.round(((remaining * 1000 - 100) / 1000) * 1000) / 1000);
        yield* SubscriptionRef.set(seconds, remaining);
        yield* offer({ type: "countdown.tick", remaining });
        return remaining;
      });
      yield* Effect.sleep(tick);
      yield* Effect.repeat(step, {
        schedule: Schedule.spaced(tick),
        while: (left) => left > 0,
      });
    }
    yield* offer({ type: "countdown.expired" });
  });
