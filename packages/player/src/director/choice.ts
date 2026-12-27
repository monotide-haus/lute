import { Cause, Effect, Stream } from "effect";
import type { MachineEvent } from "../model.js";
import type { ChoiceView, Presenter } from "../ports/index.js";

const failure = "choice menu failed";

/**
 * Show one menu and offer its answer to the machine. A menu that fails, or
 * answers an id it does not have, halts the player: the same presenter would
 * answer the same again. A menu the director closes is only interrupted.
 */
export const askMenu = (
  presenter: Presenter,
  menu: ChoiceView,
  seconds: Effect.Effect<number>,
  offer: (event: MachineEvent) => Effect.Effect<void>,
  stopTimers: () => Effect.Effect<void>,
): Effect.Effect<void> => {
  const remaining = Stream.fromEffectRepeat(Effect.andThen(Effect.sleep(100), seconds));
  return Effect.suspend(() => presenter.showChoice(menu, remaining)).pipe(
    Effect.tap((option) => {
      if (menu.options.some(({ id }) => id === option)) return Effect.void;
      const ids = menu.options.map(({ id }) => id).join(", ");
      return Effect.die(new Error(`menu "${menu.id}" has no option "${option}"; it has: ${ids}`));
    }),
    Effect.flatMap((option) => offer({ type: "choose", option })),
    // failure-policy: logged, and the player halts; an interrupted menu was closed, not broken.
    Effect.catchCauseIf(
      (cause) => !Cause.hasInterrupts(cause),
      (cause) =>
        Effect.logError(failure, cause).pipe(
          Effect.andThen(stopTimers()),
          // The machine's halt: its `failed` leaves the choice open to be answered or time out.
          Effect.andThen(
            offer({
              type: "batch.settled",
              await: { type: "halted", kind: "presenter", message: failure },
            }),
          ),
          Effect.andThen(presenter.hideChoice),
        ),
    ),
  );
};
