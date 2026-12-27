/**
 * The host's side of an await: its hooks on a fiber of their own, the idle menu, the bridge,
 * and the inputs sent while the story waits.
 */

import { Effect, Fiber, Schema, Scope } from "effect";
import type { Errors } from "@lute-lang/runtime";
import type { DirectorCommand, Input, MachineEvent, Output, PlayerView } from "../model.js";
import type { PlayerHost, Presenter } from "../ports/index.js";
import type { PlayerSessionShape } from "../session/index.js";
import type { makeReport } from "./failure.js";

export const makeHost = <Busy>(deps: {
  readonly options: {
    readonly session: PlayerSessionShape;
    readonly presenter: Presenter;
    readonly host?: PlayerHost;
  };
  readonly currentView: () => PlayerView;
  readonly busy: () => Busy;
  /** Whether a batch is presenting. */
  readonly presenting: () => boolean;
  readonly playBatch: (output: Output) => Effect.Effect<void, never, Scope.Scope>;
  readonly reportFailure: ReturnType<typeof makeReport>;
  readonly tell: (event: MachineEvent) => Effect.Effect<void>;
  readonly queueResult: (
    generation: number,
    apply: Effect.Effect<void, unknown, Scope.Scope>,
  ) => Effect.Effect<boolean>;
}) => {
  const { options, currentView, busy, presenting, playBatch } = deps;
  const { reportFailure, tell, queueResult } = deps;
  type SendError = Errors.RuntimeRejection | Errors.InputLogError | Busy;
  // The host hook (idle flow, bridge handler) of the current await, on a fiber
  // of its own; `hostGeneration` invalidates results of an abandoned await.
  let hostFiber: Fiber.Fiber<void, never> | undefined;
  let hostGeneration = 0;
  let idleOptions: ReadonlyArray<{ readonly label: string; readonly input: Input }> = [];

  /** Abandon the host hook of the current await (a `send`, or any input that leaves it). */
  const interruptHost = Effect.fn("Lute.Player.Director.interruptHost")(function* () {
    hostGeneration++;
    if (hostFiber !== undefined) {
      yield* Fiber.interrupt(hostFiber);
      hostFiber = undefined;
    }
  });

  const clearIdle = (): void => {
    idleOptions = [];
  };

  /** Run a host hook on its own fiber; `apply` its result in the loop while the await is current. */
  const forkHost = <A>(
    hook: Effect.Effect<A>,
    apply: (value: A) => Effect.Effect<void, unknown, Scope.Scope>,
  ): Effect.Effect<void, never, Scope.Scope> =>
    Effect.gen(function* () {
      yield* interruptHost();
      const generation = hostGeneration;
      hostFiber = yield* Effect.forkScoped(
        Effect.flatMap(hook, (value) => queueResult(generation, apply(value))).pipe(Effect.asVoid),
      );
    });

  /**
   * Send `input` at `idle` / `ended` (spec 0.41.0 §7.2–§7.3). A refusal (busy,
   * or the runtime's) changes nothing; an accepted input leaves the await and
   * plays its batch.
   */
  const sendInput = (input: Input): Effect.Effect<void, SendError, Scope.Scope> =>
    Effect.gen(function* () {
      const { story } = currentView();
      if (presenting() || (story !== "idle" && story !== "ended"))
        return yield* Effect.fail(busy());
      const output = yield* options.session.send(input);
      yield* interruptHost();
      // The idle menu or the ending screen gives way to the batch.
      if (idleOptions.length > 0 || story === "ended") yield* options.presenter.hideScreen;
      idleOptions = [];
      yield* playBatch(output);
    });

  /** Run the host's handler of a bridge the story waits at. */
  const callBridge = (command: Extract<DirectorCommand, { readonly type: "bridge.call" }>) => {
    const handler = options.host?.bridge?.[command.await.tag];
    if (handler === undefined) return tell({ type: "bridge.unhandled", tag: command.await.tag });
    const request = command.await.request;
    // The handler runs on a fiber of its own: actions keep working while
    // the host plays, and its `send` is refused as busy, not deadlocked.
    return forkHost(handler(command.await), (answer) =>
      Effect.gen(function* () {
        const fields = Schema.decodeUnknownSync(Schema.Record(Schema.String, Schema.Json))(
          answer.fields,
        );
        const output = yield* options.session.send({
          type: "bridgeResult",
          request,
          fields,
          ...(answer.writes === undefined ? {} : { writes: answer.writes }),
        });
        yield* playBatch(output);
        yield* tell({ type: "bridge.answered" });
      }).pipe(reportFailure("bridge answer failed")),
    );
  };

  const runIdle = (command: Extract<DirectorCommand, { readonly type: "idle.flow" }>) => {
    const sendIdle = (input: Input) => sendInput(input).pipe(reportFailure("idle input failed"));
    return Effect.gen(function* () {
      // 0.51.0 §4.6: the story settled at `idle` (after a batch, a load or
      // a rollback). The pending declared raises go first, one batch each,
      // until the queue is empty; only then the host `idle` and the
      // bindings' idle flow.
      const raised = yield* options.session.deliverRaise;
      if (raised !== undefined) return yield* playBatch(raised);
      // The idle flow runs on a fiber of its own (spec 0.41.0 §7.2): a host
      // `idle` that waits for the game never blocks actions or `send`.
      yield* forkHost(
        Effect.gen(function* () {
          const hostInput =
            options.host?.idle === undefined ? undefined : yield* options.host.idle(command.await);
          return hostInput !== undefined
            ? { _tag: "Input" as const, input: hostInput }
            : yield* options.session.idle;
        }),
        (result) => {
          if (result?._tag === "Input") return sendIdle(result.input);
          if (result?._tag !== "Menu") return Effect.void;
          idleOptions = result.options;
          return options.presenter.showScreen({
            _tag: "Idle",
            options: result.options.map(({ label }) => ({ label })),
          });
        },
      );
    });
  };

  /** Send what the reader picked in the idle menu. */
  const pickIdle = (index: number) => {
    // The idle menu answers once: a repeated pick (double click, held
    // key) must not send a second input while the first one runs.
    const selected = idleOptions[index];
    return selected === undefined
      ? Effect.void
      : sendInput(selected.input).pipe(reportFailure("idle input failed"));
  };

  /** Apply a hook's result, unless its await has been left. */
  const settle = (generation: number, apply: Effect.Effect<void, never, Scope.Scope>) =>
    Effect.suspend(() => {
      if (generation !== hostGeneration) return Effect.void;
      hostFiber = undefined;
      return apply;
    });

  return { interruptHost, clearIdle, sendInput, callBridge, runIdle, pickIdle, settle };
};
