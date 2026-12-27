import { describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { Effect, Fiber, Stream } from "effect";
import { Container, Rectangle, Sprite, Text, Texture, type FederatedPointerEvent } from "pixi.js";
import type { PlayerAction, ScreenModel, Settings, SlotId, SlotInfo } from "@lute-lang/player";
import { layer } from "../../../src/input/map.js";
import { PixiApp } from "../../../src/engine/app.js";
import type { Behaviour, WorldShape } from "../../../src/engine/types.js";
import { BacklogScreen, HudScreen } from "../../../src/ui/screens/backlog.js";
import {
  ConfirmScreen,
  EndedScreen,
  HaltedScreen,
  IdleScreen,
  LoadingScreen,
  MenuScreen,
  TitleScreen,
} from "../../../src/ui/screens/common.js";
import { SaveLoadScreen } from "../../../src/ui/screens/save-load.js";
import { SettingsScreen } from "../../../src/ui/screens/settings.js";
import { Notices } from "../../../src/ui/notices.js";
import { Ui } from "../../../src/ui/ui.js";
import {
  Button,
  Panel,
  ScrollList,
  Segmented,
  Slider,
  Toggle,
} from "../../../src/ui/widgets/index.js";
const theme = {
  font: "sans-serif",
  text: 0xffffff,
  accent: 0xffcc66,
  panel: 0x111122,
  panelAlpha: 0.8,
  readText: 0xcccccc,
};
const settings: Settings = {
  textSpeed: 60,
  autoDelay: 2,
  skipMode: "read",
  volumes: { master: 1, music: 0.8, sfx: 0.8, voice: 0.8 },
  locale: "en",
  windowOpacity: 0.9,
  readColour: true,
  rollbackDepth: 20,
};
function actions(): { values: PlayerAction[]; emit: (action: PlayerAction) => void } {
  const values: PlayerAction[] = [];
  return { values, emit: (action) => values.push(action) };
}
function buttons(screen: Container): Button[] {
  const result: Button[] = [];
  for (const child of screen.children) {
    if (child instanceof Button) result.push(child);
    if (child instanceof Container) result.push(...buttons(child));
  }
  return result;
}
function clickAll(
  screen: Container,
  emit: (action: PlayerAction) => void,
): ReadonlyArray<PlayerAction> {
  const found = buttons(screen);
  found.forEach((button) => button.activate());
  return found.length === 0 ? [] : [];
}
function keyStream(): {
  stream: ReturnType<typeof layer>;
  collect: Promise<ReadonlyArray<PlayerAction>>;
} {
  const stream = layer(document.body);
  return { stream, collect: Effect.runPromise(Stream.runCollect(Stream.take(stream, 1))) };
}

it("Title buttons emit New, Continue, Load and Settings", () => {
  const value = actions();
  buttons(
    new TitleScreen({ _tag: "Title", canContinue: true, background: undefined }, theme, value.emit),
  ).forEach((button) => button.activate());
  expect(value.values.map((action) => action.type)).toEqual([
    "newGame",
    "continue",
    "openLoad",
    "openSettings",
  ]);
});
it("Hud has all nine quick actions", () => {
  const hud = new HudScreen(theme, () => {}, { auto: true, skip: true });
  expect(buttons(hud)).toHaveLength(9);
  // Each caption is drawn at its own size and stays on its button.
  for (const button of buttons(hud)) {
    const caption = button.children.find((child) => child instanceof Text)!;
    expect(caption.getBounds().height).toBeGreaterThan(14);
    expect(caption.getBounds().right).toBeLessThan(button.getBounds().right);
  }
});
it("Ui passes on what its quick bar asks, also when the bar is built before anyone listens", async () => {
  const root = new Container();
  const ui = Effect.runSync(Ui.make(root, theme));
  ui.setPlaying(true, { auto: false, skip: false });
  const press = (caption: string): void =>
    buttons(root)
      .find((button) =>
        button.children.some((child) => child instanceof Text && child.text === caption),
      )!
      .activate();
  press("Log");
  const emitted: PlayerAction[] = [];
  const fiber = Effect.runFork(
    Stream.runForEach(ui.actions, (action) => Effect.sync(() => emitted.push(action))),
  );
  await vi.waitFor(() => expect(emitted).toEqual([{ type: "openBacklog" }]));
  press("Save");
  await vi.waitFor(() => expect(emitted).toEqual([{ type: "openBacklog" }, { type: "openSave" }]));
  await Effect.runPromise(Fiber.interrupt(fiber));
});
it("Backlog voice button emits replayVoice", () => {
  const value = actions();
  const view = new BacklogScreen(
    {
      _tag: "Backlog",
      entries: [{ lineId: "l1", voiceKey: "v", speakerName: "A", text: "Hi", hasVoice: true }],
    },
    theme,
    value.emit,
  );
  const voice = buttons(view).find((button) =>
    button.children.some((child) => child instanceof Text && child.text === "Voice"),
  );
  voice?.activate();
  expect(value.values).toContainEqual({ type: "replayVoice", lineId: "l1", voiceKey: "v" });
});
it("Backlog rows show the cast display name", () => {
  const view = new BacklogScreen(
    {
      _tag: "Backlog",
      entries: [{ lineId: "l1", voiceKey: "", speakerName: "에다", text: "Hi", hasVoice: false }],
    },
    theme,
    () => {},
  );
  expect(texts(view)).toContain("에다");
});
const save = (slot: SlotId): SlotInfo => ({
  slot,
  label: `save ${slot}`,
  savedAt: "",
  thumbnail: undefined,
});
function saveLoad(
  mode: "save" | "load",
  slots: ReadonlyArray<SlotInfo>,
  occupied: ReadonlyArray<SlotId> = slots.map((entry) => entry.slot),
): Extract<ScreenModel, { _tag: "SaveLoad" }> {
  return { _tag: "SaveLoad", mode, slots, occupied, indexUnreadable: false, locale: "en" };
}
function texts(node: Container): string[] {
  return node.children.flatMap((child) =>
    child instanceof Text ? [child.text] : child instanceof Container ? texts(child) : [],
  );
}
/** Activate every button below `screen` captioned `caption`. */
function press(screen: Container, caption: string): void {
  buttons(screen)
    .filter((button) => texts(button).includes(caption))
    .forEach((button) => button.activate());
}
it("SaveLoad empty cards save to their own slot numbers on every page", () => {
  const value = actions();
  const view = new SaveLoadScreen(
    saveLoad("save", [save("quick"), save("auto")]),
    theme,
    value.emit,
  );
  press(view, "Save");
  press(view, "Next");
  press(view, "Save");
  press(view, "Close");
  expect(value.values).toEqual([
    ...Array.from({ length: 12 }, (_, index) => ({ type: "saveSlot", slot: index + 1 })),
    { type: "close" },
  ]);
});
it("SaveLoad writes a save's time in the player's locale and the reader's time zone", () => {
  const savedAt = "2026-12-23T01:59:03.898Z";
  const model = { ...saveLoad("load", [{ ...save(1), savedAt }]), locale: "ko" };
  const written = new Date(savedAt).toLocaleString("ko", {
    dateStyle: "medium",
    timeStyle: "short",
  });
  expect(texts(new SaveLoadScreen(model, theme, () => {}))).toContain(written);
});
it("SaveLoad shows a slot whose save cannot be read as taken, not empty", () => {
  const view = new SaveLoadScreen(saveLoad("save", [], [2]), theme, () => {});
  expect(texts(view).filter((text) => text === "Can't read this save")).toHaveLength(1);
  expect(texts(view).filter((text) => text === "Empty slot")).toHaveLength(5);
  expect(texts(view)).not.toContain("Delete");
});
it("SaveLoad lists a slot whose save cannot be read among the loads, with no Load", () => {
  const value = actions();
  const view = new SaveLoadScreen(saveLoad("load", [save(2)], [1, 2]), theme, value.emit);
  expect(texts(view).filter((text) => text === "Can't read this save")).toHaveLength(1);
  press(view, "Load");
  expect(value.values).toEqual([{ type: "loadSlot", slot: 2 }]);
});
it.each(["save", "load"] as const)(
  "SaveLoad says in %s mode that the saves cannot be read, and offers no slot",
  (mode) => {
    const view = new SaveLoadScreen(
      { ...saveLoad(mode, []), indexUnreadable: true },
      theme,
      () => {},
    );
    expect(texts(view)).toContain("Couldn't read your saves.");
    expect(texts(view)).not.toContain("Empty slot");
    expect(buttons(view).flatMap(texts)).toEqual(["Close"]);
  },
);
it("SaveLoad keeps Save and Delete of a card apart", () => {
  const long = "The bell answers from the fog. Once. Twice. Then silence. ".repeat(3);
  const view = new SaveLoadScreen(saveLoad("save", [{ ...save(1), label: long }]), theme, () => {});
  // A long label stays in its card (420 wide at 36, 90), above the date at 48.
  const label = view.children.find((child) => child instanceof Text && child.text.endsWith("…"))!;
  const { right, bottom } = label.getBounds();
  expect({ inCard: right <= 456, aboveDate: bottom <= 138 }).toEqual({
    inCard: true,
    aboveDate: true,
  });
  const box = (caption: string) =>
    buttons(view)
      .find((button) => texts(button).includes(caption))!
      .getBounds();
  const [saves, deletes] = [box("Save"), box("Delete")];
  expect(saves.x + saves.width).toBeLessThanOrEqual(deletes.x);
});
it("SaveLoad pages through the saves by keyboard", () => {
  const saves = Array.from({ length: 13 }, (_, index) => save(index + 1));
  const view = new SaveLoadScreen(saveLoad("load", saves), theme, () => {});
  const shown = (): string[] => texts(view).filter((text) => text.startsWith("save "));
  const labels = (from: number, to: number): string[] =>
    saves.slice(from - 1, to).map((entry) => entry.label);
  expect(shown()).toEqual(labels(1, 6));
  expect(texts(view)).not.toContain("Previous");
  // Back from the first card: Close, then Next.
  view.handleKey("ArrowUp");
  view.handleKey("ArrowUp");
  view.handleKey("Enter");
  expect(shown()).toEqual(labels(7, 12));
  view.handleKey("Enter");
  expect(shown()).toEqual(labels(13, 13));
  expect(texts(view)).not.toContain("Next");
  // The last page has no Next: focus moved to Previous.
  view.handleKey("Enter");
  expect(shown()).toEqual(labels(7, 12));
});
it("SaveLoad keeps its page when a delete is cancelled and starts over when reopened", () => {
  const root = new Container();
  const ui = Effect.runSync(Ui.make(root, theme));
  const show = (screen: ScreenModel): void => Effect.runSync(ui.show(screen));
  const model = () => saveLoad("save", [save(1), save(7)]);
  show(model());
  press(root, "Next");
  show({ _tag: "Confirm", message: "Delete this save?" });
  show(model());
  expect(texts(root)).toContain("save 7");
  Effect.runSync(ui.hide);
  show(model());
  expect(texts(root)).toContain("save 1");
  expect(texts(root)).not.toContain("save 7");
});

it("A click on a backlog row's Voice button reaches it through the scroll list", async () => {
  await page.viewport(1280, 720);
  const element = document.createElement("div");
  element.style.width = "1280px";
  element.style.height = "720px";
  document.body.appendChild(element);
  const value = actions();
  await Effect.runPromise(
    Effect.scoped(
      Effect.gen(function* () {
        const pixi = yield* PixiApp;
        pixi.layers.overlay.addChild(
          new BacklogScreen(
            {
              _tag: "Backlog",
              entries: [
                { lineId: "l1", voiceKey: "v", speakerName: "A", text: "Hi", hasVoice: true },
              ],
            },
            theme,
            value.emit,
          ),
        );
        pixi.app.render();
        // The list is at (36, 90), its row's button at (720, 14), 240 by 48.
        yield* Effect.promise(() =>
          userEvent.click(pixi.app.canvas, { position: { x: 876, y: 128 } }),
        );
      }).pipe(Effect.provide(PixiApp.layer(element, { width: 1280, height: 720 }))),
    ),
  );
  element.remove();
  expect(value.values).toEqual([{ type: "replayVoice", lineId: "l1", voiceKey: "v" }]);
});

it("keeps the dragged backlog row under the pointer in a scaled player", () => {
  const list = new ScrollList(
    Array.from({ length: 40 }, (_, index) => index),
    theme,
    () => new Container(),
    20,
    100,
    200,
  );
  const player = new Container();
  player.scale.set(0.5);
  player.addChild(list);
  const at = (type: "pointerdown" | "pointermove", y: number): void => {
    list.emit(type, {
      button: 0,
      getLocalPosition: (node: Container) => node.toLocal({ x: 0, y }),
      stopPropagation: () => {},
      nativeEvent: {},
    } as unknown as FederatedPointerEvent);
  };
  at("pointerdown", 40);
  at("pointermove", 10);
  // 30 pixels on the screen are 60 in the list.
  expect(list.scrollOffset).toBe(60);
});

it("draws no backlog row over the heading", async () => {
  const element = document.createElement("div");
  element.style.width = "1280px";
  element.style.height = "720px";
  document.body.appendChild(element);
  const backlog = (count: number): BacklogScreen =>
    new BacklogScreen(
      {
        _tag: "Backlog",
        entries: Array.from({ length: count }, (_, index) => ({
          lineId: `l${index}`,
          voiceKey: "",
          speakerName: "A",
          text: "A line long enough to be seen under the heading",
          hasVoice: false,
        })),
      },
      theme,
      () => {},
    );
  await Effect.runPromise(
    Effect.scoped(
      Effect.gen(function* () {
        const pixi = yield* PixiApp;
        // The heading, down to the list at y = 90, left of the scroll bar.
        const frame = new Rectangle(0, 0, 900, 89);
        const above = (view: BacklogScreen): Uint8ClampedArray => {
          pixi.layers.overlay.addChild(view);
          pixi.app.render();
          const { pixels } = pixi.app.renderer.extract.pixels({ target: pixi.app.stage, frame });
          view.removeFromParent();
          return pixels;
        };
        // Thirty rows open at the last one, with a row cut by the list's upper edge.
        expect(above(backlog(30))).toEqual(above(backlog(0)));
      }).pipe(Effect.provide(PixiApp.layer(element, { width: 1280, height: 720 }))),
    ),
  );
  element.remove();
});

it("SaveLoad keeps keyboard focus on its card when the slots are listed again", async () => {
  const ui = Effect.runSync(Ui.make(new Container(), theme));
  const emitted: PlayerAction[] = [];
  const fiber = Effect.runFork(
    Stream.runForEach(ui.actions, (action) => Effect.sync(() => emitted.push(action))),
  );
  await Effect.runPromise(Effect.yieldNow);
  Effect.runSync(ui.show(saveLoad("save", [])));
  // The third card's Save.
  ui.handleKey("ArrowDown");
  ui.handleKey("ArrowDown");
  // The player shows the screen again once the save is written: the card gains Delete.
  Effect.runSync(ui.show(saveLoad("save", [save(3)])));
  ui.handleKey("Enter");
  await vi.waitFor(() => expect(emitted).toEqual([{ type: "saveSlot", slot: 3 }]));
  await Effect.runPromise(Fiber.interrupt(fiber));
});

/** The input layer reading a stubbed standard pad, and what it emits. */
async function padInput(
  options: {
    readonly held?: ReadonlyArray<number>;
    readonly uiKey?: (key: string) => boolean;
    readonly choiceKey?: (key: string) => boolean;
  } = {},
) {
  let held = options.held ?? [];
  let axes: ReadonlyArray<number> = [0, 0, 0, 0];
  let connected = true;
  const read = vi.spyOn(navigator, "getGamepads").mockImplementation(() => [
    connected
      ? ({
          index: 0,
          connected,
          mapping: "standard",
          buttons: Array.from({ length: 17 }, (_, index) => ({ pressed: held.includes(index) })),
          axes,
        } as unknown as Gamepad)
      : null,
  ]);
  const emitted: PlayerAction[] = [];
  const uiKey = options.uiKey;
  const fiber = Effect.runFork(
    Stream.runForEach(
      layer(document.body, undefined, () => uiKey !== undefined, uiKey, options.choiceKey),
      (action) => Effect.sync(() => emitted.push(action)),
    ),
  );
  /** Let the layer read the pad and deliver what it emitted. */
  const settle = async (): Promise<void> => {
    for (let frame = 0; frame < 3; frame += 1)
      await new Promise((resolve) => requestAnimationFrame(resolve));
  };
  await vi.waitFor(() => expect(read).toHaveBeenCalled());
  return {
    emitted,
    read,
    settle,
    press: async (...pressed: number[]): Promise<void> => {
      held = pressed;
      await settle();
    },
    stick: async (x: number, y: number): Promise<void> => {
      axes = [x, y, 0, 0];
      await settle();
    },
    connect: async (value: boolean): Promise<void> => {
      connected = value;
      await settle();
    },
    unmount: () => Effect.runPromise(Fiber.interrupt(fiber)),
  };
}
describe("Input layer gamepad", () => {
  const skip = (held: boolean): PlayerAction => ({ type: "skipHold", held });

  it("advances the line once per press of A", async () => {
    const pad = await padInput();
    await pad.press(0);
    await pad.settle();
    expect(pad.emitted).toEqual([{ type: "advance" }]);
    await pad.unmount();
    pad.read.mockRestore();
  });

  it("ignores a button already down when polling starts", async () => {
    const pad = await padInput({ held: [0] });
    await pad.settle();
    expect(pad.emitted).toEqual([]);
    await pad.press();
    await pad.press(0);
    expect(pad.emitted).toEqual([{ type: "advance" }]);
    await pad.unmount();
    pad.read.mockRestore();
  });

  it("releases a held RB on disconnect and on window blur", async () => {
    const pad = await padInput();
    await pad.press(5);
    await pad.connect(false);
    expect(pad.emitted).toEqual([skip(true), skip(false)]);
    await pad.press();
    await pad.connect(true);
    await pad.press(5);
    window.dispatchEvent(new Event("blur"));
    await pad.settle();
    expect(pad.emitted).toEqual([skip(true), skip(false), skip(true), skip(false)]);
    await pad.unmount();
    pad.read.mockRestore();
  });

  it("neither reads the pad nor emits after unmount", async () => {
    const pad = await padInput();
    await pad.unmount();
    pad.read.mockClear();
    await pad.press(0);
    expect(pad.read).not.toHaveBeenCalled();
    expect(pad.emitted).toEqual([]);
    pad.read.mockRestore();
  });

  it("acts on the screen that has the focus, not on the story", async () => {
    const keys: string[] = [];
    const pad = await padInput({ uiKey: (key) => keys.push(key) > 0 });
    for (const button of [0, 1, 3, 4, 5]) {
      await pad.press(button);
      await pad.press();
    }
    expect(keys).toEqual(["Enter", "Escape", "PageUp"]);
    expect(pad.emitted).toEqual([]);
    await pad.unmount();
    pad.read.mockRestore();
  });

  it("sends the D-pad to the screen that has the focus as arrow keys", async () => {
    const keys: string[] = [];
    const pad = await padInput({ uiKey: (key) => keys.push(key) > 0 });
    for (const button of [12, 13, 14, 15]) {
      await pad.press(button);
      await pad.press();
    }
    expect(keys).toEqual(["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"]);
    await pad.unmount();
    pad.read.mockRestore();
  });

  it("steps once for each push of the left stick", async () => {
    const keys: string[] = [];
    const pad = await padInput({ choiceKey: (key) => keys.push(key) > 0 });
    await pad.stick(0.1, 0.8);
    await pad.settle();
    // Wavering about the threshold without coming back to rest is the same push.
    await pad.stick(0.1, 0.4);
    await pad.stick(0.1, 0.9);
    expect(keys).toEqual(["ArrowDown"]);
    await pad.stick(0, 0);
    await pad.stick(-0.9, 0.3);
    expect(keys).toEqual(["ArrowDown", "ArrowLeft"]);
    expect(pad.emitted).toEqual([]);
    await pad.unmount();
    pad.read.mockRestore();
  });

  it("stops reading a pad the permissions policy denies, and keeps the keys", async () => {
    const read = vi.spyOn(navigator, "getGamepads").mockImplementation(() => {
      throw new DOMException("denied", "SecurityError");
    });
    const emitted: PlayerAction[] = [];
    const fiber = Effect.runFork(
      Stream.runForEach(
        layer(document.body, undefined, () => false),
        (action) => Effect.sync(() => emitted.push(action)),
      ),
    );
    await vi.waitFor(() => expect(read).toHaveBeenCalled());
    for (let frame = 0; frame < 3; frame += 1)
      await new Promise((resolve) => requestAnimationFrame(resolve));
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await vi.waitFor(() => expect(emitted).toEqual([{ type: "openMenu" }]));
    expect(read).toHaveBeenCalledTimes(1);
    await Effect.runPromise(Fiber.interrupt(fiber));
    read.mockRestore();
  });
});
it("Settings renders all controls", () => {
  const view = new SettingsScreen(
    { _tag: "Settings", settings, locales: ["en", "ja"] },
    theme,
    () => {},
  );
  expect(
    view.children.filter(
      (child) => child instanceof Slider || child instanceof Toggle || child instanceof Segmented,
    ),
  ).toHaveLength(10);
});
it("Settings moves the focus off a slider with Up and Down", () => {
  const value = actions();
  const view = new SettingsScreen(
    { _tag: "Settings", settings, locales: ["en", "ja"] },
    theme,
    value.emit,
  );
  // Down from the text speed slider to the auto delay slider, which Right changes.
  view.handleKey("ArrowDown");
  view.handleKey("ArrowRight");
  expect(value.values).toEqual([{ type: "setSettings", settings: { autoDelay: 3 } }]);
});
it("Confirm yes emits confirm true", () => {
  const value = actions();
  const view = new ConfirmScreen({ _tag: "Confirm", message: "Overwrite?" }, theme, value.emit);
  buttons(view)[0]?.activate();
  expect(value.values).toEqual([{ type: "confirm", yes: true }]);
});
it("Confirm no emits confirm false", () => {
  const value = actions();
  const view = new ConfirmScreen({ _tag: "Confirm", message: "Overwrite?" }, theme, value.emit);
  buttons(view)[1]?.activate();
  expect(value.values).toEqual([{ type: "confirm", yes: false }]);
});
it("Loading renders progress bar", () => {
  expect(
    new LoadingScreen({ _tag: "Loading", progress: 0.5 }, theme, () => {}).children.length,
  ).toBeGreaterThan(2);
});
it("Halted back button emits toTitle", () => {
  const value = actions();
  buttons(new HaltedScreen({ _tag: "Halted", message: "Error" }, theme, value.emit)).forEach(
    (button) => button.activate(),
  );
  expect(value.values).toEqual([{ type: "toTitle" }]);
});
it("Idle option emits pickIdle", () => {
  const value = actions();
  buttons(new IdleScreen({ _tag: "Idle", options: [{ label: "One" }] }, theme, value.emit)).forEach(
    (button) => button.activate(),
  );
  expect(value.values).toEqual([{ type: "pickIdle", index: 0 }]);
});
it("Ended back button emits toTitle", () => {
  const value = actions();
  buttons(new EndedScreen({ _tag: "Ended", reason: "Done" }, theme, value.emit)).forEach((button) =>
    button.activate(),
  );
  expect(value.values).toEqual([{ type: "toTitle" }]);
});
it("Ended renders a resolved title, text and background behind its panel", () => {
  const texture = Texture.WHITE;
  const view = new EndedScreen(
    {
      _tag: "Ended",
      reason: "terminal",
      title: "Restored",
      text: "A new dawn",
      background: "ending.png",
    },
    theme,
    () => {},
    () => texture,
  );
  expect(view.children[0]).toBeInstanceOf(Sprite);
  expect(view.children[1]).toBeInstanceOf(Panel);
  const texts = view.children.filter((child) => child instanceof Text).map((child) => child.text);
  expect(texts).toContain("Restored");
  expect(texts).toContain("A new dawn");
  expect(texts).not.toContain("The End");
  expect(texts).not.toContain("Thank you for playing");
});
it("Ended without a resolved screen keeps stock title and text", () => {
  const view = new EndedScreen({ _tag: "Ended", reason: "terminal" }, theme, () => {});
  const texts = view.children.filter((child) => child instanceof Text).map((child) => child.text);
  expect(texts).toContain("The End");
  expect(texts).toContain("Thank you for playing");
});
it("draws a heading in the size and weight of its screen", () => {
  const heading = (view: Container, text: string): ReadonlyArray<unknown> => {
    const found = view.children.find(
      (child): child is Text => child instanceof Text && child.text === text,
    );
    return [found?.style.fontSize, found?.style.fontWeight];
  };
  const title = new TitleScreen(
    { _tag: "Title", canContinue: true, background: undefined },
    theme,
    () => {},
    "Low Tide",
  );
  expect(heading(title, "Low Tide")).toEqual([68, "700"]);
  const ended = new EndedScreen({ _tag: "Ended", reason: "terminal" }, theme, () => {});
  expect(heading(ended, "The End")).toEqual([56, "700"]);
});
it("Menu buttons emit resume save load settings title", () => {
  const value = actions();
  buttons(new MenuScreen(theme, value.emit)).forEach((button) => button.activate());
  expect(value.values.map((action) => action.type)).toEqual([
    "close",
    "openSave",
    "openLoad",
    "openSettings",
    "toTitle",
  ]);
});
function settingControl(index: number): PlayerAction {
  const value = actions();
  const view = new SettingsScreen(
    { _tag: "Settings", settings, locales: ["en", "ja"] },
    theme,
    value.emit,
  );
  const controls = view.children.filter(
    (child) => child instanceof Slider || child instanceof Toggle || child instanceof Segmented,
  );
  const control = controls[index];
  if (control instanceof Slider || control instanceof Toggle || control instanceof Segmented)
    control.activate();
  return value.values[0]!;
}
it("Settings text speed emits setSettings", () =>
  expect(settingControl(0)).toEqual({ type: "setSettings", settings: { textSpeed: 60 } }));
it("Settings auto delay emits setSettings", () =>
  expect(settingControl(1)).toEqual({ type: "setSettings", settings: { autoDelay: 2 } }));
it("Settings skip mode emits setSettings", () =>
  expect(settingControl(2)).toEqual({ type: "setSettings", settings: { skipMode: "all" } }));
it("Settings master volume emits setSettings", () =>
  expect(settingControl(3).type).toBe("setSettings"));
it("Settings music volume emits setSettings", () =>
  expect(settingControl(4).type).toBe("setSettings"));
it("Settings sfx volume emits setSettings", () =>
  expect(settingControl(5).type).toBe("setSettings"));
it("Settings voice volume emits setSettings", () =>
  expect(settingControl(6).type).toBe("setSettings"));
it("Settings opacity emits setSettings", () => expect(settingControl(7).type).toBe("setSettings"));
it("Settings read colour emits setSettings", () =>
  expect(settingControl(8)).toEqual({ type: "setSettings", settings: { readColour: false } }));
it("Settings locale emits setSettings", () =>
  expect(settingControl(9)).toEqual({ type: "setSettings", settings: { locale: "ja" } }));
it("Input layer keydown emits advance", async () => {
  const value = keyStream();
  await Effect.runPromise(Effect.yieldNow);
  document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  expect(Array.from(await value.collect)).toEqual([{ type: "advance" }]);
});
it("Input layer pointer tap emits advance", async () => {
  const value = keyStream();
  await Effect.runPromise(Effect.yieldNow);
  document.body.dispatchEvent(
    new PointerEvent("pointerdown", { button: 0, clientY: 20, bubbles: true }),
  );
  document.body.dispatchEvent(
    new PointerEvent("pointerup", { button: 0, clientY: 20, bubbles: true }),
  );
  expect(Array.from(await value.collect)).toEqual([{ type: "advance" }]);
});
it("Input layer wheel up emits backlog", async () => {
  const value = keyStream();
  await Effect.runPromise(Effect.yieldNow);
  document.body.dispatchEvent(new WheelEvent("wheel", { deltaY: -20, bubbles: true }));
  expect(Array.from(await value.collect)).toEqual([{ type: "openBacklog" }]);
});
it("Input layer removes listeners on stream close", async () => {
  const value = keyStream();
  await Effect.runPromise(Effect.yieldNow);
  document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  await value.collect;
  const event = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  document.body.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(false);
});
it("Input layer consumes game keys while UI is open", async () => {
  let open = true;
  const stream = layer(document.body, undefined, () => open);
  const collect = Effect.runPromise(Stream.runCollect(Stream.take(stream, 1)));
  await Effect.runPromise(Effect.yieldNow);
  const event = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  document.body.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(true);
  open = false;
  document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  await collect;
});
it("a notice told again while it is up holds its time again", () => {
  // A world stepped by hand: no time passes but what the test gives.
  const running = new Set<Behaviour>();
  const world = {
    launch: (_target: Container, behaviour: Behaviour) => void running.add(behaviour),
    cancelNow: () => {
      for (const behaviour of running) behaviour.dispose();
      running.clear();
    },
  } as unknown as WorldShape;
  const pass = (seconds: number) => {
    for (let at = 0; at < seconds; at += 0.05)
      for (const behaviour of running)
        if (behaviour.update(0.05) === "done") {
          running.delete(behaviour);
          behaviour.dispose();
        }
  };
  const notices = new Notices(theme, world, () => ({ width: 1280, left: 0, top: 0, scale: 1 }));
  notices.show("Not saved.");
  pass(4);
  notices.show("Not saved.");
  pass(4);
  expect(notices.children.map((card) => card.alpha)).toEqual([1]);
  pass(4);
  expect(notices.children).toHaveLength(0);
});
