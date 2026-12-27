import { Deferred, Effect, Layer, Schema, Stream, SubscriptionRef } from "effect";
import { TestClock } from "effect/testing";
import * as KeyValueStore from "effect/persistence/KeyValueStore";
import * as Contract from "../../../runtime/src/generated/Contract.js";
import * as LuteBun from "../../../runtime/src/bun.js";
import { BundleSource } from "../../../runtime/src/BundleSource.js";
import * as RuntimeSession from "../../../runtime/src/Session.js";
import { PlayerSession, layer as sessionLayer } from "../../src/session/index.js";
import {
  ProfileStore,
  SaveStore,
  profileLayer,
  layer as saveLayer,
} from "../../src/stores/index.js";
import type { SettingsChanges } from "../../src/stores/index.js";
import { make as makeDirector } from "../../src/director/index.js";
import type { Autosave, LinePacing } from "../../src/director/index.js";
import type { CueFactoryOptions } from "../../src/cues/index.js";
import * as Scheduler from "../../src/scheduler/index.js";
import { AssetMissing } from "../../src/ports/index.js";
import type {
  AudioChannel,
  AudioPlay,
  LineView,
  PlayerNotice,
  Presenter,
  ScreenModel,
  StageCue,
  Volumes,
  PlayerHost,
} from "../../src/ports/index.js";
import type { Bindings } from "../../src/bindings/schema.js";
import type { CueFactoryShape, CueFactoryWrapper, Stage } from "../../src/model.js";

/** Keys whose reads, or writes (`set` and `remove`), fail: a full or broken store. */
export interface Faults {
  read: (key: string) => boolean;
  write: (key: string) => boolean;
}
export const faults = (): Faults => ({ read: () => false, write: () => false });

/** A memory store that fails where `failing` says so, when it is asked. */
const faultyStore = (failing: Faults) =>
  Layer.effect(
    KeyValueStore.KeyValueStore,
    Effect.map(KeyValueStore.KeyValueStore, (store) => {
      const refused = (method: string, key: string) =>
        Effect.fail(
          new KeyValueStore.KeyValueStoreError({ method, key, message: `${method} refused` }),
        );
      return {
        ...store,
        get: (key: string) => (failing.read(key) ? refused("get", key) : store.get(key)),
        has: (key: string) => (failing.read(key) ? refused("has", key) : store.has(key)),
        set: (key: string, value: string | Uint8Array) =>
          failing.write(key) ? refused("set", key) : store.set(key, value),
        remove: (key: string) => (failing.write(key) ? refused("remove", key) : store.remove(key)),
      };
    }),
  ).pipe(Layer.provide(KeyValueStore.layerMemory));

export const flush = Effect.forEach(Array.from({ length: 100 }), () => Effect.yieldNow, {
  discard: true,
});
export const record = (value: unknown): Readonly<Record<string, unknown>> =>
  Schema.decodeUnknownSync(Schema.Record(Schema.String, Schema.Unknown))(value);
export const seed = { derive: true };
export const defaultBindings: Bindings = {
  bindingsVersion: "0.55",
  canvas: { width: 1920, height: 1080 },
  flow: { newGame: { occasion: "visit" } },
};
export interface Options {
  readonly host?: PlayerHost;
  readonly bindings?: Bindings;
  readonly choices?: string[];
  /** `showLine` waits until the line is revealed (`revealLine`) or the reader confirms (`h.confirmLine`). */
  readonly typing?: boolean;
  readonly voiceMs?: number;
  readonly missing?: ReadonlySet<string>;
  readonly seed?: Contract.Seed;
  readonly linePacing?: LinePacing;
  readonly autosave?: Autosave;
  readonly confirmsLines?: boolean;
  /** Entries the store holds before the player boots. */
  readonly stored?: Readonly<Record<string, string>>;
  /** Where the store fails; a test changes its functions while it runs. */
  readonly faults?: Faults;
  /** What the presenter's `notify` does beyond recording; `false`: a presenter without one. */
  readonly notify?: Effect.Effect<void> | false;
  /** Settings the profile holds before the player boots. */
  readonly settings?: SettingsChanges;
  /** A `showChoice` of the test's own; also one a host without types could write (it may fail). */
  readonly menu?: () => Effect.Effect<string, string>;
  /** What `hideChoice` also does, for a `menu` that waits for it. */
  readonly hide?: Effect.Effect<void>;
  /** Runs before a capture answers, so a test can hold the director's loop in a save. */
  readonly capture?: Effect.Effect<void>;
  /** What playing a voice does, instead of sounding for `voiceMs`. */
  readonly voice?: Effect.Effect<void>;
  /** A default-factory wrapper, or a pre-composed factory built from the loaded bundle. */
  readonly cueFactory?:
    | CueFactoryWrapper
    | {
        readonly compose: (
          bundle: CueFactoryOptions["bundle"],
          bindings: Bindings,
        ) => CueFactoryShape;
      };
}
export const harness = (options: Options = {}) =>
  Effect.gen(function* () {
    const session = yield* PlayerSession;
    const runtime = yield* RuntimeSession.Session;
    const source = yield* BundleSource;
    const compiled = yield* source.load;
    const profile = yield* ProfileStore;
    const saves = yield* SaveStore;
    const kv = yield* KeyValueStore.KeyValueStore;
    const lines: LineView[] = [];
    const lineModes: string[] = [];
    const stages: StageCue[] = [];
    const restores: Stage[] = [];
    const screens: ScreenModel[] = [];
    const plays: { channel: AudioChannel; sound: AudioPlay }[] = [];
    const stops: { channel: AudioChannel; fade: number }[] = [];
    const volumes: Volumes[] = [];
    const ensured: ReadonlyArray<string>[] = [];
    /** Asset loads and sound starts, in call order. */
    const media: string[] = [];
    const choices = options.choices ?? [];
    let typing: Deferred.Deferred<void> | undefined;
    let reveals = 0;
    let clears = 0;
    let captures = 0;
    let hiddenScreens = 0;
    let hiddenChoices = 0;
    /** The values `setUiHidden` was given, in order. */
    const uiHidden: boolean[] = [];
    const notices: PlayerNotice[] = [];
    const presenter: Presenter = {
      stage: (cue) =>
        Effect.sync(() => {
          stages.push(cue);
        }),
      showLine: (line, mode) =>
        Effect.gen(function* () {
          lines.push(line);
          lineModes.push(mode);
          if (options.typing && mode === "normal") {
            typing = yield* Deferred.make<void>();
            yield* Deferred.await(typing);
          }
        }),
      revealLine: Effect.gen(function* () {
        reveals++;
        if (typing) yield* Deferred.succeed(typing, undefined);
      }),
      clearLine: Effect.sync(() => {
        clears++;
      }),
      restore: (stage) =>
        Effect.sync(() => {
          restores.push(stage);
        }),
      showChoice: () =>
        Effect.suspend(() => {
          const next = choices.shift();
          return next === undefined ? Effect.never : Effect.succeed(next);
        }),
      hideChoice: Effect.suspend(() => {
        hiddenChoices++;
        return options.hide ?? Effect.void;
      }),
      showScreen: (screen) =>
        Effect.sync(() => {
          screens.push(screen);
        }),
      hideScreen: Effect.sync(() => {
        hiddenScreens++;
      }),
      setUiHidden: (hidden) =>
        Effect.sync(() => {
          uiHidden.push(hidden);
        }),
      applySettings: () => Effect.void,
      capture: Effect.suspend(() => {
        captures++;
        return Effect.as(options.capture ?? Effect.void, "data:image/png;base64,test");
      }),
      actions: Stream.empty,
      ...(options.confirmsLines === undefined ? {} : { confirmsLines: options.confirmsLines }),
      ...(options.notify === false
        ? {}
        : {
            notify: (notice: PlayerNotice) =>
              Effect.suspend(() => {
                notices.push(notice);
                return options.notify || Effect.void;
              }),
          }),
    };
    if (options.menu !== undefined) Reflect.set(presenter, "showChoice", options.menu);
    const bindings = options.bindings ?? defaultBindings;
    if (options.settings !== undefined) yield* profile.updateSettings(options.settings);
    const director = yield* makeDirector({
      session,
      profile,
      saves,
      presenter,
      bindings,
      bundle: compiled,
      ...(options.host === undefined ? {} : { host: options.host }),
      ...(options.linePacing === undefined ? {} : { linePacing: options.linePacing }),
      ...(options.autosave === undefined ? {} : { autosave: options.autosave }),
      ...(options.cueFactory === undefined
        ? {}
        : {
            cueFactory:
              typeof options.cueFactory === "function"
                ? options.cueFactory
                : options.cueFactory.compose(compiled, bindings),
          }),
      scheduler: yield* Scheduler.make(),
      audio: {
        play: (channel, sound) =>
          Effect.gen(function* () {
            plays.push({ channel, sound });
            media.push(`play ${channel} ${sound.file}`);
            if (channel === "voice") yield* options.voice ?? Effect.sleep(options.voiceMs ?? 2000);
          }),
        stop: (channel, fade) =>
          Effect.sync(() => {
            stops.push({ channel, fade });
          }),
        setVolumes: (value) =>
          Effect.sync(() => {
            volumes.push(value);
          }),
      },
      assets: {
        ensure: (files) =>
          Effect.suspend(() => {
            ensured.push(files);
            media.push(...files.map((file) => `ensure ${file}`));
            const missing = files.find((file) => options.missing?.has(file));
            return missing === undefined
              ? Effect.void
              : Effect.fail(new AssetMissing({ file: missing, message: "missing fixture" }));
          }),
        progress: Stream.empty,
      },
    });
    const action = (action: Parameters<typeof director.actions>[0]) =>
      director.actions(action).pipe(Effect.andThen(flush));
    return {
      director,
      session,
      runtime,
      profile,
      saves,
      kv,
      lines,
      lineModes,
      stages,
      restores,
      screens,
      plays,
      stops,
      volumes,
      ensured,
      media,
      action,
      uiHidden,
      notices,
      reveals: () => reveals,
      clears: () => clears,
      captures: () => captures,
      hiddenScreens: () => hiddenScreens,
      hiddenChoices: () => hiddenChoices,
      /** The reader confirms the typing line (a presenter that takes the confirm itself). */
      confirmLine: Effect.suspend(() =>
        typing === undefined ? Effect.void : Deferred.succeed(typing, undefined),
      ).pipe(Effect.andThen(flush)),
      view: SubscriptionRef.get(director.view),
      tick: (ms: number) => TestClock.adjust(ms).pipe(Effect.andThen(flush)),
    };
  });
export type Harness = Effect.Success<ReturnType<typeof harness>>;
export const withHarness = <A, E, R>(
  bundle: string,
  options: Options,
  use: (h: Harness) => Effect.Effect<A, E, R>,
) => {
  const bindings = options.bindings ?? defaultBindings;
  const runtime = LuteBun.session({ bundle, seed: options.seed ?? seed });
  const player = sessionLayer({ bindings, seed: options.seed ?? seed }).pipe(
    Layer.provideMerge(runtime),
  );
  return Effect.scoped(
    Effect.gen(function* () {
      const session = yield* PlayerSession;
      const store = yield* KeyValueStore.KeyValueStore;
      for (const [key, value] of Object.entries(options.stored ?? {})) yield* store.set(key, value);
      return yield* Effect.flatMap(harness(options), use).pipe(
        Effect.provide(
          Layer.mergeAll(
            profileLayer({ project: session.fingerprint, debounceMs: 0 }),
            saveLayer({ project: session.fingerprint }),
          ),
        ),
      );
    }),
  ).pipe(
    Effect.provide(
      Layer.mergeAll(
        player,
        LuteBun.bundle(bundle),
        options.faults === undefined ? KeyValueStore.layerMemory : faultyStore(options.faults),
      ),
    ),
  );
};
