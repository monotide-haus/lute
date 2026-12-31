import { Deferred, Effect, Stream } from "effect";
import { Container, Graphics, Text, TextStyle } from "pixi.js";
import { takePointer } from "../input/map.js";
import type { ChoiceView } from "@lute-lang/player";
import type { Theme, WorldShape } from "../engine/types.js";
import { appear, launch, vanish } from "../engine/presence.js";
import { uiMotion } from "../motion.js";

/** A menu option with the runtime's visibility verdict and authored display text. */
export interface ChoiceOption {
  readonly id: string;
  readonly verdict: string;
  readonly text?: string;
  readonly once?: boolean;
  readonly exit?: boolean;
}

type ChoiceInput = ChoiceView;

/** Whether a runtime verdict leaves an option selectable. */
export const isChoiceEnabled = (verdict: string): boolean => verdict === "open";

/** Immutable keyboard/pointer navigation state. */
export interface ChoiceNavigationState {
  readonly ids: ReadonlyArray<string>;
  readonly enabled: ReadonlyArray<boolean>;
  readonly focused: number;
}

/** Creates navigation state, selecting the first enabled option. */
export const choiceNavigation = (options: ReadonlyArray<ChoiceOption>): ChoiceNavigationState => {
  const enabled = options.map((option) => isChoiceEnabled(option.verdict));
  const first = enabled.findIndex(Boolean);
  return { ids: options.map((option) => option.id), enabled, focused: first < 0 ? -1 : first };
};

/** Applies a navigation key or a one-based digit to a menu state. */
export const navigateChoice = (
  state: ChoiceNavigationState,
  key: "up" | "down" | "enter" | string,
): ChoiceNavigationState | string | undefined => {
  if (key === "enter")
    return state.focused >= 0 && state.enabled[state.focused] === true
      ? state.ids[state.focused]
      : undefined;
  if (/^[1-9]$/u.test(key)) {
    const index = Number(key) - 1;
    return state.enabled[index] === true ? state.ids[index] : undefined;
  }
  if (state.focused < 0 || (key !== "up" && key !== "down")) return state;
  const direction = key === "up" ? -1 : 1;
  let index = state.focused;
  for (let count = 0; count < state.ids.length; count += 1) {
    index = (index + direction + state.ids.length) % state.ids.length;
    if (state.enabled[index] === true) return { ...state, focused: index };
  }
  return state;
};

interface RenderedOption {
  readonly option: ChoiceOption;
  readonly button: Graphics;
  readonly label: Text;
}

const hasLabel = (option: ChoiceOption): option is ChoiceOption & { readonly text: string } =>
  typeof option.text === "string";

/** The choice menu's left edge, in design pixels. */
export const CHOICE_MENU_LEFT = 300;

/** A vertical, keyboard and pointer accessible choice menu. */
export class ChoiceMenu {
  readonly target: Container;
  private readonly theme: Theme;
  private readonly world: WorldShape;
  private readonly panel: Graphics;
  private readonly prompt: Text;
  private readonly optionsLayer: Container;
  private readonly countdown: Graphics;
  private readonly rendered: RenderedOption[] = [];
  private navigation: ChoiceNavigationState = { ids: [], enabled: [], focused: -1 };
  private deferred: Deferred.Deferred<string> | undefined;
  private resolveChoice: ((id: string) => void) | undefined;
  private maxRemaining = 0;
  private remainingValue = 0;
  private pulsePhase = 0;
  private leaving = false;

  constructor(parent: Container, theme: Theme, world: WorldShape) {
    this.theme = theme;
    this.world = world;
    this.target = new Container();
    this.target.label = "ChoiceMenu";
    this.panel = new Graphics();
    this.prompt = new Text({
      text: "",
      style: new TextStyle({
        fontFamily: theme.font,
        fontSize: 24,
        fill: theme.text,
        wordWrap: true,
        wordWrapWidth: 632,
      }),
    });
    this.optionsLayer = new Container();
    this.countdown = new Graphics();
    this.target.addChild(this.panel, this.prompt, this.optionsLayer, this.countdown);
    parent.addChild(this.target);
    this.target.position.set(CHOICE_MENU_LEFT, 0);
    this.target.eventMode = "static";
    this.target.on("pointerdown", takePointer);
    this.target.on("pointerup", takePointer);
    this.target.visible = false;
  }

  /** Shows a menu and resolves with the selected option id. */
  show = (choice: ChoiceInput, remaining: Stream.Stream<number>): Effect.Effect<string> =>
    this.reset.pipe(
      Effect.andThen(
        Effect.sync(() => {
          this.target.visible = true;
          this.target.eventMode = "static";
          this.enter();
          const options: ChoiceOption[] = choice.options
            .filter((option) => option.verdict !== "spent")
            .map((option) => ({
              ...option,
              text: "text" in option && typeof option.text === "string" ? option.text : option.id,
            }));
          this.navigation = choiceNavigation(options);
          this.prompt.text = choice.prompt ?? "";
          this.renderOptions(options);
        }),
      ),
      Effect.andThen(Deferred.make<string>()),
      Effect.flatMap((deferred) =>
        Effect.suspend(() => {
          this.deferred = deferred;
          this.resolveChoice = (id: string): void => {
            if (this.deferred === deferred) Deferred.doneUnsafe(deferred, Effect.succeed(id));
          };
          return Stream.runForEach(remaining, (seconds) =>
            Effect.sync(() => {
              if (this.maxRemaining === 0) this.maxRemaining = Math.max(0, seconds);
              this.remainingValue = Math.max(0, seconds);
              this.drawCountdown();
            }),
          ).pipe(Effect.forkScoped, Effect.andThen(Deferred.await(deferred)));
        }),
      ),
      Effect.scoped,
      Effect.ensuring(this.hide),
    );

  /** The menu arrives: it fades in and rises a little. */
  private enter = (): void => {
    const motion = uiMotion();
    launch(
      this.world,
      this.target,
      appear(this.target, { duration: motion.enter, slide: motion.slide, restY: 0 }),
    );
  };

  /** Back to the empty, hidden state at once (before the next menu is built). */
  private readonly reset: Effect.Effect<void> = Effect.sync(() => {
    this.world.cancelNow(this.target);
    this.empty();
  });

  /**
   * The empty, hidden state itself. Kept apart from `reset` because the exit
   * runs this from inside the world's frame step, which must not be asked to
   * cancel behaviours while it is stepping them.
   */
  private readonly empty = (): void => {
    this.leaving = false;
    this.target.visible = false;
    this.target.alpha = 1;
    this.target.y = 0;
    this.resolveChoice = undefined;
    this.deferred = undefined;
    this.maxRemaining = 0;
    this.remainingValue = 0;
    for (const item of this.rendered) {
      item.button.removeFromParent();
      item.button.visible = false;
      item.label.removeFromParent();
      item.label.visible = false;
    }
    this.rendered.length = 0;
    this.optionsLayer.removeChildren();
  };

  /**
   * Closes the menu: it stops taking answers at once, fades out and sinks a
   * little, and is emptied and hidden when it has left.
   */
  readonly hide: Effect.Effect<void> = Effect.sync(() => {
    this.resolveChoice = undefined;
    this.deferred = undefined;
    if (!this.target.visible || this.leaving) return;
    this.leaving = true;
    this.target.eventMode = "none";
    this.world.cancelNow(this.target);
    const motion = uiMotion();
    launch(
      this.world,
      this.target,
      vanish(this.target, {
        duration: motion.exit,
        slide: motion.slide,
        restY: 0,
        onGone: this.empty,
      }),
    );
  });

  /** Updates the countdown from a test or host without consuming a stream. */
  readonly setRemaining = (seconds: number): void => {
    if (this.maxRemaining === 0) this.maxRemaining = Math.max(0, seconds);
    this.remainingValue = Math.max(0, seconds);
    this.drawCountdown();
  };

  /** Advances the countdown pulse by seconds; called by a ticker if desired. */
  readonly tick = (dt: number): void => {
    this.pulsePhase += Math.max(0, dt);
    if (this.remainingValue < 3) this.drawCountdown();
  };

  /**
   * Act on a key: `ArrowUp` and `ArrowDown` move between the open options,
   * `Enter` takes the focused one, a digit takes the option it names. False for
   * any other key, and while no menu takes answers.
   */
  readonly handleKey = (key: string): boolean => {
    if (!this.target.visible || this.leaving) return false;
    const command =
      key === "ArrowUp"
        ? "up"
        : key === "ArrowDown"
          ? "down"
          : key === "Enter"
            ? "enter"
            : /^[1-9]$/u.test(key)
              ? key
              : undefined;
    if (command === undefined) return false;
    const result = navigateChoice(this.navigation, command);
    if (typeof result === "string") this.resolveChoice?.(result);
    else if (result !== undefined) {
      this.navigation = result;
      this.updateFocus();
    }
    return true;
  };

  private renderOptions = (options: ReadonlyArray<ChoiceOption>): void => {
    const width = 680;
    this.panel
      .clear()
      .roundRect(0, 0, width, 460, 12)
      .fill({ color: this.theme.panel, alpha: this.theme.panelAlpha });
    this.prompt.x = 24;
    this.prompt.y = 20;
    options.forEach((option, index) => {
      const button = new Graphics();
      const label = new Text({
        text: hasLabel(option) ? option.text : option.id,
        style: new TextStyle({ fontFamily: this.theme.font, fontSize: 22, fill: this.theme.text }),
      });
      button.y = 70 + index * 48;
      button.roundRect(20, 0, width - 40, 38, 6).fill({
        color: this.theme.accent,
        alpha: this.navigation.enabled[index] === true ? 0.35 : 0.25,
      });
      label.x = 32;
      label.y = button.y + 6;
      // The caption lies over its button: a click on it is the button's.
      label.eventMode = "none";
      button.eventMode = this.navigation.enabled[index] === true ? "static" : "none";
      button.on("pointertap", (event) => {
        if (event.button === 0 && this.navigation.enabled[index] === true)
          this.resolveChoice?.(option.id);
      });
      this.optionsLayer.addChild(button, label);
      this.rendered.push({ option, button, label });
    });
    this.updateFocus();
    this.drawCountdown();
  };

  private updateFocus = (): void => {
    for (const [index, item] of this.rendered.entries()) {
      const active = index === this.navigation.focused;
      item.button.alpha = active ? 1 : 0.8;
    }
  };

  private drawCountdown = (): void => {
    const ratio = this.maxRemaining <= 0 ? 0 : Math.min(1, this.remainingValue / this.maxRemaining);
    const pulse = this.remainingValue < 3 ? 0.7 + Math.sin(this.pulsePhase * 8) * 0.3 : 1;
    this.countdown.alpha = pulse;
    this.countdown
      .clear()
      .rect(20, 450, 640 * ratio, 6)
      .fill({ color: this.theme.accent, alpha: pulse });
  };
}
