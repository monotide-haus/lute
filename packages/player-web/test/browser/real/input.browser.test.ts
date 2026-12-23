// Clicks and the gamepad over a mounted player: real pointer input on the
// canvas, routed by PixiJS to what it landed on, and a stubbed standard pad.
import { Effect } from "effect";
import { Container, Text } from "pixi.js";
import { afterEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import type { AudioBackend } from "../../../src/audio/pixiAudio.js";
import { pixiSoundBackend } from "../../../src/audio/pixiSoundBackend.js";
import { Segmented, Toggle } from "../../../src/ui/widgets/index.js";
import {
  alphaOf,
  buttonLabelled,
  drawnTexts,
  elapse,
  isDrawn,
  mountProject,
  playReading,
  playthroughTimeout,
  playUntil,
  press,
  resize,
  screenTakesKeys,
  waitFor,
  type RealPlayer,
} from "../support/real-player.js";

/** Click the canvas at a point of the stage (the canvas's own CSS pixels). */
const clickAt = (player: RealPlayer, x: number, y: number): Promise<void> =>
  userEvent.click(player.pixi.app.canvas, { position: { x, y } });

/** Click the middle of a drawn object. */
const clickOn = (player: RealPlayer, node: Container): Promise<void> => {
  const bounds = node.getBounds();
  return clickAt(player, bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
};

/** The first object below `root` that `match` accepts. */
const find = <A extends Container>(
  root: Container,
  match: (node: Container) => node is A,
): A | undefined => {
  if (match(root)) return root;
  for (const child of root.children) {
    const found = find(child, match);
    if (found !== undefined) return found;
  }
  return undefined;
};

/** The dialogue window's drawn texts, without the advance indicator. */
const line = (player: RealPlayer): string =>
  drawnTexts(player.pixi.layers.dialogue)
    .filter((piece) => piece !== "" && piece !== "▼")
    .join("\n");

const button = (player: RealPlayer, caption: string) =>
  waitFor(() => buttonLabelled(player.pixi.layers.overlay, caption), `the ${caption} button`);

/** The drawn caption of a choice option, once the menu has arrived. */
const option = (player: RealPlayer, caption: string): Promise<Text> =>
  waitFor(() => {
    const text = find(
      player.pixi.layers.choice,
      (node): node is Text => node instanceof Text && node.text === caption,
    );
    return text !== undefined && isDrawn(text) && alphaOf(text) === 1 ? text : undefined;
  }, `the option "${caption}"`);

describe("input over a mounted player", () => {
  let player: RealPlayer | undefined;
  const extra: HTMLElement[] = [];
  afterEach(async () => {
    await player?.close();
    player = undefined;
    for (const element of extra.splice(0)) element.remove();
    vi.restoreAllMocks();
  });

  it(
    "gives a click on a HUD button to the button, and one on the empty stage to the story",
    async () => {
      await page.viewport(1280, 720);
      const mounted = await mountProject("demo");
      player = mounted;
      await playReading(mounted, (reading) => reading.lines.length > 0);
      const shown = line(mounted);

      mounted.element.blur();
      await clickOn(mounted, await button(mounted, "Log"));
      await waitFor(async () => (await mounted.view()).overlay === "backlog", "the backlog");
      // The press also gives the player the keyboard.
      expect(document.activeElement).toBe(mounted.element);
      await mounted.act({ type: "close" });
      await waitFor(
        () => !drawnTexts(mounted.pixi.layers.overlay).includes("Backlog"),
        "the backlog to leave",
      );
      expect((await mounted.view()).story).toBe("shown");
      expect(line(mounted)).toBe(shown);

      await clickAt(mounted, 640, 100);
      await waitFor(
        async () => (await mounted.view()).story !== "shown" || line(mounted) !== shown,
        "the line to be released",
      );
    },
    playthroughTimeout(),
  );

  it("activates the button under the pointer in an offset, scrolled, scaled player", async () => {
    await page.viewport(1280, 720);
    const mounted = await mountProject("demo");
    player = mounted;
    // A scrolled frame puts the element 120 px from the left and 80 from the top.
    const frame = document.createElement("div");
    frame.style.cssText = "position:fixed;left:0;top:0;width:1280px;height:720px;overflow:auto";
    const above = document.createElement("div");
    above.style.height = "200px";
    const below = document.createElement("div");
    below.style.height = "400px";
    mounted.element.style.marginLeft = "120px";
    frame.append(above, mounted.element, below);
    document.body.appendChild(frame);
    extra.push(frame);
    frame.scrollTop = 120;
    // 960×600 for a 1280×720 design: scaled, with bars above and below.
    resize(mounted, 960, 600);
    const corner = mounted.pixi.app.canvas.getBoundingClientRect();
    expect([corner.left, corner.top]).toEqual([120, 80]);

    await clickOn(mounted, await button(mounted, "Settings"));

    await waitFor(async () => (await mounted.view()).overlay === "settings", "the settings");
    expect((await mounted.view()).flow).toBe("title");
  });

  it("changes a setting by a click on its control", async () => {
    await page.viewport(1280, 720);
    const mounted = await mountProject("demo");
    player = mounted;
    await button(mounted, "Settings");
    await mounted.act({ type: "openSettings" });
    const overlay = mounted.pixi.layers.overlay;
    const toggle = await waitFor(() => {
      const found = find(overlay, (node): node is Toggle => node instanceof Toggle);
      return found !== undefined && alphaOf(found) === 1 ? found : undefined;
    }, "the settings controls");
    const on = toggle.current;
    await clickOn(mounted, toggle);
    expect(toggle.current).toBe(!on);

    // The first segmented control is the skip mode: click the blank end of the other segment.
    const skip = find(overlay, (node): node is Segmented<string> => node instanceof Segmented)!;
    const other = skip.current === "read" ? 1 : 0;
    const spot = skip.toGlobal({ x: other * 130 + 120, y: 22 });
    await clickAt(mounted, spot.x, spot.y);
    expect(skip.current).toBe(other === 1 ? "all" : "read");
  });

  it(
    "takes a choice option by a click on its caption, once",
    async () => {
      await page.viewport(1280, 720);
      const mounted = await mountProject("demo");
      player = mounted;
      resize(mounted, 480, 270);
      await playUntil(mounted, (view) => view.story === "choice");

      await clickOn(mounted, await option(mounted, "Stay and search the harbor"));

      await waitFor(
        async () =>
          (await mounted.view()).story === "shown" &&
          line(mounted).includes("Sensible. Also warmer."),
        "the chosen option's first line",
      );
      // The click chose and did no more: the line is still there a moment later.
      await elapse(mounted, 0.3);
      expect((await mounted.view()).story).toBe("shown");
      expect(line(mounted)).toContain("Sensible. Also warmer.");
    },
    playthroughTimeout(),
  );

  it(
    "answers a choice with the D-pad and A",
    async () => {
      let held: ReadonlyArray<number> = [];
      vi.spyOn(navigator, "getGamepads").mockImplementation(() => [
        {
          index: 0,
          connected: true,
          mapping: "standard",
          buttons: Array.from({ length: 17 }, (_, index) => ({ pressed: held.includes(index) })),
          axes: [0, 0, 0, 0],
        } as unknown as Gamepad,
      ]);
      /** Hold `buttons` for long enough that the player reads them. */
      const hold = async (...buttons: number[]): Promise<void> => {
        held = buttons;
        for (let frame = 0; frame < 3; frame += 1)
          await new Promise((resolve) => requestAnimationFrame(resolve));
      };
      const mounted = await mountProject("demo");
      player = mounted;
      await playUntil(mounted, (view) => view.story === "choice");
      await option(mounted, "Stay and search the harbor");

      // D-pad down to the second option, then A.
      await hold(13);
      await hold();
      await hold(0);
      await hold();

      await waitFor(
        () => line(mounted).includes("Sensible. Also warmer."),
        "the second option's first line",
      );
    },
    playthroughTimeout(),
  );

  it(
    "gives the keys to an open menu, and to the choice once the menu is closed",
    async () => {
      await page.viewport(1280, 720);
      const mounted = await mountProject("demo");
      player = mounted;
      await playUntil(mounted, (view) => view.story === "choice");
      await option(mounted, "Follow the signal to the lighthouse");
      const openMenu = async (): Promise<void> => {
        press(mounted, "Escape");
        await button(mounted, "Resume");
      };
      const menuClosed = async (): Promise<void> => {
        await waitFor(
          () => buttonLabelled(mounted.pixi.layers.overlay, "Resume") === undefined,
          "the menu to leave",
        );
        expect((await mounted.view()).story).toBe("choice");
      };

      // Enter presses the focused menu button and does not answer the choice behind.
      await openMenu();
      press(mounted, "Enter");
      await menuClosed();

      // Neither a number nor an arrow reaches the choice while the menu is up.
      await openMenu();
      press(mounted, "2");
      press(mounted, "ArrowDown");
      press(mounted, "Escape");
      await menuClosed();

      // The first option still has the focus, and Enter takes it, once.
      press(mounted, "Enter");
      const first = "Then we climb before the tide hides the path.";
      await waitFor(
        async () => (await mounted.view()).story === "shown" && line(mounted).includes(first),
        "the first option's line",
      );
      await elapse(mounted, 0.3);
      expect((await mounted.view()).story).toBe("shown");
      expect(line(mounted)).toContain(first);
    },
    playthroughTimeout(),
  );

  it("holds a key press for its audio unlock 500 ms at most, and no later one", async () => {
    // An audio context that never resumes; the mount reads the backend's unlock once.
    const backend: { unlock: AudioBackend["unlock"] } = pixiSoundBackend;
    const resume = backend.unlock;
    backend.unlock = Effect.never;
    const mounted = await mountProject("demo").finally(() => (backend.unlock = resume));
    player = mounted;
    const overlay = async () => (await mounted.view()).overlay;
    await waitFor(async () => (await mounted.view()).flow === "title", "the title");
    await mounted.act({ type: "newGame" });
    // The idle menu keeps the keys to itself: go on to chapter one's first line, where
    // the story has them. Its music waits for the unlock, the story does not.
    await button(mounted, "Begin the Signal");
    await mounted.act({ type: "pickIdle", index: 0 });
    await waitFor(
      async () => (await mounted.view()).story === "shown" && !screenTakesKeys(mounted),
      "chapter one's first line",
    );

    // Hold every 500 ms timer until the test ends it: what waits for one stays waiting
    // however fast or slow the page is, and what does not wait is answered.
    const holds: Array<() => void> = [];
    const { setTimeout } = globalThis;
    vi.spyOn(globalThis, "setTimeout").mockImplementation(((run: () => void, delay?: number) => {
      if (delay !== 500) return setTimeout(run, delay);
      holds.push(run);
      return 0;
    }) as typeof setTimeout);

    press(mounted, "Escape");
    expect(holds).toHaveLength(1);
    await elapse(mounted, 0.3);
    expect(await overlay(), "the press is held for the unlock").toBe("none");
    holds[0]!();
    await waitFor(async () => (await overlay()) === "menu", "the menu, without the unlock");

    // The unlock was given up: neither a screen's key nor the story's waits for it again.
    await button(mounted, "Resume");
    press(mounted, "Escape");
    await waitFor(async () => (await overlay()) === "none", "the menu to close, not held");
    press(mounted, "Escape");
    await waitFor(async () => (await overlay()) === "menu", "the menu to open, not held");
  }, 180_000);
});
