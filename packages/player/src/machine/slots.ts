/** Which save slots hold a save, and which of them Continue resumes. */

import type { SlotId } from "../ports/index.js";

/** Whether Continue resumes `slot`: the quick and the auto save, never a numbered one. */
export const isResumable = (slot: SlotId): boolean => slot === "quick" || slot === "auto";

type SlotChange = { readonly slot: SlotId; readonly occupied: boolean };

/** `slots` once `event` was applied. */
export const slotsAfter = (
  slots: ReadonlyArray<SlotId>,
  event: SlotChange,
): ReadonlyArray<SlotId> => {
  if (!event.occupied) return slots.filter((slot) => slot !== event.slot);
  return slots.includes(event.slot) ? slots : [...slots, event.slot];
};

/** The readable resumable slots once `event` was applied: a save just written can be read. */
export const resumableAfter = (
  slots: ReadonlyArray<SlotId>,
  event: SlotChange,
): ReadonlyArray<SlotId> => (isResumable(event.slot) ? slotsAfter(slots, event) : slots);
