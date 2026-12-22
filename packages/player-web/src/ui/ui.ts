import { Context, Effect, Layer, Queue, Stream } from "effect";
import { Container, Graphics, Texture } from "pixi.js";
import { Button } from "./widgets/index.js";
import type { PlayerAction, ScreenModel } from "@lute-lang/player";
import type { WorldShape, Theme } from "../engine/types.js";
import { tween } from "../engine/behaviours.js";
import { quadOut } from "../engine/easing.js";
import { appear, launch, vanish } from "../engine/presence.js";
import { uiMotion } from "../motion.js";
import { BacklogScreen, HudScreen } from "./screens/backlog.js";
import {
  ConfirmScreen,
  EndedScreen,
  HaltedScreen,
  IdleScreen,
  LoadingScreen,
  MenuScreen,
  TitleScreen,
  ScreenView,
  type EmitAction,
} from "./screens/common.js";
import { SaveLoadScreen } from "./screens/save-load.js";
import { SettingsScreen } from "./screens/settings.js";

/** UI renderer service contract. */
export interface UiShape {
  readonly show: (screen: ScreenModel) => Effect.Effect<void>;
  readonly hide: Effect.Effect<void>;
  readonly actions: Stream.Stream<PlayerAction>;
  readonly setTheme: (theme: Theme) => void;
}

/** UI context service key. */
export const UiTag = Context.Service<UiShape>("Lute.Web.Ui");

/** Design-space screens, overlays and HUD; the application owns viewport scaling. */
export class Ui implements UiShape {
  readonly actions: Stream.Stream<PlayerAction>;
  private readonly root: Container;
  private theme: Theme;
  private readonly textureFor: ((file: string) => Texture | undefined) | undefined;
  private current: ScreenView | undefined;
  /** The save/load screen last shown: its page outlives a confirm dialog over it. */
  private saveLoad: SaveLoadScreen | undefined;
  private base: ScreenView | undefined;
  private overlay: Container | undefined;
  /** The modal panel inside `overlay` (a modal replaced by another swaps only this). */
  private overlayPanel: ScreenView | undefined;
  private hud: HudScreen | undefined;
  private hudShown = false;
  private readonly world: WorldShape | undefined;
  private hudState = "";
  private design = { width: 1280, height: 720 };
  private titleName: string | undefined;
  private push: (action: PlayerAction) => void = () => {};

  /**
   * `world` steps the screens' enter and exit motion (durations: `../motion.ts`).
   * A standalone Ui without one changes at once.
   */
  constructor(
    root: Container,
    theme: Theme,
    world?: WorldShape,
    textureFor?: (file: string) => Texture | undefined,
  ) {
    this.root = root;
    this.world = world;
    this.theme = theme;
    this.textureFor = textureFor;
    this.actions = Stream.callback<PlayerAction>((queue) =>
      Effect.sync(() => {
        this.push = (action) => {
          Queue.offerUnsafe(queue, action);
        };
      }),
    );
  }

  /**
   * Replace a screen or the topmost modal. What was shown fades out where it
   * stands while the new screen arrives; a modal opened over a modal keeps
   * the dim and swaps only its panel.
   */
  show(screen: ScreenModel): Effect.Effect<void> {
    return Effect.sync(() => {
      const modal = ["Menu", "Backlog", "SaveLoad", "Settings", "Confirm"].includes(screen._tag);
      const next = this.build(screen);
      // A confirm dialog returns to the screen under it; any other screen closes it.
      if (next instanceof SaveLoadScreen) this.saveLoad = next;
      else if (screen._tag !== "Confirm") this.saveLoad = undefined;
      if (modal) {
        next.layout(this.design, false);
        const existing = this.overlay;
        const previousPanel = this.overlayPanel;
        if (existing !== undefined && previousPanel !== undefined) {
          existing.addChild(next);
          this.arrive(next, true);
          this.leave(previousPanel, true);
        } else {
          const overlay = new Container();
          const dim = new Graphics()
            .rect(0, 0, this.design.width, this.design.height)
            .fill({ color: 0x000000, alpha: 0.6 });
          dim.eventMode = "static";
          overlay.eventMode = "static";
          overlay.on("pointerdown", (event) => {
            if ("preventDefault" in event.nativeEvent) event.nativeEvent.preventDefault();
            if ("stopImmediatePropagation" in event.nativeEvent)
              event.nativeEvent.stopImmediatePropagation();
            event.stopPropagation();
          });
          overlay.on("pointerup", (event) => {
            if ("preventDefault" in event.nativeEvent) event.nativeEvent.preventDefault();
            if ("stopImmediatePropagation" in event.nativeEvent)
              event.nativeEvent.stopImmediatePropagation();
            event.stopPropagation();
            if (event.button === 2) this.push({ type: "close" });
          });
          overlay.addChild(dim, next);
          this.root.addChild(overlay);
          this.overlay = overlay;
          this.arrive(overlay, false);
          this.slideIn(next);
        }
        this.overlayPanel = next;
      } else {
        if (this.overlay) {
          this.leave(this.overlay, false);
          this.overlay = undefined;
          this.overlayPanel = undefined;
        }
        if (this.base) this.leave(this.base, false);
        next.layout(this.design, true);
        this.root.addChild(next);
        this.arrive(next, false);
        this.base = next;
      }
      this.current = next;
      this.syncHud(!this.current);
    });
  }

  /** Close a modal back to its base screen, or remove the full screen for gameplay. */
  readonly hide: Effect.Effect<void> = Effect.sync(() => {
    this.saveLoad = undefined;
    if (this.overlay) {
      this.leave(this.overlay, false);
      this.overlay = undefined;
      this.overlayPanel = undefined;
      this.current = this.base;
    } else {
      if (this.base) this.leave(this.base, false);
      this.base = undefined;
      this.current = undefined;
    }
    this.syncHud(!this.current);
  });

  /** Replace theme for future screens. */
  setTheme(theme: Theme): void {
    this.theme = theme;
  }

  /** Configure the game's design coordinates and the bound title heading (`ui.title.text`; none when absent). */
  setDesign(design: { readonly width: number; readonly height: number }, title?: string): void {
    this.design = { width: Math.max(1, design.width), height: Math.max(1, design.height) };
    this.titleName = title;
  }

  /** Standalone viewport layout; mounted UI inherits the application's letterbox. */
  resize(viewWidth: number, viewHeight: number): void {
    const scale = Math.min(viewWidth / this.design.width, viewHeight / this.design.height);
    this.root.scale.set(Math.max(0, scale));
    this.root.position.set(
      (viewWidth - this.design.width * scale) / 2,
      (viewHeight - this.design.height * scale) / 2,
    );
  }

  /** Render the quick menu independently from modal screen ownership. */
  showHud(state: {
    readonly auto: boolean;
    readonly skip: boolean;
    readonly hidden?: boolean;
  }): void {
    const previous = this.hud;
    const hud = new HudScreen(this.theme, this.push, state);
    hud.position.set(
      Math.max(16, this.design.width - HudScreen.totalWidth - 20),
      this.design.height - 32,
    );
    // A rebuilt bar (a label changed) takes over exactly what the old one was doing on screen.
    hud.visible = previous?.visible ?? false;
    hud.alpha = previous?.alpha ?? 1;
    if (previous) {
      if (this.world) Effect.runSync(this.world.cancel(previous));
      previous.removeFromParent();
      previous.visible = false;
    }
    this.hud = hud;
    this.root.addChild(hud);
    this.syncHud(this.hudShown || previous === undefined);
  }

  /** Synchronize gameplay chrome without rebuilding controls on every frame. */
  setPlaying(
    playing: boolean,
    state: { readonly auto: boolean; readonly skip: boolean; readonly hidden?: boolean },
  ): void {
    if (playing && this.base) {
      this.leave(this.base, false);
      if (this.current === this.base) this.current = undefined;
      this.base = undefined;
    }
    const key = `${state.auto}:${state.skip}:${state.hidden}`;
    if (playing && key !== this.hudState) {
      this.showHud(state);
      this.hudState = key;
    }
    this.syncHud(playing && !state.hidden && !this.current);
  }

  /** The bar fades in when it is meant to show and out when it is not. */
  private syncHud(show: boolean): void {
    this.hudShown = show;
    const hud = this.hud;
    if (hud === undefined) return;
    if (this.world === undefined) {
      hud.visible = show;
      hud.alpha = 1;
      return;
    }
    if (show) {
      if (hud.visible && hud.alpha >= 1) return;
      Effect.runSync(this.world.cancel(hud));
      const resuming = hud.visible && hud.alpha > 0;
      hud.visible = true;
      launch(
        this.world,
        hud,
        appear(hud, { duration: uiMotion().enter, restY: hud.y, resume: resuming }),
      );
      return;
    }
    if (!hud.visible) return;
    Effect.runSync(this.world.cancel(hud));
    launch(
      this.world,
      hud,
      vanish(hud, {
        duration: uiMotion().exit,
        restY: hud.y,
        onGone: () => {
          if (this.hudShown) return;
          hud.visible = false;
          hud.alpha = 1;
        },
      }),
    );
  }

  /** Whether a screen, rather than the story, owns keyboard focus. */
  get hasScreen(): boolean {
    return this.current !== undefined;
  }
  /** Activate a screen button at viewport CSS coordinates before gameplay input. */
  pointerAction(clientX: number, clientY: number): boolean {
    if (!this.current) return false;
    const visit = (node: Container): boolean => {
      const bounds = node.getBounds();
      if (
        node instanceof Button &&
        node.isEnabled &&
        clientX >= bounds.x &&
        clientX <= bounds.x + bounds.width &&
        clientY >= bounds.y &&
        clientY <= bounds.y + bounds.height
      ) {
        node.activate();
        return true;
      }
      return node.children.some((child) => child instanceof Container && visit(child));
    };
    return visit(this.current);
  }

  /** Route modal closing and focus keys before gameplay input. */
  handleKey(key: string): boolean {
    if (this.overlay && key === "Escape") {
      this.push({ type: "close" });
      return true;
    }
    return this.current?.handleKey(key) ?? false;
  }

  /** A screen (or the dim and panel of a modal) fades in, rising a little when `slide`. */
  private arrive(node: Container, slide: boolean): void {
    if (this.world === undefined) return;
    const motion = uiMotion();
    launch(
      this.world,
      node,
      appear(node, { duration: motion.enter, slide: slide ? motion.slide : 0, restY: node.y }),
    );
  }

  /** A modal panel rises into place over the already fading dim. */
  private slideIn(node: Container): void {
    if (this.world === undefined) return;
    const motion = uiMotion();
    if (motion.slide === 0) return;
    const restY = node.y;
    node.y = restY + motion.slide;
    launch(this.world, node, tween(node, { y: node.y }, { y: restY }, motion.enter, quadOut));
  }

  /** Detach a screen: it stops taking input at once, fades out where it stands, and is removed when gone. */
  private leave(node: Container, slide: boolean): void {
    const remove = (): void => {
      node.removeFromParent();
      node.visible = false;
    };
    if (this.world === undefined) return remove();
    node.eventMode = "none";
    node.interactiveChildren = false;
    const motion = uiMotion();
    launch(
      this.world,
      node,
      vanish(node, {
        duration: motion.exit,
        slide: slide ? motion.slide : 0,
        restY: node.y,
        onGone: remove,
      }),
    );
  }

  private build(screen: ScreenModel): ScreenView {
    const emit: EmitAction = (action) => this.push(action);
    switch (screen._tag) {
      case "Title":
        return new TitleScreen(screen, this.theme, emit, this.titleName, this.textureFor);
      case "Backlog":
        return new BacklogScreen(screen, this.theme, emit);
      case "SaveLoad":
        return new SaveLoadScreen(
          screen,
          this.theme,
          emit,
          this.saveLoad?.mode === screen.mode ? this.saveLoad.page : 0,
        );
      case "Settings":
        return new SettingsScreen(screen, this.theme, emit);
      case "Confirm":
        return new ConfirmScreen(screen, this.theme, emit);
      case "Loading":
        return new LoadingScreen(screen, this.theme, emit);
      case "Halted":
        return new HaltedScreen(screen, this.theme, emit);
      case "Idle":
        return new IdleScreen(screen, this.theme, emit);
      case "Menu":
        return new MenuScreen(this.theme, emit);
      case "Ended":
        return new EndedScreen(screen, this.theme, emit, this.textureFor);
    }
  }
}

/** Construct a renderer service on an existing design-space root. */
export function uiLayer(root: Container, theme: Theme, world?: WorldShape): Layer.Layer<UiShape> {
  return Layer.succeed(UiTag, new Ui(root, theme, world));
}
