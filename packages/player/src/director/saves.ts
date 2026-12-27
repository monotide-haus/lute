/** Writing saves: a slot the reader or the autosave writes or deletes, and the lineage. */

import { Effect, Scope, SubscriptionRef } from "effect";
import type { MachineEvent } from "../model.js";
import type { Presenter, Settings, SlotId } from "../ports/index.js";
import type { PlayerSessionShape } from "../session/index.js";
import { localizedEntry } from "../session/index.js";
import type { ProfileStoreShape, SaveStoreShape } from "../stores/index.js";
import type { Notices } from "./notices.js";

export const makeSaves = (deps: {
  readonly options: {
    readonly session: PlayerSessionShape;
    readonly presenter: Presenter;
    readonly saves: SaveStoreShape;
    readonly profile: ProfileStoreShape;
  };
  readonly live: { readonly settings: Settings };
  readonly localeOf: (value: Settings) => string;
  readonly offerEvent: (event: MachineEvent) => Effect.Effect<boolean>;
  readonly notices: Notices;
}) => {
  const { options, live, localeOf, offerEvent, notices } = deps;

  const writeSlot = (slot: SlotId) =>
    Effect.gen(function* () {
      const runtime = yield* options.session.snapshot;
      const backlog = yield* SubscriptionRef.get(options.session.backlog);
      const last = backlog.at(-1);
      const label =
        last === undefined ? "Save" : localizedEntry(last, localeOf(live.settings)).text;
      const thumbnail = yield* options.presenter.capture;
      yield* options.saves.save(slot, {
        project: options.session.fingerprint,
        runtime,
        label,
        thumbnail,
      });
      yield* offerEvent({ type: "save.done" });
      yield* offerEvent({ type: "slot.occupied", slot, occupied: true });
    });

  /** A save the reader asked for. */
  const saveSlot = (slot: SlotId): Effect.Effect<void, unknown, Scope.Scope> =>
    writeSlot(slot).pipe(
      // failure-policy: logged and told, and the player stays where it is; another failure halts.
      Effect.catchTag("SaveCorrupt", (error) =>
        Effect.andThen(
          Effect.logWarning("save failed", error),
          notices.notify({ _tag: "SaveFailed", slot }),
        ),
      ),
    );

  // failure-policy: an autosave that fails is logged and told once; it never stops the story.
  const autosave = notices.autosaveWrite(writeSlot("auto"), "autosave failed");

  // failure-policy: a lineage that cannot be written is logged and told once; it never stops
  // the story.
  const writeLineage = notices.progressWrite(
    Effect.flatMap(options.session.snapshot, ({ snapshot }) =>
      options.profile.setLineage(snapshot),
    ),
    "lineage write failed",
  );

  const deleteSlot = (slot: SlotId) =>
    options.saves.delete(slot).pipe(
      Effect.andThen(offerEvent({ type: "slot.occupied", slot, occupied: false })),
      // failure-policy: logged and told, and the player stays where it is.
      Effect.catchTag("SaveCorrupt", (error) =>
        Effect.andThen(
          Effect.logWarning("delete failed", error),
          notices.notify({ _tag: "DeleteFailed", slot }),
        ),
      ),
    );

  return { saveSlot, autosave, writeLineage, deleteSlot };
};
