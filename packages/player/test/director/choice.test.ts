/** A presenter whose choice menu fails, answers wrongly, or is closed under it. */
import { Deferred, Effect, Fiber, Logger } from "effect";
import { describe, expect, it } from "@effect/vitest";
import { join } from "node:path";
import { compileBundle, sessionRoot } from "../../../runtime/test/support.js";
import type { Bindings } from "../../src/bindings/schema.js";
import { flush, withHarness } from "./support.js";
import type { Harness, Options } from "./support.js";

const bindings: Bindings = {
  bindingsVersion: "0.55",
  canvas: { width: 1920, height: 1080 },
  flow: { newGame: { occasion: "visit" } },
};

/** Start the fixture and read on until its first choice (or past it). */
const atChoice = <A, E, R>(
  fixture: string,
  options: Options,
  use: (h: Harness) => Effect.Effect<A, E, R>,
) =>
  Effect.flatMap(compileBundle(join(sessionRoot, fixture, "project")), (bundle) =>
    withHarness(bundle, { bindings, ...options }, (h) =>
      h.action({ type: "newGame" }).pipe(Effect.andThen(read(h)), Effect.andThen(use(h))),
    ),
  );

const read = (h: Harness) =>
  Effect.gen(function* () {
    for (let i = 0; i < 100; i++) {
      const { story } = yield* h.view;
      if (story !== "typing" && story !== "shown" && story !== "running") return;
      yield* h.action({ type: "advance" });
    }
  });

/** The harness asks `shift` once per menu shown: `answer` gives each menu's answer. */
const menus = (answer: (shown: number) => string | undefined) => {
  const choices: string[] = [];
  let shown = 0;
  choices.shift = () => answer(++shown);
  return { choices, shown: () => shown };
};

const halted = (h: Harness) =>
  Effect.gen(function* () {
    expect(yield* h.view).toMatchObject({ flow: "error", story: "halted" });
    expect((yield* h.view).countdownRemaining).toBeUndefined();
    expect(h.screens.at(-1)).toMatchObject({ _tag: "Halted", message: "choice menu failed" });
    // A timed choice must not answer itself under the Halted screen.
    yield* h.tick(6000);
    expect((yield* h.session.current).await.type).toBe("awaitChoice");
  });

const logged = () => {
  const lines: string[] = [];
  const layer = Logger.layer([
    Logger.make(({ message, cause }) => lines.push(`${String(message)} ${String(cause)}`)),
  ]);
  return { lines, layer };
};

describe("a choice menu that cannot answer", () => {
  it.effect("halts the player when it throws", () => {
    const menu = menus(() => {
      throw new Error("menu broke");
    });
    return atChoice("timed-choice", { choices: menu.choices }, (h) =>
      Effect.gen(function* () {
        yield* halted(h);
        expect(menu.shown()).toBe(1);
      }),
    );
  });

  it.effect("halts the player when it fails", () =>
    atChoice("timed-choice", { menu: () => Effect.fail("menu refused to open") }, halted),
  );

  it.effect("halts at once on an option it was not given, naming the options", () => {
    const menu = menus(() => "nope");
    const log = logged();
    return atChoice("timed-choice", { choices: menu.choices }, (h) =>
      Effect.gen(function* () {
        yield* halted(h);
        expect(menu.shown()).toBe(1);
        expect(log.lines.join("\n")).toContain(
          'menu "knock" has no option "nope"; it has: open, wait',
        );
      }),
    ).pipe(Effect.provide(log.layer));
  });

  it.effect("halts the player when it interrupts itself", () => {
    const log = logged();
    return atChoice("timed-choice", { menu: () => Effect.interrupt }, (h) =>
      Effect.gen(function* () {
        yield* halted(h);
        expect(log.lines.join("\n")).toContain("choice menu failed");
      }),
    ).pipe(Effect.provide(log.layer));
  });

  it.effect("halts the player when its view cannot be built", () =>
    atChoice(
      "timed-choice",
      {
        cueFactory: (base) => ({
          ...base,
          choiceView: () => {
            throw new Error("no view");
          },
        }),
      },
      halted,
    ),
  );
});

/**
 * The first menu answers or breaks when `settle` is run, while the director's loop is held in a
 * save with `leave` queued ahead of whatever that menu then says.
 */
const settledLate = <A, E>(
  first: Effect.Effect<string>,
  settle: Effect.Effect<A>,
  leave: (h: Harness) => Effect.Effect<unknown, E>,
  then: (h: Harness) => Effect.Effect<void, E>,
) => {
  const saving = Deferred.makeUnsafe<void>();
  let held = false;
  let shown = 0;
  const menu = () => (++shown === 1 ? first : Effect.never);
  const capture = Effect.suspend(() => (held ? Deferred.await(saving) : Effect.void));
  return atChoice("timed-choice", { menu, capture }, (h) =>
    Effect.gen(function* () {
      held = true;
      yield* h.action({ type: "quickSave" });
      const left = yield* Effect.forkChild(leave(h));
      yield* flush;
      yield* settle;
      yield* flush;
      yield* Deferred.succeed(saving, undefined);
      yield* flush;
      yield* Fiber.join(left);
      yield* flush;
      yield* then(h);
    }),
  );
};

const load = (h: Harness) => Effect.flatMap(h.session.snapshot, (save) => h.director.restore(save));

/** Both queued at once: the loop is held, so there is nothing to wait for between them. */
const title = (h: Harness) =>
  h.director
    .actions({ type: "toTitle" })
    .pipe(Effect.andThen(h.director.actions({ type: "confirm", yes: true })));

const stillAsking = (h: Harness) =>
  Effect.gen(function* () {
    expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
    expect((yield* h.session.current).await.type).toBe("awaitChoice");
  });

describe("a choice menu the player has left", () => {
  const breaking = () => {
    const gate = Deferred.makeUnsafe<void>();
    return {
      first: Deferred.await(gate).pipe(Effect.andThen(Effect.die(new Error("menu broke")))),
      settle: Deferred.succeed(gate, undefined),
    };
  };

  it.effect("does not halt the loaded run when it fails late", () => {
    const menu = breaking();
    return settledLate(menu.first, menu.settle, load, stillAsking);
  });

  it.effect("does not cover the title when it fails late", () => {
    const menu = breaking();
    return settledLate(menu.first, menu.settle, title, (h) =>
      Effect.gen(function* () {
        expect((yield* h.view).flow).toBe("title");
        expect(h.screens.at(-1)).toMatchObject({ _tag: "Title" });
      }),
    );
  });

  it.effect("does not answer the loaded choice", () => {
    const gate = Deferred.makeUnsafe<string>();
    return settledLate(Deferred.await(gate), Deferred.succeed(gate, "open"), load, stillAsking);
  });
});

/** A menu that nothing but `hideChoice` releases. */
const releasedByHiding = () => {
  let release = Deferred.makeUnsafe<string>();
  let shown = 0;
  return {
    menu: () =>
      Effect.suspend(() => {
        shown++;
        release = Deferred.makeUnsafe<string>();
        return Effect.uninterruptible(Deferred.await(release));
      }),
    hide: Effect.suspend(() => Effect.asVoid(Deferred.succeed(release, "open"))),
    shown: () => shown,
  };
};

describe("a choice menu that only hiding releases", () => {
  it.effect("does not hold the player when the choice times out", () => {
    const menu = releasedByHiding();
    return atChoice("timed-choice", menu, (h) =>
      Effect.gen(function* () {
        yield* h.tick(5100);
        expect((yield* h.session.current).await.type).not.toBe("awaitChoice");
      }),
    );
  });

  it.effect("does not hold the player when an action answers", () => {
    const menu = releasedByHiding();
    return atChoice("timed-choice", menu, (h) =>
      Effect.gen(function* () {
        yield* h.action({ type: "choose", option: "open" });
        expect((yield* h.session.current).await.type).not.toBe("awaitChoice");
      }),
    );
  });

  it.effect("is shown again by a load", () => {
    const menu = releasedByHiding();
    return atChoice("timed-choice", menu, (h) =>
      Effect.gen(function* () {
        yield* load(h);
        yield* flush;
        expect(menu.shown()).toBe(2);
        yield* stillAsking(h);
        // Left open, it would hold the harness's scope.
        yield* h.action({ type: "choose", option: "open" });
      }),
    );
  });
});

describe("a choice menu that answers again or is closed", () => {
  it.effect("is waited for, with one warning, when nothing ends it", () => {
    const release = Deferred.makeUnsafe<string>();
    let shown = 0;
    const menu = () =>
      ++shown === 1 ? Effect.uninterruptible(Deferred.await(release)) : Effect.never;
    const log = logged();
    const warnings = () => log.lines.filter((line) => line.includes('for menu "knock" to end'));
    return atChoice("timed-choice", { menu }, (h) =>
      Effect.gen(function* () {
        yield* load(h);
        yield* h.tick(3100);
        expect(warnings()).toHaveLength(1);
        yield* h.tick(1000);
        expect(warnings()).toHaveLength(1);
        expect((yield* h.view).flow).toBe("playing");
        yield* Deferred.succeed(release, "open");
        yield* flush;
        expect(shown).toBe(2);
      }),
    ).pipe(Effect.provide(log.layer));
  });

  it.effect("has cleaned up before the next menu is shown", () => {
    const events: string[] = [];
    /** The first menu takes a second to clean up after itself. */
    const menu = () =>
      Effect.suspend(() => {
        const first = events.push("shown") === 1;
        const cleanUp = Effect.sleep(1000).pipe(
          Effect.andThen(Effect.sync(() => events.push("cleaned"))),
        );
        return Effect.never.pipe(Effect.onInterrupt(() => (first ? cleanUp : Effect.void)));
      });
    return atChoice("timed-choice", { menu }, (h) =>
      Effect.gen(function* () {
        const loaded = yield* Effect.forkChild(load(h));
        yield* h.tick(1100);
        yield* Fiber.join(loaded);
        yield* flush;
        expect(events).toEqual(["shown", "cleaned", "shown"]);
      }),
    );
  });

  it.effect("is asked again after answering an option that is spent", () => {
    // `take` is a once-choice: the hub comes back with it spent, and the runtime refuses it.
    const answers = ["take", "yes", "take", "leave"];
    const menu = menus((shown) => answers[shown - 1]);
    return atChoice("hub-once", { choices: menu.choices }, (h) =>
      Effect.gen(function* () {
        yield* read(h);
        expect(menu.shown()).toBe(4);
        expect((yield* h.view).flow).not.toBe("error");
        expect(h.screens.map((screen) => screen._tag)).not.toContain("Halted");
      }),
    );
  });

  it.effect("is shown again by a load, not reported", () => {
    const menu = menus(() => undefined);
    return atChoice("timed-choice", { choices: menu.choices }, (h) =>
      Effect.gen(function* () {
        const save = yield* h.session.snapshot;
        yield* h.director.restore(save);
        yield* flush;
        expect(menu.shown()).toBe(2);
        expect(yield* h.view).toMatchObject({ flow: "playing", story: "choice" });
        expect(h.screens.map((screen) => screen._tag)).not.toContain("Halted");
      }),
    );
  });

  it.effect("is interrupted when the choice times out, so that it cannot answer late", () => {
    let interrupted = 0;
    const open = () =>
      Effect.never.pipe(Effect.onInterrupt(() => Effect.sync(() => interrupted++)));
    return atChoice("timed-choice", { menu: open }, (h) =>
      Effect.gen(function* () {
        yield* h.tick(5100);
        expect(interrupted).toBe(1);
        expect((yield* h.view).flow).toBe("playing");
      }),
    );
  });
});
