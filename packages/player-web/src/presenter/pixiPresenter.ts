import { Context, Effect, Layer, Stream, type Scope } from "effect";
import type {
  Bindings,
  ChoiceView,
  EffectSpec,
  LineView,
  PlayMode,
  PlayerAction,
  Presenter,
  ScreenModel,
  Settings,
  Stage,
  StageCue,
} from "@lute-lang/player";
import { Notices, noticeText } from "../ui/notices.js";
import type { TextStyleBinding } from "../text/richText.js";
import type { PixiAppShape } from "../engine/types.js";
import type { WorldShape } from "../engine/types.js";
import { PixiApp } from "../engine/app.js";
import { World } from "../engine/world.js";
import { UiTag, type UiShape } from "../ui/ui.js";
import { ChoiceMenu } from "../choice/choiceMenu.js";
import { DialogueWindow } from "../text/dialogueWindow.js";
import { ActorSprite } from "../scene/actor.js";
import { Background } from "../scene/background.js";
import { Camera } from "../scene/camera.js";
import { CgLayer } from "../scene/cgLayer.js";
import { VideoLayer } from "../scene/videoLayer.js";
import { Vfx } from "../scene/vfx.js";
import { clearContainer, type TextureAssets } from "../scene/shared.js";
import { appear, launch, vanish } from "../engine/presence.js";
import { sceneMotion } from "../motion.js";
import { Color, Graphics, type TextStyleFontStyle, type TextStyleFontWeight } from "pixi.js";
import type { Theme } from "../engine/types.js";

/** A font word as the canvas reads it: case and extra blanks do not count. */
const fontWord = (value: string): string => value.trim().replace(/\s+/g, " ").toLowerCase();

/**
 * A style the canvas takes: a keyword, or `oblique` with an angle. PixiJS
 * declares only the keywords and passes the text on to the canvas.
 */
const isFontStyle = (value: string): value is TextStyleFontStyle => {
  const angle = /^oblique ([+-]?\d*\.?\d+)deg$/.exec(value)?.[1];
  return (
    /^(normal|italic|oblique)$/.test(value) ||
    (angle !== undefined && Math.abs(Number(angle)) <= 90)
  );
};

/**
 * A weight the canvas takes: a keyword, or a number from 1 to 1000. PixiJS
 * declares only the hundreds and passes the text on to the canvas.
 */
const isFontWeight = (value: string): value is TextStyleFontWeight =>
  /^(normal|bold|bolder|lighter)$/.test(value) ||
  (/^\+?\d*\.?\d+(e[+-]?\d+)?$/.test(value) && Number(value) >= 1 && Number(value) <= 1000);

export interface PresenterOptions {
  readonly pixi: PixiAppShape;
  readonly world: WorldShape;
  readonly ui: UiShape;
  readonly assets: TextureAssets;
  readonly bindings: Bindings;
  readonly theme: Theme;
  /** The player's scope: camera transitions run in it, outliving their cue (closed on unmount). */
  readonly scope: Scope.Scope;
  readonly titleBackground?: string;
  /** Resolve an ended screen against the session's current state. */
  readonly resolveEnded?: (
    screen: Extract<ScreenModel, { _tag: "Ended" }>,
  ) => Effect.Effect<ScreenModel>;
  /** Waited for before an action of a screen or a choice is passed on. */
  readonly beforeAction?: Effect.Effect<void>;
  readonly logger?: (message: string, error?: unknown) => void;
  /** Debug-level log; defaults to `console.debug`. Receives one line per custom vfx name. */
  readonly debug?: (message: string) => void;
}

/** Pixi implementation of the renderer-free player Presenter port. */
/** Presenter service key. */
export const PixiPresenterTag = Context.Service<PixiPresenter>("Lute.Web.PixiPresenter");

/** Pixi implementation of the renderer-free player Presenter port. */
export class PixiPresenter implements Presenter {
  static readonly layer = (bindings: Bindings, theme: Theme, assets: TextureAssets) =>
    Layer.effect(
      PixiPresenterTag,
      Effect.gen(function* () {
        const pixi = yield* PixiApp;
        const world = yield* World;
        const ui = yield* UiTag;
        const scope = yield* Effect.scope;
        return new PixiPresenter({ pixi, world, ui, assets, bindings, theme, scope });
      }),
    );

  readonly stage: Presenter["stage"];
  readonly showLine: Presenter["showLine"];
  readonly revealLine: Presenter["revealLine"];
  readonly clearLine: Presenter["clearLine"];
  readonly restore: Presenter["restore"];
  readonly showChoice: Presenter["showChoice"];
  readonly hideChoice: Presenter["hideChoice"];
  readonly showScreen: Presenter["showScreen"];
  readonly hideScreen: Presenter["hideScreen"];
  readonly setUiHidden: Presenter["setUiHidden"];
  readonly applySettings: Presenter["applySettings"];
  readonly capture: Presenter["capture"];
  readonly notify: NonNullable<Presenter["notify"]>;
  readonly actions: Stream.Stream<PlayerAction>;

  private readonly pixi: PixiAppShape;
  private readonly world: WorldShape;
  private readonly ui: UiShape;
  private readonly assets: TextureAssets;
  private readonly bindings: Bindings;
  private readonly theme: Theme;
  private readonly logger: (message: string, error?: unknown) => void;
  private readonly debug: (message: string) => void;
  private readonly actors = new Map<string, ActorSprite>();
  private readonly background: Background;
  private readonly cg: CgLayer;
  private readonly video: VideoLayer;
  private readonly camera: Camera;
  private readonly vfx: Vfx;
  private readonly resolveEnded: PresenterOptions["resolveEnded"];
  private readonly dialogue: DialogueWindow;
  private readonly choice: ChoiceMenu;
  private readonly missing = new Set<string>();
  private readonly customVfx = new Set<string>();
  /** Black cover over the scene (not the UI) while a restored stage is rebuilt. */
  private readonly curtain = new Graphics();
  private readonly notices: Notices;

  constructor(options: PresenterOptions) {
    this.pixi = options.pixi;
    this.world = options.world;
    this.ui = options.ui;
    this.assets = options.assets;
    this.bindings = options.bindings;
    this.theme = options.theme;
    this.resolveEnded = options.resolveEnded;
    this.logger = options.logger ?? ((message, error) => console.warn(message, error));
    this.debug = options.debug ?? ((message) => console.debug(message));
    const design = this.pixi.design;
    this.background = new Background(
      this.pixi.layers.background,
      this.world,
      this.bindings,
      this.assets,
      design,
      this.theme,
      (message) => this.logMissing(message),
    );
    this.cg = new CgLayer(
      this.pixi.layers.cg,
      this.world,
      this.bindings,
      this.assets,
      design,
      this.theme,
      (message) => this.logMissing(message),
    );
    this.video = new VideoLayer(
      this.pixi.layers.video,
      this.world,
      this.bindings,
      this.assets,
      design,
      this.theme,
      (message) => this.logMissing(message),
    );
    this.camera = new Camera(
      this.pixi.layers.camera,
      this.pixi.layers.actors,
      this.world,
      this.bindings,
      design,
      options.scope,
      (message) => this.logMissing(message),
    );
    this.vfx = new Vfx(
      this.pixi.layers.stage,
      this.pixi.layers.effects,
      this.world,
      design,
      (message) => this.logMissing(message),
    );
    const nameColors: Record<string, number> = {};
    for (const [character, binding] of Object.entries(this.bindings.characters ?? {})) {
      if (binding.nameColor !== null && binding.nameColor !== undefined) {
        const text = binding.nameColor.replace(/^#/, "");
        if (/^[0-9a-f]{6}$/i.test(text)) nameColors[character] = Number.parseInt(text, 16);
      }
    }
    // Only what a style writes: an absent key must not undo an earlier style's.
    const textStyles: Record<string, TextStyleBinding> = {};
    for (const [name, style] of Object.entries(this.bindings.textStyles ?? {})) {
      let color: number | undefined;
      if (style.color != null) {
        try {
          color = new Color(style.color).toNumber();
          // failure-policy: logged; the style keeps the theme's colour.
        } catch {
          this.logMissing(`Invalid colour of text style ${name}: ${style.color}`);
        }
      }
      const styleWord = style.fontStyle == null ? undefined : fontWord(style.fontStyle);
      const fontStyle = styleWord !== undefined && isFontStyle(styleWord) ? styleWord : undefined;
      if (style.fontStyle != null && fontStyle === undefined) {
        this.logMissing(`Invalid font style of text style ${name}: ${style.fontStyle}`);
      }
      const weightWord = style.fontWeight == null ? undefined : fontWord(style.fontWeight);
      const fontWeight =
        weightWord !== undefined && isFontWeight(weightWord) ? weightWord : undefined;
      if (style.fontWeight != null && fontWeight === undefined) {
        this.logMissing(`Invalid font weight of text style ${name}: ${style.fontWeight}`);
      }
      textStyles[name] = {
        ...(fontWeight === undefined ? {} : { fontWeight }),
        ...(fontStyle === undefined ? {} : { fontStyle }),
        ...(color === undefined ? {} : { color }),
        ...(style.alpha == null ? {} : { alpha: style.alpha }),
        ...(style.scale == null ? {} : { scale: style.scale }),
        ...(style.letterSpacing == null ? {} : { letterSpacing: style.letterSpacing }),
      };
    }
    this.dialogue = new DialogueWindow(this.pixi.layers.dialogue, this.world, this.theme, {
      nameColors,
      textStyles,
    });
    this.dialogue.relayout(design);
    this.choice = new ChoiceMenu(this.pixi.layers.choice, this.theme, this.world);
    const beforeAction = options.beforeAction ?? Effect.void;
    // A pick is one answer: `showChoice` resolves with it, and it is not an action too.
    this.actions = Stream.tap(this.ui.actions, () => beforeAction);
    // Skipping leaves no screen effect on: all that is staged or said in skip mode clears them.
    const inMode = <A>(mode: PlayMode, effect: Effect.Effect<A>): Effect.Effect<A> =>
      mode === "skip" ? Effect.andThen(this.vfx.clear, effect) : effect;
    this.stage = (cue, mode) => inMode(mode, this.stageCue(cue, mode));
    this.showLine = (line, mode) =>
      inMode(mode, this.dialogue.show(line, this.defaultSettings, mode));
    this.revealLine = this.dialogue.reveal;
    this.clearLine = this.dialogue.clear;
    this.restore = (stage) => this.restoreStage(stage);
    this.showChoice = (choice, remaining) =>
      Effect.tap(this.choice.show(choice, remaining), () => beforeAction);
    this.hideChoice = this.choice.hide;
    this.showScreen = (screen) => {
      const modal = ["Menu", "Backlog", "SaveLoad", "Settings", "Confirm"].includes(screen._tag);
      const hideDialogue = modal
        ? Effect.void
        : Effect.andThen(
            this.dialogue.clear,
            Effect.sync(() => {
              this.dialogue.setHidden(true);
            }),
          );
      const resolved =
        screen._tag === "Ended" && this.resolveEnded !== undefined
          ? this.resolveEnded(screen)
          : Effect.succeed(screen);
      return Effect.andThen(
        hideDialogue,
        Effect.flatMap(resolved, (next) =>
          next._tag === "Title" && options.titleBackground !== undefined
            ? this.ui.show({ ...next, background: options.titleBackground })
            : this.ui.show(next),
        ),
      );
    };
    this.hideScreen = Effect.andThen(
      this.ui.hide,
      Effect.sync(() => {
        // A closed modal may leave a full screen up: the window stays away under it.
        this.dialogue.setHidden(this.ui.hasFullScreen);
      }),
    );
    this.setUiHidden = (hidden) =>
      Effect.sync(() => {
        this.dialogue.setUiHidden(hidden);
        // It comes back only with a line to read and no full screen over it.
        if (!hidden && this.dialogue.hasLine && !this.ui.hasFullScreen)
          this.dialogue.setHidden(false);
      });
    this.applySettings = (settings) =>
      Effect.sync(() => {
        this.defaultSettings = { ...this.defaultSettings, ...settings };
        this.dialogue.setOpacity(this.defaultSettings.windowOpacity);
      });
    // Over the game, in the view's own pixels: the game's letterbox is room for them.
    this.notices = new Notices(this.theme, this.world, () => {
      const game = this.pixi.layers.stage.parent;
      return {
        width: this.pixi.app.screen.width,
        left: game?.x ?? 0,
        top: game?.y ?? 0,
        scale: game?.scale.x ?? 1,
      };
    });
    this.pixi.app.stage.addChild(this.notices);
    // Added after the application's own listener, which has placed the game by now.
    this.pixi.app.renderer.on("resize", () => this.notices.layout());
    this.notify = (notice) => Effect.sync(() => this.notices.show(noticeText(notice)));
    this.capture = Effect.tryPromise(() => {
      // A notice is no part of the frame a save shows. The frame is drawn before
      // `base64` returns, so the screen never misses one.
      this.notices.visible = false;
      const frame = this.pixi.app.renderer.extract.base64({
        target: this.pixi.app.stage,
        format: "png",
        resolution: Math.min(320 / design.width, 180 / design.height),
      });
      this.notices.visible = true;
      return frame;
    }).pipe(
      // failure-policy: logged; the save gets an empty thumbnail.
      Effect.catch((error) =>
        Effect.sync(() => {
          this.logger("Could not capture the thumbnail", error);
          return "data:image/png;base64,";
        }),
      ),
    );
  }

  private defaultSettings: Settings = {
    locale: "",
    textSpeed: 30,
    windowOpacity: 1,
    autoDelay: 1,
    readColour: true,
    skipMode: "all",
    rollbackDepth: 0,
    volumes: { master: 1, music: 1, sfx: 1, voice: 1 },
  };

  private readonly stageCue = (cue: StageCue, mode: PlayMode): Effect.Effect<void> => {
    const instant = mode === "skip";
    switch (cue._tag) {
      case "Background":
        return this.background.set(cue.bg, cue.transition, instant, cue.duration);
      case "ActorShow":
        return this.upsertActor(cue.actor, cue.action, instant, cue.duration);
      case "ActorExit":
        return this.exitActor(cue.character, cue.action, instant, cue.duration);
      case "Cg":
        return this.cg.show(cue.cg, cue.transition, instant, cue.duration);
      case "Video":
        return cue.video === null
          ? this.video.hide(instant)
          : this.video.show(cue.video, cue.blocking, instant);
      case "Sequence": {
        const file =
          cue.video === undefined ? this.bindings.sequences?.[cue.name]?.video : cue.video;
        const stageVideo = file === undefined ? null : { assetId: file };
        return stageVideo === null
          ? this.video.hide(instant)
          : this.video.show(stageVideo, true, instant);
      }
      case "Camera":
        return this.camera.stage(cue, instant);
      case "Vfx":
        return cue.effect.effect === "custom"
          ? this.logCustomVfx(cue.effect.name ?? "")
          : this.vfx.play(cue.effect, cue.duration, instant);
    }
  };

  private readonly upsertActor = (
    actor: Stage["actors"][number],
    action: EffectSpec | undefined,
    instant: boolean,
    duration?: number,
  ): Effect.Effect<void> => {
    const current = this.actors.get(actor.character);
    // No author action: the actor arrives (or changes) with the player's default motion.
    // `cut` and `none` are authored and stay instant.
    const authored = action !== undefined;
    if (current === undefined) {
      const created = new ActorSprite(
        this.pixi.layers.actors,
        actor,
        this.world,
        this.bindings,
        this.assets,
        this.pixi.design,
        this.theme,
        (message) => this.logMissing(message),
      );
      this.actors.set(actor.character, created);
      // An authored `fadeIn` starts from nothing; without this the actor was already opaque and it did nothing.
      if (!instant && action?.effect === "fadeIn") created.target.alpha = 0;
      if (!instant && !authored) created.arrive();
      return created.play(action, instant, duration);
    }
    current.updateTexture(actor, !instant && action?.effect !== "cut" && action?.effect !== "none");
    return current.play(action, instant, duration);
  };

  private readonly exitActor = (
    character: string,
    action: EffectSpec | undefined,
    instant: boolean,
    duration?: number,
  ): Effect.Effect<void> => {
    const actor = this.actors.get(character);
    if (actor === undefined) return Effect.void;
    this.actors.delete(character);
    if (!instant && action === undefined) {
      actor.depart();
      return Effect.void;
    }
    // Removed also when a skip interrupts the action: nothing else knows this actor any more.
    return actor
      .play(action, instant, duration)
      .pipe(Effect.ensuring(Effect.sync(() => actor.destroy())));
  };

  /**
   * Rebuild the whole stage (load, rollback, start). The old scene fades to
   * black under a curtain, the new one is built behind it, and the curtain
   * lifts. A stage that is still empty has nothing to fade out: it fades in.
   */
  private readonly restoreStage = (stage: Stage): Effect.Effect<void> => {
    const layers = this.pixi.layers;
    const empty = [layers.background, layers.actors, layers.cg, layers.video].every(
      (layer) => layer.children.length === 0,
    );
    const rebuild = Effect.andThen(
      this.world.cancel(layers.background),
      this.world.cancel(layers.cg),
    ).pipe(
      Effect.andThen(
        Effect.sync(() => {
          clearContainer(layers.background);
          clearContainer(layers.cg);
          clearContainer(layers.video);
          clearContainer(layers.actors);
          this.actors.clear();
        }),
      ),
      Effect.flatMap(() => this.camera.restore),
      Effect.flatMap(() => this.background.set(stage.bg, undefined, true)),
      Effect.flatMap(() =>
        Effect.forEach(stage.actors, (actor) => this.upsertActor(actor, undefined, true), {
          discard: true,
        }),
      ),
      Effect.flatMap(() => this.cg.show(stage.cg, undefined, true)),
      Effect.flatMap(() => this.video.show(stage.video, false, true)),
    );
    // A rebuilt stage starts clean; the colour effects would show over the curtain.
    return Effect.andThen(
      this.vfx.clear,
      Effect.suspend(() => {
        const curtain = this.curtainOver();
        const motion = sceneMotion();
        const covered: Effect.Effect<void> = empty
          ? Effect.sync(() => {
              curtain.alpha = 1;
            })
          : Effect.suspend(() => {
              this.world.cancelNow(curtain);
              curtain.alpha = 0;
              curtain.visible = true;
              return this.world.run(
                curtain,
                appear(curtain, { duration: motion.exit, restY: 0, resume: true }),
              );
            });
        return covered.pipe(
          Effect.andThen(rebuild),
          Effect.andThen(
            Effect.sync(() => {
              launch(
                this.world,
                curtain,
                vanish(curtain, {
                  duration: motion.enter,
                  restY: 0,
                  onGone: () => {
                    curtain.visible = false;
                    curtain.alpha = 1;
                  },
                }),
              );
            }),
          ),
        );
      }),
    );
  };

  /** The curtain, placed above the scene layers and below the dialogue window. */
  private readonly curtainOver = (): Graphics => {
    const curtain = this.curtain;
    if (curtain.parent === null) {
      const { width, height } = this.pixi.design;
      curtain.label = "Curtain";
      curtain.rect(0, 0, width, height).fill(0x000000);
      curtain.eventMode = "none";
      const root = this.pixi.layers.stage.parent;
      root?.addChildAt(curtain, root.getChildIndex(this.pixi.layers.stage) + 1);
    }
    curtain.visible = true;
    return curtain;
  };

  /** Offer a key to the open choice menu; false while no menu takes answers. */
  readonly handleChoiceKey = (key: string): boolean => this.choice.handleKey(key);

  private readonly logMissing = (message: string): void => {
    if (this.missing.has(message)) return;
    this.missing.add(message);
    this.logger(message);
  };

  /**
   * A custom vfx (spec 0.41.0 §7.7) has no catalogue effect here: the Pixi
   * presenter plays nothing and logs each name once at debug level.
   */
  private readonly logCustomVfx = (name: string): Effect.Effect<void> =>
    Effect.sync(() => {
      if (this.customVfx.has(name)) return;
      this.customVfx.add(name);
      this.debug(`Custom vfx "${name}" has no Pixi effect; nothing is played`);
    });
}

export const presenterLayer = (bindings: Bindings, theme: Theme, assets: TextureAssets) =>
  PixiPresenter.layer(bindings, theme, assets);
