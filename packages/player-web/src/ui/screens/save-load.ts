import { CanvasTextMetrics, Sprite, Text, TextStyle, Texture } from "pixi.js";
import {
  Stores,
  type PlayerAction,
  type ScreenModel,
  type SlotId,
  type SlotInfo,
} from "@lute-lang/player";
import type { Theme } from "../../engine/types.js";
import { graphemes } from "../../text/segments.js";
import { Button, Panel, type Focusable } from "../widgets/index.js";
import { ScreenView, type EmitAction } from "./common.js";

type SaveLoadModel = Extract<ScreenModel, { _tag: "SaveLoad" }>;

/** Number of cards per page. */
export const SLOTS_PER_PAGE = 6;

/** A save's ISO time in the reader's time zone, written for `locale`; one that is no time as it is. */
const savedTime = (savedAt: string, locale: string): string => {
  const time = Date.parse(savedAt);
  return Number.isNaN(time)
    ? savedAt
    : new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(time);
};

/** A button of the screen, named so a rebuilt screen finds it again. */
interface Spot {
  /** The slot of the card it is on; none for the paging and Close buttons. */
  readonly slot: SlotId | undefined;
  readonly caption: string;
}

/**
 * Save/load slot grid with thumbnails and paging. Save mode shows the numbered
 * slots, empty ones included, and never offers the `quick` or `auto` save as a
 * target; load mode shows the slots that hold a save. A save that cannot be read
 * is named as such and has no Load button; an index that cannot be read is said
 * in place of the slots. The page is the screen's own state: the player is not
 * told about it.
 */
export class SaveLoadScreen extends ScreenView {
  readonly mode: SaveLoadModel["mode"];
  private readonly model: SaveLoadModel;
  private shownPage = 0;
  private readonly spots = new Map<Focusable, Spot>();

  /** `previous` is the screen this one replaces: its page and keyboard focus carry over. */
  constructor(model: SaveLoadModel, theme: Theme, emit: EmitAction, previous?: SaveLoadScreen) {
    super(model.mode === "save" ? "Save game" : "Load game", theme, emit, 1000, 650);
    this.mode = model.mode;
    this.model = model;
    this.showPage(previous?.page ?? 0);
    const spot = previous?.focusedSpot;
    if (spot === undefined) return;
    // The same button, or else another of its card (a deleted save has no Delete).
    const card = [...this.spots].filter(([, at]) => at.slot === spot.slot);
    const found = card.find(([, at]) => at.caption === spot.caption) ?? card[0];
    if (found !== undefined) this.focus.focusOn(found[0]);
  }

  /** The page on screen, from 0. */
  get page(): number {
    return this.shownPage;
  }

  /** The button under keyboard focus. */
  get focusedSpot(): Spot | undefined {
    const current = this.focus.current;
    return current === undefined ? undefined : this.spots.get(current);
  }

  /** Draw `page`; after a press of a paging button, keyboard focus stays on the paging buttons. */
  private showPage(page: number, pressed?: "Previous" | "Next"): void {
    // Load mode lists the slots that hold a save; save mode the slot numbers, with what each holds.
    // An index that cannot be read says nothing of either, so no card is drawn.
    const { indexUnreadable, occupied, slots } = this.model;
    const total = indexUnreadable ? 0 : this.mode === "save" ? Stores.MAX_SLOTS : occupied.length;
    const last = Math.max(0, Math.ceil(total / SLOTS_PER_PAGE) - 1);
    const shown = Math.min(page, last);
    this.shownPage = shown;
    this.clearContent();
    this.spots.clear();
    if (indexUnreadable) {
      const told = new Text({
        text: "Couldn't read your saves.",
        style: { fontFamily: this.theme.font, fontSize: 18, fill: this.theme.text },
      });
      told.position.set(36, 90);
      this.addChild(told);
    }
    const first = shown * SLOTS_PER_PAGE;
    for (let index = first; index < Math.min(total, first + SLOTS_PER_PAGE); index += 1) {
      const slot = this.mode === "load" ? occupied[index] : index + 1;
      const cell = index - first;
      if (slot !== undefined)
        this.card(
          36 + (cell % 2) * 460,
          90 + Math.floor(cell / 2) * 130,
          slot,
          slots.find((entry) => entry.slot === slot),
        );
    }
    const previous =
      shown > 0
        ? this.pageButton("Previous", () => this.showPage(shown - 1, "Previous"), 36)
        : undefined;
    const next =
      shown < last
        ? this.pageButton("Next", () => this.showPage(shown + 1, "Next"), 290)
        : undefined;
    this.pageButton("Close", { type: "close" }, 770);
    const stay = pressed === "Next" ? (next ?? previous) : (previous ?? next);
    if (pressed !== undefined && stay !== undefined) this.focus.focusOn(stay);
  }

  private card(x: number, y: number, slot: SlotId, save: SlotInfo | undefined): void {
    const theme = this.theme;
    const panel = new Panel(420, 130, theme, 8);
    panel.position.set(x, y);
    this.addChild(panel);
    if (save?.thumbnail !== undefined) {
      const image = new Sprite(Texture.from(save.thumbnail));
      image.width = 110;
      image.height = 80;
      image.position.set(x + 10, y + 10);
      this.addChild(image);
    }
    // A taken slot with no save to show holds one that cannot be read.
    const placeholder = this.model.occupied.includes(slot) ? "Can't read this save" : "Empty slot";
    this.addChild(this.cardLabel(save?.label ?? placeholder, x + 135, y));
    const date = new Text({
      text: save === undefined ? "" : savedTime(save.savedAt, this.model.locale),
      style: { fontFamily: theme.font, fontSize: 14, fill: theme.text },
    });
    date.position.set(x + 135, y + 48);
    this.addChild(date);
    if (this.mode === "load") {
      if (save !== undefined)
        this.cardButton("Load", slot, { type: "loadSlot", slot }, x + 270, y + 72);
      return;
    }
    this.cardButton("Save", slot, { type: "saveSlot", slot }, x + 126, y + 72);
    if (save !== undefined)
      this.cardButton("Delete", slot, { type: "deleteSlot", slot }, x + 272, y + 72);
  }

  /**
   * A card's label, kept inside the card: at most two lines, the second ending
   * in an ellipsis when there is more. Two lines start higher, clear of the date.
   */
  private cardLabel(text: string, x: number, cardY: number): Text {
    const style = new TextStyle({
      fontFamily: this.theme.font,
      fontSize: 18,
      lineHeight: 21,
      fill: this.theme.text,
      wordWrap: true,
      wordWrapWidth: 273,
      breakWords: true,
    });
    const linesOf = (value: string) => CanvasTextMetrics.measureText(value, style).lines;
    const [first = "", second, ...more] = linesOf(text);
    let shown = text;
    if (second !== undefined && more.length > 0) {
      const last = [...graphemes(second.trimEnd(), this.model.locale)];
      while (last.length > 0 && linesOf(`${last.join("")}…`).length > 1) last.pop();
      shown = `${first.trimEnd()}\n${last.join("").trimEnd()}…`;
    }
    const label = new Text({ text: shown, style });
    label.position.set(x, cardY + (second === undefined ? 20 : 5));
    return label;
  }

  /** A button of the bottom row, on no card. */
  private pageButton(caption: string, action: PlayerAction | (() => void), x: number): Button {
    const button = this.button(caption, action, x, 595);
    this.spots.set(button, { slot: undefined, caption });
    return button;
  }

  private cardButton(
    caption: string,
    slot: SlotId,
    action: PlayerAction,
    x: number,
    y: number,
  ): void {
    const button = new Button(caption, this.theme, () => this.emitAction(action));
    button.scale.set(0.6);
    button.position.set(x, y);
    this.addChild(button);
    this.focus.register(button);
    this.spots.set(button, { slot, caption });
  }
}
