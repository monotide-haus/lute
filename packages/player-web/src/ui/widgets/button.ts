import { Graphics, Text } from "pixi.js";
import type { Theme } from "../../engine/types.js";
import { Widget } from "./base.js";

/** A button's size and its caption's, in design coordinates. */
export interface ButtonSize {
  readonly width: number;
  readonly height: number;
  readonly fontSize: number;
}

const standard: ButtonSize = { width: 240, height: 48, fontSize: 20 };

/** An interactive labelled button with pointer, focus and keyboard states. */
export class Button extends Widget {
  private readonly background: Graphics;
  private readonly caption: Text;
  private readonly onPress: () => void;
  private readonly size: ButtonSize;
  private hovered = false;

  constructor(
    text: string,
    theme: Theme,
    onPress: () => void,
    icon?: string,
    size: ButtonSize = standard,
  ) {
    super(theme, size.width, size.height);
    this.onPress = onPress;
    this.size = size;
    this.background = new Graphics();
    this.caption = new Text({
      text: icon ? `${icon} ${text}` : text,
      style: { fontFamily: theme.font, fontSize: size.fontSize, fill: theme.text },
    });
    this.caption.anchor.set(0, 0.5);
    this.caption.position.set(size.fontSize * 0.7, size.height / 2);
    this.addChild(this.background, this.caption);
    this.draw(false);
  }

  /** Invoke the button action when enabled. */
  activate(): void {
    if (this.isEnabled) this.onPress();
  }

  protected override setHover(hovered: boolean): void {
    this.hovered = hovered;
    this.draw(hovered);
  }

  override setTheme(theme: Theme): void {
    super.setTheme(theme);
    Object.assign(this.caption.style, { fontFamily: theme.font, fill: theme.text });
    this.draw(this.hovered);
  }

  private draw(hovered: boolean): void {
    const color = hovered || this.focused ? this.theme.accent : this.theme.panel;
    this.background
      .clear()
      .roundRect(0, 0, this.size.width, this.size.height, this.size.height / 6)
      .fill({ color, alpha: this.focused ? 0.95 : 0.85 });
  }
}
