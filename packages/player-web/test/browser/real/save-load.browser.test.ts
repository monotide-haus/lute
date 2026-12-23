// The save screen's paging, driven by the real mouse over a mounted player.
import { afterEach, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import {
  buttonLabelled,
  drawnTexts,
  mountProject,
  waitFor,
  type RealPlayer,
} from "../support/real-player.js";

let player: RealPlayer | undefined;
afterEach(async () => {
  await player?.close();
  player = undefined;
});

it("one click on Next shows the second page of the save slots", async () => {
  await page.viewport(1280, 720);
  const mounted = await mountProject("demo");
  player = mounted;
  // At the viewport origin, where viewport and canvas coordinates agree.
  mounted.element.style.position = "fixed";
  mounted.element.style.left = "0";
  mounted.element.style.top = "0";
  const drawn = (): ReadonlyArray<string> => drawnTexts(mounted.pixi.layers.overlay);
  await waitFor(async () => (await mounted.view()).flow === "title", "the title");
  await mounted.act({ type: "newGame" });
  await waitFor(async () => (await mounted.view()).story === "idle", "the idle menu");
  // A save in slot 7 marks the second page: it alone has a card with Delete.
  await mounted.act({ type: "openSave" });
  await waitFor(async () => (await mounted.view()).overlay === "saveLoad", "the save overlay");
  await mounted.act({ type: "saveSlot", slot: 7 });
  await mounted.act({ type: "close" });
  await waitFor(async () => (await mounted.view()).overlay === "none", "the overlay to close");
  await waitFor(() => !drawn().includes("Next"), "the first save screen to leave");
  await mounted.act({ type: "openSave" });
  const next = await waitFor(
    () => buttonLabelled(mounted.pixi.layers.overlay, "Next"),
    "the save screen",
  );
  expect(drawn()).not.toContain("Delete");

  const bounds = next.getBounds();
  await userEvent.click(mounted.pixi.app.canvas, {
    position: { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 },
  });

  expect(drawn()).toContain("Previous");
  expect(drawn()).toContain("Next");
  expect(drawn().filter((text) => text === "Delete")).toHaveLength(1);
});
