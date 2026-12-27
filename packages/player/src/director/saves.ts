/** Writing saves: a slot the reader or the autosave writes or deletes, and the lineage. */

import { Effect, Scope, SubscriptionRef } from "effect";
import type { MachineEvent } from "../model.js";
import type { Presenter, Settings, SlotId } from "../ports/index.js";
import type { PlayerSessionShape } from "../session/index.js";
import { localizedEntry } from "../session/index.js";
import type { ProfileStoreShape, SaveStoreShape } from "../stores/index.js";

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
}) => {
  const { options, live, localeOf, offerEvent } = deps;

  const saveSlot = (slot: SlotId): Effect.Effect<void, unknown, Scope.Scope> =>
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

  // failure-policy: an autosave that fails is logged; it never stops the story.
  const autosave = saveSlot("auto").pipe(
    Effect.catchCause((cause) => Effect.logWarning("autosave failed", cause)),
  );

  // failure-policy: a lineage that cannot be written is logged; it never stops the story.
  const writeLineage = options.session.snapshot.pipe(
    Effect.flatMap(({ snapshot }) => options.profile.setLineage(snapshot)),
    Effect.catchCause((cause) => Effect.logWarning("lineage write failed", cause)),
  );

  const deleteSlot = (slot: SlotId) =>
    options.saves
      .delete(slot)
      .pipe(Effect.andThen(offerEvent({ type: "slot.occupied", slot, occupied: false })));

  return { saveSlot, autosave, writeLineage, deleteSlot };
};
