import { createActor } from "xstate";
import { describe, expect, it } from "vitest";
import type { MachineEvent } from "../../src/model.js";
import { derivePlayerView, playerMachine } from "../../src/machine/playerMachine.js";

const choiceAwait = (timeout?: number) => ({
  type: "awaitChoice" as const,
  request: 7,
  menu: {
    construct: "menu",
    document: "doc",
    id: "choice",
    options: [],
    position: "0",
    presentation: 0,
    ...(timeout === undefined ? {} : { timeout }),
  },
});

const bridgeAwait = {
  type: "awaitBridge" as const,
  attrs: {},
  document: "doc",
  position: "0",
  request: 4,
  results: {},
  tag: "host",
};

const makeActor = () => {
  const actor = createActor(playerMachine);
  const commands: Array<{ readonly type: string }> = [];
  actor.on("*", (command) => commands.push(command));
  actor.start();
  return { actor, commands };
};

const playingActor = () => {
  const run = makeActor();
  run.actor.send({
    type: "boot.ready",
    occupiedSlots: ["quick"],
    resumableSlots: ["quick"],
    skipMode: "read",
  });
  run.actor.send({ type: "newGame" });
  run.actor.send({ type: "batch.started" });
  return run;
};

const lineActor = () => {
  const run = playingActor();
  run.actor.send({ type: "line.typing", read: false, hasVoice: false });
  return run;
};

const commandTypes = (commands: ReadonlyArray<{ readonly type: string }>) =>
  commands.map(({ type }) => type);

describe("playerMachine", () => {
  it("reveals typing lines and releases shown lines on advance", () => {
    const run = lineActor();
    run.actor.send({ type: "advance" });
    expect(run.actor.getSnapshot().value).toMatchObject({ story: "shown" });
    expect(run.commands.at(-1)?.type).toBe("line.reveal");
    run.actor.send({ type: "advance" });
    expect(run.commands.at(-1)?.type).toBe("line.release");
    expect(run.actor.getSnapshot().value).toMatchObject({ story: "running" });
  });

  it("ignores advance while an overlay or choice is open", () => {
    const overlay = lineActor();
    overlay.actor.send({ type: "openMenu" });
    const beforeOverlay = overlay.commands.length;
    overlay.actor.send({ type: "advance" });
    expect(overlay.commands).toHaveLength(beforeOverlay);
    const choice = playingActor();
    choice.actor.send({ type: "batch.settled", await: choiceAwait() });
    const beforeChoice = choice.commands.length;
    choice.actor.send({ type: "advance" });
    expect(choice.commands).toHaveLength(beforeChoice);
  });

  it("starts auto with voice", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "line.shown", read: true, hasVoice: true });
    expect(run.commands.at(-1)).toEqual({ type: "auto.start", waitVoice: true });
  });

  it("starts auto without voice", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "line.shown", read: true, hasVoice: false });
    expect(run.commands.at(-1)).toEqual({ type: "auto.start", waitVoice: false });
  });

  it("releases a line when auto elapses", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "line.shown", read: true, hasVoice: true });
    run.actor.send({ type: "auto.elapsed" });
    expect(run.commands.at(-1)?.type).toBe("line.release");
  });

  it("cancels pending auto on reader input and rearms on the next line", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "line.shown", read: true, hasVoice: true });
    run.actor.send({ type: "advance" });
    expect(commandTypes(run.commands)).toContain("auto.cancel");
    run.actor.send({ type: "line.shown", read: true, hasVoice: false });
    expect(run.commands.at(-1)).toEqual({ type: "auto.start", waitVoice: false });
  });

  it("a rollback keeps the auto timer, and the point it restores ends auto mode", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "line.shown", read: true, hasVoice: false });
    const before = run.commands.length;
    run.actor.send({ type: "rollback" });
    expect(commandTypes(run.commands.slice(before))).toEqual(["rollback"]);
    expect(run.actor.getSnapshot().context).toMatchObject({ mode: "auto", autoPending: true });
    run.actor.send({ type: "load.done", await: { type: "idle" } });
    expect(commandTypes(run.commands.slice(before))).toContain("auto.cancel");
    expect(run.actor.getSnapshot().value).toMatchObject({ mode: "normal", story: "idle" });
    expect(run.actor.getSnapshot().context).toMatchObject({ mode: "normal", autoPending: false });
  });

  it("never answers a choice in auto mode", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "batch.settled", await: choiceAwait() });
    run.actor.send({ type: "auto.elapsed" });
    expect(commandTypes(run.commands)).not.toContain("session.send");
  });

  it("read-only skip releases read lines and leaves skip on unread lines", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleSkip" });
    run.actor.send({ type: "line.shown", read: true, hasVoice: false });
    expect(run.commands.at(-1)?.type).toBe("line.release");
    run.actor.send({ type: "line.shown", read: false, hasVoice: false });
    expect(run.actor.getSnapshot().context.mode).toBe("normal");
  });

  it("does not activate read-only skip on an unread current line", () => {
    const run = lineActor();
    const before = run.commands.length;
    run.actor.send({ type: "toggleSkip" });
    expect(run.actor.getSnapshot().context.mode).toBe("normal");
    expect(run.commands.slice(before)).toHaveLength(0);
  });
  it("stops read skip at choices", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleSkip" });
    run.actor.send({ type: "batch.settled", await: choiceAwait() });
    expect(run.actor.getSnapshot().context.mode).toBe("normal");
  });

  it("stops read skip at bridges", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleSkip" });
    run.actor.send({ type: "batch.settled", await: bridgeAwait });
    expect(run.actor.getSnapshot().context.mode).toBe("normal");
  });

  it("stops read skip at idle", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleSkip" });
    run.actor.send({ type: "batch.settled", await: { type: "idle" } });
    expect(run.actor.getSnapshot().context.mode).toBe("normal");
  });

  it("stops read skip at ended", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleSkip" });
    run.actor.send({ type: "batch.settled", await: { type: "ended", reason: "done" } });
    expect(run.actor.getSnapshot().context.mode).toBe("normal");
  });

  it("skip all releases every line", () => {
    const run = playingActor();
    run.actor.send({ type: "setSettings", settings: { skipMode: "all" } });
    run.actor.send({ type: "toggleSkip" });
    run.actor.send({ type: "line.shown", read: false, hasVoice: false });
    expect(run.commands.at(-1)?.type).toBe("line.release");
  });

  it("skip all releases an unread current line on activation", () => {
    const run = lineActor();
    run.actor.send({ type: "setSettings", settings: { skipMode: "all" } });
    run.actor.send({ type: "toggleSkip" });
    expect(run.actor.getSnapshot().context.mode).toBe("skip");
    expect(run.commands.at(-1)?.type).toBe("line.release");
  });
  it("skipHold is active only while held", () => {
    const run = playingActor();
    run.actor.send({ type: "skipHold", held: true });
    expect(run.actor.getSnapshot().context.mode).toBe("skip");
    run.actor.send({ type: "skipHold", held: false });
    expect(run.actor.getSnapshot().context.mode).toBe("normal");
  });

  it("shows an open choice", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait() });
    expect(run.commands.at(-1)).toEqual({ type: "choice.show", await: choiceAwait() });
  });

  it("starts countdown for timed choices", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait(9) });
    expect(commandTypes(run.commands).slice(-2)).toEqual(["choice.show", "countdown.start"]);
  });

  it("chooses with cancel, hide, and runtime input", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait(9) });
    run.actor.send({ type: "choose", option: "yes" });
    expect(run.commands.slice(-3)).toEqual([
      { type: "countdown.cancel" },
      { type: "choice.hide" },
      { type: "session.send", input: { type: "choose", option: "yes", request: 7 } },
    ]);
  });

  it("expires timed choices with timeout and request", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait(9) });
    run.actor.send({ type: "countdown.expired" });
    expect(run.commands.slice(-3)).toEqual([
      { type: "countdown.cancel" },
      { type: "choice.hide" },
      { type: "session.send", input: { type: "timeout", request: 7 } },
    ]);
  });

  it("pauses countdown when an overlay opens and resumes on last pop", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait(3) });
    run.actor.send({ type: "openMenu" });
    run.actor.send({ type: "close" });
    expect(run.commands.slice(-4)).toEqual([
      { type: "countdown.pause" },
      { type: "overlay.show", overlay: "menu", confirm: undefined },
      { type: "overlay.hide" },
      { type: "countdown.resume" },
    ]);
  });

  it("resumes a timed choice's countdown after a confirmed overwrite", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait(3) });
    run.actor.send({ type: "openSave" });
    run.actor.send({ type: "saveSlot", slot: "quick" });
    const before = run.commands.length;
    run.actor.send({ type: "confirm", yes: true });
    expect(run.commands.slice(before)).toContainEqual({ type: "countdown.resume" });
  });

  it("cancels pending auto when an overlay opens", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "line.shown", read: true, hasVoice: false });
    run.actor.send({ type: "openMenu" });
    expect(commandTypes(run.commands)).toContain("auto.cancel");
  });

  it("calls a bridge", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: bridgeAwait });
    expect(run.commands.at(-1)).toEqual({ type: "bridge.call", await: bridgeAwait });
  });

  it("continues after a bridge answer", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: bridgeAwait });
    run.actor.send({ type: "bridge.answered" });
    expect(run.actor.getSnapshot().value).toMatchObject({ story: "running" });
  });

  it("halts on an unhandled bridge", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: bridgeAwait });
    run.actor.send({ type: "bridge.unhandled", tag: "missing" });
    expect(run.actor.getSnapshot().value).toMatchObject({ story: "halted" });
  });

  it("flows idle", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: { type: "idle" } });
    expect(run.commands.at(-1)).toEqual({ type: "idle.flow", await: { type: "idle" } });
  });

  it("shows the ended screen", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: { type: "ended", reason: "done" } });
    expect(run.commands.at(-1)).toEqual({
      type: "screen.show",
      screen: { _tag: "Ended", reason: "done" },
    });
  });

  it("shows the halted screen", () => {
    const run = playingActor();
    run.actor.send({
      type: "batch.settled",
      await: { type: "halted", kind: "error", message: "bad", site: null },
    });
    expect(run.commands.at(-1)).toEqual({
      type: "screen.show",
      screen: { _tag: "Halted", message: "bad" },
    });
  });

  it("hides UI, and the input that shows it again says so and does nothing else", () => {
    const run = playingActor();
    run.actor.send({ type: "hideUI" });
    expect(run.actor.getSnapshot().context.uiHidden).toBe(true);
    const before = run.commands.length;
    run.actor.send({ type: "advance" });
    expect(run.actor.getSnapshot().context.uiHidden).toBe(false);
    expect(run.commands.slice(before)).toEqual([{ type: "ui.hidden", hidden: false }]);
  });

  it("what the story reports leaves a hidden UI hidden, and a load shows it", () => {
    const run = lineActor();
    run.actor.send({ type: "hideUI" });
    const before = run.commands.length;
    run.actor.send({ type: "line.shown", read: false, hasVoice: false });
    run.actor.send({ type: "skipHold", held: false });
    run.actor.send({ type: "slot.occupied", slot: 1, occupied: true });
    expect(run.commands.slice(before)).toEqual([]);
    expect(run.actor.getSnapshot().context).toMatchObject({
      uiHidden: true,
      occupiedSlots: ["quick", 1],
    });
    run.actor.send({ type: "load.done", await: { type: "idle" } });
    expect(run.commands.slice(before)).toContainEqual({ type: "ui.hidden", hidden: false });
    expect(run.actor.getSnapshot().context.uiHidden).toBe(false);
  });

  it("an error shows a hidden UI, and Title with the UI hidden again only shows it", () => {
    const run = lineActor();
    run.actor.send({ type: "hideUI" });
    const before = run.commands.length;
    run.actor.send({ type: "failed", message: "bad" });
    expect(run.commands.slice(before)).toContainEqual({ type: "ui.hidden", hidden: false });
    run.actor.send({ type: "hideUI" });
    const hidden = run.commands.length;
    run.actor.send({ type: "toTitle" });
    expect(run.commands.slice(hidden)).toEqual([{ type: "ui.hidden", hidden: false }]);
  });

  it("going back to the title from the ending shows a hidden UI", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: { type: "ended", reason: "done" } });
    run.actor.send({ type: "hideUI" });
    const before = run.commands.length;
    run.actor.send({ type: "toTitle" });
    expect(run.commands.slice(before)).toContainEqual({ type: "ui.hidden", hidden: false });
    expect(derivePlayerView(run.actor.getSnapshot())).toMatchObject({
      flow: "title",
      uiHidden: false,
    });
  });

  it("a choice picked with the UI hidden is answered and shows it", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait() });
    run.actor.send({ type: "hideUI" });
    const before = run.commands.length;
    run.actor.send({ type: "choose", option: "yes" });
    // Two regions answer: the order of their commands is not part of the contract.
    expect(run.commands.slice(before)).toContainEqual({
      type: "session.send",
      input: { type: "choose", option: "yes", request: 7 },
    });
    expect(run.commands.slice(before)).toContainEqual({ type: "ui.hidden", hidden: false });
  });

  it("applies a setting changed while the auto timer runs", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "line.shown", read: true, hasVoice: false });
    const before = run.commands.length;
    run.actor.send({ type: "setSettings", settings: { rollbackDepth: 1 } });
    expect(run.commands.slice(before)).toEqual([
      { type: "settings.apply", settings: { rollbackDepth: 1 } },
    ]);
  });

  it("quick-saves while playing", () => {
    const run = playingActor();
    run.actor.send({ type: "quickSave" });
    expect(run.commands.at(-1)).toEqual({ type: "save", slot: "quick" });
  });

  it("confirms quick-load while playing", () => {
    const run = playingActor();
    run.actor.send({ type: "quickLoad" });
    expect(run.actor.getSnapshot().context.pendingConfirm).toEqual({ type: "load", slot: "quick" });
  });

  it("confirms overwrite of an occupied save slot", () => {
    const run = playingActor();
    run.actor.send({ type: "openSave" });
    run.actor.send({ type: "slot.occupied", slot: 2, occupied: true });
    run.actor.send({ type: "saveSlot", slot: 2 });
    expect(run.actor.getSnapshot().context.pendingConfirm).toEqual({ type: "overwrite", slot: 2 });
  });

  it("confirms overwrite of a slot that was occupied at boot", () => {
    const run = playingActor();
    run.actor.send({ type: "openSave" });
    run.actor.send({ type: "saveSlot", slot: "quick" });
    expect(run.actor.getSnapshot().context.pendingConfirm).toEqual({
      type: "overwrite",
      slot: "quick",
    });
  });

  it("confirms loading a save slot", () => {
    const run = playingActor();
    run.actor.send({ type: "openLoad" });
    run.actor.send({ type: "loadSlot", slot: 2 });
    expect(run.actor.getSnapshot().context.pendingConfirm).toEqual({ type: "load", slot: 2 });
  });

  it("confirms deleting a save slot", () => {
    const run = playingActor();
    run.actor.send({ type: "openLoad" });
    run.actor.send({ type: "deleteSlot", slot: 2 });
    expect(run.actor.getSnapshot().context.pendingConfirm).toEqual({ type: "delete", slot: 2 });
  });

  it("load.done resets await, mode, and overlays", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleSkip" });
    run.actor.send({ type: "openMenu" });
    run.actor.send({ type: "load.done", await: { type: "idle" } });
    expect(run.actor.getSnapshot().value).toMatchObject({
      mode: "normal",
      overlay: "none",
      story: "idle",
    });
  });

  it("rolls back from a line", () => {
    const run = lineActor();
    run.actor.send({ type: "rollback" });
    expect(run.commands.at(-1)?.type).toBe("rollback");
  });

  it("rolls back from a choice", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait() });
    run.actor.send({ type: "rollback" });
    expect(run.commands.at(-1)?.type).toBe("rollback");
  });

  it("rolls back from a later choice", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait() });
    run.actor.send({ type: "choose", option: "first" });
    run.actor.send({ type: "batch.settled", await: choiceAwait() });
    run.actor.send({ type: "rollback" });
    expect(run.commands.at(-1)?.type).toBe("rollback");
  });
  it("rolls back from idle", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: { type: "idle" } });
    run.actor.send({ type: "rollback" });
    expect(run.commands.at(-1)?.type).toBe("rollback");
  });

  it("does not roll back during a running batch", () => {
    const run = playingActor();
    const before = run.commands.length;
    run.actor.send({ type: "rollback" });
    expect(run.commands).toHaveLength(before);
  });

  it("boot.ready enters title", () => {
    const run = makeActor();
    run.actor.send({
      type: "boot.ready",
      occupiedSlots: ["quick"],
      resumableSlots: ["quick"],
      skipMode: "read",
    });
    expect(run.actor.getSnapshot().value).toMatchObject({ flow: "title" });
  });

  it("opens settings from title", () => {
    const run = makeActor();
    run.actor.send({
      type: "boot.ready",
      occupiedSlots: ["quick"],
      resumableSlots: ["quick"],
      skipMode: "read",
    });
    run.actor.send({ type: "openSettings" });
    expect(run.actor.getSnapshot().value).toMatchObject({ overlay: "settings" });
  });

  it("starts a new game", () => {
    const run = makeActor();
    run.actor.send({ type: "boot.ready", occupiedSlots: [], resumableSlots: [], skipMode: "read" });
    run.actor.send({ type: "newGame" });
    expect(run.commands.at(-1)?.type).toBe("session.newGame");
  });

  it("continues a saved game", () => {
    const run = makeActor();
    run.actor.send({
      type: "boot.ready",
      occupiedSlots: ["quick"],
      resumableSlots: ["quick"],
      skipMode: "read",
    });
    run.actor.send({ type: "continue" });
    expect(run.commands.at(-1)?.type).toBe("session.continue");
  });

  it("the title offers Continue until the last quick or auto save is deleted", () => {
    const run = makeActor();
    run.actor.send({
      type: "boot.ready",
      occupiedSlots: ["quick", "auto", 1],
      resumableSlots: ["quick", "auto"],
      skipMode: "read",
    });
    const before = run.commands.length;
    run.actor.send({ type: "slot.occupied", slot: "quick", occupied: false });
    expect(run.commands).toHaveLength(before);
    run.actor.send({ type: "slot.occupied", slot: "auto", occupied: false });
    expect(run.commands.slice(before)).toEqual([
      {
        type: "screen.show",
        screen: { _tag: "Title", canContinue: false, background: undefined },
      },
    ]);
    expect(run.actor.getSnapshot().context.occupiedSlots).toEqual([1]);
  });

  it("emits mode.changed entering auto", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    expect(run.commands.at(-1)).toEqual({ type: "mode.changed", mode: "auto" });
  });

  it("emits mode.changed leaving auto", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "toggleAuto" });
    expect(run.commands.at(-1)).toEqual({ type: "mode.changed", mode: "normal" });
  });

  it("emits mode.changed entering and leaving skip", () => {
    const run = playingActor();
    run.actor.send({ type: "toggleSkip" });
    expect(run.commands.at(-1)).toEqual({ type: "mode.changed", mode: "skip" });
    run.actor.send({ type: "toggleSkip" });
    expect(run.commands.at(-1)).toEqual({ type: "mode.changed", mode: "normal" });
  });

  it("emits mode.changed entering and leaving skipHold", () => {
    const run = playingActor();
    run.actor.send({ type: "skipHold", held: true });
    expect(run.commands.at(-1)).toEqual({ type: "mode.changed", mode: "skip" });
    run.actor.send({ type: "skipHold", held: false });
    expect(run.commands.at(-1)).toEqual({ type: "mode.changed", mode: "normal" });
  });

  it("derives a renderer view from a snapshot", () => {
    const run = playingActor();
    run.actor.send({ type: "openMenu" });
    const view = derivePlayerView(run.actor.getSnapshot());
    expect(view).toEqual({
      flow: "playing",
      story: "running",
      mode: "normal",
      overlay: "menu",
      countdownRemaining: undefined,
      uiHidden: false,
    });
  });

  it("derives choice from the nested story state", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: choiceAwait() });
    expect(derivePlayerView(run.actor.getSnapshot()).story).toBe("choice");
  });
  it("buffers an advance while typing when the presenter confirms lines, releasing at line.shown (§7.5)", () => {
    const run = makeActor();
    run.actor.send({
      type: "boot.ready",
      occupiedSlots: [],
      resumableSlots: [],
      confirmsLines: true,
      skipMode: "read",
    });
    run.actor.send({ type: "newGame" });
    run.actor.send({ type: "batch.started" });
    run.actor.send({ type: "line.typing", read: false, hasVoice: false });
    const before = run.commands.length;
    run.actor.send({ type: "advance" });
    expect(run.commands.slice(before)).toEqual([]);
    expect(run.actor.getSnapshot().value).toMatchObject({ story: "typing" });
    run.actor.send({ type: "line.shown", read: false, hasVoice: false });
    expect(commandTypes(run.commands.slice(before))).toEqual(["line.release"]);
    expect(run.actor.getSnapshot().value).toMatchObject({ story: "running" });
    // The next line types without a buffered confirm.
    run.actor.send({ type: "line.typing", read: false, hasVoice: false });
    run.actor.send({ type: "line.shown", read: false, hasVoice: false });
    expect(run.actor.getSnapshot().value).toMatchObject({ story: "shown" });
  });
  it("a buffered confirm in auto mode starts no auto timer (§7.5)", () => {
    const run = makeActor();
    run.actor.send({
      type: "boot.ready",
      occupiedSlots: [],
      resumableSlots: [],
      confirmsLines: true,
      skipMode: "read",
    });
    run.actor.send({ type: "newGame" });
    run.actor.send({ type: "batch.started" });
    run.actor.send({ type: "toggleAuto" });
    run.actor.send({ type: "line.typing", read: false, hasVoice: false });
    run.actor.send({ type: "advance" });
    const before = run.commands.length;
    run.actor.send({ type: "line.shown", read: false, hasVoice: false });
    expect(commandTypes(run.commands.slice(before))).toEqual(["line.release"]);
  });
  it("without confirmsLines an advance while typing still reveals", () => {
    const run = lineActor();
    run.actor.send({ type: "advance" });
    expect(run.commands.at(-1)?.type).toBe("line.reveal");
  });
  it("plays on from ended when a batch starts (§7.3)", () => {
    const run = playingActor();
    run.actor.send({ type: "batch.settled", await: { type: "ended", reason: "terminal" } });
    expect(derivePlayerView(run.actor.getSnapshot())).toMatchObject({
      flow: "ended",
      story: "ended",
    });
    run.actor.send({ type: "batch.started" });
    expect(derivePlayerView(run.actor.getSnapshot())).toMatchObject({
      flow: "playing",
      story: "running",
    });
  });
  it("accepts load.done from ended, halted and title and re-presents the await (§7.4)", () => {
    const ended = playingActor();
    ended.actor.send({ type: "batch.settled", await: { type: "ended", reason: "terminal" } });
    ended.actor.send({ type: "load.done", await: choiceAwait() });
    expect(derivePlayerView(ended.actor.getSnapshot())).toMatchObject({
      flow: "playing",
      story: "choice",
    });
    expect(commandTypes(ended.commands)).toContain("choice.show");

    const halted = playingActor();
    halted.actor.send({
      type: "batch.settled",
      await: { type: "halted", kind: "incomplete", message: "stuck" },
    });
    expect(derivePlayerView(halted.actor.getSnapshot()).flow).toBe("error");
    halted.actor.send({ type: "load.done", await: { type: "idle" } });
    expect(derivePlayerView(halted.actor.getSnapshot())).toMatchObject({
      flow: "playing",
      story: "idle",
    });
    expect(commandTypes(halted.commands)).toContain("idle.flow");

    const title = makeActor();
    title.actor.send({
      type: "boot.ready",
      occupiedSlots: [],
      resumableSlots: [],
      skipMode: "read",
    });
    title.actor.send({ type: "load.done", await: { type: "ended", reason: "terminal" } });
    expect(derivePlayerView(title.actor.getSnapshot())).toMatchObject({
      flow: "ended",
      story: "ended",
    });
    expect(title.commands).toContainEqual({
      type: "screen.show",
      screen: { _tag: "Ended", reason: "terminal" },
    });
  });
  it("survives seeded random action sequences without sending runtime input through overlays", () => {
    let seed = 0x12345678;
    const next = () => {
      seed = (seed * 1664525 + 1013904223) >>> 0;
      return seed;
    };
    const actions: ReadonlyArray<MachineEvent> = [
      { type: "advance" },
      { type: "toggleAuto" },
      { type: "toggleSkip" },
      { type: "skipHold", held: true },
      { type: "skipHold", held: false },
      { type: "rollback" },
      { type: "openMenu" },
      { type: "openBacklog" },
      { type: "openSave" },
      { type: "openLoad" },
      { type: "openSettings" },
      { type: "quickSave" },
      { type: "quickLoad" },
      { type: "hideUI" },
      { type: "choose", option: "x" },
      { type: "close" },
      { type: "newGame" },
      { type: "continue" },
      { type: "toTitle" },
      { type: "saveSlot", slot: 1 },
      { type: "loadSlot", slot: 1 },
      { type: "deleteSlot", slot: 1 },
      { type: "confirm", yes: true },
    ];
    for (let sequence = 0; sequence < 500; sequence += 1) {
      const run = makeActor();
      for (let step = 0; step < 50; step += 1) {
        const event = actions[next() % actions.length];
        const open = run.actor.getSnapshot().context.overlayStack.length > 0;
        const before = run.commands.length;
        if (event === undefined) continue;
        expect(() => run.actor.send(event)).not.toThrow();
        if (open)
          expect(
            run.commands.slice(before).some((command) => command.type === "session.send"),
          ).toBe(false);
      }
    }
  });
});
