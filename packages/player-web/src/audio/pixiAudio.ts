import { Clock, Deferred, Duration, Effect, Fiber, Option, Ref, Schedule, Scope } from "effect";
import type { AudioChannel, AudioPlay, AudioPort, Volumes } from "@lute-lang/player";

/** A typed failure raised by the sound backend while decoding or starting media. */
export class AudioDecodeError extends Error {
  readonly _tag = "AudioDecodeError";

  constructor(
    readonly file: string,
    cause: unknown,
  ) {
    super(
      `Unable to decode or play audio ${file}: ${cause instanceof Error ? cause.message : String(cause)}`,
    );
  }
}

/** The playback object required by {@link PixiAudio}; useful for deterministic unit tests. */
export interface AudioPlayback {
  readonly setVolume: (volume: number) => void;
  readonly stop: () => void;
  readonly ended: Effect.Effect<void>;
}

/** Backend seam for PixiAudio. The default implementation delegates to @pixi/sound. */
export interface AudioBackend {
  readonly load: (file: string) => Effect.Effect<void, AudioDecodeError>;
  readonly play: (
    file: string,
    options: { readonly loop: boolean; readonly volume: number },
  ) => Effect.Effect<AudioPlayback, AudioDecodeError>;
  readonly unlock: Effect.Effect<void, AudioDecodeError>;
}

interface ActivePlayback {
  readonly channel: AudioChannel;
  readonly file: string;
  /** The requested level in [0, 1]; mid volume-change ramp it holds the ramp's current value. */
  inputVolume: number;
  /** The live fade multiplier in [0, 1] (0 while silent before a fade-in, 1 at rest). */
  factor: number;
  readonly playback: AudioPlayback;
  fade: Fiber.Fiber<void, never> | undefined;
  /** Set once the playback is fading out or stopped; it no longer counts as playing. */
  stopping: boolean;
}

const channels = ["music", "sfx", "voice"] as const;
/** How often a fade sets the volume. */
const fadeStep = Duration.millis(50);

const clamp = (value: number): number => Math.max(0, Math.min(1, value));
const positive = (value: number): number => (Number.isFinite(value) && value > 0 ? value : 0);

/** Constructor options for {@link PixiAudio}. */
export interface PixiAudioOptions {
  readonly backend: AudioBackend;
  readonly logger?: (message: string, error?: unknown) => void;
  readonly initialVolumes?: Volumes;
  /**
   * The scope that owns the fibers of plays begun while audio is locked: closing it
   * interrupts them, so none outlives the player. Without it they are detached.
   */
  readonly scope?: Scope.Scope;
}

interface AudioState {
  readonly unlocked: Ref.Ref<boolean>;
  readonly backend: AudioBackend;
  readonly logger: (message: string, error?: unknown) => void;
  readonly active: Record<AudioChannel, Array<ActivePlayback>>;
  currentVolumes: Volumes;
  readonly gate: Deferred.Deferred<void>;
  /** Tokens of the plays still in progress (not yet started), per channel; see {@link beginRequest}. */
  readonly pending: Record<AudioChannel, Set<Deferred.Deferred<void>>>;
  readonly scope: Scope.Scope | undefined;
  closed: boolean;
}

/** Complete every play of `channel` still in progress (not yet started): each returns without starting. */
const supersede = (state: AudioState, channel: AudioChannel): void => {
  const requests = [...state.pending[channel]];
  state.pending[channel].clear();
  for (const request of requests) Deferred.doneUnsafe(request, Effect.void);
};

/**
 * Register a `play` of `channel`: its token is completed by that channel's `stop`
 * (every pending play of the channel) and, for music, by any later music `play`
 * (superseding the play still in progress, whatever it waits for). Once the audio
 * is closed, a new play's token is complete from the start.
 */
const beginRequest = (state: AudioState, channel: AudioChannel): Deferred.Deferred<void> => {
  if (channel === "music") supersede(state, channel);
  const request = Deferred.makeUnsafe<void>();
  if (state.closed) Deferred.doneUnsafe(request, Effect.void);
  else state.pending[channel].add(request);
  return request;
};

const effectiveVolume = (state: AudioState, channel: AudioChannel, inputVolume: number): number =>
  clamp(inputVolume * state.currentVolumes.master * state.currentVolumes[channel]);

const removeRecord = (state: AudioState, record: ActivePlayback): void => {
  const records = state.active[record.channel];
  const index = records.indexOf(record);
  if (index >= 0) records.splice(index, 1);
};

const interruptFade = (record: ActivePlayback): Effect.Effect<void> =>
  record.fade === undefined
    ? Effect.void
    : Fiber.interrupt(record.fade).pipe(
        Effect.asVoid,
        Effect.tap(() =>
          Effect.sync(() => {
            record.fade = undefined;
          }),
        ),
      );

const applyVolume = (state: AudioState, record: ActivePlayback): void => {
  record.playback.setVolume(
    effectiveVolume(state, record.channel, record.inputVolume) * record.factor,
  );
};

/**
 * Move `record` through `advance(progress)` over `duration` seconds on a
 * detached fiber, applying its volume after each step. Progress is read from the
 * clock, so late steps make a fade coarser, not longer.
 */
const ramp = (
  state: AudioState,
  record: ActivePlayback,
  duration: number,
  advance: (progress: number) => void,
  stopAtEnd: boolean,
): Effect.Effect<Fiber.Fiber<void, never>> => {
  const total = Duration.toMillis(Duration.seconds(duration));
  const stepLimit = Duration.toMillis(fadeStep);
  const fade = Effect.gen(function* () {
    if (total > 0) {
      const begun = yield* Clock.currentTimeMillis;
      let elapsed = 0;
      const step = Effect.gen(function* () {
        elapsed = (yield* Clock.currentTimeMillis) - begun;
        advance(Math.min(1, elapsed / total));
        applyVolume(state, record);
        return elapsed;
      });
      yield* Effect.sleep(Duration.millis(Math.min(stepLimit, total)));
      yield* Effect.repeat(step, {
        schedule: Schedule.spaced(fadeStep).pipe(
          Schedule.modifyDelay(() =>
            Effect.succeed(Duration.millis(Math.min(stepLimit, Math.max(0, total - elapsed)))),
          ),
        ),
        while: (current) => current < total,
      });
    }
    if (stopAtEnd) {
      record.playback.stop();
      removeRecord(state, record);
    }
  });
  return Effect.tap(Effect.forkDetach(fade), (fiber) =>
    Effect.sync(() => {
      record.fade = fiber;
    }),
  );
};

/** Fade `record`'s live factor to `to` over `duration` seconds, starting from wherever it is now. */
const startFade = (
  state: AudioState,
  record: ActivePlayback,
  to: number,
  duration: number,
  stopAtEnd: boolean,
): Effect.Effect<Fiber.Fiber<void, never>> => {
  const from = record.factor;
  return ramp(
    state,
    record,
    duration,
    (progress) => {
      record.factor = from + (to - from) * progress;
    },
    stopAtEnd,
  );
};

/**
 * Move a playing record to a new input volume, fading over `fade` seconds
 * from its current level (finishing an interrupted fade-in); it keeps playing.
 */
const changeVolume = (
  state: AudioState,
  record: ActivePlayback,
  inputVolume: number,
  fade: number,
): Effect.Effect<void> =>
  Effect.gen(function* () {
    yield* interruptFade(record);
    const duration = positive(fade);
    if (duration === 0) {
      record.inputVolume = inputVolume;
      record.factor = 1;
      applyVolume(state, record);
      return;
    }
    const fromVolume = record.inputVolume;
    const fromFactor = record.factor;
    yield* ramp(
      state,
      record,
      duration,
      (progress) => {
        record.inputVolume = fromVolume + (inputVolume - fromVolume) * progress;
        record.factor = fromFactor + (1 - fromFactor) * progress;
      },
      false,
    );
  });

const stopVoiceImmediately = (state: AudioState): Effect.Effect<void> =>
  Effect.gen(function* () {
    const records = state.active.voice.slice();
    for (const record of records) {
      yield* interruptFade(record);
      record.playback.stop();
      removeRecord(state, record);
    }
  });

const replaceMusic = (state: AudioState, fade: number): Effect.Effect<void> =>
  Effect.gen(function* () {
    const old = state.active.music.slice();
    for (const record of old) {
      record.stopping = true;
      yield* interruptFade(record);
      if (positive(fade) === 0) {
        record.playback.stop();
        removeRecord(state, record);
      } else {
        yield* startFade(state, record, 0, fade, true);
      }
    }
  });

const beginPlayback = (
  state: AudioState,
  channel: AudioChannel,
  soundToPlay: AudioPlay,
  superseded: () => boolean,
): Effect.Effect<void> =>
  // Uninterruptible but for its waits: a sound that started is always recorded, so `stop` and `close` find it.
  Effect.uninterruptibleMask((restore) =>
    Effect.gen(function* () {
      if (channel === "music" && !soundToPlay.restart) {
        const playing = state.active.music.filter((record) => !record.stopping).at(-1);
        if (playing !== undefined && playing.file === soundToPlay.file) {
          yield* changeVolume(state, playing, clamp(soundToPlay.volume), soundToPlay.fade);
          return;
        }
      }
      const loaded = yield* restore(state.backend.load(soundToPlay.file)).pipe(
        Effect.tapError((error) =>
          Effect.sync(() =>
            state.logger(`Audio file missing or undecodable: ${soundToPlay.file}`, error),
          ),
        ),
        // failure-policy: logged above; a sound that does not load is not played.
        Effect.option,
      );
      if (Option.isNone(loaded) || superseded()) return;
      const inputVolume = clamp(soundToPlay.volume);
      if (channel === "voice") yield* stopVoiceImmediately(state);
      const playback = yield* restore(
        state.backend.play(soundToPlay.file, {
          loop: soundToPlay.loop,
          volume: effectiveVolume(state, channel, inputVolume),
        }),
      ).pipe(
        Effect.tapError((error) =>
          Effect.sync(() => state.logger(`Audio playback failed: ${soundToPlay.file}`, error)),
        ),
        // failure-policy: logged above; a sound the backend refuses is not played.
        Effect.option,
      );
      if (Option.isNone(playback)) return;
      if (channel === "music" && !superseded()) yield* replaceMusic(state, soundToPlay.fade);
      if (superseded()) {
        // Superseded while the backend started it or the old music gave way: stop it at once, never record it.
        playback.value.stop();
        return;
      }
      const record: ActivePlayback = {
        channel,
        file: soundToPlay.file,
        inputVolume,
        factor: positive(soundToPlay.fade) > 0 ? 0 : 1,
        playback: playback.value,
        fade: undefined,
        stopping: false,
      };
      state.active[channel].push(record);
      applyVolume(state, record);
      if (positive(soundToPlay.fade) > 0) {
        yield* startFade(state, record, 1, soundToPlay.fade, false);
      }
      if (!soundToPlay.loop) {
        // Forgotten when it ends, also when nothing waits for it any more.
        const ended = yield* Effect.forkDetach(
          Effect.andThen(
            record.playback.ended,
            Effect.sync(() => removeRecord(state, record)),
          ),
          { startImmediately: true },
        );
        yield* restore(Fiber.await(ended));
      }
    }),
  );

/** Play the sound, first waiting for the unlock gate when `locked`; `request` is the play's token (see {@link beginRequest}). */
const startPlayback = (
  state: AudioState,
  channel: AudioChannel,
  soundToPlay: AudioPlay,
  request: Deferred.Deferred<void>,
  locked: boolean,
): Effect.Effect<void> =>
  Effect.gen(function* () {
    const superseded = (): boolean => Deferred.isDoneUnsafe(request);
    if (locked) {
      // The supersession must wake the wait: the gate may stay closed for good.
      yield* Effect.raceFirst(Deferred.await(state.gate), Deferred.await(request));
    }
    if (superseded()) return;
    yield* beginPlayback(state, channel, soundToPlay, superseded);
  }).pipe(
    Effect.ensuring(
      Effect.sync(() => {
        state.pending[channel].delete(request);
      }),
    ),
  );

/**
 * PixiJS/@pixi-sound implementation of the player AudioPort.
 *
 * Playback is deliberately best-effort: an absent optional file is logged and does
 * not stop the story. Fade jobs run in detached Effect fibers so superseding a
 * channel interrupts the old Clock-driven fade without interrupting the caller.
 */
export class PixiAudio implements AudioPort {
  readonly unlocked = Ref.makeUnsafe(false);
  readonly unlock: Effect.Effect<void>;
  private readonly state: AudioState;

  constructor(options: PixiAudioOptions) {
    const state: AudioState = {
      unlocked: this.unlocked,
      scope: options.scope,
      backend: options.backend,
      logger: options.logger ?? ((message, error) => console.warn(message, error)),
      active: { music: [], sfx: [], voice: [] },
      currentVolumes: options.initialVolumes ?? { master: 1, music: 1, sfx: 1, voice: 1 },
      gate: Deferred.makeUnsafe<void>(),
      pending: { music: new Set(), sfx: new Set(), voice: new Set() },
      closed: false,
    };
    this.state = state;
    this.unlock = Effect.gen(function* () {
      if (!Ref.getUnsafe(state.unlocked)) {
        // failure-policy: logged to the logger; the gate opens anyway, so nothing waits for good.
        yield* state.backend.unlock.pipe(
          Effect.catch((error) => {
            state.logger("Audio context could not be resumed", error);
            return Effect.void;
          }),
        );
        yield* Ref.set(state.unlocked, true);
        yield* Deferred.succeed(state.gate, undefined);
      }
    });
  }

  /**
   * Play a channel sound, waiting for finite sounds to end; while audio is locked
   * it returns at once and the sound starts on unlock. Music without
   * `restart` whose file is the one already playing only changes its volume,
   * fading over `fade`, without restarting it (spec 0.41.0 §7.7). A music `play`
   * or `stop` supersedes every earlier music `play` still in progress (waiting for
   * the unlock, its file or the backend): that play completes at once without
   * starting, and a backend play resolving after that is stopped, not recorded.
   */
  readonly play = Effect.fn("Lute.Web.PixiAudio.play")(
    { self: this },
    function* (
      this: PixiAudio,
      channel: AudioChannel,
      soundToPlay: AudioPlay,
    ): Effect.fn.Return<void> {
      const { state } = this;
      // A play is superseded by its channel's `stop`, and a music play also by any later music play (spec 0.47.2 §3).
      const request = beginRequest(state, channel);
      if (!Ref.getUnsafe(state.unlocked)) {
        // Audio is locked (spec 0.48.1 §3): the sound starts once it unlocks, on a
        // fiber of the audio's scope, and this `play` returns at once so that nothing waits
        // for a sound that cannot start (a host-driven batch never hangs on the first gesture).
        const locked = startPlayback(state, channel, soundToPlay, request, true);
        yield* state.scope === undefined
          ? Effect.forkDetach(locked, { startImmediately: true })
          : Effect.forkIn(locked, state.scope, { startImmediately: true });
        return;
      }
      yield* startPlayback(state, channel, soundToPlay, request, false);
    },
  );

  /**
   * Fade and stop every playback currently in a channel. A later `stop` or music
   * `play` takes over a fade still running, and this one then completes at once.
   */
  readonly stop = Effect.fn("Lute.Web.PixiAudio.stop")(
    { self: this },
    function* (this: PixiAudio, channel: AudioChannel, fade: number): Effect.fn.Return<void> {
      const { state } = this;
      supersede(state, channel);
      const records = state.active[channel].slice();
      if (records.length === 0) return;
      for (const record of records) {
        record.stopping = true;
        yield* interruptFade(record);
      }
      const duration = positive(fade);
      if (duration === 0) {
        for (const record of records) {
          record.playback.stop();
          removeRecord(state, record);
        }
        return;
      }
      yield* Effect.forEach(
        records,
        (record) => Effect.flatMap(startFade(state, record, 0, duration, true), Fiber.await),
        { concurrency: "unbounded", discard: true },
      );
    },
  );

  /** Stop every sound of this audio at once and start no more; other sounds of the page play on. */
  readonly close: Effect.Effect<void> = Effect.suspend(() => {
    this.state.closed = true;
    return Effect.forEach(channels, (channel) => this.stop(channel, 0), { discard: true });
  });

  /** Set master/channel gains and apply them immediately to every active instance. */
  readonly setVolumes = Effect.fn("Lute.Web.PixiAudio.setVolumes")(
    { self: this },
    function* (this: PixiAudio, volumes: Volumes): Effect.fn.Return<void> {
      const { state } = this;
      yield* Effect.sync(() => {
        state.currentVolumes = {
          master: clamp(volumes.master),
          music: clamp(volumes.music),
          sfx: clamp(volumes.sfx),
          voice: clamp(volumes.voice),
        };
        for (const channel of channels) {
          for (const record of state.active[channel]) applyVolume(state, record);
        }
      });
    },
  );
}

/** Construct a PixiAudio from an injected backend. */
export const makePixiAudio = (options: PixiAudioOptions): PixiAudio => new PixiAudio(options);
