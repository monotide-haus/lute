/** What every region of the statechart is written with. */

import { setup, types } from "xstate";
import type { DirectorCommand, MachineEvent, PlayerMachineContext } from "../model.js";
import type { ScreenModel } from "../ports/index.js";

const eventSchemas = {
  advance: types<Extract<MachineEvent, { readonly type: "advance" }>>(),
  toggleAuto: types<Extract<MachineEvent, { readonly type: "toggleAuto" }>>(),
  toggleSkip: types<Extract<MachineEvent, { readonly type: "toggleSkip" }>>(),
  skipHold: types<Extract<MachineEvent, { readonly type: "skipHold" }>>(),
  rollback: types<Extract<MachineEvent, { readonly type: "rollback" }>>(),
  openBacklog: types<Extract<MachineEvent, { readonly type: "openBacklog" }>>(),
  openMenu: types<Extract<MachineEvent, { readonly type: "openMenu" }>>(),
  openSave: types<Extract<MachineEvent, { readonly type: "openSave" }>>(),
  openLoad: types<Extract<MachineEvent, { readonly type: "openLoad" }>>(),
  openSettings: types<Extract<MachineEvent, { readonly type: "openSettings" }>>(),
  quickSave: types<Extract<MachineEvent, { readonly type: "quickSave" }>>(),
  quickLoad: types<Extract<MachineEvent, { readonly type: "quickLoad" }>>(),
  hideUI: types<Extract<MachineEvent, { readonly type: "hideUI" }>>(),
  choose: types<Extract<MachineEvent, { readonly type: "choose" }>>(),
  close: types<Extract<MachineEvent, { readonly type: "close" }>>(),
  newGame: types<Extract<MachineEvent, { readonly type: "newGame" }>>(),
  continue: types<Extract<MachineEvent, { readonly type: "continue" }>>(),
  toTitle: types<Extract<MachineEvent, { readonly type: "toTitle" }>>(),
  saveSlot: types<Extract<MachineEvent, { readonly type: "saveSlot" }>>(),
  loadSlot: types<Extract<MachineEvent, { readonly type: "loadSlot" }>>(),
  deleteSlot: types<Extract<MachineEvent, { readonly type: "deleteSlot" }>>(),
  confirm: types<Extract<MachineEvent, { readonly type: "confirm" }>>(),
  pickIdle: types<Extract<MachineEvent, { readonly type: "pickIdle" }>>(),
  replayVoice: types<Extract<MachineEvent, { readonly type: "replayVoice" }>>(),
  setSettings: types<Extract<MachineEvent, { readonly type: "setSettings" }>>(),
  send: types<Extract<MachineEvent, { readonly type: "send" }>>(),
  "boot.ready": types<Extract<MachineEvent, { readonly type: "boot.ready" }>>(),
  "batch.started": types<Extract<MachineEvent, { readonly type: "batch.started" }>>(),
  "batch.settled": types<Extract<MachineEvent, { readonly type: "batch.settled" }>>(),
  "line.typing": types<Extract<MachineEvent, { readonly type: "line.typing" }>>(),
  "line.shown": types<Extract<MachineEvent, { readonly type: "line.shown" }>>(),
  "line.released": types<Extract<MachineEvent, { readonly type: "line.released" }>>(),
  "voice.ended": types<Extract<MachineEvent, { readonly type: "voice.ended" }>>(),
  "auto.elapsed": types<Extract<MachineEvent, { readonly type: "auto.elapsed" }>>(),
  "countdown.tick": types<Extract<MachineEvent, { readonly type: "countdown.tick" }>>(),
  "countdown.expired": types<Extract<MachineEvent, { readonly type: "countdown.expired" }>>(),
  "bridge.answered": types<Extract<MachineEvent, { readonly type: "bridge.answered" }>>(),
  "bridge.unhandled": types<Extract<MachineEvent, { readonly type: "bridge.unhandled" }>>(),
  "load.done": types<Extract<MachineEvent, { readonly type: "load.done" }>>(),
  "load.failed": types<Extract<MachineEvent, { readonly type: "load.failed" }>>(),
  "save.done": types<Extract<MachineEvent, { readonly type: "save.done" }>>(),
  "slots.listed": types<Extract<MachineEvent, { readonly type: "slots.listed" }>>(),
  "slot.occupied": types<Extract<MachineEvent, { readonly type: "slot.occupied" }>>(),
  failed: types<Extract<MachineEvent, { readonly type: "failed" }>>(),
  halted: types<Extract<MachineEvent, { readonly type: "halted" }>>(),
};

type TransitionArgs = {
  readonly context: PlayerMachineContext;
  readonly event: MachineEvent;
};

export type Enqueuer = { readonly emit: (command: { readonly type: string }) => void };

export type TransitionResult = {
  readonly target?: string;
  readonly context?: Partial<PlayerMachineContext>;
};

export type Transition = (args: TransitionArgs, enq: Enqueuer) => TransitionResult | void;

export const emit = (enq: Enqueuer, command: DirectorCommand): void => enq.emit(command);

export const noOverlay = ({ context }: TransitionArgs): boolean =>
  context.overlayStack.length === 0 && !context.uiHidden;

export const initialContext: PlayerMachineContext = {
  await: undefined,
  line: undefined,
  mode: "normal",
  skipMode: "read",
  overlayStack: [],
  countdownRemaining: undefined,
  uiHidden: false,
  lastLineRead: false,
  hasVoice: false,
  autoPending: false,
  canContinue: false,
  occupiedSlots: [],
  resumableSlots: [],
  pendingConfirm: undefined,
  haltedMessage: undefined,
  confirmsLines: false,
  advanceBuffered: false,
};

export const showHalted = (message: string): ScreenModel => ({ _tag: "Halted", message });

export const showEnded = (reason: string): ScreenModel => ({ _tag: "Ended", reason });

export const initial = setup({
  schemas: { context: types<PlayerMachineContext>(), events: eventSchemas },
});
