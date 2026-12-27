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
import { makeBatches } from "./batch.js";
import { makeChoiceMenu } from "./choice.js";
import { makeNotices } from "./notices.js";
import { makeReport } from "./failure.js";
import { makeHost } from "./host.js";
import { makeRestores } from "./restore.js";
import { makeSaves } from "./saves.js";
import { makeScreens } from "./screens.js";
import { makeStage } from "./stage.js";
import * as Runtime from "@lute-lang/runtime";
import type { Errors } from "@lute-lang/runtime";
import { derivePlayerView, playerMachine } from "../machine/playerMachine.js";
import { isResumable } from "../machine/slots.js";
import type {
  CueFactoryShape,
  CueFactoryWrapper,
  CueSchedulerShape,
  DirectorCommand,
  Input,
  MachineEvent,
  PlayerView,
  SaveRuntime,
} from "../model.js";
import type { PlayerSessionShape } from "../session/index.js";
import type { SaveIncompatible } from "../session/index.js";
import type { Bindings } from "../bindings/schema.js";
import type {
  AssetLoader,
  AudioPort,
  PlayerAction,
  PlayerHost,
  Presenter,
  Settings,
} from "../ports/index.js";
import { make as makeCues, mergePlugin } from "../cues/index.js";
import { bundleLocales } from "../cues/text.js";
import type { ProfileStoreShape, SaveStoreShape } from "../stores/index.js";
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

/** The events the loop answers itself: the statechart has no transition for them. */
const loopEvents = {
  pickIdle: true,
  send: true,
  replayVoice: true,
} satisfies Partial<Record<MachineEvent["type"], true>>;
type LoopEvent = Extract<MachineEvent, { readonly type: keyof typeof loopEvents }>;
const isLoopEvent = (event: MachineEvent): event is LoopEvent =>
  Object.hasOwn(loopEvents, event.type);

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
  // Spec 0.47.0 §2.2: the bundle's locales; a saved locale it does not carry reads source text.
  const { source: sourceLocale, locales } = bundleLocales(options.bundle);
  const localeOf = (value: Settings): string =>
    locales.includes(value.locale) ? value.locale : sourceLocale;
  let closed = false;
  const commandBuffer: DirectorCommand[] = [];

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
  /** What the loop itself has to say is told at once, so that nothing queued overtakes it. */
  const tell = (event: MachineEvent) => Effect.sync(() => actor.send(event));
  const choiceMenu = yield* makeChoiceMenu(options.presenter, offerEvent);
  const reportFailure = makeReport(tell);
  const { ensureAssets, presentStage } = makeStage(options);
  const notices = makeNotices(options.presenter, yield* Effect.scope);
  const { saveSlot, autosave, writeLineage, deleteSlot } = makeSaves({
    options,
    live,
    localeOf,
    offerEvent,
    notices,
  });
  const {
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
  } = yield* makeBatches({
    options,
    factory,
    ensureAssets,
    autosave,
    writeLineage,
    notices,
    live,
    localeOf,
    presenterPaced,
    offerEvent,
    tell,
    actor,
  });
  const { interruptHost, clearIdle, sendInput, callBridge, runIdle, pickIdle, settle } = makeHost({
    options,
    currentView,
    busy,
    presenting,
    playBatch,
    reportFailure,
    tell,
    queueResult,
  });
  /** A reader's answer to what is on screen goes with it; any other action stands. */
  const answers = new Set<PlayerAction["type"]>(["choose", "advance", "pickIdle"]);
  const act = (action: PlayerAction) =>
    Effect.suspend(() => (answers.has(action.type) ? presented()(action) : offerEvent(action)));

  actor.on("*", (value) => {
    if (isCommand(value)) commandBuffer.push(value);
  });

  const stopTimers = Effect.fn("Lute.Player.Director.stopTimers")(function* () {
    yield* choiceMenu.stopCountdown;
    yield* stopAuto;
  });

  /** Stop what the current await runs: batch, timers, host hook and choice menu. */
  const stopAwait = Effect.gen(function* () {
    yield* interruptBatch();
    yield* stopTimers();
    yield* interruptHost();
    yield* choiceMenu.close;
    clearIdle();
  });

  const { loadSlot, continueLatest, restoreSave, rollback } = makeRestores({
    options,
    stopAwait,
    presentStage,
    readJournal,
    forgetLine,
    autosave,
    tell,
    currentView,
    busy,
    notices,
  });
  const overlayScreen = makeScreens({ options, live, localeOf, locales });

  const answerEvent = (event: LoopEvent): Effect.Effect<void, never, Scope.Scope> => {
    switch (event.type) {
      case "pickIdle":
        return pickIdle(event.index);
      case "send":
        return sendInput(event.input).pipe(
          // failure-policy: a UI send has no caller to answer; it is logged.
          Effect.catchCause((cause) => Effect.logWarning("send refused", cause)),
        );
      case "replayVoice":
        return replayVoice(event.voiceKey);
    }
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
        return choiceMenu.startCountdown(command.seconds);
      case "countdown.pause":
        return choiceMenu.pauseCountdown;
      case "countdown.resume":
        return choiceMenu.resumeCountdown;
      case "countdown.cancel":
        return choiceMenu.cancelCountdown;
      case "choice.show": {
        const locale = localeOf(live.settings);
        const view = () => factory.choiceView(command.await, locale);
        return choiceMenu.show(view);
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
          if (isLoopEvent(event)) yield* answerEvent(event);
          else if (event.type === "advance" && presenterPaced && !currentView().uiHidden) {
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
  // Settings are written after the call that changed them returned: their failures come here.
  yield* Effect.forkScoped(
    Stream.runForEach(options.profile.settingsWriteFailures, (error) =>
      Effect.andThen(
        Effect.logWarning("settings write failed", error),
        notices.notify({ _tag: "SettingsNotSaved" }),
      ),
    ),
  );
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
