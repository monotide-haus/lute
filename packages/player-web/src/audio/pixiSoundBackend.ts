import { Deferred, Effect } from "effect";
import { sound, webaudio } from "@pixi/sound";
import { AudioDecodeError, type AudioBackend, type AudioPlayback } from "./pixiAudio.js";

const clamp = (value: number): number => Math.max(0, Math.min(1, value));

/** Real @pixi/sound backend used by the browser player. */
export const pixiSoundBackend: AudioBackend = {
  load: (file) =>
    Effect.callback<void, AudioDecodeError>((resume) => {
      if (sound.exists(file)) {
        resume(Effect.succeed(undefined));
        return;
      }
      try {
        sound.add(file, {
          url: file,
          preload: true,
          loaded: (error) =>
            resume(
              error == null
                ? Effect.succeed(undefined)
                : Effect.fail(new AudioDecodeError(file, error)),
            ),
        });
      } catch (error) {
        resume(Effect.fail(new AudioDecodeError(file, error)));
      }
    }),
  play: (file, options) =>
    Effect.tryPromise({
      try: async (signal): Promise<AudioPlayback> => {
        const instance = await sound.play(file, { loop: options.loop, volume: options.volume });
        // The library hands an instance that ended to the next sound, whoever plays it:
        // from then on this playback must not touch it.
        const ended = Deferred.makeUnsafe<void>();
        const finish = (): void => {
          Deferred.doneUnsafe(ended, Effect.void);
        };
        instance.once("end", finish);
        instance.once("stop", finish);
        const stop = (): void => {
          if (Deferred.isDoneUnsafe(ended)) return;
          instance.stop();
          // While the window is unfocused the library keeps its sounds paused, and stopping a
          // paused one does nothing: it would play on at focus. The event makes it let go at once.
          if (!Deferred.isDoneUnsafe(ended) && instance instanceof webaudio.WebAudioInstance)
            instance.emit("stop");
        };
        // One started while the window is unfocused does not know that it is paused, and the
        // library would start it a second time at focus: this makes it look.
        if (sound.context.paused) instance.paused = false;
        // An interrupted play hands its sound to nobody, so nobody else would stop it.
        if (signal.aborted) stop();
        else signal.addEventListener("abort", stop, { once: true });
        return {
          setVolume: (volume) => {
            if (!Deferred.isDoneUnsafe(ended)) instance.volume = clamp(volume);
          },
          stop,
          ended: Deferred.await(ended),
        };
      },
      catch: (error) => new AudioDecodeError(file, error),
    }),
  unlock: Effect.tryPromise({
    try: () => {
      const context = sound.context;
      if (
        context instanceof webaudio.WebAudioContext &&
        context.audioContext.state === "suspended"
      ) {
        return context.audioContext.resume().then(() => undefined);
      }
      return Promise.resolve(undefined);
    },
    catch: (error) => new AudioDecodeError("<audio-context>", error),
  }),
};
