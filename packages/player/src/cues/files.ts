/** The bound file a name in a record or a stage stands for, and the music a stage plays. */

import type { Bindings } from "../bindings/schema.js";
import type { Stage } from "../model.js";
import type { AudioPlay } from "../ports/index.js";
import { string, number } from "./record.js";
import type { JsonRecord } from "./record.js";

/**
 * The bound file of an asset id: its `assets` entry, or the id itself as a
 * file relative to `assetsBase`. Cues and restored stages name bound files
 * the same way; the host's `AssetLoader` / `AudioPort` resolve them against
 * `assetsBase` (`BindingsLoader.resolveFile`).
 */
export const assetFile = (bindings: Bindings, assetId: string): string =>
  bindings.assets?.[assetId] ?? assetId;

export const filesForAsset = (bindings: Bindings, assetId: unknown): ReadonlyArray<string> =>
  string(assetId) ? [assetFile(bindings, assetId)] : [];

/** The bound file of a voice key (`voice.pattern`), when voice is bound. */
export const voiceFile = (bindings: Bindings, voiceKey: string): string | undefined => {
  const pattern = bindings.voice?.pattern;
  return pattern && voiceKey ? pattern.replaceAll("{voiceKey}", voiceKey) : undefined;
};

/** A music record's or stage's file: `assetId` (see {@link assetFile}), else the bound `mood`. */
export const musicFile = (
  bindings: Bindings,
  value: { readonly assetId?: unknown; readonly mood?: unknown },
): string | undefined =>
  string(value.assetId)
    ? assetFile(bindings, value.assetId)
    : string(value.mood)
      ? bindings.music?.moods?.[value.mood]
      : undefined;

/**
 * Every bound file a restored stage needs, resolved exactly as the cues and
 * {@link stageMusic} resolve them (ensured before `Presenter.restore` and the
 * music restart).
 */
export const stageFiles = (bindings: Bindings, stage: Stage): ReadonlyArray<string> => {
  const files: string[] = [];
  const background = backgroundFile(bindings, stage.bg ?? {});
  if (background !== undefined) files.push(background);
  for (const actor of stage.actors) {
    const file = spriteFile(bindings, actor);
    if (file !== undefined) files.push(file);
  }
  files.push(
    ...filesForAsset(bindings, stage.cg?.assetId),
    ...filesForAsset(bindings, stage.video?.assetId),
  );
  const music = stageMusic(bindings, stage);
  if (music !== undefined) files.push(music.file);
  return files;
};

/** A background's file: the bound location (and time), else its `assetId` (see {@link assetFile}). */
export const backgroundFile = (bindings: Bindings, value: JsonRecord): string | undefined => {
  const location = string(value.location) ? value.location : undefined;
  const time = string(value.time) ? value.time : undefined;
  const background = location && bindings.backgrounds ? bindings.backgrounds[location] : undefined;
  if (background !== undefined)
    return time && background.times?.[time] ? background.times[time] : background.image;
  return string(value.assetId) ? assetFile(bindings, value.assetId) : undefined;
};

export const spriteFile = (bindings: Bindings, value: JsonRecord): string | undefined => {
  const character =
    string(value.character) && bindings.characters
      ? bindings.characters[value.character]
      : undefined;
  if (!character) return undefined;
  const costume =
    string(value.costume) && character.costumes ? character.costumes[value.costume] : undefined;
  if (costume)
    return string(value.emotion) && costume.emotions?.[value.emotion]
      ? costume.emotions[value.emotion]
      : costume.default;
  return string(value.emotion) && character.sprite.emotions?.[value.emotion]
    ? character.sprite.emotions[value.emotion]
    : character.sprite.default;
};

/**
 * A music record's or stage's `volume` member, as the gain `bindings.volumes`
 * maps it to (clamped to [0, 1]). Absent → 1; a member without a finite gain
 * → 0 (`lute check` rejects it; a stale build plays silent, never loud).
 * Numeric strings are members like any other, never parsed as numbers.
 */
export const musicVolume = (bindings: Bindings, value: unknown): number => {
  if (value === undefined) return 1;
  const gain = string(value) ? bindings.volumes?.[value] : undefined;
  return number(gain) && Number.isFinite(gain) ? Math.min(1, Math.max(0, gain)) : 0;
};

/**
 * The music a restored stage plays (load, rollback, `restore`): none when the
 * stage has no music or its `playback` is `stop` / `fadeOut` (spec 0.41.0 §7.7).
 */
export const stageMusic = (bindings: Bindings, stage: Stage): AudioPlay | undefined => {
  const music = stage.music;
  if (music == null || music.playback === "stop" || music.playback === "fadeOut") return undefined;
  const file = musicFile(bindings, music);
  return file === undefined
    ? undefined
    : { file, loop: true, volume: musicVolume(bindings, music.volume), fade: 0, restart: false };
};
