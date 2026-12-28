/**
 * Presenting a batch: its cues, the release of each line, the auto timer and the voices it
 * waits for, and the read marks. A batch that is left takes what it queued with it.
 */

import { Deferred, Duration, Effect, Fiber, Scope, Stream, SubscriptionRef } from "effect";
import type { Actor } from "xstate";
import type { Bindings } from "../bindings/schema.js";
import { voiceFile } from "../cues/files.js";
import type { playerMachine } from "../machine/playerMachine.js";
import type {
  Cue,
  CueContext,
  CueFactoryShape,
  CueSchedulerShape,
  DirectorCommand,
  LineGate,
  MachineEvent,
  Output,
} from "../model.js";
import type { AudioPort, LineView, Presenter, Settings } from "../ports/index.js";
import type { PlayerSessionShape } from "../session/index.js";
import type { ProfileStoreShape } from "../stores/index.js";
import { autosavesAt } from "../stores/autosave.js";
import type { Autosave } from "../stores/autosave.js";
import type { Notices } from "./notices.js";

const seconds = (value: number): number => Math.max(0, value);

export const makeBatches = Effect.fnUntraced(function* (deps: {
  readonly options: {
    readonly bindings: Bindings;
    readonly presenter: Presenter;
    readonly audio: AudioPort;
    readonly session: PlayerSessionShape;
    readonly profile: ProfileStoreShape;
    readonly scheduler: CueSchedulerShape;
    readonly autosave?: Autosave;
  };
  readonly factory: CueFactoryShape;
  readonly ensureAssets: (files: ReadonlyArray<string>) => Effect.Effect<void, never, Scope.Scope>;
  readonly autosave: Effect.Effect<void, never, Scope.Scope>;
  readonly writeLineage: Effect.Effect<void>;
  readonly notices: Notices;
  readonly live: { readonly settings: Settings };
  readonly localeOf: (value: Settings) => string;
  readonly presenterPaced: boolean;
  readonly offerEvent: (event: MachineEvent, current?: () => boolean) => Effect.Effect<boolean>;
  readonly tell: (event: MachineEvent) => Effect.Effect<void>;
  readonly actor: Actor<typeof playerMachine>;
}) {
  const { options, factory, ensureAssets, autosave, writeLineage, notices } = deps;
  const { live, localeOf, presenterPaced, offerEvent, tell, actor } = deps;
  const scheduler = options.scheduler;
  let batchFiber: Fiber.Fiber<void, unknown> | undefined;
  // The batch that runs; cleared by the batch itself before it settles.
  let batchRunning: number | undefined;
  let batchCount = 0;
  let generation = 0; // moved when a batch is left: what was queued for it is dropped
  // The running batch's cues for the current locale (spec 0.47.0 §2.2): a
  // locale switch re-resolves them, so its next line reads the new locale.
  let batchCues:
    | {
        readonly output: Output;
        readonly read: ReadonlySet<string>;
        locale: string;
        cues: ReadonlyArray<Cue>;
      }
    | undefined;
  let autoFiber: Fiber.Fiber<void, never> | undefined;
  let currentLine: LineView | undefined;
  const voiceWaiters = new Map<string, Deferred.Deferred<void>>();
  const voiceEnded = new Set<string>();
  // Read marks this director added, by the input point (log length) of their batch.
  const readJournal = new Map<number, ReadonlyArray<string>>();

  /** An `offer` for what is presented now: what it queues is dropped once that is left. */
  const presented = () => {
    const at = generation;
    return (event: MachineEvent) => offerEvent(event, () => at === generation);
  };

  const markVoiceEnded = (lineId: string): Effect.Effect<void> =>
    Effect.gen(function* () {
      const waiter = voiceWaiters.get(lineId);
      if (waiter === undefined) voiceEnded.add(lineId);
      else {
        voiceWaiters.delete(lineId);
        yield* Deferred.succeed(waiter, undefined);
      }
    });

  const awaitVoice = (lineId: string): Effect.Effect<void> =>
    Effect.gen(function* () {
      if (voiceEnded.has(lineId)) return;
      const waiter = yield* Deferred.make<void>();
      voiceWaiters.set(lineId, waiter);
      yield* Deferred.await(waiter);
    });

  const interruptBatch = Effect.fn("Lute.Player.Director.interruptBatch")(function* () {
    generation++;
    batchRunning = undefined;
    batchCues = undefined;
    if (batchFiber !== undefined) {
      yield* Fiber.interrupt(batchFiber);
      batchFiber = undefined;
    }
  });

  /** Whether a batch is presenting. */
  const presenting = (): boolean => batchRunning !== undefined;

  // The release of the current line. Created when the line starts typing, so
  // a release that arrives while it still types (skip, auto) is kept.
  let lineReleased: Deferred.Deferred<void> | undefined;

  const finishLine = Effect.fn("Lute.Player.Director.finishLine")(function* () {
    const released = lineReleased;
    currentLine = undefined;
    if (released !== undefined) yield* Deferred.succeed(released, undefined);
  });

  /** Forget the line being presented, without releasing it. */
  const forgetLine = (): void => {
    lineReleased = undefined;
    currentLine = undefined;
  };

  const hasVoice = (line: LineView): boolean =>
    line.voiceKey.length > 0 && typeof options.bindings.voice?.pattern === "string";

  const lineGate = (offer: (event: MachineEvent) => Effect.Effect<void>): LineGate => ({
    started: (line) =>
      Effect.gen(function* () {
        currentLine = line;
        lineReleased = yield* Deferred.make<void>();
        yield* offer({ type: "line.typing", read: line.read, hasVoice: hasVoice(line) });
      }),
    release: (line) =>
      Effect.gen(function* () {
        const released = lineReleased;
        yield* offer({ type: "line.shown", read: line.read, hasVoice: hasVoice(line) });
        if (released === undefined) return;
        if (presenterPaced) {
          // The presenter's `showLine` completed: the reader released the line.
          // Skipping that began while it typed is released by the machine — or
          // stops at an unread line, which the presenter then shows normally.
          if ((yield* SubscriptionRef.get(modeRef)) === "skip") {
            const stopped = Stream.runHead(
              Stream.filter(SubscriptionRef.changes(modeRef), (mode) => mode !== "skip"),
            );
            const outcome = yield* Effect.raceFirst(
              Effect.as(Deferred.await(released), "released" as const),
              Effect.as(stopped, "stopped" as const),
            );
            if (outcome === "stopped") yield* options.presenter.showLine(line, "normal");
          }
          if (!(yield* Deferred.isDone(released))) {
            yield* options.presenter.clearLine;
            yield* offer({ type: "line.released" });
            yield* finishLine();
          }
        } else yield* Deferred.await(released);
        lineReleased = undefined;
      }),
  });

  // CueScheduler's mode is only normal/skip; auto is normal pacing.
  const modeRef = yield* SubscriptionRef.make<"normal" | "skip">("normal");

  const setMode = (mode: "normal" | "auto" | "skip"): Effect.Effect<void> =>
    SubscriptionRef.set(modeRef, mode === "skip" ? "skip" : "normal");

  /** Read the running batch's cues in the locale now in force (spec 0.47.0 §2.2). */
  const relocalize = Effect.gen(function* () {
    const running = batchCues;
    const locale = localeOf(live.settings);
    if (running !== undefined && running.locale !== locale) {
      running.cues = yield* factory.fromOutput(running.output, running.read, locale);
      running.locale = locale;
    }
  });

  const playBatch: (output: Output) => Effect.Effect<void, never, Scope.Scope> = Effect.fn(
    "Lute.Player.Director.playBatch",
  )(function* (output: Output) {
    const read = yield* SubscriptionRef.get(options.profile.readLines);
    const locale = localeOf(live.settings);
    const resolved = yield* factory.fromOutput(output, read, locale);
    const localized = { output, read, locale, cues: resolved };
    batchCues = localized;
    // A line or plugin cue takes the batch's cue at its index for the locale
    // current when it starts (`fromOutput` returns one cue per event, in
    // order), then keeps it: a line's text, a plugin call's `localized`.
    const cues = resolved.map((cue, index): Cue => {
      if (cue.kind !== "line" && cue.kind !== "plugin") return cue;
      let pinned: Cue | undefined;
      const current = (): Cue => (pinned ??= localized.cues[index] ?? cue);
      const deferred = {
        kind: cue.kind,
        timing: cue.timing,
        stage: cue.stage,
        files: cue.files,
        describe: cue.describe,
        execute: (ctx: CueContext) => Effect.suspend(() => current().execute(ctx)),
        complete: (ctx: CueContext) => Effect.suspend(() => current().complete(ctx)),
      };
      // A plugin cue has no line: reading it must not pin the cue early.
      return cue.kind === "plugin"
        ? { ...deferred, line: undefined }
        : {
            ...deferred,
            get line() {
              return current().line;
            },
          };
    });
    const files = cues.flatMap((cue) => cue.files);
    const inputPoint = (yield* options.session.current).logLength;
    const context: CueContext = {
      presenter: options.presenter,
      audio: options.audio,
      bindings: options.bindings,
      settings: live.settings,
      voiceEnded: markVoiceEnded,
    };
    if (
      autosavesAt(options.autosave, "presentation") &&
      output.events.some((event) => event.type === "presentation")
    )
      yield* autosave;
    // Inside the loop: the machine takes the batch start before the batch runs.
    actor.send({ type: "batch.started" });
    const batch = ++batchCount;
    batchRunning = batch;
    const offer = presented();
    const running = Effect.scoped(
      Effect.gen(function* () {
        yield* ensureAssets(files);
        yield* scheduler.play(cues, context, modeRef, lineGate(offer));
        const marked = new Set<string>();
        for (const cue of cues) {
          if (cue.line === undefined || read.has(cue.line.lineId) || marked.has(cue.line.lineId))
            continue;
          // failure-policy: a read mark that cannot be written is told once; the story goes on.
          yield* notices.progressWrite(
            options.profile.markRead(cue.line.lineId),
            "read history update failed",
          );
          marked.add(cue.line.lineId);
        }
        if (marked.size > 0)
          readJournal.set(inputPoint, [...(readJournal.get(inputPoint) ?? []), ...marked]);
        const point = yield* options.session.current;
        if (autosavesAt(options.autosave, "choice") && point.await.type === "awaitChoice")
          yield* autosave;
        // Spec 0.47.0 §2.3: the lineage is the snapshot at the presented `ended`, written at once.
        if (point.await.type === "ended") yield* writeLineage;
        if (batchRunning === batch) batchRunning = undefined;
        if (batchCues === localized) batchCues = undefined;
        yield* offer({ type: "batch.settled", await: point.await });
      }),
    );
    batchFiber = yield* Effect.forkScoped(running);
  });

  const releaseLine = Effect.gen(function* () {
    // A line released while it types (skip) is first shown in full.
    yield* options.presenter.revealLine;
    yield* options.presenter.clearLine;
    yield* tell({ type: "line.released" });
    yield* finishLine();
  });

  const startAuto = (command: Extract<DirectorCommand, { readonly type: "auto.start" }>) => {
    // Presenter-paced lines run no auto timer: the presenter reads `PlayerView.mode`.
    if (presenterPaced) return Effect.void;
    return Effect.gen(function* () {
      if (autoFiber !== undefined) yield* Fiber.interrupt(autoFiber);
      const lineId = currentLine?.lineId;
      autoFiber = yield* Effect.forkScoped(
        Effect.gen(function* () {
          if (command.waitVoice && lineId !== undefined) yield* awaitVoice(lineId);
          yield* Effect.sleep(Duration.seconds(seconds(live.settings.autoDelay)));
          yield* offerEvent({ type: "auto.elapsed" });
          yield* Effect.yieldNow;
        }),
      );
    });
  };

  const cancelAuto = () =>
    autoFiber === undefined
      ? Effect.void
      : Fiber.interrupt(autoFiber).pipe(
          Effect.andThen(
            Effect.sync(() => {
              autoFiber = undefined;
            }),
          ),
        );

  /** The auto timer's part of stopping every timer. */
  const stopAuto = Effect.gen(function* () {
    if (autoFiber !== undefined) yield* Fiber.interrupt(autoFiber);
    autoFiber = undefined;
  });

  const replayVoice = (voiceKey: string): Effect.Effect<void> => {
    const file = voiceFile(options.bindings, voiceKey);
    if (file === undefined) return Effect.void;
    // failure-policy: the line was already read; logged, and the game stays where it is.
    return options.audio
      .play("voice", { file, loop: false, volume: 1, fade: 0, restart: true })
      .pipe(Effect.catchCause((cause) => Effect.logWarning("voice replay failed", cause)));
  };

  return {
    playBatch,
    interruptBatch,
    presented,
    presenting,
    setMode,
    relocalize,
    releaseLine,
    startAuto,
    cancelAuto,
    stopAuto,
    forgetLine,
    replayVoice,
    readJournal,
  };
});
