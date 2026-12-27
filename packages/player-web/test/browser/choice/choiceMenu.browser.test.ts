import { Effect, Fiber, Stream } from "effect";
import { Container, Text } from "pixi.js";
import { describe, expect, it, vi } from "vitest";
import type { ChoiceView } from "@lute-lang/player";
import type { Theme } from "../../../src/engine/types.js";
import { ChoiceMenu } from "../../../src/choice/choiceMenu.js";
import { instantWorld } from "../../support/instantWorld.js";

const theme: Theme = {
  font: "sans-serif",
  text: 0xffffff,
  accent: 0xffcc66,
  panel: 0x111122,
  panelAlpha: 0.9,
  readText: 0x99aacc,
};

const menu: ChoiceView = {
  id: "menu-1",
  construct: "branch",
  prompt: "Choose",
  timeout: 10,
  default: "first",
  options: [
    { id: "first", text: "First way", exit: false, once: false, verdict: "open" },
    { id: "closed", text: "Closed way", exit: false, once: false, verdict: "closed" },
    { id: "third", text: "Third way", exit: true, once: false, verdict: "open" },
  ],
};

describe("ChoiceMenu browser scene", () => {
  it("shows disabled options without selecting them", () => {
    const entity = new ChoiceMenu(new Container(), theme, instantWorld());
    expect(entity.target.visible).toBe(false);
  });

  it("renders the prompt and the authored option text, not option ids", async () => {
    const entity = new ChoiceMenu(new Container(), theme, instantWorld());
    const result = Effect.runPromise(entity.show(menu, Stream.empty));
    const texts: string[] = [];
    const collect = (node: Container): void => {
      if (node instanceof Text) texts.push(node.text);
      for (const child of node.children) collect(child);
    };
    collect(entity.target);
    expect(texts).toEqual(
      expect.arrayContaining(["Choose", "First way", "Closed way", "Third way"]),
    );
    expect(texts).not.toContain("first");
    entity.handleKey("1");
    await expect(result).resolves.toBe("first");
  });

  it("supports keyboard navigation and enter", async () => {
    const entity = new ChoiceMenu(new Container(), theme, instantWorld());
    const result = Effect.runPromise(entity.show(menu, Stream.empty));
    entity.handleKey("ArrowDown");
    entity.handleKey("Enter");
    await expect(result).resolves.toBe("third");
  });

  it("stops reading the countdown with its menu, answered or interrupted", async () => {
    let reads = 0;
    const remaining = Stream.fromEffectRepeat(
      Effect.andThen(
        Effect.sleep(5),
        Effect.sync(() => ++reads),
      ),
    );
    /** Long enough for many reads of a reader still running. */
    const readsLater = async () => {
      const before = reads;
      await new Promise((resolve) => setTimeout(resolve, 60));
      return reads - before;
    };
    const entity = new ChoiceMenu(new Container(), theme, instantWorld());

    const answered = Effect.runPromise(entity.show(menu, remaining));
    await vi.waitFor(() => expect(reads).toBeGreaterThan(0));
    entity.handleKey("1");
    await answered;
    expect(await readsLater()).toBe(0);

    const left = Effect.runFork(entity.show(menu, remaining));
    const before = reads;
    await vi.waitFor(() => expect(reads).toBeGreaterThan(before));
    await Effect.runPromise(Fiber.interrupt(left));
    expect(await readsLater()).toBe(0);
  });

  it("supports digit selection", async () => {
    const entity = new ChoiceMenu(new Container(), theme, instantWorld());
    const result = Effect.runPromise(entity.show(menu, Stream.empty));
    entity.handleKey("3");
    await expect(result).resolves.toBe("third");
  });
  it("takes no input while it leaves, and takes it again when shown again", async () => {
    // Behaviours that never end: the exit stays in flight.
    const entity = new ChoiceMenu(new Container(), theme, {
      ...instantWorld(),
      run: () => Effect.never,
    });
    const first = Effect.runPromise(entity.show(menu, Stream.empty));
    entity.handleKey("1");
    await expect(first).resolves.toBe("first");
    expect(entity.target.visible).toBe(true);
    expect(entity.target.eventMode).toBe("none");
    const second = Effect.runPromise(entity.show(menu, Stream.empty));
    expect(entity.target.eventMode).toBe("static");
    entity.handleKey("3");
    await expect(second).resolves.toBe("third");
  });

  it("selects by keyboard and ignores disabled options", async () => {
    const menuEntity = new ChoiceMenu(new Container(), theme, instantWorld());
    const result = Effect.runPromise(menuEntity.show(menu, Stream.make(10, 3)));
    menuEntity.handleKey("ArrowDown");
    menuEntity.handleKey("Enter");
    await expect(result).resolves.toBe("third");
  });

  it("selects by digit and follows countdown remaining", async () => {
    const menuEntity = new ChoiceMenu(new Container(), theme, instantWorld());
    const result = Effect.runPromise(menuEntity.show(menu, Stream.make(10)));
    menuEntity.setRemaining(5);
    menuEntity.setRemaining(2);
    menuEntity.handleKey("3");
    await expect(result).resolves.toBe("third");
    await Effect.runPromise(menuEntity.hide);
    expect(menuEntity.target.visible).toBe(false);
  });
});
