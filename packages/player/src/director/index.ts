/** Effect director: owns the progression actor and all player side effects. */
import {
  Context,
  Deferred,
  Effect,
  Exit,
  Fiber,
  Layer,
  Queue,
  Schema,
  Scope,
  Stream,
  SubscriptionRef,
} from "effect";
import { createActor } from "xstate";
import { countdown, makeChoiceMenu } from "./choice.js";
import * as Runtime from "@lute-lang/runtime";
import type { Errors } from "@lute-lang/runtime";
import { derivePlayerView, playerMachine } from "../machine/playerMachine.js";
import { isResumable } from "../machine/slots.js";
import type {
  ConfirmAction,
  Cue,
  CueContext,
  CueFactoryShape,
  CueFactoryWrapper,
  CueSchedulerShape,
  DirectorCommand,
  Input,
  LineGate,
  MachineEvent,
  Output,
  Overlay,
  PlayerView,
  SaveRuntime,
  Stage,
} from "../model.js";
import type { PlayerSessionShape } from "../session/index.js";
import { localizedEntry, SaveIncompatible } from "../session/index.js";
import type { Bindings } from "../bindings/schema.js";
import type {
  AssetLoader,
  AudioPort,
  LineView,
  PlayerAction,
  PlayerHost,
  Presenter,
  ScreenModel,
  Settings,
  SlotId,
} from "../ports/index.js";
import { make as makeCues, mergePlugin } from "../cues/index.js";
import { stageFiles, stageMusic, voiceFile } from "../cues/files.js";
import { bundleLocales } from "../cues/text.js";
import { AssetMissing } from "../ports/index.js";
import type { ProfileStoreShape, SaveStoreShape } from "../stores/index.js";
import { autosavesAt } from "../stores/autosave.js";
import type { Autosave } from "../stores/autosave.js";

export type { Autosave } from "../stores/autosave.js";

/** Who paces lines (spec 0.41.0 §7.5): the director (reveal/release on `advance`), or the presenter. */
export type LinePacing = "director" | "presenter";

export interface DirectorOptions {
  readonly bindings: Bindings;
  readonly bundle: Runtime.Bundle.Bundle;
  readonly session: PlayerSessionShape;
  readonly presenter: Presenter;
  readonly audio: AudioPort;
  readonly assets: AssetLoader;
  readonly profile: ProfileStoreShape;
  readonly saves: SaveStoreShape;
  readonly host?: PlayerHost;
  /** A pre-composed factory, or a wrapper around the default factory. */
  readonly cueFactory?: CueFactoryShape | CueFactoryWrapper;
  readonly scheduler: CueSchedulerShape;
  /**
   * `"presenter"`: `Presenter.showLine` completes when the reader released the
   * line; `advance` never reveals or releases a line and no auto timer runs
   * for lines. Default `"director"`.
   */
  readonly linePacing?: LinePacing;
  /** When the `auto` slot is written; default at a presentation start and at every `awaitChoice`. */
  readonly autosave?: Autosave;
}

/** The director is not at an await that takes the operation (spec 0.41.0 §7.2, §7.4). */
export class DirectorBusy extends Schema.TaggedError<DirectorBusy>()("DirectorBusy", {
  flow: Schema.String,
  story: Schema.String,
}) {}

export interface DirectorHandle {
  readonly actions: (action: PlayerAction) => Effect.Effect<void>;
  readonly view: SubscriptionRef.SubscriptionRef<PlayerView>;
  /**
   * Send a runtime input while no batch runs and the story waits at `idle` or
   * `ended` (else `DirectorBusy`, nothing changes). A runtime rejection fails
   * with it and the director stays at the same await. Completes when the
   * runtime accepted the input and its batch started, not when it ends.
   */
  readonly send: (
    input: Input,
  ) => Effect.Effect<void, Errors.RuntimeRejection | Errors.InputLogError | DirectorBusy>;
  /**
   * Continue from a host's save (spec 0.41.0 §7.4) in every flow state but
   * `boot`: abandon the running presentation, restore the session, drop the
   * read marks added after the save, rewrite the `auto` slot (when autosave is
   * on), rebuild the stage and re-present the restored await.
   */
  readonly restore: (
    save: SaveRuntime,
  ) => Effect.Effect<
    void,
    SaveIncompatible | Errors.RuntimeRejection | Errors.InputLogError | DirectorBusy
  >;
  /** A coherent runtime snapshot, accepted-input log and backlog. */
  readonly snapshot: Effect.Effect<SaveRuntime, Errors.RuntimeRejection>;
  readonly shutdown: Effect.Effect<void>;
}

type SendError = Errors.RuntimeRejection | Errors.InputLogError | DirectorBusy;
type RestoreError = SaveIncompatible | SendError;

type Work =
  | { readonly _tag: "event"; readonly event: MachineEvent; readonly current: () => boolean }
  | { readonly _tag: "command"; readonly command: DirectorCommand }
  | {
      readonly _tag: "send";
      readonly input: Input;
      readonly reply: Deferred.Deferred<void, SendError>;
    }
  | {
      readonly _tag: "restore";
      readonly save: SaveRuntime;
      readonly reply: Deferred.Deferred<void, RestoreError>;
    }
  /** A host hook's result, applied in the loop while its await is still current. */
  | {
      readonly _tag: "host";
      readonly generation: number;
      readonly apply: Effect.Effect<void, unknown, Scope.Scope>;
    };

const isCommand = (value: unknown): value is DirectorCommand =>
  typeof value === "object" && value !== null && "type" in value && typeof value.type === "string";

const seconds = (value: number): number => Math.max(0, value);

/** Runtime director value. Most hosts should use {@link LutePlayer.make}. */
export class Director extends Context.Service<Director, DirectorHandle>()("Lute.Player.Director") {}

export const make = Effect.fn("Lute.Player.Director.make")(function* (options: DirectorOptions) {
  const defaultFactory = makeCues({
    bundle: options.bundle,
    bindings: options.bindings,
    ...(options.host?.plugin === undefined ? {} : { plugin: options.host.plugin }),
  });
  const factory =
    options.cueFactory === undefined
      ? defaultFactory
      : typeof options.cueFactory === "function"
        ? options.cueFactory(defaultFactory)
        : mergePlugin(options.cueFactory, options.host?.plugin);
  if (factory === undefined) {
    return yield* Effect.die(
      new Error(
        "host.plugin cannot be merged into a cue factory not built by Cues.make; pass a cueFactory wrapper instead",
      ),
    );
  }
  const scheduler = options.scheduler;
  const presenterPaced = options.linePacing === "presenter";
  // The settings in force; `settings.apply` replaces them.
  const live = { settings: yield* SubscriptionRef.get(options.profile.settings) };
  const view = yield* SubscriptionRef.make<PlayerView>({
    flow: "boot",
    story: "running",
    mode: "normal",
    overlay: "none",
    countdownRemaining: undefined,
    uiHidden: false,
  });
  const work = yield* Queue.unbounded<Work>();
  const actor = createActor(playerMachine);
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
  let countdownFiber: Fiber.Fiber<void, never> | undefined;
  let autoFiber: Fiber.Fiber<void, never> | undefined;
  // The host hook (idle flow, bridge handler) of the current await, on a fiber
  // of its own; `hostGeneration` invalidates results of an abandoned await.
  let hostFiber: Fiber.Fiber<void, never> | undefined;
  let hostGeneration = 0;
  const countdownRef = yield* SubscriptionRef.make<number>(0);
  let countdownPaused = false;
  let currentLine: LineView | undefined;
  const voiceWaiters = new Map<string, Deferred.Deferred<void>>();
  const voiceEnded = new Set<string>();
  let idleOptions: ReadonlyArray<{ readonly label: string; readonly input: Input }> = [];
  // Spec 0.47.0 §2.2: the bundle's locales; a saved locale it does not carry reads source text.
  const { source: sourceLocale, locales } = bundleLocales(options.bundle);
  const localeOf = (value: Settings): string =>
    locales.includes(value.locale) ? value.locale : sourceLocale;
  let closed = false;
  const commandBuffer: DirectorCommand[] = [];
  // Read marks this director added, by the input point (log length) of their batch.
  const readJournal = new Map<number, ReadonlyArray<string>>();

  const currentView = (): PlayerView => derivePlayerView(actor.getSnapshot());
  const busy = (): DirectorBusy => {
    const { flow, story } = currentView();
    return new DirectorBusy({ flow, story });
  };
  const updateView = Effect.gen(function* () {
    yield* SubscriptionRef.set(view, currentView());
  });
  const offerEvent = (event: MachineEvent, current: () => boolean = () => true) =>
    Queue.offer(work, { _tag: "event", event, current });
  /** Queue a host hook's result for the loop, which applies it through `settle`. */
  const queueResult = (generation: number, apply: Effect.Effect<void, unknown, Scope.Scope>) =>
    Queue.offer(work, { _tag: "host", generation, apply });
  /** An `offer` for what is presented now: what it queues is dropped once that is left. */
  const presented = () => {
    const at = generation;
    return (event: MachineEvent) => offerEvent(event, () => at === generation);
  };
  /** A reader's answer to what is on screen goes with it; any other action stands. */
  const answers = new Set<PlayerAction["type"]>(["choose", "advance", "pickIdle"]);
  const act = (action: PlayerAction) =>
    Effect.suspend(() => (answers.has(action.type) ? presented()(action) : offerEvent(action)));
  /** What the loop itself has to say is told at once, so that nothing queued overtakes it. */
  const tell = (event: MachineEvent) => Effect.sync(() => actor.send(event));
  const choiceMenu = yield* makeChoiceMenu(options.presenter, offerEvent);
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

  actor.on("*", (value) => {
    if (isCommand(value)) commandBuffer.push(value);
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

  /** Abandon the host hook of the current await (a `send`, or any input that leaves it). */
  const interruptHost = Effect.fn("Lute.Player.Director.interruptHost")(function* () {
    hostGeneration++;
    if (hostFiber !== undefined) {
      yield* Fiber.interrupt(hostFiber);
      hostFiber = undefined;
    }
  });

  const clearIdle = (): void => {
    idleOptions = [];
  };

  /** Run a host hook on its own fiber; `apply` its result in the loop while the await is current. */
  const forkHost = <A>(
    hook: Effect.Effect<A>,
    apply: (value: A) => Effect.Effect<void, unknown, Scope.Scope>,
  ): Effect.Effect<void, never, Scope.Scope> =>
    Effect.gen(function* () {
      yield* interruptHost();
      const generation = hostGeneration;
      hostFiber = yield* Effect.forkScoped(
        Effect.flatMap(hook, (value) => queueResult(generation, apply(value))).pipe(Effect.asVoid),
      );
    });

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

  const showLoadingDuring = <A, E>(
    effect: Effect.Effect<A, E, Scope.Scope>,
  ): Effect.Effect<A, E, Scope.Scope> =>
    Effect.gen(function* () {
      let shown = false;
      const timer = yield* Effect.forkScoped(
        Effect.andThen(
          Effect.sleep(300),
          Effect.sync(() => {
            shown = true;
          }),
        ).pipe(Effect.andThen(options.presenter.showScreen({ _tag: "Loading", progress: 0 }))),
      );
      // failure-policy: held only to take the Loading screen down, then raised again.
      const result = yield* Effect.exit(effect);
      yield* Fiber.interrupt(timer);
      if (shown) yield* options.presenter.hideScreen;
      return yield* result;
    });

  const ensureAssets = (files: ReadonlyArray<string>): Effect.Effect<void, never, Scope.Scope> => {
    const unique = [...new Set(files)];
    if (unique.length === 0) return Effect.void;
    return showLoadingDuring(
      options.assets
        .ensure(unique)
        .pipe(
          Effect.catchTag("AssetMissing", (error: AssetMissing) =>
            Effect.logDebug(`AssetMissing: ${error.file}`),
          ),
        ),
    );
  };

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

  const saveSlot = (slot: SlotId): Effect.Effect<void, unknown, Scope.Scope> =>
    Effect.gen(function* () {
      const runtime = yield* options.session.snapshot;
      const backlog = yield* SubscriptionRef.get(options.session.backlog);
      const last = backlog.at(-1);
      const label =
        last === undefined ? "Save" : localizedEntry(last, localeOf(live.settings)).text;
      const thumbnail = yield* options.presenter.capture;
      yield* options.saves.save(slot, {
        project: options.session.fingerprint,
        runtime,
        label,
        thumbnail,
      });
      yield* offerEvent({ type: "save.done" });
      yield* offerEvent({ type: "slot.occupied", slot, occupied: true });
    });

  // failure-policy: an autosave that fails is logged; it never stops the story.
  const autosave = saveSlot("auto").pipe(
    Effect.catchCause((cause) => Effect.logWarning("autosave failed", cause)),
  );

  // failure-policy: a lineage that cannot be written is logged; it never stops the story.
  const writeLineage = options.session.snapshot.pipe(
    Effect.flatMap(({ snapshot }) => options.profile.setLineage(snapshot)),
    Effect.catchCause((cause) => Effect.logWarning("lineage write failed", cause)),
  );

  const deleteSlot = (slot: SlotId) =>
    options.saves
      .delete(slot)
      .pipe(Effect.andThen(offerEvent({ type: "slot.occupied", slot, occupied: false })));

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
          yield* options.profile.markRead(cue.line.lineId);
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
          yield* Effect.sleep(seconds(live.settings.autoDelay) * 1000);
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

  const stopTimers = Effect.fn("Lute.Player.Director.stopTimers")(function* () {
    if (countdownFiber !== undefined) yield* Fiber.interrupt(countdownFiber);
    countdownFiber = undefined;
    countdownPaused = false;
    yield* stopAuto;
  });

  /**
   * The restored stage's music (§7.7): silent without music or at `stop` / `fadeOut`.
   * Begun on a fiber of the player scope, started at once and not awaited: a port
   * whose `play` waits (player-web before audio is unlocked) must not hold a
   * restore, and a later restore does not interrupt it (spec 0.47.2 §3).
   */
  const restartMusic = (stage: Stage): Effect.Effect<void, never, Scope.Scope> => {
    const music = stageMusic(options.bindings, stage);
    // failure-policy: nothing joins this fiber, so a failing custom port is logged here.
    const call = (
      music === undefined ? options.audio.stop("music", 0) : options.audio.play("music", music)
    ).pipe(Effect.catchCause((cause) => Effect.logWarning("stage music failed", cause)));
    return Effect.asVoid(Effect.forkScoped(call, { startImmediately: true }));
  };

  const presentStage = (stage: Stage): Effect.Effect<void, never, Scope.Scope> =>
    Effect.gen(function* () {
      yield* ensureAssets(stageFiles(options.bindings, stage));
      yield* options.presenter.restore(stage);
      yield* restartMusic(stage);
    });

  const loadSlot = (slot: SlotId): Effect.Effect<void, unknown, Scope.Scope> =>
    Effect.gen(function* () {
      yield* stopAwait;
      const saved = yield* options.saves.load(slot);
      const point = yield* options.session.restore(saved.runtime);
      // A loaded save starts another lineage: its input points are not the journal's.
      readJournal.clear();
      yield* options.presenter.hideScreen;
      yield* presentStage(point.stage);
      yield* tell({ type: "load.done", await: point.await });
    });

  /**
   * Send `input` at `idle` / `ended` (spec 0.41.0 §7.2–§7.3). A refusal (busy,
   * or the runtime's) changes nothing; an accepted input leaves the await and
   * plays its batch.
   */
  const sendInput = (input: Input): Effect.Effect<void, SendError, Scope.Scope> =>
    Effect.gen(function* () {
      const { story } = currentView();
      if (presenting() || (story !== "idle" && story !== "ended"))
        return yield* Effect.fail(busy());
      const output = yield* options.session.send(input);
      yield* interruptHost();
      // The idle menu or the ending screen gives way to the batch.
      if (idleOptions.length > 0 || story === "ended") yield* options.presenter.hideScreen;
      idleOptions = [];
      yield* playBatch(output);
    });

  /** Stop what the current await runs: batch, timers, host hook and choice menu. */
  const stopAwait = Effect.gen(function* () {
    yield* interruptBatch();
    yield* stopTimers();
    yield* interruptHost();
    yield* choiceMenu.close;
    clearIdle();
  });

  /** Stop everything the current await runs, and take down what it shows. */
  const abandonPresentation = Effect.gen(function* () {
    yield* stopAwait;
    forgetLine();
    yield* options.presenter.hideScreen;
    yield* options.presenter.clearLine;
  });

  /** A host `restore` (spec 0.41.0 §7.4). */
  const restoreSave = (save: SaveRuntime): Effect.Effect<void, RestoreError, Scope.Scope> =>
    Effect.gen(function* () {
      if (currentView().flow === "boot") return yield* Effect.fail(busy());
      if (
        save.snapshot.project !== undefined &&
        save.snapshot.project !== options.session.fingerprint
      ) {
        return yield* Effect.fail(
          new SaveIncompatible({ message: "save belongs to another project" }),
        );
      }
      yield* abandonPresentation;
      const point = yield* options.session
        .restore(save)
        .pipe(Effect.tapCause(() => tell({ type: "failed", message: "restore failed" })));
      // The abandoned presentation's read marks go; the marks up to the save stay.
      const dropped: string[] = [];
      for (const [inputPoint, lineIds] of readJournal) {
        if (inputPoint <= save.log.length) continue;
        dropped.push(...lineIds);
        readJournal.delete(inputPoint);
      }
      if (dropped.length > 0)
        yield* options.profile.unmarkRead(dropped).pipe(
          // failure-policy: the abandoned read marks stay, and the restore goes on.
          Effect.catchCause((cause) => Effect.logWarning("read history update failed", cause)),
        );
      yield* presentStage(point.stage);
      if (options.autosave !== false) yield* autosave;
      yield* tell({ type: "load.done", await: point.await });
    });

  const rollback = Effect.gen(function* () {
    // Without an earlier point the player stays where it is, so what
    // the current await runs is abandoned only once one is restored, or
    // when the session fails for another reason.
    const point = yield* options.session.rollback(1).pipe(
      Effect.catchTag("NothingToRollback", () => Effect.succeed(undefined)),
      Effect.onError(() => stopAwait),
    );
    if (point === undefined) return;
    yield* stopAwait;
    // Input points past the rolled-back one are an abandoned branch.
    for (const inputPoint of readJournal.keys())
      if (inputPoint > point.logLength) readJournal.delete(inputPoint);
    yield* presentStage(point.stage);
    yield* tell({ type: "load.done", await: point.await });
  });

  /** Load the latest of the quick and the auto save. */
  const continueLatest = () =>
    Effect.flatMap(options.saves.list, (slots) => {
      // `savedAt` is an ISO time, so the later save compares greater.
      const latest = slots
        .filter(({ slot }) => isResumable(slot))
        .reduce<(typeof slots)[number] | undefined>(
          (best, save) => (best === undefined || save.savedAt > best.savedAt ? save : best),
          undefined,
        );
      return loadSlot(latest?.slot ?? "quick");
    });

  const confirmMessage = (action: ConfirmAction | undefined): string => {
    switch (action?.type) {
      case "overwrite":
        return "Overwrite this save?";
      case "load":
        return "Load this save? Unsaved progress will be lost.";
      case "delete":
        return "Delete this save?";
      case "toTitle":
        return "Return to the title screen? Unsaved progress will be lost.";
      case undefined:
        return "Are you sure?";
    }
  };

  /** The screen model of an overlay, built from the current stores. */
  const overlayScreen = (
    overlay: Overlay,
    confirm: ConfirmAction | undefined,
  ): Effect.Effect<ScreenModel> => {
    switch (overlay) {
      case "menu":
        return Effect.succeed({ _tag: "Menu" });
      case "backlog":
        return Effect.map(SubscriptionRef.get(options.session.backlog), (entries): ScreenModel => {
          const locale = localeOf(live.settings);
          return {
            _tag: "Backlog",
            entries: entries.map((entry) => localizedEntry(entry, locale)),
          };
        });
      case "save":
      case "load":
        return Effect.all({ slots: options.saves.list, occupied: options.saves.occupied }).pipe(
          // A corrupt index must not block the screen; the slots read as empty.
          Effect.catchTag("SaveCorrupt", (error) =>
            Effect.as(Effect.logWarning("save index unreadable", error), {
              slots: [],
              occupied: [],
            }),
          ),
          Effect.map((saves): ScreenModel => ({
            _tag: "SaveLoad",
            mode: overlay,
            locale: localeOf(live.settings),
            ...saves,
          })),
        );
      case "settings":
        return Effect.succeed({
          _tag: "Settings",
          settings: { ...live.settings, locale: localeOf(live.settings) },
          locales,
        });
      case "confirm":
        return Effect.succeed({ _tag: "Confirm", message: confirmMessage(confirm) });
    }
  };

  // failure-policy: logged; the Halted screen follows only from boot, title, loading and playing.
  const reportFailure = (message: string) =>
    Effect.catchCause((cause) =>
      Effect.logError(message, cause).pipe(Effect.andThen(tell({ type: "failed", message }))),
    );

  /** Run the host's handler of a bridge the story waits at. */
  const callBridge = (command: Extract<DirectorCommand, { readonly type: "bridge.call" }>) => {
    const handler = options.host?.bridge?.[command.await.tag];
    if (handler === undefined) return tell({ type: "bridge.unhandled", tag: command.await.tag });
    const request = command.await.request;
    // The handler runs on a fiber of its own: actions keep working while
    // the host plays, and its `send` is refused as busy, not deadlocked.
    return forkHost(handler(command.await), (answer) =>
      Effect.gen(function* () {
        const fields = Schema.decodeUnknownSync(Schema.Record(Schema.String, Schema.Json))(
          answer.fields,
        );
        const output = yield* options.session.send({
          type: "bridgeResult",
          request,
          fields,
          ...(answer.writes === undefined ? {} : { writes: answer.writes }),
        });
        yield* playBatch(output);
        yield* tell({ type: "bridge.answered" });
      }).pipe(reportFailure("bridge answer failed")),
    );
  };

  const runIdle = (command: Extract<DirectorCommand, { readonly type: "idle.flow" }>) => {
    const sendIdle = (input: Input) => sendInput(input).pipe(reportFailure("idle input failed"));
    return Effect.gen(function* () {
      // 0.51.0 §4.6: the story settled at `idle` (after a batch, a load or
      // a rollback). The pending declared raises go first, one batch each,
      // until the queue is empty; only then the host `idle` and the
      // bindings' idle flow.
      const raised = yield* options.session.deliverRaise;
      if (raised !== undefined) return yield* playBatch(raised);
      // The idle flow runs on a fiber of its own (spec 0.41.0 §7.2): a host
      // `idle` that waits for the game never blocks actions or `send`.
      yield* forkHost(
        Effect.gen(function* () {
          const hostInput =
            options.host?.idle === undefined ? undefined : yield* options.host.idle(command.await);
          return hostInput !== undefined
            ? { _tag: "Input" as const, input: hostInput }
            : yield* options.session.idle;
        }),
        (result) => {
          if (result?._tag === "Input") return sendIdle(result.input);
          if (result?._tag !== "Menu") return Effect.void;
          idleOptions = result.options;
          return options.presenter.showScreen({
            _tag: "Idle",
            options: result.options.map(({ label }) => ({ label })),
          });
        },
      );
    });
  };

  /** Send what the reader picked in the idle menu. */
  const pickIdle = (index: number) => {
    // The idle menu answers once: a repeated pick (double click, held
    // key) must not send a second input while the first one runs.
    const selected = idleOptions[index];
    return selected === undefined
      ? Effect.void
      : sendInput(selected.input).pipe(reportFailure("idle input failed"));
  };

  /** Apply a hook's result, unless its await has been left. */
  const settle = (generation: number, apply: Effect.Effect<void, never, Scope.Scope>) =>
    Effect.suspend(() => {
      if (generation !== hostGeneration) return Effect.void;
      hostFiber = undefined;
      return apply;
    });

  const replayVoice = (voiceKey: string): Effect.Effect<void> => {
    const file = voiceFile(options.bindings, voiceKey);
    if (file === undefined) return Effect.void;
    // failure-policy: the line was already read; logged, and the game stays where it is.
    return options.audio
      .play("voice", { file, loop: false, volume: 1, fade: 0, restart: true })
      .pipe(Effect.catchCause((cause) => Effect.logWarning("voice replay failed", cause)));
  };

  const handleCommand = (command: DirectorCommand): Effect.Effect<void, unknown, Scope.Scope> => {
    switch (command.type) {
      case "session.newGame":
        return Effect.gen(function* () {
          yield* interruptBatch();
          yield* interruptHost();
          const output = yield* options.session.begin;
          yield* playBatch(output);
        });
      case "session.continue":
        return continueLatest();
      case "session.send":
        return Effect.gen(function* () {
          yield* interruptBatch();
          // failure-policy: a refused answer (a closed option, a stale request) changes nothing in
          // the runtime, so the same await is presented again; another input's failure is raised.
          const sent = yield* Effect.exit(options.session.send(command.input));
          if (Exit.isSuccess(sent)) return yield* playBatch(sent.value);
          if (command.input.type === "choose" || command.input.type === "timeout") {
            yield* Effect.logWarning("runtime refused the answer", sent.cause);
            const point = yield* options.session.current;
            return yield* tell({ type: "batch.settled", await: point.await });
          }
          return yield* Effect.failCause(sent.cause);
        });
      case "line.reveal":
        return options.presenter.revealLine;
      case "line.release":
        return releaseLine;
      case "auto.start":
        return startAuto(command);
      case "auto.cancel":
        return cancelAuto();
      case "countdown.start":
        return Effect.gen(function* () {
          if (countdownFiber !== undefined) yield* Fiber.interrupt(countdownFiber);
          countdownPaused = false;
          const offer = choiceMenu.opened().offer;
          countdownFiber = yield* Effect.forkScoped(
            countdown(command.seconds, countdownRef, () => countdownPaused, offer),
          );
        });
      case "countdown.pause":
        return Effect.sync(() => {
          countdownPaused = true;
        });
      case "countdown.resume":
        return Effect.sync(() => {
          countdownPaused = false;
        });
      case "countdown.cancel":
        return countdownFiber === undefined
          ? Effect.void
          : Fiber.interrupt(countdownFiber).pipe(
              Effect.andThen(
                Effect.sync(() => {
                  countdownFiber = undefined;
                }),
              ),
            );
      case "choice.show": {
        const locale = localeOf(live.settings);
        const view = () => factory.choiceView(command.await, locale);
        return choiceMenu.show(view, SubscriptionRef.get(countdownRef));
      }
      case "choice.hide":
        // A menu still open (a timeout or an action answered) is interrupted: it has no say left.
        return choiceMenu.close;
      case "bridge.call":
        return callBridge(command);
      case "idle.flow":
        return runIdle(command);
      case "mode.changed":
        return setMode(command.mode);
      case "save":
        return saveSlot(command.slot);
      case "load":
        return loadSlot(command.slot);
      case "delete":
        return deleteSlot(command.slot);
      case "rollback":
        return rollback;
      case "screen.show": {
        const show = options.presenter.showScreen(command.screen);
        if (command.screen._tag !== "Halted") return show;
        // Every halt, whatever failed: nothing runs on. Screen first: a slow stop cannot keep it away.
        return tell({ type: "halted" }).pipe(Effect.andThen(show), Effect.ensuring(stopAwait));
      }
      case "screen.hide":
        return options.presenter.hideScreen;
      case "overlay.show":
        return Effect.flatMap(
          overlayScreen(command.overlay, command.confirm),
          options.presenter.showScreen,
        );
      case "overlay.hide":
        return options.presenter.hideScreen;
      case "ui.hidden":
        return options.presenter.setUiHidden(command.hidden);
      case "settings.apply":
        return Effect.gen(function* () {
          yield* options.profile.updateSettings(command.settings);
          live.settings = yield* SubscriptionRef.get(options.profile.settings);
          yield* relocalize;
          yield* options.presenter.applySettings(live.settings);
          yield* options.audio.setVolumes(live.settings.volumes);
        });
      case "voice.replay":
        return replayVoice(command.voiceKey);
      case "toTitle":
        return stopAwait;
    }
  };

  const process = Effect.gen(function* () {
    while (!closed) {
      const item = yield* Queue.take(work);
      // A `send` / `restore` is answered once the machine took the batch
      // start or restored await and the view shows it.
      let answer: Effect.Effect<void> = Effect.void;
      switch (item._tag) {
        case "event": {
          const event = item.event;
          if (!item.current()) break; // queued for what has since been left
          if (event.type === "pickIdle") {
            yield* pickIdle(event.index);
          } else if (event.type === "send") {
            yield* sendInput(event.input).pipe(
              // failure-policy: a UI send has no caller to answer; it is logged.
              Effect.catchCause((cause) => Effect.logWarning("send refused", cause)),
            );
          } else if (event.type === "replayVoice") {
            yield* replayVoice(event.voiceKey);
          } else if (event.type === "advance" && presenterPaced && !currentView().uiHidden) {
            // The presenter takes the reader's confirm itself.
          } else actor.send(event);
          break;
        }
        case "command":
          yield* handleCommand(item.command).pipe(reportFailure("director command failed"));
          break;
        case "send": {
          // failure-policy: not dropped: the exit is the answer the caller of `send` gets.
          const exit = yield* Effect.exit(sendInput(item.input));
          answer = Deferred.done(item.reply, exit).pipe(Effect.asVoid);
          break;
        }
        case "restore": {
          // failure-policy: not dropped: the exit is the answer the caller of `restore` gets.
          const exit = yield* Effect.exit(restoreSave(item.save));
          answer = Deferred.done(item.reply, exit).pipe(Effect.asVoid);
          break;
        }
        default: // "host": another kind has no `apply`, so a new one stops the type check.
          yield* settle(item.generation, item.apply.pipe(reportFailure("host hook failed")));
          break;
      }
      while (commandBuffer.length > 0) {
        const command = commandBuffer.shift();
        if (command !== undefined)
          yield* handleCommand(command).pipe(reportFailure("director command failed"));
      }
      yield* updateView;
      yield* answer;
    }
  });
  const processor = yield* Effect.forkScoped(process);
  yield* Effect.forkScoped(Stream.runForEach(options.presenter.actions, act));
  actor.start();
  yield* options.presenter.applySettings(live.settings);
  yield* options.audio.setVolumes(live.settings.volumes);
  const occupiedSlots = yield* options.saves.occupied;
  const resumableSlots = (yield* options.saves.list).map(({ slot }) => slot).filter(isResumable);
  actor.send({
    type: "boot.ready",
    occupiedSlots,
    resumableSlots,
    skipMode: live.settings.skipMode,
    confirmsLines: options.presenter.confirmsLines === true,
  });
  yield* updateView;
  while (commandBuffer.length > 0) {
    const command = commandBuffer.shift();
    if (command !== undefined)
      yield* handleCommand(command).pipe(reportFailure("boot command failed"));
  }

  /** Hand `make` to the loop and wait for its reply; a closed director is busy. */
  const ask = <E>(
    make: (reply: Deferred.Deferred<void, E | DirectorBusy>) => Work,
  ): Effect.Effect<void, E | DirectorBusy> =>
    Effect.gen(function* () {
      if (closed) return yield* Effect.fail(busy());
      const reply = yield* Deferred.make<void, E | DirectorBusy>();
      yield* Queue.offer(work, make(reply));
      return yield* Deferred.await(reply);
    });

  const shutdown = Effect.gen(function* () {
    if (closed) return;
    closed = true;
    yield* Fiber.interrupt(processor);
    // Questions the loop will not answer any more.
    for (const item of yield* Queue.clear(work)) {
      if (item._tag === "send") yield* Deferred.fail(item.reply, busy());
      else if (item._tag === "restore") yield* Deferred.fail(item.reply, busy());
    }
    yield* Queue.shutdown(work);
    actor.stop();
  });
  return {
    actions: act,
    view,
    send: (input: Input) => ask<SendError>((reply) => ({ _tag: "send", input, reply })),
    restore: (save: SaveRuntime) =>
      ask<RestoreError>((reply) => ({ _tag: "restore", save, reply })),
    // The session lock linearizes this with send/restore: a call made while a
    // batch is presenting returns the last committed point without waiting.
    snapshot: options.session.snapshot,
    shutdown,
  } satisfies DirectorHandle;
});

/** Layer constructor for hosts that already provide all player dependencies. */
export const layer = (options: DirectorOptions): Layer.Layer<Director, unknown> =>
  Layer.effect(Director, make(options));
