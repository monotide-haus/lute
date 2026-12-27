/** Coming back to a point of a run: a slot's save, a host's save, a rollback. */

import { Effect, Scope } from "effect";
import type { Errors } from "@lute-lang/runtime";
import { isResumable } from "../machine/slots.js";
import type { MachineEvent, PlayerView, SaveRuntime, Stage } from "../model.js";
import type { Presenter, SlotId } from "../ports/index.js";
import type { PlayerSessionShape } from "../session/index.js";
import { SaveIncompatible } from "../session/index.js";
import type { ProfileStoreShape, SaveStoreShape } from "../stores/index.js";
import type { Autosave } from "../stores/autosave.js";

export const makeRestores = <Busy>(deps: {
  readonly options: {
    readonly session: PlayerSessionShape;
    readonly presenter: Presenter;
    readonly saves: SaveStoreShape;
    readonly profile: ProfileStoreShape;
    readonly autosave?: Autosave;
  };
  readonly stopAwait: Effect.Effect<void>;
  readonly presentStage: (stage: Stage) => Effect.Effect<void, never, Scope.Scope>;
  readonly readJournal: Map<number, ReadonlyArray<string>>;
  readonly forgetLine: () => void;
  readonly autosave: Effect.Effect<void, never, Scope.Scope>;
  readonly tell: (event: MachineEvent) => Effect.Effect<void>;
  readonly currentView: () => PlayerView;
  readonly busy: () => Busy;
}) => {
  const { options, stopAwait, presentStage, readJournal, forgetLine } = deps;
  const { autosave, tell, currentView, busy } = deps;
  type RestoreError = SaveIncompatible | Errors.RuntimeRejection | Errors.InputLogError | Busy;

  const loadSlot = (slot: SlotId): Effect.Effect<void, unknown, Scope.Scope> =>
    Effect.gen(function* () {
      yield* stopAwait;
      const saved = yield* options.saves.load(slot);
      const point = yield* options.session.restore(saved.runtime);
      // A loaded save starts another lineage: its input points are not the journal's.
      readJournal.clear();
      yield* options.presenter.hideScreen;
      yield* presentStage(point.stage);
      yield* tell({ type: "load.done", await: point.await });
    });

  /** Load the latest of the quick and the auto save. */
  const continueLatest = () =>
    Effect.flatMap(options.saves.list, (slots) => {
      // `savedAt` is an ISO time, so the later save compares greater.
      const latest = slots
        .filter(({ slot }) => isResumable(slot))
        .reduce<(typeof slots)[number] | undefined>(
          (best, save) => (best === undefined || save.savedAt > best.savedAt ? save : best),
          undefined,
        );
      return loadSlot(latest?.slot ?? "quick");
    });

  /** Stop everything the current await runs, and take down what it shows. */
  const abandonPresentation = Effect.gen(function* () {
    yield* stopAwait;
    forgetLine();
    yield* options.presenter.hideScreen;
    yield* options.presenter.clearLine;
  });

  /** A host `restore` (spec 0.41.0 §7.4). */
  const restoreSave = (save: SaveRuntime): Effect.Effect<void, RestoreError, Scope.Scope> =>
    Effect.gen(function* () {
      if (currentView().flow === "boot") return yield* Effect.fail(busy());
      if (
        save.snapshot.project !== undefined &&
        save.snapshot.project !== options.session.fingerprint
      ) {
        return yield* Effect.fail(
          new SaveIncompatible({ message: "save belongs to another project" }),
        );
      }
      yield* abandonPresentation;
      const point = yield* options.session
        .restore(save)
        .pipe(Effect.tapCause(() => tell({ type: "failed", message: "restore failed" })));
      // The abandoned presentation's read marks go; the marks up to the save stay.
      const dropped: string[] = [];
      for (const [inputPoint, lineIds] of readJournal) {
        if (inputPoint <= save.log.length) continue;
        dropped.push(...lineIds);
        readJournal.delete(inputPoint);
      }
      if (dropped.length > 0)
        yield* options.profile.unmarkRead(dropped).pipe(
          // failure-policy: the abandoned read marks stay, and the restore goes on.
          Effect.catchCause((cause) => Effect.logWarning("read history update failed", cause)),
        );
      yield* presentStage(point.stage);
      if (options.autosave !== false) yield* autosave;
      yield* tell({ type: "load.done", await: point.await });
    });

  const rollback = Effect.gen(function* () {
    // Without an earlier point the player stays where it is, so what
    // the current await runs is abandoned only once one is restored, or
    // when the session fails for another reason.
    const point = yield* options.session.rollback(1).pipe(
      Effect.catchTag("NothingToRollback", () => Effect.succeed(undefined)),
      Effect.onError(() => stopAwait),
    );
    if (point === undefined) return;
    yield* stopAwait;
    // Input points past the rolled-back one are an abandoned branch.
    for (const inputPoint of readJournal.keys())
      if (inputPoint > point.logLength) readJournal.delete(inputPoint);
    yield* presentStage(point.stage);
    yield* tell({ type: "load.done", await: point.await });
  });

  return { loadSlot, continueLatest, restoreSave, rollback };
};
