/** Putting a stage up: its assets, behind a Loading screen if they are slow, and its music. */

import { Effect, Fiber, Scope } from "effect";
import type { Bindings } from "../bindings/schema.js";
import { stageFiles, stageMusic } from "../cues/files.js";
import type { Stage } from "../model.js";
import { AssetMissing } from "../ports/index.js";
import type { AssetLoader, AudioPort, Presenter } from "../ports/index.js";

export const makeStage = (options: {
  readonly presenter: Presenter;
  readonly assets: AssetLoader;
  readonly audio: AudioPort;
  readonly bindings: Bindings;
}) => {
  const showLoadingDuring = <A, E>(
    effect: Effect.Effect<A, E, Scope.Scope>,
  ): Effect.Effect<A, E, Scope.Scope> =>
    Effect.gen(function* () {
      let shown = false;
      const timer = yield* Effect.forkScoped(
        Effect.andThen(
          Effect.sleep("300 millis"),
          Effect.sync(() => {
            shown = true;
          }),
        ).pipe(Effect.andThen(options.presenter.showScreen({ _tag: "Loading", progress: 0 }))),
      );
      // failure-policy: held only to take the Loading screen down, then raised again.
      const result = yield* Effect.exit(effect);
      yield* Fiber.interrupt(timer);
      if (shown) yield* options.presenter.hideScreen;
      return yield* result;
    });

  const ensureAssets = (files: ReadonlyArray<string>): Effect.Effect<void, never, Scope.Scope> => {
    const unique = [...new Set(files)];
    if (unique.length === 0) return Effect.void;
    return showLoadingDuring(
      options.assets
        .ensure(unique)
        .pipe(
          Effect.catchTag("AssetMissing", (error: AssetMissing) =>
            Effect.logDebug(`AssetMissing: ${error.file}`),
          ),
        ),
    );
  };

  /**
   * The restored stage's music (§7.7): silent without music or at `stop` / `fadeOut`.
   * Begun on a fiber of the player scope, started at once and not awaited: a port
   * whose `play` waits (player-web before audio is unlocked) must not hold a
   * restore, and a later restore does not interrupt it (spec 0.47.2 §3).
   */
  const restartMusic = (stage: Stage): Effect.Effect<void, never, Scope.Scope> => {
    const music = stageMusic(options.bindings, stage);
    // failure-policy: nothing joins this fiber, so a failing custom port is logged here.
    const call = (
      music === undefined ? options.audio.stop("music", 0) : options.audio.play("music", music)
    ).pipe(Effect.catchCause((cause) => Effect.logWarning("stage music failed", cause)));
    return Effect.asVoid(Effect.forkScoped(call, { startImmediately: true }));
  };

  const presentStage = (stage: Stage): Effect.Effect<void, never, Scope.Scope> =>
    Effect.gen(function* () {
      yield* ensureAssets(stageFiles(options.bindings, stage));
      yield* options.presenter.restore(stage);
      yield* restartMusic(stage);
    });

  return { ensureAssets, presentStage };
};
