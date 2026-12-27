// A browser store that refuses every write, as a full one does: the reader is told, the story
// goes on, and the notice is in the way of nothing.
import { Effect, SubscriptionRef } from "effect";
import { Text, type Container, type Rectangle } from "pixi.js";
import { afterEach, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import {
  drawnTexts,
  mountProject,
  playReading,
  press,
  resize,
  waitFor,
  type RealPlayer,
} from "../support/real-player.js";

const storageKey = "refusing";
let player: RealPlayer | undefined;
afterEach(async () => {
  await player?.close();
  player = undefined;
  vi.restoreAllMocks();
  await page.viewport(1280, 720);
});

const overlaps = (a: Rectangle, b: Rectangle): boolean =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

/** The panel of the screen that takes input: the last screen of the topmost modal. */
const openPanel = (layer: Container): Container | undefined => {
  const modals = layer.children.filter((node) => node.visible && node.eventMode === "static");
  return modals.at(-1)?.children.at(-1)?.children[0];
};

it("a store that refuses writes is told, and the story and its choice go on", async () => {
  await page.viewport(1280, 720);
  const write = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key.startsWith(`${storageKey}:`)) throw new DOMException("full", "QuotaExceededError");
    write.call(this, key, value);
  });
  const mounted = await mountProject("demo", { storageKey });
  player = mounted;
  const { app, layers } = mounted.pixi;
  const notice = (): Container | undefined =>
    app.stage.children.find((node) => node.label === "Notice")?.children[0];
  const told = (text: string) =>
    waitFor(() => {
      const card = notice();
      return card !== undefined && drawnTexts(card).includes(text) ? card : undefined;
    }, `the notice "${text}"`);
  const click = (bounds: Rectangle) =>
    userEvent.click(app.canvas, {
      position: { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 },
    });

  // The first write is the text speed the player sets at the title, the next the autosave.
  const reading = await playReading(mounted, (_reading, view) => view.story === "shown");
  const first = await told("Settings changed, but not saved.");
  // A click on the notice is a click on the story under it.
  const line = () => drawnTexts(layers.dialogue).join(" ");
  const before = await waitFor(() => line() || undefined, "the first line");
  await click(first.getBounds().rectangle);
  await waitFor(() => line() !== "" && line() !== before, "the next line");
  await told("Autosave failed. You can keep playing.");

  // Up to the first choice: the read marks of the lines on the way cannot be written either.
  await playReading(mounted, (_reading, view) => view.story === "choice", [], reading);
  await told("Your playthrough record wasn't saved. You can keep playing.");

  // A quick save fails at the choice, and the menu still answers.
  const menu = await waitFor(
    () => layers.choice.children.find((node) => node.visible && node.alpha === 1),
    "the choice menu",
  );
  press(mounted, "F5");
  const quick = await told("Quick save failed. You can keep playing.");
  expect(overlaps(quick.getBounds().rectangle, menu.getBounds().rectangle)).toBe(false);
  expect((await mounted.view()).story).toBe("choice");
  const current = await Effect.runPromise(SubscriptionRef.get(mounted.handle.session.current));
  expect(current.await.type).toBe("awaitChoice");

  // Over a screen: the panel stays clear of the notice.
  await mounted.act({ type: "openSave" });
  const panel = await waitFor(() => openPanel(layers.overlay), "the save screen");
  await mounted.act({ type: "saveSlot", slot: 1 });
  const slot = await told("Slot 1 not saved. You can keep playing.");
  await waitFor(
    () => panel.parent?.y !== undefined && panel.parent.alpha === 1,
    "the panel to rest",
  );
  expect(overlaps(slot.getBounds().rectangle, panel.getBounds().rectangle)).toBe(false);
  expect((await mounted.view()).overlay).toBe("saveLoad");

  // A narrow phone: readable, inside the view, above the picture.
  await page.viewport(390, 844);
  resize(mounted, 390, 844);
  await mounted.act({ type: "saveSlot", slot: 2 });
  const narrow = await told("Slot 2 not saved. You can keep playing.");
  const bounds = narrow.getBounds().rectangle;
  expect(bounds.x).toBeGreaterThanOrEqual(0);
  expect(bounds.x + bounds.width).toBeLessThanOrEqual(390);
  expect(overlaps(bounds, panel.getBounds().rectangle)).toBe(false);
  const caption = narrow.children.find((node) => node instanceof Text);
  expect(Number(caption?.style.fontSize)).toBeGreaterThanOrEqual(14);
  await page.viewport(1280, 720);
  resize(mounted, 1280, 720);
  await mounted.act({ type: "close" });
  await waitFor(async () => (await mounted.view()).overlay === "none", "the overlay to close");

  // It goes away by itself, and the choice is still the reader's.
  await waitFor(() => notice() === undefined, "the notice to leave");
  await playReading(
    mounted,
    (read, view) => read.choices.length > 0 && view.story === "shown",
    [],
    reading,
  );
});
