import {
  AssetsClass,
  detectAvif,
  detectDefaults,
  detectMp4,
  detectOgv,
  detectWebm,
  detectWebp,
  loadJson,
  loadSvg,
  loadTextures,
  loadTxt,
  loadVideoTextures,
  resolveJsonUrl,
  resolveTextureUrl,
  Texture,
  type LoaderParser,
} from "pixi.js";
import { Effect } from "effect";
import { sound } from "@pixi/sound";
import type { AssetBackend } from "./pixiAssets.js";

/**
 * Pixi's video parser, as the loader's parser type has it: there `load` may get
 * no asset or loader, which the video parser needs and Pixi's loader always passes.
 */
const videoTextures: LoaderParser = {
  ...loadVideoTextures,
  load: (url, asset, loader) =>
    asset === undefined || loader === undefined
      ? Promise.reject(new Error(`cannot load the video ${url} without its asset and loader`))
      : loadVideoTextures.load(url, asset, loader),
};

/** Create a private Pixi asset manager with the built-in image parsers attached. */
const createAssetManager = (): AssetsClass => {
  const assets = new AssetsClass();
  assets.loader.parsers.push(loadJson, loadTxt, loadSvg, loadTextures, videoTextures);
  assets.resolver.parsers.push(resolveJsonUrl, resolveTextureUrl);
  assets.detections.push(detectDefaults, detectAvif, detectWebp, detectMp4, detectOgv, detectWebm);
  return assets;
};

/**
 * Remove a sound from the page's sound library once nothing plays it: removing it
 * stops it, and music outlives the batch that loaded its file. A play loads its
 * file first, so one that starts later finds the sound or loads it again.
 */
const removeWhenSilent = (url: string): void => {
  if (!sound.exists(url, false)) return;
  const [playing] = sound.find(url).instances;
  if (playing === undefined) {
    sound.remove(url);
    return;
  }
  const ended = (): void => removeWhenSilent(url);
  playing.once("end", ended);
  playing.once("stop", ended);
};

/** Real Pixi/@pixi-sound asset backend used by the browser player. */
export const createPixiAssetsBackend = (): AssetBackend => {
  const assets = createAssetManager();
  return {
    loadTexture: (url) => Effect.tryPromise(() => assets.load<Texture>(url)),
    // Scene sprites retain textures after a cue scope ends; this private manager
    // outlives those display objects for the duration of the player.
    unloadTexture: (_url, _texture) => Effect.void,
    loadAudio: (url) =>
      Effect.callback<void, unknown>((resume) => {
        if (sound.exists(url)) {
          resume(Effect.succeed(undefined));
          return;
        }
        try {
          sound.add(url, {
            url,
            preload: true,
            loaded: (error) =>
              resume(error == null ? Effect.succeed(undefined) : Effect.fail(error)),
          });
        } catch (error) {
          resume(Effect.fail(error));
        }
      }),
    unloadAudio: (url) => Effect.sync(() => removeWhenSilent(url)),
  };
};

/** Standalone backend for tests and hosts that need one loader instance. */
export const pixiAssetsBackend: AssetBackend = createPixiAssetsBackend();
