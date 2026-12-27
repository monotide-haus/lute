/** What runs for one open choice: its menu and, on a timed one, its countdown. */
import { Effect, Fiber, Semaphore, Stream, SubscriptionRef } from "effect";
import type { MachineEvent } from "../model.js";
import type { ChoiceView, Presenter } from "../ports/index.js";

const failure = "choice menu failed";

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
  /** An `offer` for the choice open now: what it queues is dropped once that one is closed. */
  const opened = () => {
    const at = generation;
    const current = () => at === generation;
    return { current, offer: (event: MachineEvent) => queue(event, current) };
  };
  return {
    opened,
    show: (view: () => ChoiceView, seconds: Effect.Effect<number>) =>
      Effect.gen(function* () {
        const { current, offer } = opened();
        const asked = askMenu(presenter, view, seconds, offer, current);
        fiber = yield* Effect.forkScoped(turn.withPermit(asked));
      }),
    close: Effect.suspend(() => {
      generation++;
      // Not awaited: a menu that only `hideChoice` releases would hold the director for ever.
      fiber?.interruptUnsafe();
      fiber = undefined;
      return presenter.hideChoice;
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
): Effect.Effect<void> => {
  const remaining = Stream.fromEffectRepeat(Effect.andThen(Effect.sleep(100), seconds));
  return Effect.suspend(() => {
    const menu = view();
    return presenter.showChoice(menu, remaining).pipe(
      Effect.tap((option) => {
        if (menu.options.some(({ id }) => id === option)) return Effect.void;
        const ids = menu.options.map(({ id }) => id).join(", ");
        return Effect.die(new Error(`menu "${menu.id}" has no option "${option}"; it has: ${ids}`));
      }),
      Effect.flatMap((option) => offer({ type: "choose", option })),
    );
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
export const countdown = (
  from: number,
  seconds: SubscriptionRef.SubscriptionRef<number>,
  paused: () => boolean,
  offer: (event: MachineEvent) => Effect.Effect<void>,
): Effect.Effect<void> =>
  Effect.gen(function* () {
    let remaining = from;
    yield* SubscriptionRef.set(seconds, remaining);
    while (remaining > 0) {
      yield* Effect.sleep(100);
      if (paused()) continue;
      remaining = Math.max(0, Math.round(((remaining * 1000 - 100) / 1000) * 1000) / 1000);
      yield* SubscriptionRef.set(seconds, remaining);
      yield* offer({ type: "countdown.tick", remaining });
    }
    yield* offer({ type: "countdown.expired" });
  });
