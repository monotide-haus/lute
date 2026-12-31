import { Effect } from "effect";
import { Container, Graphics, Text, TextStyle } from "pixi.js";
import type { LineView, PlayMode, Settings } from "@lute-lang/player";
import type { Behaviour, Theme, WorldShape } from "../engine/types.js";
import { appear, launch, vanish } from "../engine/presence.js";
import { swapMotion, uiMotion } from "../motion.js";
import { buildRevealTimeline, type RevealTimeline } from "./segments.js";
import { layoutStyledRuns, type TextStyleBindings } from "./richText.js";

/** Design-space dimensions used to place the dialogue window. */
export interface DialogueDesign {
  readonly width: number;
  readonly height: number;
}

/** Optional visual configuration for the dialogue entity. */
export interface DialogueWindowOptions {
  readonly nameColors?: Readonly<Record<string, number>>;
  readonly textStyles?: TextStyleBindings;
  readonly boxWidth?: number;
  readonly boxHeight?: number;
  readonly fontSize?: number;
}

/** Width of the line box, in design pixels: where a line wraps. */
const TEXT_WIDTH = 1110;

const textStyle = (font: string, fill: number, size: number, italic = false): TextStyle =>
  new TextStyle({
    fontFamily: font,
    fontSize: size,
    fill,
    fontStyle: italic ? "italic" : "normal",
  });

const rolePrefix = (role: string): string => (role === "os" ? "(" : "");
const roleSuffix = (role: string): string => (role === "os" ? ")" : "");

/** A Pixi dialogue panel with a world-owned typewriter behaviour. */
export class DialogueWindow {
  readonly target: Container;
  private readonly panel: Graphics;
  private readonly namePlate: Container;
  private readonly nameText: Text;
  private readonly textArea: Container;
  private readonly indicator: Text;
  private readonly world: WorldShape;
  private readonly theme: Theme;
  private readonly options: DialogueWindowOptions;
  private readonly graphemeTexts: Text[] = [];
  private timeline: RevealTimeline = { graphemes: [], pauses: [], duration: 0, locale: "" };
  private currentLine: LineView | undefined;
  private revealed = false;
  private panelOpacity = 1;
  /** Whether the window is meant to be showing (it keeps showing while it leaves). */
  private shown = false;
  /** The reader's Hide: while it holds, no line brings the window back. */
  private uiHidden = false;
  private plateY = 0;
  private indicatorY = 0;

  constructor(
    parent: Container,
    world: WorldShape,
    theme: Theme,
    options: DialogueWindowOptions = {},
  ) {
    this.world = world;
    this.theme = theme;
    this.options = options;
    this.target = new Container();
    this.target.label = "DialogueWindow";
    this.panel = new Graphics();
    this.namePlate = new Container();
    const plate = new Graphics();
    this.nameText = new Text({
      text: "",
      style: textStyle(theme.font, theme.text, options.fontSize ?? 24),
    });
    this.textArea = new Container();
    this.indicator = new Text({ text: "▼", style: textStyle(theme.font, theme.accent, 18) });
    this.indicator.visible = false;
    this.namePlate.visible = false;
    this.namePlate.addChild(plate, this.nameText);
    this.target.addChild(this.panel, this.namePlate, this.textArea, this.indicator);
    parent.addChild(this.target);
    this.target.visible = false;
    this.relayout({ width: 1280, height: 720 });
  }

  /** Shows a line and completes when its reveal behaviour ends. */
  show = (line: LineView, settings: Settings, mode: PlayMode): Effect.Effect<void> => {
    const animate = mode !== "skip";
    return this.world.cancel(this.textArea).pipe(
      Effect.andThen(
        Effect.suspend(() => {
          this.present(true, animate);
          this.currentLine = line;
          this.timeline = buildRevealTimeline(line.segments, settings.textSpeed, settings.locale);
          this.revealed = mode === "skip" || this.timeline.duration === 0;
          this.hideIndicator(animate);
          const role = line.role;
          const displayName = `${rolePrefix(role)}${line.speakerName}${roleSuffix(role)}`;
          const previousName = this.namePlate.visible ? this.nameText.text : "";
          if (animate && previousName !== "" && previousName !== displayName)
            this.retireName(previousName);
          this.setPlate(line.speakerName.length > 0, animate);
          this.nameText.text = displayName;
          this.nameText.style = textStyle(
            this.theme.font,
            this.options.nameColors?.[line.speaker] ?? this.theme.accent,
            this.options.fontSize ?? 24,
            role === "mono" || role === "vo",
          );
          if (
            animate &&
            previousName !== "" &&
            previousName !== displayName &&
            line.speakerName.length > 0
          ) {
            launch(
              this.world,
              this.nameText,
              appear(this.nameText, { duration: swapMotion().enter, restY: 5 }),
            );
          }
          this.retireText(animate);
          this.buildTextChildren(
            line.read && settings.readColour ? this.theme.readText : this.theme.text,
          );
          this.setOpacity(settings.windowOpacity);
          const behaviour = this.typewriterBehaviour();
          if (this.revealed) behaviour.finish();
          return this.world.run(this.textArea, behaviour);
        }),
      ),
      Effect.andThen(Effect.sync(() => this.showIndicator(animate))),
    );
  };

  /** Finishes the current typewriter and makes the complete line visible. */
  get reveal(): Effect.Effect<void> {
    return Effect.andThen(
      this.world.finishAll(this.textArea),
      Effect.sync(() => {
        this.revealed = true;
        if (this.currentLine !== undefined) this.showIndicator(true);
      }),
    );
  }

  /** Removes line content and cancels behaviours attached to the window. */
  get clear(): Effect.Effect<void> {
    return Effect.andThen(
      this.world.cancel(this.textArea),
      Effect.sync(() => {
        // Keep the dialogue chrome present between staged lines; full screens and
        // the explicit Hide action control visibility separately.
        this.present(true, true);
        this.currentLine = undefined;
        this.timeline = { graphemes: [], pauses: [], duration: 0, locale: "" };
        this.retireText(true);
        this.hideIndicator(true);
        this.setPlate(false, true);
      }),
    );
  }

  /** Whether there is a line to read: one is shown and not yet cleared. */
  get hasLine(): boolean {
    return this.currentLine !== undefined;
  }

  /** Changes panel opacity without changing the user's configured setting. */
  setOpacity = (alpha: number): void => {
    this.panelOpacity = Math.min(1, Math.max(0, alpha));
    this.panel.alpha = this.panelOpacity;
  };

  /** Hides or shows the complete dialogue entity. */
  setHidden = (hidden: boolean): void => {
    this.present(!hidden, true);
  };

  /** Hide the UI, or lift that. While hidden, lines come and go unseen; lifting it shows nothing by itself. */
  setUiHidden = (hidden: boolean): void => {
    this.uiHidden = hidden;
    if (hidden) this.present(false, true);
  };

  /** Repositions and resizes the panel for a new design resolution. */
  relayout = (design: DialogueDesign): void => {
    const width = this.options.boxWidth ?? Math.min(1180, design.width - 100);
    const height = this.options.boxHeight ?? 190;
    const x = (design.width - width) / 2;
    const y = design.height - height - 30;
    this.panel
      .clear()
      .roundRect(x, y, width, height, 18)
      .fill({ color: this.theme.panel, alpha: this.panelOpacity * this.theme.panelAlpha });
    const plate = this.namePlate.children[0];
    if (!(plate instanceof Graphics)) throw new Error("dialogue name plate background is missing");
    plate.clear().roundRect(0, 0, 190, 38, 10).fill({ color: this.theme.panel, alpha: 0.92 });
    this.namePlate.x = x + 26;
    this.plateY = y - 40;
    this.namePlate.y = this.plateY;
    this.nameText.x = 14;
    this.nameText.y = 5;
    this.textArea.x = x + 28;
    this.textArea.y = y + 52;
    this.indicator.x = x + width - 42;
    this.indicatorY = y + height - 36;
    this.indicator.y = this.indicatorY;
  };

  /**
   * The whole window arrives (fading and sliding up a little) or leaves. A
   * window that is already showing stays as it is; one that is leaving turns
   * round from where it is.
   */
  private present = (show: boolean, animate: boolean): void => {
    if (show) {
      if (this.uiHidden) return;
      const wasShown = this.shown;
      this.shown = true;
      if (wasShown && this.target.visible && this.target.alpha >= 1) return;
      this.world.cancelNow(this.target);
      const resuming = this.target.visible && this.target.alpha > 0;
      this.target.visible = true;
      if (!animate) {
        this.target.alpha = 1;
        this.target.y = 0;
        return;
      }
      const motion = uiMotion();
      launch(
        this.world,
        this.target,
        appear(this.target, {
          duration: motion.enter,
          slide: motion.slide,
          restY: 0,
          resume: resuming,
        }),
      );
      return;
    }
    this.shown = false;
    if (!this.target.visible) return;
    this.world.cancelNow(this.target);
    const gone = (): void => {
      if (this.shown) return;
      this.target.visible = false;
      this.target.alpha = 1;
      this.target.y = 0;
    };
    if (!animate) return gone();
    const motion = uiMotion();
    launch(
      this.world,
      this.target,
      vanish(this.target, { duration: motion.exit, slide: motion.slide, restY: 0, onGone: gone }),
    );
  };

  /** The speaker's name plate arrives or leaves; the name it shows stays until it has left. */
  private setPlate = (show: boolean, animate: boolean): void => {
    if (show) {
      if (this.namePlate.visible && this.namePlate.alpha >= 1) return;
      this.world.cancelNow(this.namePlate);
      const resuming = this.namePlate.visible && this.namePlate.alpha > 0;
      this.namePlate.visible = true;
      if (!animate) {
        this.namePlate.alpha = 1;
        this.namePlate.y = this.plateY;
        return;
      }
      const motion = uiMotion();
      launch(
        this.world,
        this.namePlate,
        appear(this.namePlate, {
          duration: motion.enter,
          slide: motion.slide / 2,
          restY: this.plateY,
          resume: resuming,
        }),
      );
      return;
    }
    if (!this.namePlate.visible) return;
    this.world.cancelNow(this.namePlate);
    // What leaves is a copy: the plate itself is already gone, so nothing
    // reading the window sees a speaker who no longer speaks.
    if (animate) this.retirePlate();
    this.namePlate.visible = false;
    this.namePlate.alpha = 1;
    this.namePlate.y = this.plateY;
    this.nameText.text = "";
  };

  private retirePlate = (): void => {
    const ghost = new Container();
    ghost.label = "DialogueGhost";
    ghost.position.set(this.namePlate.x, this.namePlate.y);
    const plate = this.namePlate.children[0];
    if (plate instanceof Graphics) ghost.addChild(plate.clone());
    const name = new Text({ text: this.nameText.text, style: this.nameText.style });
    name.position.set(this.nameText.x, this.nameText.y);
    ghost.addChild(name);
    this.target.addChild(ghost);
    const motion = uiMotion();
    launch(
      this.world,
      ghost,
      vanish(ghost, {
        duration: motion.exit,
        slide: motion.slide / 2,
        restY: ghost.y,
        onGone: () => ghost.destroy({ children: true }),
      }),
    );
  };

  /** The advance indicator (▼) fades in once the line is whole and out when the next begins. */
  private showIndicator = (animate: boolean): void => {
    if (this.indicator.visible && this.indicator.alpha >= 1) return;
    this.world.cancelNow(this.indicator);
    const resuming = this.indicator.visible && this.indicator.alpha > 0;
    this.indicator.visible = true;
    this.indicator.y = this.indicatorY;
    if (!animate) {
      this.indicator.alpha = 1;
      return;
    }
    launch(
      this.world,
      this.indicator,
      appear(this.indicator, {
        duration: swapMotion().enter,
        restY: this.indicatorY,
        resume: resuming,
      }),
    );
  };

  private hideIndicator = (animate: boolean): void => {
    if (!this.indicator.visible) return;
    this.world.cancelNow(this.indicator);
    const gone = (): void => {
      this.indicator.visible = false;
      this.indicator.alpha = 1;
    };
    if (!animate) return gone();
    launch(
      this.world,
      this.indicator,
      vanish(this.indicator, { duration: swapMotion().exit, restY: this.indicatorY, onGone: gone }),
    );
  };

  /** What is on screen as a line stays in place and fades out while the next line types over it. */
  private retireText = (animate: boolean): void => {
    if (!animate || this.textArea.children.length === 0 || !this.target.visible)
      return this.clearTextChildren();
    const ghost = new Container();
    ghost.label = "DialogueGhost";
    ghost.position.copyFrom(this.textArea.position);
    ghost.addChild(...this.textArea.removeChildren());
    this.graphemeTexts.length = 0;
    this.target.addChild(ghost);
    launch(
      this.world,
      ghost,
      vanish(ghost, {
        duration: swapMotion().exit,
        restY: ghost.y,
        onGone: () => ghost.destroy({ children: true }),
      }),
    );
  };

  /** The speaker name being replaced stays in place and fades out. */
  private retireName = (name: string): void => {
    const ghost = new Text({ text: name, style: this.nameText.style });
    ghost.label = "DialogueGhost";
    ghost.position.set(this.namePlate.x + this.nameText.x, this.namePlate.y + this.nameText.y);
    this.target.addChild(ghost);
    launch(
      this.world,
      ghost,
      vanish(ghost, { duration: swapMotion().exit, restY: ghost.y, onGone: () => ghost.destroy() }),
    );
  };

  private clearTextChildren = (): void => {
    for (const child of this.textArea.removeChildren()) child.visible = false;
    this.graphemeTexts.length = 0;
  };

  /** One empty Text per laid-out run, in place; the typewriter fills them in order. */
  private buildTextChildren = (colour: number): void => {
    const runs = layoutStyledRuns(
      this.timeline.graphemes,
      TEXT_WIDTH,
      this.options.textStyles ?? {},
      { fontFamily: this.theme.font, fontSize: this.options.fontSize ?? 24, color: colour },
    );
    for (const run of runs) {
      const text = new Text({ text: "", style: run.style });
      text.position.set(run.x, run.y);
      text.scale.set(run.scale);
      text.alpha = run.alpha;
      this.textArea.addChild(text);
      for (let i = 0; i < run.length; i += 1) this.graphemeTexts.push(text);
    }
  };

  private typewriterBehaviour = (): Behaviour => {
    let elapsed = 0;
    let revealedCount = 0;
    return {
      update: (dt) => {
        elapsed += Math.max(0, dt);
        while (revealedCount < this.timeline.graphemes.length) {
          const item = this.timeline.graphemes[revealedCount];
          if (item === undefined || item.end > elapsed) break;
          const text = this.graphemeTexts[revealedCount];
          if (text !== undefined) text.text += item.grapheme;
          revealedCount += 1;
        }
        if (revealedCount >= this.timeline.graphemes.length && elapsed >= this.timeline.duration) {
          this.revealed = true;
          return "done";
        }
        return "running";
      },
      finish: () => {
        for (let index = revealedCount; index < this.timeline.graphemes.length; index += 1) {
          const item = this.timeline.graphemes[index];
          const text = this.graphemeTexts[index];
          if (item !== undefined && text !== undefined) text.text += item.grapheme;
        }
        revealedCount = this.timeline.graphemes.length;
        elapsed = this.timeline.duration;
        this.revealed = true;
      },
      dispose: () => undefined,
    };
  };
}
