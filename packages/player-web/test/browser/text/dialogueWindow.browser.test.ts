import { Effect } from "effect";
import { CanvasTextMetrics, Container, Graphics, Text, TextStyle } from "pixi.js";
import { describe, expect, it } from "vitest";
import type { LineView, Settings } from "@lute-lang/player";
import type { Behaviour, Theme, WorldShape } from "../../../src/engine/types.js";
import { DialogueWindow } from "../../../src/text/dialogueWindow.js";
import { layoutStyledRuns } from "../../../src/text/richText.js";
import { buildRevealTimeline } from "../../../src/text/segments.js";

const theme: Theme = {
  font: "sans-serif",
  text: 0xffffff,
  accent: 0xffcc66,
  panel: 0x111122,
  panelAlpha: 0.9,
  readText: 0x99aacc,
};

const settings: Settings = {
  textSpeed: 8,
  autoDelay: 0,
  skipMode: "read",
  volumes: { master: 1, music: 1, sfx: 1, voice: 1 },
  locale: "en",
  windowOpacity: 0.8,
  readColour: true,
  rollbackDepth: 10,
};

const line: LineView = {
  lineId: "line-1",
  voiceKey: "",
  role: "dialogue",
  speaker: "alice",
  speakerName: "Alice",
  segments: [{ _tag: "Text", text: "Hello world", styles: [] }],
  read: false,
};

/**
 * A world that steps each behaviour once by a quarter second when it starts
 * (enough to finish a 0.16 s exit, not a 0.28 s enter or a typewriter) and
 * finishes or cancels per target like the real one.
 */
const worldFor = (): WorldShape => {
  const active = new Map<Container, Behaviour[]>();
  const end = (target: Container | undefined, how: "finish" | "dispose"): void => {
    for (const [key, behaviours] of [...active]) {
      if (target !== undefined && key !== target) continue;
      active.delete(key);
      for (const behaviour of behaviours) {
        if (how === "finish") behaviour.finish();
        behaviour.dispose();
      }
    }
  };
  const launch: WorldShape["launch"] = (target, behaviour) => {
    if (behaviour.update(0.25) === "done") return behaviour.dispose();
    active.set(target, [...(active.get(target) ?? []), behaviour]);
  };
  return {
    run: (target, behaviour) => Effect.sync(() => launch(target, behaviour)),
    launch,
    finishAll: (target) => Effect.sync(() => end(target, "finish")),
    cancel: (target) => Effect.sync(() => end(target, "dispose")),
    cancelNow: (target) => end(target, "dispose"),
    size: Effect.sync(() => [...active.values()].reduce((sum, list) => sum + list.length, 0)),
  };
};

describe("DialogueWindow browser scene", () => {
  it("renders the speaker name above a reusable plate background", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    await Effect.runPromise(entity.show(line, settings, "skip"));
    const plate = entity.target.children[1]?.children[0];
    const name = entity.target.children[1]?.children[1];
    expect(plate).toBeInstanceOf(Graphics);
    expect(name).toBeInstanceOf(Text);
    expect((name as Text).text).toBe("Alice");
    entity.relayout({ width: 1920, height: 1080 });
    expect(entity.target.children[1]?.children).toHaveLength(2);
    expect(entity.target.children[1]?.children[0]).toBe(plate);
  });

  it("shows the cast display name, coloured by the speaker id, for a line with emotion and variant", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme, {
      nameColors: { edda: 0x66ccff },
    });
    const cast: LineView = {
      ...line,
      speaker: "edda",
      speakerName: "에다",
      emotion: "happy",
      variant: "wet",
    };
    await Effect.runPromise(entity.show(cast, settings, "skip"));
    const name = entity.target.children[1]?.children[1];
    expect(name).toBeInstanceOf(Text);
    expect((name as Text).text).toBe("에다");
    expect((name as Text).style.fill).toBe(0x66ccff);
  });

  it("progressively reveals text", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    await Effect.runPromise(entity.show(line, settings, "normal"));
    expect(entity.target.children[2]?.children[0]).toBeDefined();
  });

  it("reveal completes the typewriter", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    await Effect.runPromise(entity.show(line, settings, "normal"));
    await Effect.runPromise(entity.reveal);
    expect(entity.target.children[2]?.children[0]).toBeDefined();
  });

  it("applies the speaker name color", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme, {
      nameColors: { alice: 0x66ccff },
    });
    await Effect.runPromise(entity.show(line, settings, "skip"));
    expect(entity.target.children[1]?.children[1]).toBeDefined();
  });
  it("renders speaker and progressively reveals text, then reveals", async () => {
    const parent = new Container();
    const entity = new DialogueWindow(parent, worldFor(), theme, {
      nameColors: { alice: 0x66ccff },
    });
    await Effect.runPromise(entity.show(line, settings, "normal"));
    expect(entity.target.visible).toBe(true);
    expect(parent.children).toHaveLength(1);
    expect(entity.target.children[1]?.visible).toBe(true);
    await Effect.runPromise(entity.reveal);
    expect(entity.target.children[2]?.children[0]).toBeDefined();
    entity.setOpacity(0.4);
    expect(entity.target.children[0]?.alpha).toBe(0.4);
    entity.setHidden(true);
    expect(entity.target.visible).toBe(false);
  });

  it("clears the text area", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    await Effect.runPromise(entity.show(line, settings, "skip"));
    await Effect.runPromise(entity.clear);
    expect(entity.target.children[2]?.children).toHaveLength(0);
  });

  it("sets opacity", () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    entity.setOpacity(0.4);
    expect(entity.target.children[0]?.alpha).toBe(0.4);
  });

  it("sets hidden state", () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    entity.setHidden(true);
    expect(entity.target.visible).toBe(false);
  });

  it("applies read tint", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    await Effect.runPromise(entity.show({ ...line, read: true }, settings, "skip"));
    expect(entity.target.children[2]?.children[0]).toBeDefined();
  });

  it("hides the name plate for narration and clears the text area", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    const narration = { ...line, speakerName: "", role: "os", read: true };
    await Effect.runPromise(entity.show(narration, settings, "skip"));
    expect(entity.target.children[1]?.visible).toBe(false);
    expect(entity.target.children[2]?.children[0]).toBeDefined();
    await Effect.runPromise(entity.clear);
    expect(entity.target.children[2]?.children).toHaveLength(0);
  });

  it("relayouts the panel and updates visibility", () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    entity.relayout({ width: 1920, height: 1080 });
    entity.setHidden(true);
    expect(entity.target.visible).toBe(false);
    entity.setHidden(false);
    expect(entity.target.visible).toBe(true);
  });

  it("styles mono and parenthesizes os role names", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    await Effect.runPromise(entity.show({ ...line, role: "mono" }, settings, "skip"));
    const name = entity.target.children[1]?.children[1];
    expect(name instanceof Text).toBe(true);
    if (name instanceof Text) expect(name.text).toBe("Alice");
    await Effect.runPromise(entity.show({ ...line, role: "os" }, settings, "skip"));
    const osName = entity.target.children[1]?.children[1];
    expect(osName instanceof Text).toBe(true);
    if (osName instanceof Text) expect(osName.text).toBe("(Alice)");
  });

  it("styles voice-over role", async () => {
    const entity = new DialogueWindow(new Container(), worldFor(), theme);
    await Effect.runPromise(entity.show({ ...line, role: "vo" }, settings, "skip"));
    expect(entity.target.children[1]?.children[1]).toBeDefined();
  });
});

describe("lines with inline text styles", () => {
  const textStyles = {
    emphasis: { fontWeight: "bold" as const, color: 0xff0000 },
    whisper: { fontStyle: "italic" as const, alpha: 0.6, scale: 0.9, letterSpacing: 2 },
  };
  const styled: LineView = {
    ...line,
    segments: [
      { _tag: "Text", text: "You look ", styles: [] },
      { _tag: "Text", text: "tired", styles: ["emphasis"] },
      { _tag: "Text", text: ". Slow down.", styles: [] },
      { _tag: "Text", text: " Rest.", styles: ["whisper"] },
    ],
  };
  const windowFor = (): DialogueWindow =>
    new DialogueWindow(new Container(), worldFor(), theme, { textStyles });
  const runsOf = (entity: DialogueWindow): ReadonlyArray<Text> =>
    entity.target.children[2]?.children.filter((child): child is Text => child instanceof Text) ??
    [];

  /** Each run starts where the one before it on its visual line ends: no overlap, no gap. */
  const expectContinuous = (runs: ReadonlyArray<Text>): void => {
    for (const [index, run] of runs.entries()) {
      const before = runs[index - 1];
      if (before === undefined || run.x === 0) continue;
      expect(Math.abs(run.x - (before.x + before.width))).toBeLessThan(2);
    }
  };

  it("reads as one line, each run in its own style", async () => {
    const entity = windowFor();
    await Effect.runPromise(entity.show(styled, settings, "skip"));
    const runs = runsOf(entity);
    expect(runs.map((run) => run.text)).toEqual(["You look ", "tired", ". Slow down.", " Rest."]);
    expect(runs[0]?.x).toBe(0);
    expect(runs.slice(1).every((run) => run.x > 0)).toBe(true);
    expectContinuous(runs);
    expect(runs.every((run) => Math.abs(run.y - runs[0]!.y) < 8)).toBe(true);
    expect(runs[1]?.style.fontWeight).toBe("bold");
    expect(runs[1]?.style.fill).toBe(0xff0000);
    expect(runs[0]?.style.fontWeight).toBe("normal");
    expect(runs[0]?.style.fill).toBe(theme.text);
    expect(runs[3]?.style.fontStyle).toBe("italic");
    expect(runs[3]?.style.letterSpacing).toBe(2);
    expect(runs[3]?.alpha).toBe(0.6);
    expect(runs[3]?.scale.x).toBe(0.9);
  });

  it("wraps a long line between words, across its styles", async () => {
    const segments = [
      { _tag: "Text" as const, text: "lantern harbour ".repeat(10), styles: [] },
      { _tag: "Text" as const, text: "glowing quietly ".repeat(10), styles: ["emphasis"] },
      { _tag: "Text" as const, text: "over the water ".repeat(10), styles: [] },
    ];
    const entity = windowFor();
    await Effect.runPromise(entity.show({ ...line, segments }, settings, "skip"));
    const runs = runsOf(entity);
    expect(runs.map((run) => run.text).join("")).toBe(
      segments.map((segment) => segment.text).join(""),
    );
    expectContinuous(runs);
    const starts = runs.filter((run) => run.x === 0);
    expect(starts.length).toBeGreaterThan(2);
    for (const [index, start] of starts.entries()) {
      if (index === 0) continue;
      expect(start.y).toBeGreaterThan(starts[index - 1]!.y + 15);
      expect(runs[runs.indexOf(start) - 1]?.text.endsWith(" ")).toBe(true);
    }
    // The box is 1110 wide; only the space a line breaks at may hang past it.
    for (const run of runs) expect(run.x + run.width).toBeLessThan(1120);
  });

  it("keeps punctuation off a line start and breaks a word wider than the box", () => {
    const style = new TextStyle({ fontFamily: "sans-serif", fontSize: 24 });
    const width = CanvasTextMetrics.measureText("あ".repeat(10), style).width + 1;
    const lay = (text: string) =>
      layoutStyledRuns(
        buildRevealTimeline([{ _tag: "Text", text, styles: [] }], 0, "ja").graphemes,
        width,
        {},
        { fontFamily: "sans-serif", fontSize: 24 },
      ).map((run) => run.text);
    expect(lay(`${"あ".repeat(10)}。`)).toEqual(["あ".repeat(9), "あ。"]);
    const word = lay("m".repeat(80));
    expect(word.length).toBeGreaterThan(1);
    expect(word.join("")).toBe("m".repeat(80));
  });

  it("keeps a run's own colour on a read line; the rest takes the read colour", async () => {
    const entity = windowFor();
    await Effect.runPromise(entity.show({ ...styled, read: true }, settings, "skip"));
    const runs = runsOf(entity);
    expect(runs[0]?.style.fill).toBe(theme.readText);
    expect(runs[1]?.style.fill).toBe(0xff0000);
  });

  it("types through the runs in place, and reveal shows the rest", async () => {
    const entity = windowFor();
    // A quarter second at 8 characters a second: two graphemes.
    await Effect.runPromise(entity.show(styled, settings, "normal"));
    const runs = runsOf(entity);
    const places = runs.map((run) => [run.x, run.y]);
    expect(runs.map((run) => run.text)).toEqual(["Yo", "", "", ""]);
    await Effect.runPromise(entity.reveal);
    expect(runs.map((run) => run.text)).toEqual(["You look ", "tired", ". Slow down.", " Rest."]);
    expect(runs.map((run) => [run.x, run.y])).toEqual(places);
    await Effect.runPromise(entity.clear);
    expect(runsOf(entity)).toHaveLength(0);
  });
});
