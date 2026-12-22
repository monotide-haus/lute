import { Sprite, Text, Texture } from "pixi.js";
import {
  Stores,
  type PlayerAction,
  type ScreenModel,
  type SlotId,
  type SlotInfo,
} from "@lute-lang/player";
import type { Theme } from "../../engine/types.js";
import { Button, Panel } from "../widgets/index.js";
import { ScreenView, type EmitAction } from "./common.js";

type SaveLoadModel = Extract<ScreenModel, { _tag: "SaveLoad" }>;

/** Number of cards per page. */
export const SLOTS_PER_PAGE = 6;

/**
 * Save/load slot grid with thumbnails and paging. Save mode shows the numbered
 * slots, empty ones included, and never offers the `quick` or `auto` save as a
 * target; load mode shows the saves that can be loaded. The page is the
 * screen's own state: the player is not told about it.
 */
export class SaveLoadScreen extends ScreenView {
  readonly mode: SaveLoadModel["mode"];
  private readonly model: SaveLoadModel;
  private shownPage = 0;

  /** `page` counts from 0; a page past the last shows the last. */
  constructor(model: SaveLoadModel, theme: Theme, emit: EmitAction, page = 0) {
    super(model.mode === "save" ? "Save game" : "Load game", theme, emit, 1000, 650);
    this.mode = model.mode;
    this.model = model;
    this.showPage(page);
  }

  /** The page on screen, from 0. */
  get page(): number {
    return this.shownPage;
  }

  /** Draw `page`; after a press of a paging button, keyboard focus stays on the paging buttons. */
  private showPage(page: number, pressed?: "Previous" | "Next"): void {
    const total = this.mode === "save" ? Stores.MAX_SLOTS : this.model.slots.length;
    const last = Math.max(0, Math.ceil(total / SLOTS_PER_PAGE) - 1);
    const shown = Math.min(page, last);
    this.shownPage = shown;
    this.clearContent();
    const first = shown * SLOTS_PER_PAGE;
    for (let index = first; index < Math.min(total, first + SLOTS_PER_PAGE); index += 1) {
      // Load mode lists the saves; save mode the slot numbers, with what each holds.
      const save =
        this.mode === "load"
          ? this.model.slots[index]
          : this.model.slots.find((entry) => entry.slot === index + 1);
      const slot = this.mode === "load" ? save?.slot : index + 1;
      const cell = index - first;
      if (slot !== undefined)
        this.card(36 + (cell % 2) * 460, 90 + Math.floor(cell / 2) * 130, slot, save);
    }
    const previous =
      shown > 0
        ? this.button("Previous", () => this.showPage(shown - 1, "Previous"), 36, 595)
        : undefined;
    const next =
      shown < last
        ? this.button("Next", () => this.showPage(shown + 1, "Next"), 290, 595)
        : undefined;
    this.button("Close", { type: "close" }, 770, 595);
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
    const placeholder = this.model.occupied.includes(slot) ? "Slot in use" : "Empty slot";
    const label = new Text({
      text: save?.label ?? placeholder,
      style: { fontFamily: theme.font, fontSize: 18, fill: theme.text },
    });
    label.position.set(x + 135, y + 20);
    this.addChild(label);
    const date = new Text({
      text: save?.savedAt ?? "",
      style: { fontFamily: theme.font, fontSize: 14, fill: theme.text },
    });
    date.position.set(x + 135, y + 48);
    this.addChild(date);
    if (this.mode === "load") {
      this.cardButton("Load", { type: "loadSlot", slot }, x + 270, y + 72);
      return;
    }
    // Side by side: a scaled button is 144 wide, and a click goes to the first one it hits.
    this.cardButton("Save", { type: "saveSlot", slot }, x + 126, y + 72);
    if (save !== undefined)
      this.cardButton("Delete", { type: "deleteSlot", slot }, x + 272, y + 72);
  }

  private cardButton(text: string, action: PlayerAction, x: number, y: number): void {
    const button = new Button(text, this.theme, () => this.emitAction(action));
    button.scale.set(0.6);
    button.position.set(x, y);
    this.addChild(button);
    this.focus.register(button);
  }
}
