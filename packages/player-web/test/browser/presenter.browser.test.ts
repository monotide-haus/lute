import { Deferred, Effect, Fiber, Layer, Stream } from "effect";
import { Container, Graphics, Rectangle, Sprite, Text, Texture, type Application } from "pixi.js";
import { describe, expect, it, vi } from "vitest";
import type { Bindings, PlayerAction, Stage, StageCue } from "@lute-lang/player";
import type { Layers, Theme } from "../../src/engine/types.js";
import { PixiApp } from "../../src/engine/app.js";
import { World } from "../../src/engine/world.js";
import { Ui } from "../../src/ui/ui.js";
import { PixiPresenter, type PresenterOptions } from "../../src/presenter/pixiPresenter.js";
import { themeFromBindings } from "../../src/theme.js";

const theme: Theme = {
  font: "sans-serif",
  text: 0xffffff,
  accent: 0xe0c080,
  panel: 0x101018,
  panelAlpha: 0.82,
  readText: 0x9a9aaa,
};
const bindings: Bindings = {
  bindingsVersion: "0.55",
  canvas: { width: 320, height: 180 },
  assets: {
    bg: "bg.png",
    night: "night.png",
    guide: "guide.png",
    happy: "happy.png",
    cg: "cg.png",
    video: "video.png",
    sequence: "sequence.png",
  },
  backgrounds: { foyer: { image: "bg.png", times: { night: "night.png" } } },
  characters: {
    guide: {
      sprite: { default: "guide.png", emotions: { happy: "happy.png" } },
      nameColor: "#e0c080",
    },
  },
  anchors: { left: { x: 0.25, y: 1, scale: 0.5 } },
  framing: { close: { zoom: 1.5, x: 3, y: -2 } },
  cgLayouts: { inset: { fit: "contain", scale: 0.5 } },
  sequences: { intro: { video: "sequence.png" } },
  textStyles: { emphasis: { fontWeight: "bold", color: "#ff0000" }, soft: { alpha: 0.5 } },
  ui: { theme: { text: "#ffffff", accent: "#e0c080" } },
};

const textureMap = (): Readonly<Record<string, Texture>> => {
  const make = (colour: string): Texture => {
    const canvas = document.createElement("canvas");
    canvas.width = 32;
    canvas.height = 32;
    const context = canvas.getContext("2d");
    if (context !== null) {
      context.fillStyle = colour;
      context.fillRect(0, 0, 32, 32);
    }
    canvas.toDataURL("image/png");
    return Texture.from(canvas);
  };
  return {
    "bg.png": make("red"),
    "night.png": make("blue"),
    "guide.png": make("green"),
    "happy.png": make("yellow"),
    "cg.png": make("purple"),
    "video.png": make("orange"),
    "sequence.png": make("pink"),
  };
};

const makeBindingsAssets = () => {
  const textures = textureMap();
  return { texture: (file: string) => textures[file], video: (file: string) => textures[file] };
};

const withPresenter = async (
  callback: (
    presenter: PixiPresenter,
    pixi: { readonly layers: Layers; readonly app: Application },
  ) => Promise<void>,
  extra: Partial<Pick<PresenterOptions, "debug" | "beforeAction" | "logger" | "bindings">> = {},
): Promise<void> => {
  const element = document.createElement("div");
  element.style.width = "320px";
  element.style.height = "180px";
  document.body.appendChild(element);
  const appLayer = PixiApp.layer(element, bindings.canvas);
  const engineLayer = World.layer.pipe(Layer.provideMerge(appLayer));
  await Effect.runPromise(
    Effect.scoped(
      Effect.gen(function* () {
        const pixi = yield* PixiApp;
        const world = yield* World;
        const ui = yield* Ui.make(pixi.layers.overlay, theme, world);
        ui.setDesign(pixi.design);
        const scope = yield* Effect.scope;
        const presenter = new PixiPresenter({
          pixi,
          world,
          ui,
          assets: makeBindingsAssets(),
          bindings,
          theme: themeFromBindings(bindings),
          scope,
          ...extra,
        });
        yield* Effect.promise(() => callback(presenter, pixi));
      }).pipe(Effect.provide(engineLayer)),
    ),
  );
  element.remove();
};

const actorCue = (
  extra: Partial<Stage["actors"][number]> = {},
): Extract<StageCue, { readonly _tag: "ActorShow" }> => ({
  _tag: "ActorShow",
  actor: { character: "guide", anchor: "left", ...extra },
  action: undefined,
  duration: undefined,
});

describe("PixiPresenter scene cues", () => {
  it("answers a pick once, through showChoice, after what an action waits for", async () => {
    const unlocked = Deferred.makeUnsafe<void>();
    await withPresenter(
      async (presenter) => {
        const actions: PlayerAction[] = [];
        const reading = Effect.runFork(
          Stream.runForEach(presenter.actions, (action) => Effect.sync(() => actions.push(action))),
        );
        let answer: string | undefined;
        const answered = Effect.runPromise(
          presenter.showChoice(
            {
              id: "menu-1",
              construct: "branch",
              prompt: "Choose",
              timeout: 10,
              default: "first",
              options: [{ id: "first", text: "First", exit: false, once: false, verdict: "open" }],
            },
            Stream.empty,
          ),
        ).then((option) => (answer = option));
        presenter.handleChoiceKey("1");
        await new Promise((resolve) => setTimeout(resolve, 30));
        expect(answer).toBeUndefined();
        Effect.runSync(Deferred.succeed(unlocked, undefined));
        await expect(answered).resolves.toBe("first");
        await new Promise((resolve) => setTimeout(resolve, 30));
        expect(actions).toEqual([]);
        await Effect.runPromise(Fiber.interrupt(reading));
      },
      { beforeAction: Deferred.await(unlocked) },
    );
  });

  it("stages backgrounds with bound time variants", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(
        presenter.stage(
          {
            _tag: "Background",
            bg: { location: "foyer", time: "night" },
            transition: undefined,
            duration: undefined,
          },
          "skip",
        ),
      );
      expect(pixi.layers.background.children[0]?.children[0]?.label).toBe("Texture:night.png");
    }));

  it("adds actors at anchors with their resolved texture", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(presenter.stage(actorCue(), "skip"));
      const actor = pixi.layers.actors.children[0];
      expect(actor?.label).toBe("Actor:guide");
      expect(actor?.children[0]).toBeInstanceOf(Sprite);
      expect(actor?.children[0]?.x).toBe(72);
    }));

  it("swaps actor emotions", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(presenter.stage(actorCue(), "skip"));
      await Effect.runPromise(presenter.stage(actorCue({ emotion: "happy" }), "skip"));
      expect(pixi.layers.actors.children[0]?.children[0]?.label).toBe("Sprite:happy.png");
    }));

  it("removes actors on exit", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(presenter.stage(actorCue(), "skip"));
      await Effect.runPromise(
        presenter.stage(
          { _tag: "ActorExit", character: "guide", action: undefined, duration: undefined },
          "skip",
        ),
      );
      expect(pixi.layers.actors.children).toHaveLength(0);
    }));

  it("shows and hides CGs with their layout", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(
        presenter.stage(
          {
            _tag: "Cg",
            cg: { assetId: "cg", layout: "inset" },
            transition: undefined,
            duration: undefined,
          },
          "skip",
        ),
      );
      const cg = pixi.layers.cg.children[0]?.children[0] as Sprite;
      expect(cg).toBeInstanceOf(Sprite);
      expect(cg.scale.x).toBeCloseTo(2.8125);
      await Effect.runPromise(
        presenter.stage(
          { _tag: "Cg", cg: null, transition: undefined, duration: undefined },
          "skip",
        ),
      );
      expect(pixi.layers.cg.children).toHaveLength(0);
    }));

  it("shows and hides videos", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(
        presenter.stage({ _tag: "Video", video: { assetId: "video" }, blocking: false }, "skip"),
      );
      expect(pixi.layers.video.children).toHaveLength(1);
      await Effect.runPromise(
        presenter.stage({ _tag: "Video", video: null, blocking: false }, "skip"),
      );
      expect(pixi.layers.video.children).toHaveLength(0);
    }));

  it("applies camera framing transforms", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(
        presenter.stage(
          {
            _tag: "Camera",
            focus: undefined,
            framing: "close",
            move: undefined,
            transition: undefined,
            duration: undefined,
          },
          "skip",
        ),
      );
      expect(pixi.layers.camera.scale.x).toBe(1.5);
      expect(pixi.layers.camera.x).toBe(163);
      expect(pixi.layers.camera.y).toBe(88);
    }));

  it("styles inline runs as the bindings say, a string colour included", async () =>
    withPresenter(async (presenter, pixi) => {
      const line = {
        lineId: "line",
        voiceKey: "",
        role: "",
        speaker: "guide",
        speakerName: "Guide",
        segments: [
          { _tag: "Text" as const, text: "You look ", styles: [] },
          // A later style that sets no colour or weight keeps the earlier one's.
          { _tag: "Text" as const, text: "tired", styles: ["emphasis", "soft"] },
          { _tag: "Text" as const, text: ".", styles: [] },
        ],
        read: false,
      };
      await Effect.runPromise(presenter.showLine(line, "skip"));
      const tired = pixi.layers.dialogue.children[0]?.children[2]?.children[1];
      expect(tired).toBeInstanceOf(Text);
      expect((tired as Text).text).toBe("tired");
      expect((tired as Text).x).toBeGreaterThan(0);
      expect((tired as Text).style.fill).toBe(0xff0000);
      expect((tired as Text).style.fontWeight).toBe("bold");
      expect((tired as Text).alpha).toBe(0.5);
    }));

  it("keeps a numeric font weight and leaves out one the canvas cannot read", async () => {
    const logged: Array<string> = [];
    await withPresenter(
      async (presenter, pixi) => {
        const run = (text: string, ...styles: Array<string>) => ({
          _tag: "Text" as const,
          text,
          styles,
        });
        const line = {
          lineId: "line",
          voiceKey: "",
          role: "",
          speaker: "guide",
          speakerName: "Guide",
          segments: [
            run("a", "variable"),
            run("b", "emphasis", "heavyish"),
            run("c", "emphasis", "zero"),
          ],
          read: false,
        };
        await Effect.runPromise(presenter.showLine(line, "skip"));
        const runs = (pixi.layers.dialogue.children[0]?.children[2]?.children ?? []) as Text[];
        expect(runs.map((text) => text.style.fontWeight)).toEqual(["450", "bold", "bold"]);
        expect(runs.map((text) => text.style.fontStyle)).toEqual([
          "italic",
          "normal",
          "oblique 10deg",
        ]);
      },
      {
        bindings: {
          ...bindings,
          textStyles: {
            emphasis: { fontWeight: " Bold " },
            variable: { fontWeight: "450", fontStyle: "Italic" },
            heavyish: { fontWeight: "heavyish" },
            zero: { fontWeight: "0", fontStyle: "oblique  10deg" },
          },
        },
        logger: (message) => logged.push(message),
      },
    );
    expect(logged).toEqual([
      "Invalid font weight of text style heavyish: heavyish",
      "Invalid font weight of text style zero: 0",
    ]);
  });

  it("plays nothing for a custom vfx and logs each name once at debug level", async () => {
    const debug: Array<string> = [];
    await withPresenter(
      async (presenter, pixi) => {
        const labels = (): Array<string> => {
          const found: Array<string> = [];
          const walk = (node: Container): void => {
            found.push(node.label);
            for (const child of node.children) walk(child);
          };
          walk(pixi.app.stage);
          return found;
        };
        const custom = (name: string): StageCue => ({
          _tag: "Vfx",
          effect: { effect: "custom", name, params: {} },
          duration: 2,
        });
        const before = labels();
        await Effect.runPromise(presenter.stage(custom("lanterns"), "normal"));
        await Effect.runPromise(presenter.stage(custom("lanterns"), "skip"));
        await Effect.runPromise(presenter.stage(custom("tide-rise"), "normal"));
        expect(labels()).toEqual(before);
      },
      { debug: (message) => debug.push(message) },
    );
    expect(debug).toHaveLength(2);
    expect(debug[0]).toContain("lanterns");
    expect(debug[1]).toContain("tide-rise");
  });

  it("plays a bound sequence", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(
        presenter.stage({ _tag: "Sequence", name: "intro", video: undefined }, "skip"),
      );
      expect(pixi.layers.video.children).toHaveLength(1);
    }));

  it("completes normal effects on the real ticker", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(
        presenter.stage(
          { ...actorCue(), action: { effect: "fadeOut", params: {} }, duration: 0.03 },
          "normal",
        ),
      );
      expect(pixi.layers.actors.children[0]?.alpha).toBeCloseTo(0);
    }));

  it("restores the same visual stage reached by cues", async () =>
    withPresenter(async (presenter, pixi) => {
      const stage: Stage = {
        actors: [{ character: "guide", anchor: "left" }],
        bg: { location: "foyer" },
        cg: { assetId: "cg", layout: "inset" },
        video: null,
        music: null,
      };
      await Effect.runPromise(
        presenter.stage(
          { _tag: "Background", bg: stage.bg, transition: undefined, duration: undefined },
          "skip",
        ),
      );
      await Effect.runPromise(presenter.stage(actorCue(), "skip"));
      await Effect.runPromise(
        presenter.stage(
          { _tag: "Cg", cg: stage.cg, transition: undefined, duration: undefined },
          "skip",
        ),
      );
      const reached = [
        pixi.layers.background.children.length,
        pixi.layers.actors.children.length,
        pixi.layers.cg.children.length,
      ];
      await Effect.runPromise(presenter.restore(stage));
      expect([
        pixi.layers.background.children.length,
        pixi.layers.actors.children.length,
        pixi.layers.cg.children.length,
      ]).toEqual(reached);
    }));

  it("shows and reveals a line", async () =>
    withPresenter(async (presenter, pixi) => {
      const line = {
        lineId: "line",
        voiceKey: "",
        role: "",
        speaker: "guide",
        speakerName: "Guide",
        segments: [{ _tag: "Text" as const, text: "Hello", styles: [] }],
        read: false,
      };
      await Effect.runPromise(presenter.showLine(line, "skip"));
      await Effect.runPromise(presenter.revealLine);
      expect(pixi.layers.dialogue.children[0]?.label).toBe("DialogueWindow");
    }));

  const greeting = {
    lineId: "line",
    voiceKey: "",
    role: "",
    speaker: "guide",
    speakerName: "Guide",
    segments: [{ _tag: "Text" as const, text: "Hello", styles: [] }],
    read: false,
  };
  const halted = { _tag: "Halted" as const, message: "boom" };

  it("leaves the window hidden under a full screen when the UI is shown again", async () =>
    withPresenter(async (presenter, pixi) => {
      const run = (effect: Effect.Effect<void>): Promise<void> => Effect.runPromise(effect);
      const box = pixi.layers.dialogue.children[0]!;
      // The error screen and the unhide arrive in either order.
      for (const unhideFirst of [false, true]) {
        await run(presenter.hideScreen);
        await run(presenter.showLine(greeting, "skip"));
        await run(presenter.setUiHidden(true));
        if (unhideFirst) await run(presenter.setUiHidden(false));
        await run(presenter.showScreen(halted));
        if (!unhideFirst) await run(presenter.setUiHidden(false));
        await vi.waitFor(() => expect(box.visible).toBe(false));
      }
      // A modal opened and closed over that screen does not bring it back either.
      await run(presenter.showScreen({ _tag: "Confirm", message: "Leave?" }));
      await run(presenter.hideScreen);
      await vi.waitFor(() => expect(box.visible).toBe(false));
    }));

  it("brings a hidden window back only when it has a line to show", async () =>
    withPresenter(async (presenter, pixi) => {
      const run = (effect: Effect.Effect<void>): Promise<void> => Effect.runPromise(effect);
      const box = pixi.layers.dialogue.children[0]!;
      await run(presenter.showLine(greeting, "skip"));
      await run(presenter.setUiHidden(true));
      await vi.waitFor(() => expect(box.visible).toBe(false));
      await run(presenter.setUiHidden(false));
      expect(box.visible).toBe(true);

      await run(presenter.clearLine);
      await run(presenter.setUiHidden(true));
      await vi.waitFor(() => expect(box.visible).toBe(false));
      await run(presenter.setUiHidden(false));
      expect(box.visible).toBe(false);
    }));

  it("keeps a new line unseen while the UI is hidden, then shows that line", async () =>
    withPresenter(async (presenter, pixi) => {
      const run = (effect: Effect.Effect<void>): Promise<void> => Effect.runPromise(effect);
      const box = pixi.layers.dialogue.children[0]!;
      const texts = (node: Container): string[] => [
        ...(node instanceof Text ? [node.text] : []),
        ...node.children.flatMap(texts),
      ];
      await run(presenter.showLine(greeting, "skip"));
      await run(presenter.setUiHidden(true));
      await vi.waitFor(() => expect(box.visible).toBe(false));

      // Typed out as usual, so the line settles and the story can go on.
      await run(
        presenter.showLine(
          {
            ...greeting,
            lineId: "second",
            segments: [{ _tag: "Text" as const, text: "Again", styles: [] }],
          },
          "normal",
        ),
      );
      expect(box.visible).toBe(false);

      await run(presenter.setUiHidden(false));
      expect(box.visible).toBe(true);
      expect(texts(box)).toContain("Again");

      // A line cleared while hidden leaves the window away too.
      await run(presenter.setUiHidden(true));
      await run(presenter.clearLine);
      await vi.waitFor(() => expect(box.visible).toBe(false));
    }));

  it("captures a PNG data URL", async () =>
    withPresenter(async (presenter) => {
      await expect(Effect.runPromise(presenter.capture)).resolves.toMatch(
        /^data:image\/png;base64/,
      );
    }));

  it("renders a placeholder for an unbound member", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(
        presenter.stage(
          {
            _tag: "ActorShow",
            actor: { character: "missing" },
            action: undefined,
            duration: undefined,
          },
          "skip",
        ),
      );
      expect(pixi.layers.actors.children[0]?.children[0]?.label).toContain(
        "Placeholder:character:missing",
      );
    }));
});

/**
 * Poll every frame until `done` holds. The limit is in frames, because the ticker
 * steps the motion once a frame, by 0.1s at most, however slow the frames are.
 */
const until = async (done: () => boolean, what: string): Promise<void> => {
  for (let frame = 0; !done(); frame += 1) {
    if (frame === 300) throw new Error(`no end to 300 frames of waiting for ${what}`);
    await new Promise((resolve) => requestAnimationFrame(resolve));
  }
};

describe("PixiPresenter default motion (nothing authored)", () => {
  const background = (time: string): Extract<StageCue, { readonly _tag: "Background" }> => ({
    _tag: "Background",
    bg: { location: "foyer", time },
    transition: undefined,
    duration: undefined,
  });

  it("fades an actor in when no action is authored; an authored cut is at once", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(presenter.stage(actorCue(), "normal"));
      const actor = pixi.layers.actors.children[0];
      expect(actor?.alpha).toBeLessThan(1);
      await until(() => actor?.alpha === 1, "the actor to finish arriving");
      await Effect.runPromise(
        presenter.stage(
          { ...actorCue({ character: "other" }), action: { effect: "cut", params: {} } },
          "normal",
        ),
      );
      expect(pixi.layers.actors.children.at(-1)?.alpha).toBe(1);
    }));

  it("starts an authored fadeIn from nothing (a new actor was already opaque, so it did nothing)", async () =>
    withPresenter(async (presenter, pixi) => {
      const shown = Effect.runPromise(
        presenter.stage(
          { ...actorCue(), action: { effect: "fadeIn", params: {} }, duration: 0.4 },
          "normal",
        ),
      );
      expect(pixi.layers.actors.children[0]?.alpha).toBe(0);
      await shown;
      expect(pixi.layers.actors.children[0]?.alpha).toBe(1);
    }));

  it("keeps a leaving actor on stage while it fades, then removes it", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(presenter.stage(actorCue(), "skip"));
      await Effect.runPromise(
        presenter.stage(
          { _tag: "ActorExit", character: "guide", action: undefined, duration: undefined },
          "normal",
        ),
      );
      expect(pixi.layers.actors.children).toHaveLength(1);
      await until(() => pixi.layers.actors.children.length === 0, "the actor to leave");
    }));

  it("cross-fades a background that has no transition; a cut replaces it at once", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(presenter.stage(background("night"), "skip"));
      await Effect.runPromise(
        presenter.stage({ ...background("day"), transition: undefined }, "normal"),
      );
      expect(pixi.layers.background.children).toHaveLength(2);
      await until(
        () => pixi.layers.background.children.length === 1,
        "the old background to leave",
      );
      await Effect.runPromise(
        presenter.stage(
          { ...background("night"), transition: { effect: "cut", params: {} } },
          "normal",
        ),
      );
      expect(pixi.layers.background.children).toHaveLength(1);
    }));

  it("fades a CG out when it is hidden with no transition", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(
        presenter.stage(
          {
            _tag: "Cg",
            cg: { assetId: "cg", layout: "inset" },
            transition: undefined,
            duration: undefined,
          },
          "skip",
        ),
      );
      await Effect.runPromise(
        presenter.stage(
          { _tag: "Cg", cg: null, transition: undefined, duration: undefined },
          "normal",
        ),
      );
      expect(pixi.layers.cg.children).toHaveLength(1);
      await until(() => pixi.layers.cg.children.length === 0, "the CG to leave");
    }));

  it("shows and hides the dialogue window by fading it, not in one frame", async () =>
    withPresenter(async (presenter, pixi) => {
      const line = {
        lineId: "line",
        voiceKey: "",
        role: "",
        speaker: "guide",
        speakerName: "Guide",
        segments: [{ _tag: "Text" as const, text: "Hi", styles: [] }],
        read: false,
      };
      const shown = Effect.runPromise(presenter.showLine(line, "normal"));
      const window = pixi.layers.dialogue.children[0];
      expect(window?.visible).toBe(true);
      expect(window?.alpha).toBeLessThan(1);
      await shown;
      await until(() => window?.alpha === 1, "the window to finish arriving");
      await Effect.runPromise(presenter.setUiHidden(true));
      expect(window?.visible).toBe(true);
      await until(() => window?.visible === false, "the window to leave");
    }));
});

/** A `::vfx` cue as the player sends it. */
const vfx = (
  effect: string,
  params: Record<string, number | string> = {},
  duration = 1,
): StageCue => ({ _tag: "Vfx", effect: { effect, params }, duration });

/** The pixels the renderer draws for the whole 320×180 stage. */
const grab = (app: Application): Uint8ClampedArray => {
  app.render();
  return app.renderer.extract.pixels({ target: app.stage, frame: new Rectangle(0, 0, 320, 180) })
    .pixels;
};

/** How many pixels differ visibly. */
const differs = (left: Uint8ClampedArray, right: Uint8ClampedArray): number => {
  let count = 0;
  for (let index = 0; index < left.length; index += 4) {
    const delta = Math.max(
      Math.abs(left[index]! - right[index]!),
      Math.abs(left[index + 1]! - right[index + 1]!),
      Math.abs(left[index + 2]! - right[index + 2]!),
    );
    if (delta > 2) count += 1;
  }
  return count;
};

describe("PixiPresenter screen effects", () => {
  /** A background, an actor and, above the stage, a white square where the window is drawn. */
  const scene = async (
    presenter: PixiPresenter,
    pixi: { readonly layers: Layers },
  ): Promise<void> => {
    await Effect.runPromise(
      presenter.stage(
        {
          _tag: "Background",
          bg: { location: "foyer" },
          transition: undefined,
          duration: undefined,
        },
        "skip",
      ),
    );
    await Effect.runPromise(presenter.stage(actorCue(), "skip"));
    pixi.layers.dialogue.addChild(new Graphics().rect(0, 0, 20, 20).fill(0xffffff));
  };

  /** The stage is where it was, unfiltered, and no colour lies over it. */
  const expectAtRest = (layers: Layers): void => {
    expect([layers.stage.x, layers.stage.y]).toEqual([0, 0]);
    expect(layers.stage.filters ?? []).toHaveLength(0);
    // Not drawn, or every frame would fill the screen once more for each.
    expect(layers.effects.children.map((shape) => shape.visible)).toEqual([false, false]);
  };

  it.each<[string, Record<string, number | string>]>([
    ["flash", { color: "#0000ff" }],
    ["tint", { color: "#0000ff" }],
    ["blur", { strength: 8 }],
    ["shake", { strength: 12 }],
  ])("%s changes the stage, not the window above it, and then leaves no trace", (effect, params) =>
    withPresenter(async (presenter, pixi) => {
      await scene(presenter, pixi);
      const before = grab(pixi.app);
      const running = Effect.runPromise(presenter.stage(vfx(effect, params), "normal"));
      let during = before;
      await until(() => {
        during = grab(pixi.app);
        return differs(during, before) > 0;
      }, `${effect} to be seen`);
      const marked = (10 * 320 + 10) * 4;
      expect(during.slice(marked, marked + 4)).toEqual(before.slice(marked, marked + 4));
      await running;
      expectAtRest(pixi.layers);
      expect(differs(grab(pixi.app), before)).toBe(0);
    }),
  );

  it("blurs the stage without darkening its edges", async () =>
    withPresenter(async (presenter, pixi) => {
      await scene(presenter, pixi);
      const before = grab(pixi.app);
      let ended = false;
      const running = Effect.runPromise(
        presenter.stage(vfx("blur", { strength: 8 }), "normal"),
      ).then(() => (ended = true));
      // The right edge: only the red background, far from the actor.
      const edge = (90 * 320 + 319) * 4;
      let most = 0;
      let darkest = 255;
      while (!ended) {
        const during = grab(pixi.app);
        most = Math.max(most, differs(during, before));
        darkest = Math.min(darkest, during[edge]!);
        await new Promise((resolve) => setTimeout(resolve, 16));
      }
      await running;
      expect(most).toBeGreaterThan(0);
      expect(darkest).toBeGreaterThan(250);
    }));

  it("leaves no trace of running effects when skipping starts", async () =>
    withPresenter(async (presenter, pixi) => {
      await scene(presenter, pixi);
      const before = grab(pixi.app);
      const running = ["flash", "tint", "blur", "shake"].map((effect) =>
        Effect.runPromise(presenter.stage(vfx(effect, {}, 30), "normal")),
      );
      await until(() => pixi.layers.stage.x !== 0, "the effects to run");
      await Effect.runPromise(presenter.stage(vfx("flash"), "skip"));
      expectAtRest(pixi.layers);
      expect(differs(grab(pixi.app), before)).toBe(0);
      await Promise.all(running);
    }));

  it("ends a running effect when a line is skipped past", async () =>
    withPresenter(async (presenter, pixi) => {
      await scene(presenter, pixi);
      const tinted = Effect.runPromise(presenter.stage(vfx("tint", {}, 30), "normal"));
      await until(() => pixi.layers.effects.children.some((shape) => shape.alpha > 0), "the tint");
      const line = {
        lineId: "line",
        voiceKey: "",
        role: "",
        speaker: "guide",
        speakerName: "Guide",
        segments: [{ _tag: "Text" as const, text: "Hi", styles: [] }],
        read: true,
      };
      await Effect.runPromise(presenter.showLine(line, "skip"));
      expectAtRest(pixi.layers);
      await tinted;
    }));

  it("ends running effects when a stage is restored", async () =>
    withPresenter(async (presenter, pixi) => {
      await scene(presenter, pixi);
      const running = ["flash", "blur", "shake"].map((effect) =>
        Effect.runPromise(presenter.stage(vfx(effect, {}, 30), "normal")),
      );
      await until(() => pixi.layers.stage.x !== 0, "the effects to run");
      await Effect.runPromise(
        presenter.restore({
          actors: [],
          bg: { location: "foyer" },
          cg: null,
          video: null,
          music: null,
        }),
      );
      expectAtRest(pixi.layers);
      await Promise.all(running);
    }));

  it("replaces a running effect with a later one of its kind without drifting", async () =>
    withPresenter(async (presenter, pixi) => {
      await scene(presenter, pixi);
      const first = ["blur", "shake"].map((effect) =>
        Effect.runPromise(presenter.stage(vfx(effect, {}, 30), "normal")),
      );
      await until(() => pixi.layers.stage.x !== 0, "the first shake to move the stage");
      const second = ["blur", "shake"].map((effect) =>
        Effect.runPromise(presenter.stage(vfx(effect, {}, 0.2), "normal")),
      );
      await Promise.all([...first, ...second]);
      expectAtRest(pixi.layers);
    }));

  it("plays out and restores after its cue is interrupted by the batch ending", async () =>
    withPresenter(async (presenter, pixi) => {
      await scene(presenter, pixi);
      const blurred = (): boolean => (pixi.layers.stage.filters ?? []).length > 0;
      const fiber = Effect.runFork(presenter.stage(vfx("blur", {}, 1), "normal"));
      await until(blurred, "the blur to start");
      await Effect.runPromise(Fiber.interrupt(fiber));
      expect(blurred()).toBe(true);
      await until(() => !blurred(), "the blur to end");
    }));

  it("shakes without undoing a camera framing that changes under it", async () =>
    withPresenter(async (presenter, pixi) => {
      const running = Effect.runPromise(presenter.stage(vfx("shake", {}, 0.5), "normal"));
      await until(() => pixi.layers.stage.x !== 0, "the shake to move the stage");
      await Effect.runPromise(
        presenter.stage(
          {
            _tag: "Camera",
            focus: undefined,
            framing: "close",
            move: undefined,
            transition: undefined,
            duration: undefined,
          },
          "skip",
        ),
      );
      await running;
      expect([pixi.layers.camera.x, pixi.layers.camera.y]).toEqual([163, 88]);
      expectAtRest(pixi.layers);
    }));
});

describe("PixiPresenter camera moves and actions that hide what they play on", () => {
  const move = (effect: string, duration = 1): StageCue => ({
    _tag: "Camera",
    focus: undefined,
    framing: "close",
    move: { effect, params: {} },
    transition: undefined,
    duration,
  });
  /** Wait on the player's clock until past the end that a move begun before this would have had. */
  const pastTheMove = (presenter: PixiPresenter): Promise<void> =>
    Effect.runPromise(presenter.stage(vfx("shake", {}, 1.2), "normal"));
  const expectShown = (target: Container): void => {
    expect(target.visible).toBe(true);
    expect(target.alpha).toBe(1);
  };

  it.each([
    ["flash", "skipped"],
    ["fade", "skipped"],
    ["flash", "interrupted by the end of its batch"],
    ["fade", "interrupted by the end of its batch"],
  ])("leaves the actors shown after a %s move that is %s", (effect, how) =>
    withPresenter(async (presenter, pixi) => {
      const { camera } = pixi.layers;
      const fiber = Effect.runFork(presenter.stage(move(effect), "normal"));
      await until(() => camera.alpha < 1, "the move to start");
      // As the scheduler does: it interrupts the running cue, and completes it when skipping.
      await Effect.runPromise(Fiber.interrupt(fiber));
      if (how === "skipped") {
        await Effect.runPromise(presenter.stage(move(effect), "skip"));
        expectShown(camera);
      }
      await pastTheMove(presenter);
      expectShown(camera);
    }),
  );

  it("leaves the actors shown when a later camera cue comes during a flash move", async () =>
    withPresenter(async (presenter, pixi) => {
      const { camera } = pixi.layers;
      const flashing = Effect.runPromise(presenter.stage(move("flash"), "normal"));
      await until(() => camera.alpha < 1, "the flash to start");
      // Over long before the flash would be, so its own rest cannot hide what the flash leaves.
      await Effect.runPromise(presenter.stage(move("shake", 0.1), "normal"));
      await flashing;
      await pastTheMove(presenter);
      expectShown(camera);
    }));

  it("shows an actor again after its flash action", async () =>
    withPresenter(async (presenter, pixi) => {
      await Effect.runPromise(presenter.stage(actorCue(), "skip"));
      const actor = pixi.layers.actors.children[0]!;
      await Effect.runPromise(
        presenter.stage(
          {
            _tag: "ActorShow",
            actor: { character: "guide", anchor: "left" },
            action: { effect: "flash", params: {} },
            duration: 0.2,
          },
          "normal",
        ),
      );
      expectShown(actor);
    }));

  it("removes an actor whose flash exit is skipped", async () =>
    withPresenter(async (presenter, pixi) => {
      const { actors } = pixi.layers;
      await Effect.runPromise(presenter.stage(actorCue(), "skip"));
      const actor = actors.children[0]!;
      const exit: StageCue = {
        _tag: "ActorExit",
        character: "guide",
        action: { effect: "flash", params: {} },
        duration: 1,
      };
      const fiber = Effect.runFork(presenter.stage(exit, "normal"));
      await until(() => actor.alpha < 1, "the flash to start");
      // As the scheduler does: it interrupts the running cue, then completes it.
      await Effect.runPromise(Fiber.interrupt(fiber));
      await Effect.runPromise(presenter.stage(exit, "skip"));
      expect(actors.children).toHaveLength(0);
      // The flash still running on the removed actor ends without harm to later effects.
      await pastTheMove(presenter);
      expect(actors.children).toHaveLength(0);
    }));
});
