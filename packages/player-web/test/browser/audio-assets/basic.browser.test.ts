import { sound } from "@pixi/sound";
import { Effect, Exit, Scope } from "effect";
import { Assets } from "pixi.js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PixiAssets } from "../../../src/assets/pixiAssets.js";
import { pixiAssetsBackend } from "../../../src/assets/pixiAssetsBackend.js";
import { pixiSoundBackend } from "../../../src/audio/pixiSoundBackend.js";
import { PixiAudio } from "../../../src/audio/pixiAudio.js";

const png =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

const wavBlob = (): Blob => {
  const bytes = new ArrayBuffer(44 + 160);
  const view = new DataView(bytes);
  const write = (offset: number, text: string): void => {
    for (let index = 0; index < text.length; index += 1)
      view.setUint8(offset + index, text.charCodeAt(index));
  };
  write(0, "RIFF");
  view.setUint32(4, 196, true);
  write(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, 8000, true);
  view.setUint32(28, 8000, true);
  view.setUint16(32, 1, true);
  view.setUint16(34, 8, true);
  write(36, "data");
  view.setUint32(40, 160, true);
  return new Blob([bytes], { type: "audio/wav" });
};

describe("browser audio and assets", () => {
  it("loads and unloads a generated PNG and WAV", async () => {
    const wavUrl = `${URL.createObjectURL(wavBlob())}#tone.wav`;
    const assets = await Effect.runPromise(
      PixiAssets.make({ backend: pixiAssetsBackend, graceSeconds: 0 }),
    );
    const scope = await Effect.runPromise(Scope.make());
    await Effect.runPromise(Scope.provide(scope)(assets.ensure([png, wavUrl])));
    expect(assets.texture(png)).toBeDefined();
    await Effect.runPromise(Scope.close(scope, Exit.void));
    URL.revokeObjectURL(wavUrl.split("#")[0] ?? wavUrl);
  });
  it("leaves the host Pixi Assets manager available for its own base path", async () => {
    const warning = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    await Assets.init({ basePath: "forge/" });
    expect(Assets.resolver.basePath).toBe("forge/");
    expect(warning).not.toHaveBeenCalledWith(expect.stringContaining("already initialized"));
    warning.mockRestore();
  });

  it("plays a generated WAV through PixiAudio", async () => {
    const wavUrl = `${URL.createObjectURL(wavBlob())}#tone.wav`;
    const audio = new PixiAudio({ backend: pixiSoundBackend });
    await Effect.runPromise(audio.unlock);
    await Effect.runPromise(
      audio.play("sfx", { file: wavUrl, loop: false, volume: 0.1, fade: 0, restart: true }),
    );
    URL.revokeObjectURL(wavUrl.split("#")[0] ?? wavUrl);
  });

  it("keeps a released sound while it plays, and removes it when it stops", async () => {
    const wavUrl = `${URL.createObjectURL(wavBlob())}#tone.wav`;
    const assets = await Effect.runPromise(
      PixiAssets.make({ backend: pixiAssetsBackend, graceSeconds: 0 }),
    );
    const audio = new PixiAudio({ backend: pixiSoundBackend });
    await Effect.runPromise(audio.unlock);
    // As a batch does: its scope loads the music, starts it, and closes.
    await Effect.runPromise(
      Effect.scoped(
        Effect.andThen(
          assets.ensure([wavUrl]),
          audio.play("music", { file: wavUrl, loop: true, volume: 0.1, fade: 0, restart: true }),
        ),
      ),
    );
    expect(sound.exists(wavUrl, false) && sound.find(wavUrl).isPlaying).toBe(true);
    await Effect.runPromise(audio.stop("music", 0));
    expect(sound.exists(wavUrl, false)).toBe(false);
    URL.revokeObjectURL(wavUrl.split("#")[0] ?? wavUrl);
  });

  it("closing an audio stops its own sounds and leaves another's, also of the same file", async () => {
    const wavUrl = `${URL.createObjectURL(wavBlob())}#tone.wav`;
    const play = { file: wavUrl, loop: true, volume: 0.1, fade: 0, restart: true };
    const audio = new PixiAudio({ backend: pixiSoundBackend });
    const other = new PixiAudio({ backend: pixiSoundBackend });
    for (const each of [audio, other]) {
      await Effect.runPromise(each.unlock);
      await Effect.runPromise(each.play("music", play));
    }
    expect(sound.find(wavUrl).instances).toHaveLength(2);
    await Effect.runPromise(audio.close);
    expect(sound.find(wavUrl).instances).toHaveLength(1);
    await Effect.runPromise(other.close);
    expect(sound.find(wavUrl).isPlaying).toBe(false);
    sound.remove(wavUrl);
    URL.revokeObjectURL(wavUrl.split("#")[0] ?? wavUrl);
  });

  it("a playback that ended never touches the next sound", async () => {
    const wavUrl = `${URL.createObjectURL(wavBlob())}#tone.wav`;
    await Effect.runPromise(pixiSoundBackend.unlock);
    await Effect.runPromise(pixiSoundBackend.load(wavUrl));
    const start = pixiSoundBackend.play(wavUrl, { loop: true, volume: 0.1 });
    const ended = await Effect.runPromise(start);
    ended.stop();
    const next = await Effect.runPromise(start);
    ended.stop();
    expect(sound.find(wavUrl).isPlaying).toBe(true);
    next.stop();
    expect(sound.find(wavUrl).isPlaying).toBe(false);
    sound.remove(wavUrl);
    URL.revokeObjectURL(wavUrl.split("#")[0] ?? wavUrl);
  });
});

describe("sounds while the window is unfocused", () => {
  /** The looping sources that really play, as the browser is told. */
  const live = new Set<AudioBufferSourceNode>();

  beforeEach(async () => {
    live.clear();
    const { start, stop } = AudioBufferSourceNode.prototype;
    vi.spyOn(AudioBufferSourceNode.prototype, "start").mockImplementation(function (
      this: AudioBufferSourceNode,
      ...args: Parameters<typeof start>
    ) {
      if (this.loop) live.add(this);
      start.apply(this, args);
    });
    vi.spyOn(AudioBufferSourceNode.prototype, "stop").mockImplementation(function (
      this: AudioBufferSourceNode,
      ...args: Parameters<typeof stop>
    ) {
      live.delete(this);
      stop.apply(this, args);
    });
    await Effect.runPromise(pixiSoundBackend.unlock);
    // The library minds the focus only once it has seen a press with audio running.
    document.dispatchEvent(new MouseEvent("mousedown"));
  });
  afterEach(() => {
    window.dispatchEvent(new Event("focus"));
    sound.removeAll();
    vi.restoreAllMocks();
  });

  const blur = async (): Promise<void> => {
    window.dispatchEvent(new Event("blur"));
    expect(sound.context.paused).toBe(true);
    // The library fades the sounds out before it stops them.
    await vi.waitFor(() => expect(live.size).toBe(0));
  };
  const focus = (): void => {
    window.dispatchEvent(new Event("focus"));
    expect(sound.context.paused).toBe(false);
  };
  const loop = (file: string) => ({ file, loop: true, volume: 0.1, fade: 0, restart: true });

  it("music changed, stopped or closed then does not come back at focus", async () => {
    const blob = URL.createObjectURL(wavBlob());
    const [one, two] = [`${blob}#one.wav`, `${blob}#two.wav`];
    const assets = await Effect.runPromise(
      PixiAssets.make({ backend: pixiAssetsBackend, graceSeconds: 0 }),
    );
    const audio = new PixiAudio({ backend: pixiSoundBackend });
    await Effect.runPromise(audio.unlock);
    const play = (file: string): Promise<void> =>
      Effect.runPromise(
        Effect.scoped(Effect.andThen(assets.ensure([file]), audio.play("music", loop(file)))),
      );

    await play(one);
    expect(live.size).toBe(1);
    await blur();
    await play(two);
    // Its file is let go of at once, without waiting for a focus that may never come.
    expect(sound.exists(one, false)).toBe(false);
    focus();
    expect(live.size).toBe(1);
    expect(sound.find(two).instances).toHaveLength(1);

    await blur();
    await Effect.runPromise(audio.stop("music", 0));
    expect(sound.exists(two, false)).toBe(false);
    focus();
    expect(live.size).toBe(0);

    await play(one);
    expect(live.size).toBe(1);
    await blur();
    // What unmounting a player does.
    await Effect.runPromise(audio.close);
    expect(sound.exists(one, false)).toBe(false);
    focus();
    expect(live.size).toBe(0);
    URL.revokeObjectURL(blob);
  });

  it("a sound started then plays once at focus, and stops", async () => {
    const blob = URL.createObjectURL(wavBlob());
    const file = `${blob}#tone.wav`;
    await Effect.runPromise(pixiSoundBackend.load(file));
    window.dispatchEvent(new Event("blur"));
    expect(sound.context.paused).toBe(true);
    // More than the library has used instances to hand out again: some are new.
    const playbacks = await Promise.all(
      Array.from({ length: 12 }, () =>
        Effect.runPromise(pixiSoundBackend.play(file, { loop: true, volume: 0.1 })),
      ),
    );
    focus();
    expect(live.size).toBe(12);
    for (const playback of playbacks) playback.stop();
    expect(live.size).toBe(0);
    URL.revokeObjectURL(blob);
  });
});
