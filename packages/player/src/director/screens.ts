/** The screen models of the overlays, built from what the stores hold now. */

import { Effect, SubscriptionRef } from "effect";
import type { ConfirmAction, Overlay } from "../model.js";
import type { ScreenModel, Settings } from "../ports/index.js";
import type { PlayerSessionShape } from "../session/index.js";
import { localizedEntry } from "../session/index.js";
import type { SaveStoreShape } from "../stores/index.js";

export const makeScreens = (deps: {
  readonly options: { readonly session: PlayerSessionShape; readonly saves: SaveStoreShape };
  readonly live: { readonly settings: Settings };
  readonly localeOf: (value: Settings) => string;
  readonly locales: ReadonlyArray<string>;
}) => {
  const { options, live, localeOf, locales } = deps;

  const confirmMessage = (action: ConfirmAction | undefined): string => {
    switch (action?.type) {
      case "overwrite":
        return "Overwrite this save?";
      case "load":
        return "Load this save? Unsaved progress will be lost.";
      case "delete":
        return "Delete this save?";
      case "toTitle":
        return "Return to the title screen? Unsaved progress will be lost.";
      case undefined:
        return "Are you sure?";
    }
  };

  /** The screen model of an overlay, built from the current stores. */
  const overlayScreen = (
    overlay: Overlay,
    confirm: ConfirmAction | undefined,
  ): Effect.Effect<ScreenModel> => {
    switch (overlay) {
      case "menu":
        return Effect.succeed({ _tag: "Menu" });
      case "backlog":
        return Effect.map(SubscriptionRef.get(options.session.backlog), (entries): ScreenModel => {
          const locale = localeOf(live.settings);
          return {
            _tag: "Backlog",
            entries: entries.map((entry) => localizedEntry(entry, locale)),
          };
        });
      case "save":
      case "load":
        return Effect.all({ slots: options.saves.list, occupied: options.saves.occupied }).pipe(
          Effect.map((saves) => ({ ...saves, indexUnreadable: false })),
          // An index that cannot be read does not block the screen, which says so.
          Effect.catchTag("SaveCorrupt", (error) =>
            Effect.as(Effect.logWarning("save index unreadable", error), {
              slots: [],
              occupied: [],
              indexUnreadable: true,
            }),
          ),
          Effect.map((saves): ScreenModel => ({
            _tag: "SaveLoad",
            mode: overlay,
            locale: localeOf(live.settings),
            ...saves,
          })),
        );
      case "settings":
        return Effect.succeed({
          _tag: "Settings",
          settings: { ...live.settings, locale: localeOf(live.settings) },
          locales,
        });
      case "confirm":
        return Effect.succeed({ _tag: "Confirm", message: confirmMessage(confirm) });
    }
  };

  return overlayScreen;
};
