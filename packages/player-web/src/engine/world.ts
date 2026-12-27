import { Context, Deferred, Effect, Layer, Stream } from "effect";
import type { Container } from "pixi.js";
import type { Behaviour, Running, WorldShape } from "./types.js";
import { PixiApp } from "./app.js";

const resume = (ended: ReadonlyArray<Running>): void => {
  for (const entry of ended) Deferred.doneUnsafe(entry.done, Effect.void);
};

/**
 * End behaviours already taken out of the world: all are disposed before the
 * first waiter resumes. A waiter may cancel the rest and put their targets at
 * rest (a restore does), which a dispose still to come would undo.
 */
const end = (ended: ReadonlyArray<Running>): void => {
  for (const entry of ended) entry.behaviour.dispose();
  resume(ended);
};

/** The scene behaviour scheduler. */
export class World extends Context.Service<World, WorldShape>()("Lute.Web.World") {
  /** Build a world and run it from the Pixi application ticker. */
  static readonly layer = Layer.effect(
    World,
    Effect.gen(function* () {
      const pixi = yield* PixiApp;
      const entries: Running[] = [];
      const takeMatching = (target: Container | undefined): Running[] | undefined => {
        let taken: Running[] | undefined;
        let index = entries.length - 1;
        while (index >= 0) {
          const entry = entries[index];
          if (entry === undefined) {
            index -= 1;
            continue;
          }
          if (target === undefined || entry.target === target) {
            const last = entries.pop();
            if (last !== undefined && index < entries.length) entries[index] = last;
            if (taken === undefined) taken = [entry];
            else taken.push(entry);
          }
          index -= 1;
        }
        return taken;
      };
      const start = (target: Container, behaviour: Behaviour): Deferred.Deferred<void> => {
        const done = Deferred.makeUnsafe<void>();
        entries.push({ target, behaviour, done });
        return done;
      };
      const cancelNow = (target: Container): void => {
        const taken = takeMatching(target);
        if (taken !== undefined) end(taken);
      };
      const world: WorldShape = {
        run: (target, behaviour) => Deferred.await(start(target, behaviour)),
        launch: start,
        finishAll: (target) =>
          Effect.sync(() => {
            const taken = takeMatching(target);
            if (taken === undefined) return;
            // Each is disposed before the next finishes: a dispose may hide the
            // target that a later one on it leaves shown.
            for (const entry of taken) {
              if (!entry.target.destroyed) entry.behaviour.finish();
              entry.behaviour.dispose();
            }
            resume(taken);
          }),
        cancel: (target) => Effect.sync(() => cancelNow(target)),
        cancelNow,
        size: Effect.sync(() => entries.length),
      };
      const ticker = Stream.runForEach(pixi.frames, (dt) =>
        Effect.sync(() => {
          let completed: Running[] | undefined;
          let index = entries.length - 1;
          while (index >= 0) {
            const entry = entries[index];
            if (entry === undefined) {
              index -= 1;
              continue;
            }
            // A behaviour on something already destroyed (an actor removed while it
            // was still arriving, say) has nothing left to move: it ends here
            // instead of throwing and stopping the world for everything else.
            if (entry.target.destroyed || entry.behaviour.update(dt) === "done") {
              const last = entries.pop();
              if (last !== undefined && index < entries.length) entries[index] = last;
              if (completed === undefined) completed = [entry];
              else completed.push(entry);
            }
            index -= 1;
          }
          // Only once `entries` is consistent: a waiter or `onEnd` callback may
          // synchronously cancel or launch behaviours on this same world.
          if (completed !== undefined) end(completed);
        }),
      );
      yield* Effect.forkScoped(ticker);
      return world;
    }),
  );
}
