/** Telling the reader what failed while the story goes on. */

import { Cause, Effect, Scope } from "effect";
import type { PlayerNotice, Presenter } from "../ports/index.js";

/** Run a write nothing may halt on; `failure` is what is logged when it fails. */
export type WatchedWrite = <A, E, R>(
  write: Effect.Effect<A, E, R>,
  failure: string,
) => Effect.Effect<void, never, R>;

export interface Notices {
  /** Tell the reader. The story waits for neither the telling nor its failure. */
  readonly notify: (notice: PlayerNotice) => Effect.Effect<void>;
  /** For the `auto` slot's writes. */
  readonly autosaveWrite: WatchedWrite;
  /** For the read history's and the lineage's writes. */
  readonly progressWrite: WatchedWrite;
}

export const makeNotices = (presenter: Presenter, scope: Scope.Scope): Notices => {
  const notify = (notice: PlayerNotice): Effect.Effect<void> =>
    Effect.suspend(() => presenter.notify?.(notice) ?? Effect.void).pipe(
      // failure-policy: a notice that cannot be shown is logged; it never halts the story.
      Effect.catchCause((cause) => Effect.logWarning("notify failed", cause)),
      Effect.forkIn(scope),
      Effect.asVoid,
    );

  /**
   * Writes the reader did not ask for: a failure is logged and never stops the
   * story. `notice` is told at the first one, and again only after one of these
   * writes succeeded in between.
   */
  const watched = (notice: PlayerNotice): WatchedWrite => {
    let told = false;
    return <A, E, R>(write: Effect.Effect<A, E, R>, failure: string) =>
      write.pipe(
        Effect.andThen(
          Effect.sync(() => {
            told = false;
          }),
        ),
        // failure-policy: logged and told; an interrupted write is not a failed one.
        Effect.catchCause((cause) => {
          if (Cause.hasInterruptsOnly(cause)) return Effect.interrupt;
          const first = !told;
          told = true;
          return Effect.andThen(
            Effect.logWarning(failure, cause),
            first ? notify(notice) : Effect.void,
          );
        }),
      );
  };

  return {
    notify,
    autosaveWrite: watched({ _tag: "SaveFailed", slot: "auto" }),
    progressWrite: watched({ _tag: "ProgressNotSaved" }),
  };
};
