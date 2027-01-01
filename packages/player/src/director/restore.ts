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
import type { Notices } from "./notices.js";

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
  readonly notices: Notices;
}) => {
  const { options, stopAwait, presentStage, readJournal, forgetLine } = deps;
  const { autosave, tell, currentView, busy, notices } = deps;
  type RestoreError = SaveIncompatible | Errors.RuntimeRejection | Errors.InputLogError | Busy;

  /** The save asked for cannot be read: what runs goes on, and the reader is told. */
  const loadFailed = (slot: SlotId | undefined, error: unknown) =>
    Effect.logWarning("load failed", error).pipe(
      Effect.andThen(notices.notify({ _tag: "LoadFailed", slot })),
      Effect.andThen(tell({ type: "load.failed" })),
    );

  const loadSlot = (slot: SlotId): Effect.Effect<void, unknown, Scope.Scope> =>
    Effect.gen(function* () {
      // Read before anything is stopped, so that a save that cannot be read leaves the story
      // as it was.
      const saved = yield* options.saves.load(slot).pipe(
        // failure-policy: logged and told; a save that reads and does not restore halts.
        Effect.catchTag(["SaveCorrupt", "SaveIncompatible"], (error) =>
          Effect.as(loadFailed(slot, error), undefined),
        ),
      );
      if (saved === undefined) return;
      yield* stopAwait;
      const point = yield* options.session.restore(saved.runtime);
      // A loaded save starts another lineage: its input points are not the journal's.
      readJournal.clear();
      yield* options.presenter.hideScreen;
      yield* presentStage(point.stage);
      yield* tell({ type: "load.done", await: point.await });
    });

  /** Load the latest of the quick and the auto save. */
  const continueLatest = () =>
    Effect.gen(function* () {
      const slots = yield* options.saves.list.pipe(
        // failure-policy: logged and told; which save is the latest is then not known.
        Effect.catchTag("SaveCorrupt", (error) =>
          Effect.as(loadFailed(undefined, error), undefined),
        ),
      );
      if (slots === undefined) return;
      // `savedAt` is an ISO time, so the later save compares greater.
      const latest = slots
        .filter(({ slot }) => isResumable(slot))
        .reduce<(typeof slots)[number] | undefined>(
          (best, save) => (best === undefined || save.savedAt > best.savedAt ? save : best),
          undefined,
        );
      yield* loadSlot(latest?.slot ?? "quick");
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
        // failure-policy: the abandoned read marks stay, told once, and the restore goes on.
        yield* notices.progressWrite(
          options.profile.unmarkRead(dropped),
          "read history update failed",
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
      Effect.catchTag("NothingToRollback", () =>
        Effect.logDebug("rollback: nothing to roll back").pipe(Effect.as(undefined)),
      ),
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
