/** A save that fails or cannot be read is told to the reader, and the story goes on. */
import { Effect, Logger } from "effect";
import { describe, expect, it } from "@effect/vitest";
import { join } from "node:path";
import { compileBundle, sessionRoot } from "../../../runtime/test/support.js";
import { defaultBindings, faults, withHarness } from "./support.js";
import type { Faults, Harness, Options } from "./support.js";

/** The door scene: one line, a choice that answers itself after 5 s, two more lines. */
const atDoor = <A, E, R>(options: Options, use: (h: Harness) => Effect.Effect<A, E, R>) =>
  Effect.flatMap(compileBundle(join(sessionRoot, "timed-choice", "project")), (bundle) =>
    withHarness(bundle, { bindings: defaultBindings, ...options }, (h) =>
      h.action({ type: "newGame" }).pipe(Effect.andThen(use(h))),
    ),
  );

/** Read on to the choice or the end. */
const read = (h: Harness) =>
  Effect.gen(function* () {
    for (let i = 0; i < 20; i++) {
      const { story } = yield* h.view;
      if (story !== "typing" && story !== "shown" && story !== "running") return;
      yield* h.action({ type: "advance" });
    }
  });

const newRun = (h: Harness) =>
  Effect.gen(function* () {
    yield* h.action({ type: "toTitle" });
    yield* h.action({ type: "confirm", yes: true });
    yield* h.action({ type: "newGame" });
  });

/** Answer the confirm a slot action asked. */
const confirmed = (
  h: Harness,
  type: "saveSlot" | "loadSlot" | "deleteSlot",
  slot: number | "quick",
) =>
  h
    .action({ type, slot })
    .pipe(Effect.andThen(h.action({ type: "confirm", yes: true })), Effect.asVoid);

const shown = (h: Harness) => h.screens.at(-1)?._tag;
const failingWrites = (prefix: string): Faults => ({
  ...faults(),
  write: (key) => key.startsWith(prefix),
});
/** The timed choice is still asked, counts on, and takes an answer. */
const stillAsked = (h: Harness, remaining: number) =>
  Effect.gen(function* () {
    expect(yield* h.view).toMatchObject({
      flow: "playing",
      story: "choice",
      overlay: "none",
      countdownRemaining: remaining,
    });
    yield* h.tick(1000);
    expect((yield* h.view).countdownRemaining).toBe(remaining - 1);
    yield* h.action({ type: "choose", option: "open" });
    expect((yield* h.session.current).await.type).not.toBe("awaitChoice");
  });

describe("an autosave or a lineage write that fails", () => {
  it.effect("is told once, and again only after one succeeded", () => {
    const store = failingWrites("save:auto");
    const failing = store.write;
    return atDoor({ faults: store }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        expect(h.notices).toEqual([{ _tag: "SaveFailed", slot: "auto" }]);
        store.write = () => false;
        yield* newRun(h);
        store.write = failing;
        yield* newRun(h);
        yield* read(h);
        expect(h.notices).toEqual([
          { _tag: "SaveFailed", slot: "auto" },
          { _tag: "SaveFailed", slot: "auto" },
        ]);
      }),
    );
  });

  it.effect("does not hold the story when the store refuses every write", () => {
    const store = { ...faults(), write: () => true };
    return atDoor({ faults: store }, (h) =>
      Effect.gen(function* () {
        expect((yield* h.view).story).toBe("shown");
        yield* read(h);
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
        yield* h.action({ type: "choose", option: "open" });
        yield* read(h);
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "idle" });
        expect(h.notices).toEqual([
          { _tag: "SaveFailed", slot: "auto" },
          { _tag: "ProgressNotSaved" },
        ]);
      }),
    );
  });

  it.effect("tells lost progress again once it was written in between", () => {
    const store = failingWrites("profile:");
    const failing = store.write;
    return atDoor({ faults: store }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        expect(h.notices).toEqual([{ _tag: "ProgressNotSaved" }]);
        store.write = () => false;
        yield* h.action({ type: "choose", option: "open" });
        yield* read(h);
        store.write = failing;
        yield* newRun(h);
        yield* read(h);
        // The other branch: a line not read before.
        yield* h.action({ type: "choose", option: "wait" });
        yield* read(h);
        expect(h.notices).toEqual([{ _tag: "ProgressNotSaved" }, { _tag: "ProgressNotSaved" }]);
      }),
    );
  });
});

describe("a save the reader asked for that fails", () => {
  it.effect("leaves the line up after a quick save", () => {
    const store = failingWrites("save:quick");
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* h.action({ type: "quickSave" });
        expect(h.notices).toEqual([{ _tag: "SaveFailed", slot: "quick" }]);
        expect(shown(h)).not.toBe("Halted");
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "shown", overlay: "none" });
        yield* read(h);
        expect((yield* h.view).story).toBe("choice");
      }),
    );
  });

  it.effect("leaves the save screen open over the line after a slot save", () => {
    const store = failingWrites("save:1");
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* h.action({ type: "openSave" });
        yield* h.action({ type: "saveSlot", slot: 1 });
        expect(h.notices).toEqual([{ _tag: "SaveFailed", slot: 1 }]);
        expect(shown(h)).toBe("SaveLoad");
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "shown" });
        expect((yield* h.view).overlay).toBe("saveLoad");
        yield* h.action({ type: "close" });
        yield* read(h);
        expect((yield* h.view).story).toBe("choice");
      }),
    );
  });

  it.effect("leaves a timed choice counting after a quick save", () => {
    const store = failingWrites("save:quick");
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.tick(1000);
        yield* h.action({ type: "quickSave" });
        expect(h.notices).toEqual([{ _tag: "SaveFailed", slot: "quick" }]);
        yield* stillAsked(h, 4);
      }),
    );
  });

  it.effect("leaves the save screen and the paused countdown after a slot save", () => {
    const store = failingWrites("save:1");
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.tick(1000);
        yield* h.action({ type: "openSave" });
        yield* h.action({ type: "saveSlot", slot: 1 });
        yield* h.tick(1000);
        expect(h.notices).toEqual([{ _tag: "SaveFailed", slot: 1 }]);
        expect(yield* h.view).toMatchObject({ overlay: "saveLoad", countdownRemaining: 4 });
        yield* h.action({ type: "close" });
        yield* stillAsked(h, 4);
      }),
    );
  });

  it.effect("runs the countdown on after a confirmed overwrite", () => {
    const store = faults();
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.action({ type: "openSave" });
        yield* h.action({ type: "saveSlot", slot: 1 });
        store.write = (key) => key.startsWith("save:1");
        yield* confirmed(h, "saveSlot", 1);
        expect(h.notices).toEqual([{ _tag: "SaveFailed", slot: 1 }]);
        yield* stillAsked(h, 5);
      }),
    );
  });

  it.effect("tells a delete that fails", () => {
    const store = faults();
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.action({ type: "openSave" });
        yield* h.action({ type: "saveSlot", slot: 1 });
        store.write = (key) => key.startsWith("save:1");
        yield* confirmed(h, "deleteSlot", 1);
        expect(h.notices).toEqual([{ _tag: "DeleteFailed", slot: 1 }]);
        expect(shown(h)).not.toBe("Halted");
        yield* stillAsked(h, 5);
      }),
    );
  });

  it.effect("tells settings that could not be written", () => {
    const store = failingWrites("profile:");
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* h.action({ type: "setSettings", settings: { textSpeed: 10 } });
        yield* h.tick(1);
        expect(h.notices).toEqual([{ _tag: "SettingsNotSaved" }]);
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "shown" });
      }),
    );
  });
});

describe("a save that cannot be read", () => {
  it.effect("leaves the running story as it was when it is loaded", () => {
    return atDoor({ autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.action({ type: "openSave" });
        yield* h.action({ type: "saveSlot", slot: 1 });
        yield* h.action({ type: "close" });
        yield* h.kv.set("save:1", "{");
        yield* h.tick(1000);
        const hidden = h.hiddenChoices();
        yield* h.action({ type: "openLoad" });
        yield* confirmed(h, "loadSlot", 1);
        expect(h.notices).toEqual([{ _tag: "LoadFailed", slot: 1 }]);
        expect(shown(h)).not.toBe("Halted");
        expect(h.hiddenChoices()).toBe(hidden);
        yield* stillAsked(h, 4);
      }),
    );
  });

  it.effect("does not stop the line being typed", () => {
    return atDoor({ autosave: false, typing: true }, (h) =>
      Effect.gen(function* () {
        yield* h.kv.set("save:quick", "{");
        yield* h.action({ type: "quickLoad" });
        yield* h.action({ type: "confirm", yes: true });
        expect(h.notices).toEqual([{ _tag: "LoadFailed", slot: "quick" }]);
        expect((yield* h.view).story).toBe("typing");
        yield* h.confirmLine;
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "shown" });
        // Auto play goes on: the confirm of a load stops its timer, the failed load runs it again.
        yield* h.action({ type: "setSettings", settings: { autoDelay: 1 } });
        yield* h.action({ type: "toggleAuto" });
        yield* h.action({ type: "quickLoad" });
        yield* h.action({ type: "confirm", yes: true });
        yield* h.tick(1000);
        expect((yield* h.view).story).toBe("choice");
      }),
    );
  });

  it.effect("returns to the title from Continue and from the load screen", () => {
    return atDoor({ autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* h.action({ type: "quickSave" });
        yield* h.action({ type: "toTitle" });
        yield* h.action({ type: "confirm", yes: true });
        yield* h.kv.set("save:quick", "{");
        yield* h.action({ type: "continue" });
        expect(h.notices).toEqual([{ _tag: "LoadFailed", slot: "quick" }]);
        expect(shown(h)).toBe("Title");
        expect((yield* h.view).flow).toBe("title");
        yield* h.action({ type: "openLoad" });
        yield* confirmed(h, "loadSlot", "quick");
        expect((yield* h.view).flow).toBe("title");
        expect(h.notices).toHaveLength(2);
        yield* h.action({ type: "newGame" });
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "shown" });
      }),
    );
  });
});

describe("an index that cannot be read", () => {
  it.effect("is said by the save and the load screen", () => {
    const store = faults();
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        store.read = (key) => key.startsWith("save:");
        yield* h.action({ type: "openSave" });
        expect(h.screens.at(-1)).toMatchObject({
          _tag: "SaveLoad",
          mode: "save",
          indexUnreadable: true,
        });
        yield* h.action({ type: "close" });
        yield* h.action({ type: "openLoad" });
        expect(h.screens.at(-1)).toMatchObject({ mode: "load", indexUnreadable: true });
      }),
    );
  });

  it.effect("is told from Continue, which stays at the title", () => {
    const store = faults();
    return atDoor({ faults: store, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* h.action({ type: "quickSave" });
        yield* h.action({ type: "toTitle" });
        yield* h.action({ type: "confirm", yes: true });
        store.read = (key) => key.startsWith("save:");
        yield* h.action({ type: "continue" });
        expect(h.notices).toEqual([{ _tag: "LoadFailed", slot: undefined }]);
        expect((yield* h.view).flow).toBe("title");
        expect(shown(h)).toBe("Title");
      }),
    );
  });
});

describe("telling the reader", () => {
  const quickSaveOver = (options: Options) =>
    atDoor({ faults: failingWrites("save:quick"), autosave: false, ...options }, (h) =>
      Effect.gen(function* () {
        yield* h.action({ type: "quickSave" });
        yield* read(h);
        yield* h.action({ type: "choose", option: "open" });
        yield* read(h);
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "idle" });
      }),
    );

  it.effect("never holds the story", () => quickSaveOver({ notify: Effect.never }));

  it.effect("never halts it", () => quickSaveOver({ notify: Effect.die(new Error("no notice")) }));

  it.effect("is a log line for a presenter without notify", () => {
    const lines: string[] = [];
    const log = Logger.layer([
      Logger.make(({ logLevel, message }) => lines.push(`${logLevel} ${String(message)}`)),
    ]);
    return quickSaveOver({ notify: false }).pipe(
      Effect.provide(log),
      Effect.andThen(
        Effect.sync(() =>
          expect(lines).toContainEqual(expect.stringContaining("Warn save failed")),
        ),
      ),
    );
  });
});
