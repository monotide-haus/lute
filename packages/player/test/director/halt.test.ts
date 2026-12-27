/** Whatever puts up the Halted screen stops the choice, its countdown and what would follow. */
import { Deferred, Effect, Fiber, Logger } from "effect";
import { describe, expect, it } from "@effect/vitest";
import { join } from "node:path";
import { compileBundle, sessionRoot } from "../../../runtime/test/support.js";
import type { Bindings } from "../../src/bindings/schema.js";
import { quayProject } from "../fixtures.js";
import { flush, withHarness } from "./support.js";
import type { Harness, Options } from "./support.js";

const bindings: Bindings = {
  bindingsVersion: "0.55",
  canvas: { width: 1920, height: 1080 },
  flow: { newGame: { occasion: "visit" } },
  voice: { pattern: "voice/{voiceKey}.ogg" },
};
const silent = Effect.die(new Error("no sound"));

/** Start the door scene: one line, then a choice that answers itself after 5 s. */
const atDoor = <A, E, R>(options: Options, use: (h: Harness) => Effect.Effect<A, E, R>) =>
  Effect.flatMap(compileBundle(join(sessionRoot, "timed-choice", "project")), (bundle) =>
    withHarness(bundle, { bindings, ...options }, (h) =>
      h.action({ type: "newGame" }).pipe(Effect.andThen(use(h))),
    ),
  );

const read = (h: Harness) =>
  Effect.gen(function* () {
    for (let i = 0; i < 20; i++) {
      const { story } = yield* h.view;
      if (story !== "typing" && story !== "shown" && story !== "running") return;
      yield* h.action({ type: "advance" });
    }
  });

const replay = (h: Harness) => h.action({ type: "replayVoice", lineId: "x", voiceKey: "x" });

/** A save the reader asks for fails; it halts the run unless the run has ended. */
const failingSave = (h: Harness, save: ReturnType<typeof breaking>) =>
  save.broken.pipe(Effect.andThen(h.action({ type: "quickSave" })));

const shown = (h: Harness) => h.screens.at(-1)?._tag;

/** A `capture` that holds the director's loop in a save until released. */
const holding = ({ thenFailing = false } = {}) => {
  const gate = Deferred.makeUnsafe<void>();
  let held = false;
  let saves = 0;
  return {
    capture: Effect.suspend(() => {
      if (!held) return Effect.void;
      return ++saves > 1 && thenFailing ? Effect.die(new Error("no frame")) : Deferred.await(gate);
    }),
    hold: (h: Harness) =>
      Effect.suspend(() => {
        held = true;
        return h.action({ type: "quickSave" });
      }),
    release: Deferred.succeed(gate, undefined).pipe(Effect.andThen(flush)),
    /** The held save fails instead. */
    breakDown: Deferred.die(gate, new Error("no frame")).pipe(Effect.andThen(flush)),
  };
};

/** A `capture` that fails once `broken` is run, and with it every save after. */
const breaking = () => {
  let broken = false;
  return {
    capture: Effect.suspend(() => (broken ? Effect.die(new Error("no frame")) : Effect.void)),
    broken: Effect.sync(() => {
      broken = true;
    }),
  };
};

describe("a failure that shows the Halted screen", () => {
  it.effect("stops a timed choice and its countdown", () => {
    const save = breaking();
    return atDoor({ capture: save.capture }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.tick(1000);
        yield* failingSave(h, save);
        expect(shown(h)).toBe("Halted");
        yield* h.tick(6000);
        yield* h.action({ type: "choose", option: "open" });
        expect((yield* h.session.current).await.type).toBe("awaitChoice");
        expect(yield* h.view).toMatchObject({ flow: "error", story: "halted" });
        expect((yield* h.view).countdownRemaining).toBeUndefined();
        expect(h.hiddenChoices()).toBeGreaterThan(0);
      }),
    );
  });

  it.effect("stops the batch being presented", () => {
    const save = breaking();
    return atDoor({ capture: save.capture, typing: true }, (h) =>
      Effect.gen(function* () {
        expect((yield* h.view).story).toBe("typing");
        yield* failingSave(h, save);
        yield* h.confirmLine;
        expect(yield* h.view).toMatchObject({ flow: "error", story: "halted" });
        expect(h.lines).toHaveLength(1);
        expect(shown(h)).toBe("Halted");
      }),
    );
  });

  it.effect("takes down the overlay it replaced, so that closing cannot hide it", () => {
    const save = breaking();
    return atDoor({ capture: save.capture }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.action({ type: "openSave" });
        yield* save.broken;
        yield* h.action({ type: "saveSlot", slot: 1 });
        const hidden = h.hiddenScreens();
        yield* h.action({ type: "close" });
        expect((yield* h.view).overlay).toBe("none");
        expect(h.hiddenScreens()).toBe(hidden);
        expect(shown(h)).toBe("Halted");
      }),
    );
  });

  it.effect("is left by a load, which runs the countdown anew", () => {
    const save = breaking();
    return atDoor({ capture: save.capture }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        const saved = yield* h.session.snapshot;
        yield* failingSave(h, save);
        yield* h.director.restore(saved);
        yield* flush;
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
        yield* h.tick(5100);
        expect((yield* h.session.current).await.type).not.toBe("awaitChoice");
      }),
    );
  });

  it.effect("is left by the title and a new game", () => {
    const save = breaking();
    return atDoor({ capture: save.capture }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* failingSave(h, save);
        yield* h.action({ type: "toTitle" });
        yield* h.action({ type: "confirm", yes: true });
        expect((yield* h.view).flow).toBe("title");
        expect((yield* h.view).countdownRemaining).toBeUndefined();
        yield* h.action({ type: "newGame" });
        expect((yield* h.view).countdownRemaining).toBeUndefined();
        yield* read(h);
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
      }),
    );
  });

  it.effect("is not shown at the end of a run, where the failure only logs", () => {
    const save = breaking();
    return Effect.flatMap(compileBundle(quayProject), (bundle) =>
      withHarness(bundle, { bindings, choices: ["dock"], capture: save.capture }, (h) =>
        Effect.gen(function* () {
          yield* h.action({ type: "newGame" });
          yield* read(h);
          yield* read(h);
          yield* failingSave(h, save);
          expect(yield* h.view).toMatchObject({ flow: "ended", story: "ended" });
          expect(h.screens.at(-1)).toMatchObject({ _tag: "Ended" });
        }),
      ),
    );
  });
});

describe("a voice replay that fails", () => {
  const logged = () => {
    const lines: string[] = [];
    const layer = Logger.layer([
      Logger.make(({ logLevel, message }) => lines.push(`${logLevel} ${String(message)}`)),
    ]);
    return { lines, layer };
  };

  it.effect("is logged, and the timed choice under it goes on", () => {
    const log = logged();
    return atDoor({ voice: silent }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* replay(h);
        expect(log.lines).toContain("Warn voice replay failed");
        expect(shown(h)).not.toBe("Halted");
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
        yield* h.tick(5100);
        expect((yield* h.session.current).await.type).not.toBe("awaitChoice");
      }),
    ).pipe(Effect.provide(log.layer));
  });

  it.effect("leaves the backlog it was asked from open", () =>
    atDoor({ voice: silent }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.action({ type: "openBacklog" });
        yield* replay(h);
        expect((yield* h.view).overlay).toBe("backlog");
        expect(shown(h)).toBe("Backlog");
      }),
    ),
  );
});

describe("what was queued for the state a load left", () => {
  const loadOver = (
    options: Options,
    meanwhile: (h: Harness) => Effect.Effect<unknown>,
    queuedFirst: (h: Harness) => Effect.Effect<unknown> = () => Effect.void,
  ) => {
    const loop = holding({ thenFailing: true });
    return atDoor({ ...options, capture: loop.capture }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        const save = yield* h.session.snapshot;
        yield* loop.hold(h);
        yield* queuedFirst(h);
        const restored = yield* Effect.forkChild(h.director.restore(save));
        yield* flush;
        yield* meanwhile(h);
        yield* loop.release;
        yield* Fiber.join(restored);
        yield* flush;
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
        expect((yield* h.session.current).await.type).toBe("awaitChoice");
      }),
    );
  };

  it.effect("does not time the loaded choice out", () => loadOver({}, (h) => h.tick(6000)));

  it.effect("does not halt the loaded run", () =>
    loadOver(
      {},
      () => Effect.void,
      (h) => h.action({ type: "quickSave" }),
    ),
  );
});

/** The reader confirms each line; a batch settles with nothing asked of the director's loop. */
const paced: Options = { typing: true, linePacing: "presenter", autosave: false };

const stillHalted = (h: Harness) =>
  Effect.gen(function* () {
    yield* h.tick(6000);
    expect(yield* h.view).toMatchObject({ flow: "error", story: "halted" });
    expect((yield* h.view).countdownRemaining).toBeUndefined();
    expect((yield* h.session.current).await.type).toBe("awaitChoice");
    expect(shown(h)).toBe("Halted");
  });

describe("what was queued behind the loop is not overtaken", () => {
  it.effect("a batch that ended during a failing save does not ask under the Halted screen", () => {
    const loop = holding();
    return atDoor({ ...paced, capture: loop.capture }, (h) =>
      Effect.gen(function* () {
        yield* loop.hold(h);
        yield* h.confirmLine;
        yield* loop.breakDown;
        yield* stillHalted(h);
      }),
    );
  });

  it.effect("a batch that ended before a load does not settle over the loaded run", () => {
    const loop = holding();
    return atDoor({ ...paced, capture: loop.capture }, (h) =>
      Effect.gen(function* () {
        yield* h.confirmLine;
        const save = yield* h.session.snapshot;
        yield* h.action({ type: "choose", option: "open" });
        yield* loop.hold(h);
        const restored = yield* Effect.forkChild(h.director.restore(save));
        yield* flush;
        yield* h.confirmLine;
        yield* h.confirmLine;
        yield* loop.release;
        yield* Fiber.join(restored);
        yield* flush;
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
      }),
    );
  });

  it.effect("a refused answer is not asked again under the Halted screen", () => {
    const save = breaking();
    return atDoor({ capture: save.capture }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* save.broken;
        yield* h.director.actions({ type: "choose", option: "nope" });
        yield* h.director.actions({ type: "quickSave" });
        yield* flush;
        yield* stillHalted(h);
      }),
    );
  });

  it.effect("a slot load is finished before a failing save after it halts the run", () => {
    const save = breaking();
    return atDoor({ capture: save.capture }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        yield* h.action({ type: "quickSave" });
        yield* h.action({ type: "quickLoad" });
        yield* save.broken;
        yield* h.director.actions({ type: "confirm", yes: true });
        yield* h.director.actions({ type: "quickSave" });
        yield* flush;
        yield* stillHalted(h);
      }),
    );
  });
});

describe("a reader's answer queued for what was left", () => {
  /** At the choice, with the loop held in a save: `leave` is queued, then a pick of the old menu. */
  const pickBehind = (leave: (h: Harness) => Effect.Effect<unknown, unknown>) => {
    const loop = holding();
    return atDoor({ capture: loop.capture, autosave: false }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        const save = yield* h.session.snapshot;
        yield* loop.hold(h);
        const left = yield* Effect.forkChild(leave(h));
        yield* flush;
        yield* h.director.actions({ type: "choose", option: "open" });
        yield* loop.release;
        yield* Fiber.join(left);
        yield* flush;
        expect((yield* h.session.current).logLength).toBe(save.log.length);
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
      }),
    );
  };

  it.effect("does not answer the loaded choice", () =>
    pickBehind((h) => Effect.flatMap(h.session.snapshot, (save) => h.director.restore(save))),
  );

  it.effect("does not answer the choice a rollback restores", () => {
    const loop = holding();
    return atDoor({ ...paced, capture: loop.capture }, (h) =>
      Effect.gen(function* () {
        yield* h.confirmLine;
        yield* h.action({ type: "choose", option: "open" });
        yield* loop.hold(h);
        yield* h.director.actions({ type: "rollback" });
        yield* h.director.actions({ type: "choose", option: "wait" });
        yield* loop.release;
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
        expect((yield* h.session.current).await.type).toBe("awaitChoice");
      }),
    );
  });
});
