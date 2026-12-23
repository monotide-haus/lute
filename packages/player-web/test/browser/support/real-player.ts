/**
 * Real-bundle browser harness (spec 0.47.0 §6): mounts player-web with
 * `mount` over a project compiled by the lute binary in `globalSetup.ts`
 * and the packaged wasm runtime, drives it with real player actions, and
 * reads what player-web drew from its Pixi stage (display tree and pixels).
 */
import { sound, webaudio, type Sound } from "@pixi/sound";
import { Effect, Exit, Fiber, Scope, Stream, SubscriptionRef } from "effect";
import { BitmapText, Container, EventBoundary, HTMLText, Point, Rectangle, Text } from "pixi.js";
import { HudScreen } from "../../../src/ui/screens/backlog.js";
import { Button } from "../../../src/ui/widgets/index.js";
import { beforeEach, inject, type ProvidedContext, type TestContext } from "vitest";
import type { LutePlayerStart, PlayerAction, PlayerView } from "@lute-lang/player";
import { pixiAppOf } from "../../../src/engine/app.js";
import type { PixiAppShape } from "../../../src/engine/types.js";
import { mount, type MountOptions, type WebPlayerHandle } from "../../../src/mount.js";

export interface RealPlayer {
  readonly element: HTMLElement;
  readonly handle: WebPlayerHandle;
  /** The mounted Pixi application: `layers` are the stage player-web draws. */
  readonly pixi: PixiAppShape;
  readonly view: () => Promise<PlayerView>;
  readonly act: (action: PlayerAction) => Promise<void>;
  /** Shut the player down and remove its element. A failed test's player says first what state it is in. */
  readonly close: () => Promise<void>;
}

/**
 * Element sizes a test mounts the player in. `design` is the design size, so
 * stage and canvas coordinates agree: for a test that reads pixels or
 * positions. `small` draws a sixteenth of the pixels, so SwiftShader frames
 * are cheaper: for a test that plays far and reads the display tree only.
 */
export const stageSizes = {
  design: { width: 1280, height: 720 },
  small: { width: 320, height: 180 },
} as const;

/** What a test may vary: the start (`seed`/`snapshot`/`session`), the host-side options and the element's size (`design` unless named). */
export type RealMountOptions = LutePlayerStart &
  Partial<Pick<MountOptions, "storageKey" | "host" | "cueFactory" | "linePacing" | "autosave">> & {
    readonly stage?: keyof typeof stageSizes;
  };

let running: TestContext["task"] | undefined;
beforeEach(({ task }) => {
  running = task;
});

/** A display object by its layer or class, its label and its caption. */
const nameOf = (pixi: PixiAppShape, node: Container): string => {
  const layer = Object.entries(pixi.layers).find(([, candidate]) => candidate === node)?.[0];
  const caption = node.children.find((child) => child instanceof Text)?.text;
  return [
    layer ?? node.constructor.name,
    ...(node.label ? [`#${node.label}`] : []),
    ...(caption === undefined ? [] : [JSON.stringify(caption)]),
  ].join("");
};

/** What PixiJS gives a pointer event at a point of the page to, from the stage down. */
const hitAt = (pixi: PixiAppShape, clientX: number, clientY: number): string => {
  const point = new Point();
  pixi.app.renderer.events.mapPositionToPoint(point, clientX, clientY);
  const boundary = new EventBoundary(pixi.app.stage);
  const hit: Container | null | undefined = boundary.hitTest(point.x, point.y);
  if (!hit) return "nothing";
  return boundary
    .propagationPath(hit)
    .map((node) => nameOf(pixi, node))
    .join(" > ");
};

/** The state of a player whose test failed, for the log. */
const describePlayer = (
  view: PlayerView,
  pixi: PixiAppShape,
  pointers: ReadonlyArray<string>,
): string => {
  const { activeElement } = document;
  const context = sound.context;
  const sounds = Object.entries(sound["_sounds"] as Record<string, Sound>);
  return [
    "the player as the failed test left it:",
    `  view: ${JSON.stringify(view)}`,
    `  focus: ${activeElement?.tagName}#${activeElement?.id} (the page has it: ${document.hasFocus()})`,
    `  overlay: ${pixi.layers.overlay.children
      .map(
        (node) =>
          `${nameOf(pixi, node)} visible=${node.visible} alpha=${node.alpha} y=${node.y} events=${node.eventMode}/${node.interactiveChildren}`,
      )
      .join("; ")}`,
    `  drawn: ${JSON.stringify(drawnTexts(pixi.app.stage))}`,
    `  last pointer events: ${pointers.length === 0 ? "none" : ""}`,
    ...pointers.map((pointer) => `    ${pointer}`),
    `  audio: ${context instanceof webaudio.WebAudioContext ? context.audioContext.state : "no WebAudio"}, paused=${context.paused}`,
    ...sounds.map(([alias, one]) => `    ${alias} loaded=${one.isLoaded} playing=${one.isPlaying}`),
  ].join("\n");
};

/**
 * Mount a project compiled in `globalSetup.ts` (`demo` is
 * `examples/player-demo`; others are `test/fixtures/<name>`) in an element
 * of `options.stage`'s size. Every mount gets a fresh `storageKey` unless
 * `options.storageKey` names one; mounting again with the same key after
 * `close` models a page reload over the same browser storage.
 */
export const mountProject = async (
  name: keyof ProvidedContext["luteProjects"],
  { stage = "design", ...options }: RealMountOptions = {},
): Promise<RealPlayer> => {
  const urls = inject("luteProjects")[name];
  const absolute = (path: string): string => new URL(path, location.origin).href;
  const element = document.createElement("div");
  element.style.width = `${stageSizes[stage].width}px`;
  element.style.height = `${stageSizes[stage].height}px`;
  element.tabIndex = 0;
  document.body.appendChild(element);
  const scope = Scope.makeUnsafe();
  const handle = await Effect.runPromise(
    Effect.provideService(
      mount(element, {
        bindings: { url: absolute(urls.bindingsUrl) },
        bundleUrl: absolute(urls.bundleUrl),
        wasmUrl: absolute(urls.wasmUrl),
        assetsUrl: absolute(urls.assetsUrl),
        ...options,
        storageKey: options.storageKey ?? `lute-test-${crypto.randomUUID()}`,
      }),
      Scope.Scope,
      scope,
    ),
  );
  const pixi = pixiAppOf(element);
  if (pixi === undefined) throw new Error("player-web mounted no Pixi application");
  const view = (): Promise<PlayerView> => Effect.runPromise(SubscriptionRef.get(handle.view));
  const pointers: string[] = [];
  // After PixiJS, which listens for both on the way down.
  for (const type of ["pointerdown", "pointerup"] as const)
    element.addEventListener(type, (event) => {
      pointers.push(
        `${type} button=${event.button} at ${event.clientX},${event.clientY} taken=${event.defaultPrevented}, now on ${hitAt(pixi, event.clientX, event.clientY)}`,
      );
      if (pointers.length > 6) pointers.shift();
    });
  return {
    element,
    handle,
    pixi,
    view,
    act: (action) => Effect.runPromise(handle.actions(action)),
    close: async () => {
      try {
        if (running?.result?.state === "fail")
          console.error(describePlayer(await view(), pixi, pointers));
      } finally {
        await Effect.runPromise(handle.shutdown);
        await Effect.runPromise(Scope.close(scope, Exit.void));
        element.remove();
      }
    },
  };
};

/** Lay the mounted player out again in an element of another size. */
export const resize = (player: RealPlayer, width: number, height: number): void => {
  player.element.style.width = `${width}px`;
  player.element.style.height = `${height}px`;
  player.pixi.app.resize();
};

/** {@link resize} to one of {@link stageSizes}. */
export const resizeStage = (player: RealPlayer, stage: keyof typeof stageSizes): void =>
  resize(player, stageSizes[stage].width, stageSizes[stage].height);

/**
 * Poll `probe` every frame-ish until it returns a value other than `undefined`/`false`.
 * The limit only ends a wait that will never succeed: on a loaded machine SwiftShader
 * frames of a second or more put 10 s between a click and the screen it opens. A limit
 * the test is about is one on the player's clock: {@link waitOnClock}.
 */
export const waitFor = async <A>(
  probe: () => A | undefined | false | Promise<A | undefined | false>,
  what: string,
): Promise<A> => {
  const deadline = performance.now() + 60_000;
  for (;;) {
    const value = await probe();
    if (value !== undefined && value !== false) return value;
    if (performance.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await Effect.runPromise(Effect.sleep("20 millis"));
  }
};

/**
 * {@link waitFor}, for at most `seconds` on the player's own clock (`pixi.frames`, at
 * most 0.1s a frame): what its behaviours advance by, however slow the frames are.
 */
export const waitOnClock = async <A>(
  player: RealPlayer,
  probe: () => A | undefined | false,
  what: string,
  seconds: number,
): Promise<A> => {
  let clock = 0;
  const fiber = Effect.runFork(
    Stream.runForEach(player.pixi.frames, (frame) =>
      Effect.sync(() => {
        clock += frame;
      }),
    ),
  );
  try {
    return await waitFor(() => {
      const value = probe();
      if ((value === undefined || value === false) && clock > seconds)
        throw new Error(`no ${what} within ${seconds}s on the player's clock`);
      return value;
    }, what);
  } finally {
    await Effect.runPromise(Fiber.interrupt(fiber));
  }
};

/** Let `seconds` pass on the player's own clock (`pixi.frames`, at most 0.1s a frame). */
export const elapse = (player: RealPlayer, seconds: number): Promise<void> =>
  Effect.runPromise(
    player.pixi.frames.pipe(
      Stream.scan(
        () => 0,
        (clock, frame) => clock + frame,
      ),
      Stream.takeWhile((clock) => clock < seconds),
      Stream.runDrain,
    ),
  );

/** The alpha `node` is drawn with: its own times every ancestor's. */
export const alphaOf = (node: Container): number => {
  let alpha = 1;
  for (let current: Container | null = node; current !== null; current = current.parent)
    alpha *= current.alpha;
  return alpha;
};

/** Whether `node` and every ancestor is visible and opaque enough to be seen. */
export const isDrawn = (node: Container): boolean => {
  for (let current: Container | null = node; current !== null; current = current.parent) {
    if (!current.visible || !current.renderable || current.alpha <= 0) return false;
  }
  return true;
};

/**
 * The text of every drawn text object below `root`, in display order. What is
 * leaving is a copy labelled `…Ghost` that fades where it stood; it is not
 * what the reader is being shown, so it is not read.
 */
export const drawnTexts = (root: Container): ReadonlyArray<string> => {
  const texts: string[] = [];
  const walk = (node: Container): void => {
    if (node.label?.endsWith("Ghost") === true) return;
    if (
      (node instanceof Text || node instanceof BitmapText || node instanceof HTMLText) &&
      isDrawn(node)
    )
      texts.push(node.text);
    for (const child of node.children) walk(child);
  };
  walk(root);
  return texts;
};

/**
 * Press `key` on the player element: a keydown/keyup pair through
 * player-web's own input path (its device input unlocks audio, as a
 * reader's first key does). Dispatched on the element, so suites running
 * in parallel never share keyboard focus.
 */
export const press = (player: RealPlayer, key: string): void => {
  player.element.dispatchEvent(
    new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
  );
  player.element.dispatchEvent(
    new KeyboardEvent("keyup", { key, bubbles: true, cancelable: true }),
  );
};

/**
 * Whether a screen (the title, the idle menu, loading, a modal) is up and gets
 * the keys. The view does not always tell: it names `idle` before that menu is
 * shown, and loading not at all. A key meant for the story waits until this is false.
 */
export const screenTakesKeys = (player: RealPlayer): boolean =>
  player.pixi.layers.overlay.children.some(
    (node) => node.visible && node.interactiveChildren && !(node instanceof HudScreen),
  );

/**
 * How long one {@link playReading}/{@link playUntil} may play: the demo
 * played to an ending takes about 1 min alone on a fast machine and over
 * 2 min on a CI runner (behaviours advance by the frame time, at most 0.1s a
 * frame, so slow SwiftShader frames stretch every cue).
 */
export const playthroughMs = 300_000;

/** A test timeout for `count` playthroughs: their deadlines fire first, plus room to mount and assert. */
export const playthroughTimeout = (count = 1): number => count * playthroughMs + 60_000;

/**
 * Play until `stop` holds: New game at the title (text speed instant), the
 * first idle menu entry at idle, and at a choice the first open option whose
 * id is in `prefer`, else the first open option. A line is advanced with
 * Enter ({@link press}) only once it is shown and drawn, so no line is
 * skipped under load; audio is unlocked first with a key press, as in
 * {@link playReading} (sounds, and the batches that wait for them, wait for
 * player-web's audio unlock). A blank shown line fails, as does `stop` not
 * holding within {@link playthroughMs}.
 */
export const playUntil = async (
  player: RealPlayer,
  stop: (view: PlayerView) => boolean,
  prefer: ReadonlyArray<string> = [],
): Promise<PlayerView> => {
  let stopped: PlayerView | undefined;
  await playReading(
    player,
    (_reading, view) => {
      if (stop(view)) stopped = view;
      return stopped !== undefined;
    },
    prefer,
  );
  if (stopped === undefined) throw new Error("playReading returned before the stop condition held");
  return stopped;
};

/** The dialogue window's drawn texts: the speaker plate (when shown), then the line. */
const drawnLine = (player: RealPlayer): ReadonlyArray<string> =>
  drawnTexts(player.pixi.layers.dialogue).filter((piece) => piece !== "" && piece !== "▼");

/**
 * The choice menu while it takes answers. A menu fades out after its answer, still
 * drawn; the view and the session can be at the next choice before that menu is built.
 */
const answeringMenu = (player: RealPlayer): Container | undefined =>
  player.pixi.layers.choice.children.find((menu) => menu.visible && menu.eventMode === "static");

/** The first option `menu` shows: a new object each time a menu is built. */
const firstOption = (menu: Container | undefined): Container | undefined =>
  menu?.children.flatMap((part) => part.children)[0];

/** What {@link playReading} saw player-web draw, in order. */
export interface Reading {
  /** Every dialogue line drawn, as its drawn texts (speaker plate first when shown). */
  readonly lines: Array<ReadonlyArray<string>>;
  /** Every choice menu drawn, as its drawn texts (prompt first). */
  readonly choices: Array<ReadonlyArray<string>>;
}

/** A drawn line or menu contains `text` (the speaker plate, the line, a prompt or a label). */
export const shows = (drawn: ReadonlyArray<string>, text: string): boolean =>
  drawn.some((piece) => piece.includes(text));

/**
 * Play as {@link playUntil} describes (text speed instant), recording each dialogue
 * line and choice menu as drawn, and never advancing a line before it has
 * been read, nor reading a menu that no longer takes answers: Enter is
 * pressed only on a `shown` line, after recording it,
 * and audio is unlocked first with Shift, a key no screen or story answers. `stop`
 * sees the reading so far; pass `reading` to continue one. A shown line
 * with no drawn text within 3s of the player's clock fails the reading (spec 0.47.0 §2.7), as
 * does `stop` not holding within {@link playthroughMs}.
 */
export const playReading = async (
  player: RealPlayer,
  stop: (reading: Reading, view: PlayerView) => boolean,
  prefer: ReadonlyArray<string> = [],
  reading: Reading = { lines: [], choices: [] },
): Promise<Reading> => {
  const deadline = performance.now() + playthroughMs;
  const trail: string[] = [];
  let unlocked = false;
  for (;;) {
    const view = await player.view();
    if (stop(reading, view)) return reading;
    const state = `${view.flow}/${view.story}/${view.overlay}`;
    if (trail.at(-1) !== state) trail.push(state);
    if (performance.now() > deadline)
      throw new Error(
        `stop condition not reached: ${trail.slice(-20).join(" ")}; first lines read: ${JSON.stringify(reading.lines.slice(0, 5))}`,
      );
    if (view.flow === "title" && view.overlay === "none") {
      await player.act({ type: "setSettings", settings: { textSpeed: 0 } });
      await player.act({ type: "newGame" });
    } else if (view.flow === "playing" && view.overlay === "none") {
      if (view.story === "idle") {
        await player.act({ type: "pickIdle", index: 0 });
      } else if (!unlocked && view.story === "running") {
        // Any key press unlocks audio. This one does nothing else, so no late
        // answer to it (a menu, say) can take a key or click meant for the story.
        press(player, "Shift");
        unlocked = true;
      } else if (view.story === "choice") {
        const current = await Effect.runPromise(SubscriptionRef.get(player.handle.session.current));
        const menu = answeringMenu(player);
        const drawn = menu === undefined ? [] : drawnTexts(menu);
        if (current.await.type === "awaitChoice" && drawn.length > 0) {
          reading.choices.push(drawn);
          if (stop(reading, view)) return reading;
          const open = current.await.menu.options.filter((option) => option.verdict === "open");
          const option = open.find((candidate) => prefer.includes(candidate.id)) ?? open[0];
          if (option !== undefined) {
            const answered = firstOption(menu);
            await player.act({ type: "choose", option: option.id });
            // One answer per menu: wait until this one is answered before reading on.
            await waitFor(
              () => firstOption(answeringMenu(player)) !== answered,
              "the answered menu to leave",
            );
          }
        }
      } else if (view.story === "shown") {
        // The machine can report a line shown a few frames before its text is
        // drawn; a line that stays blank is a failure, never read as empty.
        const drawn = await waitOnClock(
          player,
          () => {
            const line = drawnLine(player);
            return line.length > 0 ? line : undefined;
          },
          `drawn text for the shown line (after ${JSON.stringify(reading.lines.at(-1) ?? null)})`,
          3,
        );
        reading.lines.push(drawn);
        if (stop(reading, view)) return reading;
        await waitFor(() => !screenTakesKeys(player), "the screen over the line to leave");
        press(player, "Enter");
        unlocked = true;
        // One Enter per line: wait until this line is released before reading on.
        const key = drawn.join("\n");
        await waitFor(
          async () =>
            (await player.view()).story !== "shown" || drawnLine(player).join("\n") !== key,
          "the line to be released",
        );
      }
    }
    await Effect.runPromise(Effect.sleep("15 millis"));
  }
};

/** The drawn button below `root` whose caption is `label`. */
export const buttonLabelled = (root: Container, label: string): Button | undefined => {
  const find = (node: Container): Button | undefined => {
    if (
      node instanceof Button &&
      isDrawn(node) &&
      node.children.some((child) => child instanceof Text && child.text === label)
    )
      return node;
    for (const child of node.children) {
      const found = find(child);
      if (found !== undefined) return found;
    }
    return undefined;
  };
  return find(root);
};

/** RGBA bytes the renderer draws for `frame` (stage coordinates) of the current stage. */
export const stagePixels = (pixi: PixiAppShape, frame: Rectangle): Uint8ClampedArray => {
  pixi.app.render();
  return pixi.app.renderer.extract.pixels({ target: pixi.app.stage, frame }).pixels;
};
