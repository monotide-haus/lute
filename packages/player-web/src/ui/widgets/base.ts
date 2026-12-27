import { Container, Graphics, Rectangle, Text, type FederatedPointerEvent } from "pixi.js";
import type { Theme } from "../../engine/types.js";
import { quadOut } from "../../engine/easing.js";
import { takePointer } from "../../input/map.js";
import { uiMotion } from "../../motion.js";

interface Box {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

const lerp = (from: number, to: number, progress: number): number => from + (to - from) * progress;

/** A callback-free focusable scene node used by FocusManager. */
export interface Focusable {
  readonly focusable: boolean;
  focused: boolean;
  readonly activate: () => void;
  readonly focusNode: Container;
  readonly handleKey?: (key: string) => boolean;
}

/** Keyboard focus traversal shared by all UI screens. */
export class FocusManager {
  private readonly items: Focusable[] = [];
  private index = -1;
  private ring: Graphics | undefined;
  /** Where the ring is drawn now (mid-flight while it moves). */
  private ringBox: Box | undefined;
  /** The animation frame the ring's glide or fade is waiting for. */
  private frame: number | undefined;

  /** Register a focusable widget in tab order. */
  register(item: Focusable): void {
    if (!this.items.includes(item)) this.items.push(item);
    if (this.index < 0 && item.focusable) this.focus(this.items.indexOf(item));
  }

  /** Remove a widget from traversal. */
  unregister(item: Focusable): void {
    const at = this.items.indexOf(item);
    if (at < 0) return;
    this.items.splice(at, 1);
    if (this.index >= this.items.length) this.index = this.items.length - 1;
  }

  /** Forget every widget and the ring: the screen is rebuilding its controls. */
  clear(): void {
    this.items.length = 0;
    this.index = -1;
    this.ring?.removeFromParent();
    this.stopRing();
    this.ring = undefined;
  }

  /** Focus a registered widget. */
  focusOn(item: Focusable): void {
    this.focus(this.items.indexOf(item));
  }

  /** Move focus by a tab or arrow direction. */
  move(delta: number): void {
    if (this.items.length === 0) return;
    let next = this.index;
    for (let count = 0; count < this.items.length; count += 1) {
      next = (next + delta + this.items.length) % this.items.length;
      if (this.items[next]?.focusable) {
        this.focus(next);
        return;
      }
    }
  }

  handleKey(key: string): boolean {
    const current = this.items[this.index];
    if (current?.handleKey?.(key) === true) return true;
    if (key === "Tab" || key === "ArrowDown" || key === "ArrowRight") {
      this.move(1);
      return true;
    }
    if (key === "ArrowUp" || key === "ArrowLeft") {
      this.move(-1);
      return true;
    }
    if (key === "Enter" || key === " ") {
      current?.activate();
      return true;
    }
    return false;
  }

  /** Focus a specific registered index. */
  focus(index: number): void {
    const item = this.items[index];
    if (!item?.focusable) return;
    if (this.index >= 0) {
      const previous = this.items[this.index];
      if (previous) previous.focused = false;
    }
    this.index = index;
    item.focused = true;
    this.drawRing(item);
  }

  /** Focus the first available widget. */
  focusFirst(): void {
    const index = this.items.findIndex((item) => item.focusable);
    if (index >= 0) this.focus(index);
  }

  /** Current focused widget, if any. */
  get current(): Focusable | undefined {
    return this.items[this.index];
  }

  private stopRing(): void {
    if (this.frame !== undefined) cancelAnimationFrame(this.frame);
    this.frame = undefined;
  }

  /**
   * The focus ring glides to the focused widget (it fades in place under
   * reduced motion), and fades in when it first appears. It is timed by the
   * frame timestamps, so a screen needs no world to move it.
   */
  private drawRing(item: Focusable): void {
    const parent = item.focusNode.parent;
    if (!parent) return;
    const bounds = item.focusNode.getLocalBounds();
    const to: Box = {
      x: item.focusNode.x + bounds.x * item.focusNode.scale.x - 3,
      y: item.focusNode.y + bounds.y * item.focusNode.scale.y - 3,
      width: bounds.width * item.focusNode.scale.x + 6,
      height: bounds.height * item.focusNode.scale.y + 6,
    };
    const motion = uiMotion();
    const gliding =
      this.ring !== undefined &&
      // A ring not yet seen has nowhere to glide from: it fades in where the focus is.
      this.ring.alpha > 0 &&
      this.ring.parent === parent &&
      this.ringBox !== undefined &&
      motion.slide > 0;
    const from: Box = gliding && this.ringBox !== undefined ? this.ringBox : to;
    // Reduced motion: the ring does not travel, it fades back in at the new place.
    const fromAlpha = gliding ? (this.ring?.alpha ?? 0) : 0;
    if (this.ring === undefined || this.ring.parent !== parent) {
      this.ring?.removeFromParent();
      this.ring = new Graphics();
      // The ring is drawn over the screen: it must not take the click of what it passes.
      this.ring.eventMode = "none";
      parent.addChild(this.ring);
    }
    const ring = this.ring;
    const seconds = motion.enter;
    const paint = (box: Box, alpha: number): void => {
      this.ringBox = box;
      ring
        .clear()
        .roundRect(box.x, box.y, box.width, box.height, 5)
        .stroke({ color: 0xffffff, width: 2, alpha: 0.9 });
      ring.alpha = alpha;
    };
    this.stopRing();
    paint(from, fromAlpha);
    let start: number | undefined;
    const step = (now: number): void => {
      // The screen may have been destroyed since the last frame.
      if (ring.destroyed) return;
      start ??= now;
      const progress = Math.min(1, (now - start) / (seconds * 1000));
      const eased = quadOut(progress);
      paint(
        {
          x: lerp(from.x, to.x, eased),
          y: lerp(from.y, to.y, eased),
          width: lerp(from.width, to.width, eased),
          height: lerp(from.height, to.height, eased),
        },
        lerp(fromAlpha, 1, eased),
      );
      this.frame = progress < 1 ? requestAnimationFrame(step) : undefined;
    };
    this.frame = requestAnimationFrame(step);
  }
}

/** Base class for interactive Pixi widgets. */
export abstract class Widget extends Container implements Focusable {
  readonly focusable = true;
  private hasFocus = false;
  protected theme: Theme;
  private enabled = true;

  constructor(theme: Theme, width: number, height: number) {
    super();
    this.theme = theme;
    this.eventMode = "static";
    this.hitArea = new Rectangle(0, 0, width, height);
    this.cursor = "pointer";
    // The primary button is the widget's; the other buttons pass it by.
    const take = (event: FederatedPointerEvent): void => {
      if (event.button === 0) takePointer(event);
    };
    this.on("pointerdown", take);
    this.on("pointerup", take);
    this.on("pointertap", (event) => {
      if (event.button === 0) this.tap(event);
    });
    this.on("pointerout", () => this.setHover(false));
    // The invisible footprint: the focus ring surrounds the widget's whole size.
    this.addChild(new Graphics().rect(0, 0, width, height).fill({ color: 0xffffff, alpha: 0.001 }));
  }

  get focused(): boolean {
    return this.hasFocus;
  }
  set focused(value: boolean) {
    this.hasFocus = value;
    this.setHover(value);
  }
  get focusNode(): Container {
    return this;
  }

  /** Set widget availability and pointer interaction. */
  setEnabled(enabled: boolean): void {
    this.enabled = enabled;
    this.alpha = enabled ? 1 : 0.45;
    this.eventMode = enabled ? "static" : "none";
  }

  /** True when pointer and keyboard activation are accepted. */
  get isEnabled(): boolean {
    return this.enabled;
  }

  /** Implement visual activation. */
  abstract activate(): void;

  /** What a primary click or tap on the widget does. */
  protected tap(_event: FederatedPointerEvent): void {
    this.activate();
  }

  /** Apply hover visuals. */
  protected setHover(_hovered: boolean): void {}

  /** Update theme colours. */
  setTheme(theme: Theme): void {
    this.theme = theme;
  }
}

/** Draw a text label with the active theme. */
export function label(text: string, theme: Theme, size = 22): Text {
  return new Text({ text, style: { fontFamily: theme.font, fontSize: size, fill: theme.text } });
}
