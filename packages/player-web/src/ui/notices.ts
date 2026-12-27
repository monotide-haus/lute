import { Container } from "pixi.js";
import type { PlayerNotice, SlotId } from "@lute-lang/player";
import { CHOICE_MENU_LEFT } from "../choice/choiceMenu.js";
import { appear, delayed, launch, vanish } from "../engine/presence.js";
import type { Theme, WorldShape } from "../engine/types.js";
import { MOTION, uiMotion } from "../motion.js";
import { Label, Panel } from "./widgets/index.js";

/** What happened and what still holds, in the reader's words. */
export const noticeText = (notice: PlayerNotice): string => {
  const saveName = (slot: SlotId): string =>
    slot === "quick" ? "the quick save" : slot === "auto" ? "the autosave" : `slot ${slot}`;
  switch (notice._tag) {
    case "SaveFailed":
      if (notice.slot === "auto") return "Autosave failed. You can keep playing.";
      if (notice.slot === "quick") return "Quick save failed. You can keep playing.";
      return `Slot ${notice.slot} not saved. You can keep playing.`;
    case "DeleteFailed":
      return `Couldn't delete ${saveName(notice.slot)}. You can keep playing.`;
    case "LoadFailed": {
      const what = notice.slot === undefined ? "your save" : saveName(notice.slot);
      return `Can't load ${what}. Nothing changed.`;
    }
    case "SettingsNotSaved":
      return "Settings changed, but not saved.";
    case "ProgressNotSaved":
      return "Your playthrough record wasn't saved. You can keep playing.";
  }
};

/** Where the game is drawn in the view, in CSS pixels. */
export interface NoticeFrame {
  /** The width of the view. */
  readonly width: number;
  /** The game's left and top edge in the view. */
  readonly left: number;
  readonly top: number;
  /** CSS pixels per design pixel. */
  readonly scale: number;
}

/**
 * Notices over the player, one after another: each fades in where it stays,
 * takes no input and leaves by itself. It is drawn in CSS pixels, so it reads
 * the same however small the game is: above the picture where the view has
 * room there, else in the picture's top left corner, beside the choice menu.
 */
export class Notices extends Container {
  private readonly theme: Theme;
  private readonly world: WorldShape;
  private readonly frame: () => NoticeFrame;
  /** The notice on screen, then those that wait for it to leave. */
  private readonly queue: string[] = [];
  private card: Container | undefined;

  constructor(theme: Theme, world: WorldShape, frame: () => NoticeFrame) {
    super();
    this.theme = theme;
    this.world = world;
    this.frame = frame;
    this.label = "Notice";
    this.eventMode = "none";
    this.interactiveChildren = false;
  }

  /**
   * Show `text`, after the notices before it. The one that is up, told again,
   * holds its time again; one that waits is not queued twice.
   */
  show(text: string): void {
    if (this.queue[0] === text && this.card !== undefined) {
      this.world.cancelNow(this.card);
      this.hold(this.card, true);
      return;
    }
    if (this.queue.includes(text)) return;
    this.queue.push(text);
    if (this.queue.length === 1) this.next();
  }

  /** Draw the notice on screen for the view as it is now. */
  layout(): void {
    const text = this.queue[0];
    const card = this.card;
    if (text === undefined || card === undefined) return;
    for (const child of card.removeChildren()) child.destroy();
    const { width, left, top, scale } = this.frame();
    // Never smaller than on a view of the design's size.
    const unit = Math.max(1, scale);
    const size = 14 * unit;
    const margin = 4 * unit;
    const padX = 8 * unit;
    const padY = 2 * unit;
    // Beside the menu unless that is too narrow to read in: on a picture that small, the
    // notice takes a line of its top.
    const beside = left + CHOICE_MENU_LEFT * scale;
    const room = top >= 3 * size || beside < 220 * unit ? width : beside;
    const caption = new Label(text, this.theme, size);
    Object.assign(caption.style, { wordWrap: true, wordWrapWidth: room - 2 * (margin + padX) });
    caption.position.set(padX, padY);
    const height = caption.height + 2 * padY;
    card.addChild(new Panel(caption.width + 2 * padX, height, this.theme, 6), caption);
    this.position.set(margin, Math.max(0, top - height - margin));
  }

  private next(): void {
    if (this.queue.length === 0) return;
    const card = new Container();
    this.addChild(card);
    this.card = card;
    this.layout();
    this.hold(card, false);
  }

  /** Bring `card` in, from where it is when `resume`, and let it leave after its time. */
  private hold(card: Container, resume: boolean): void {
    const motion = uiMotion();
    // The exit starts from a shown card, so it is made while the card is one.
    const from = card.alpha;
    card.alpha = 1;
    const leave = vanish(card, {
      duration: motion.exit,
      onGone: () => {
        card.destroy({ children: true });
        this.card = undefined;
        this.queue.shift();
        this.next();
      },
    });
    card.alpha = from;
    launch(this.world, card, appear(card, { duration: motion.enter, resume }));
    launch(this.world, card, delayed(motion.enter + MOTION.noticeHold, leave));
  }
}
