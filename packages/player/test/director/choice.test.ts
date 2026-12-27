/** A presenter whose choice menu fails, answers wrongly, or is closed under it. */
import { Effect, Logger } from "effect";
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
});

describe("a choice menu that answers again or is closed", () => {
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
