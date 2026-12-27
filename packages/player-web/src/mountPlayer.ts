import { Effect, Exit, Layer, ManagedRuntime, Scope, SubscriptionRef } from "effect";
import type * as Runtime from "@lute-lang/runtime";
import type {
  PlayerAction,
  PlayerView,
  Input as PlayerInput,
  SaveRuntime,
} from "@lute-lang/player";
import { mount, type MountOptions, type WebPlayerHandle } from "./mount.js";

/** Promise facade for non-Effect hosts; this is the only Promise API. */
export const mountPlayer = async (
  element: HTMLElement,
  options: MountOptions,
): Promise<{
  readonly unmount: () => Promise<void>;
  readonly view: () => Promise<PlayerView>;
  readonly act: (action: PlayerAction) => Promise<void>;
  readonly send: (input: PlayerInput) => Promise<void>;
  readonly snapshot: () => Promise<SaveRuntime>;
  readonly restore: (save: SaveRuntime) => Promise<void>;
  /** The handle's runtime session: read `session.current` for the state the `program` queries take. */
  readonly session: WebPlayerHandle["session"];
  readonly program: WebPlayerHandle["program"];
  readonly bundle: Runtime.Bundle.Bundle;
}> => {
  const runtime = ManagedRuntime.make(Layer.empty);
  const scope = Scope.makeUnsafe("parallel");
  try {
    const handle = await runtime.runPromise(
      Effect.provideService(mount(element, options), Scope.Scope, scope).pipe(
        Effect.onError((cause) =>
          // failure-policy: the caller gets the mount's error; a failing close is only logged.
          Scope.close(scope, Exit.failCause(cause)).pipe(
            Effect.catchCause((failed) =>
              Effect.logWarning("closing the failed mount failed", failed),
            ),
          ),
        ),
      ),
    );
    let closed = false;
    return {
      unmount: async () => {
        if (closed) return;
        closed = true;
        await runtime.runPromise(handle.shutdown);
        await runtime.runPromise(Scope.close(scope, Exit.void));
        await runtime.dispose();
      },
      view: () => runtime.runPromise(SubscriptionRef.get(handle.view)),
      act: (action) => runtime.runPromise(handle.actions(action)),
      send: (input) => runtime.runPromise(handle.send(input)),
      snapshot: () => runtime.runPromise(handle.snapshot),
      restore: (save) => runtime.runPromise(handle.restore(save)),
      session: handle.session,
      program: handle.program,
      bundle: handle.bundle,
    };
  } catch (error) {
    await runtime.dispose();
    throw error;
  }
};

/** Namespace-style web facade. */
export const LuteWeb = { mount, mountPlayer };
