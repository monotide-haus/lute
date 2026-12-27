/** A runtime record or event as the cue that presents it. */

import { Effect } from "effect";
import type { Bindings } from "../bindings/schema.js";
import type { Cue, CueContext, CueTiming, Event } from "../model.js";
import type { AudioPlay, EffectSpec, LineView, Segment, StageCue } from "../ports/index.js";
import {
  assetFile,
  filesForAsset,
  voiceFile,
  musicFile,
  backgroundFile,
  spriteFile,
  musicVolume,
} from "./files.js";
import { isRecord, string, number, boolean, field, record, kindOf } from "./record.js";
import type { JsonRecord } from "./record.js";
import { localizedText, speakerName } from "./text.js";
import type { Cast } from "./text.js";

const effect = (value: unknown): EffectSpec | undefined => {
  if (!isRecord(value) || !string(value.effect)) return undefined;
  const params: Record<string, number | string | boolean> = {};
  for (const [key, parameter] of Object.entries(value)) {
    if (
      key !== "effect" &&
      parameter !== null &&
      parameter !== undefined &&
      (number(parameter) || string(parameter) || boolean(parameter))
    )
      params[key] = parameter;
  }
  return { effect: value.effect, params };
};

const bindingEffect = (
  values: Readonly<Record<string, unknown>> | undefined,
  key: unknown,
): EffectSpec | undefined => {
  if (!values || !string(key)) return undefined;
  return effect(values[key]);
};

export const timingOf = (value: unknown, kind: string): CueTiming => {
  const source = record(value, "timing");
  const durationValue = field(source, "duration");
  const delayValue = field(source, "delay");
  const atValue = field(source, "at");
  const timelineValue = field(source, "timeline");
  const explicitWait = field(source, "wait");
  // Spec 0.47.0 §2.7: a `presentation` cue clears the dialogue window, so it
  // runs in order — forked, it would wipe the batch's first line.
  const defaultWait =
    kind === "line" ||
    kind === "sequence" ||
    (kind === "video" && field(value, "display") === "show") ||
    kind === "barrier" ||
    kind === "presentation";
  return {
    delay: number(delayValue) ? delayValue : 0,
    duration: number(durationValue) ? durationValue : undefined,
    wait: boolean(explicitWait) ? explicitWait : defaultWait,
    timeline: number(timelineValue) ? timelineValue : undefined,
    at: number(atValue) ? atValue : undefined,
  };
};

const optionalStage = <T extends StageCue>(
  cue: T,
  duration: number | undefined,
  transition: EffectSpec | undefined,
): T => ({
  ...cue,
  ...(duration === undefined ? {} : { duration }),
  ...(transition === undefined ? {} : { transition }),
});

const lineView = (
  value: JsonRecord,
  locale: string,
  readLines: ReadonlySet<string>,
  cast: Cast,
): LineView => {
  const lineId = string(value.lineId) ? value.lineId : "";
  const speaker = string(value.speaker) ? value.speaker : "narrator";
  const role = string(value.role) ? value.role : "narration";
  const localizedSegments = record(value, "localeSegments")?.[locale];
  const texts = record(value, "texts");
  const translated = texts !== undefined && string(texts[locale]);
  const sourceSegments = field(value, "segments");
  // A translation replaces the source segments: its own segments, else its plain text.
  const rawSegments = Array.isArray(localizedSegments)
    ? localizedSegments
    : !translated && Array.isArray(sourceSegments)
      ? sourceSegments
      : [];
  const text = localizedText(texts, locale, string(value.text) ? value.text : "");
  const segments: Segment[] = [];
  for (const raw of rawSegments) {
    if (!isRecord(raw)) continue;
    if (number(raw.pause)) segments.push({ _tag: "Pause", seconds: raw.pause });
    else if (string(raw.text)) {
      const styles = Array.isArray(raw.styles) ? raw.styles.filter(string) : [];
      segments.push({
        _tag: "Text",
        text: raw.text,
        styles,
        ...(number(raw.rate) ? { rate: raw.rate } : {}),
      });
    }
  }
  if (segments.length === 0) segments.push({ _tag: "Text", text, styles: [] });
  return {
    lineId,
    voiceKey: string(value.voiceKey) ? value.voiceKey : "",
    role,
    speaker,
    speakerName: speakerName(cast, role, speaker),
    segments,
    read: readLines.has(lineId),
    ...(string(value.emotion) ? { emotion: value.emotion } : {}),
    ...(string(value.variant) || number(value.variant) ? { variant: String(value.variant) } : {}),
  };
};

export const noop = (_ctx: CueContext): Effect.Effect<void> => Effect.void;

export const cueBase = (
  kind: Cue["kind"],
  timing: CueTiming,
  stage: boolean,
  files: ReadonlyArray<string>,
  describe: string,
  execute: Cue["execute"],
  complete: Cue["complete"],
  line?: LineView,
): Cue => ({
  kind,
  timing,
  stage,
  files,
  line,
  execute,
  complete,
  describe,
});

/**
 * A `vfx` type's effect (spec 0.41.0 §7.7): a catalogue binding gives its
 * effect; a custom binding gives `{ effect: "custom", name: name ?? type }`
 * and its `duration`; an unbound type gives `{ effect: "custom", name: type }`.
 */
const vfxEffect = (
  bindings: Bindings,
  type: string,
): { readonly effect: EffectSpec; readonly duration: number | undefined } => {
  const binding = bindings.vfx?.[type];
  if (binding === undefined)
    return { effect: { effect: "custom", name: type, params: {} }, duration: undefined };
  if (binding.effect === "custom") {
    return {
      effect: { effect: "custom", name: binding.name ?? type, params: {} },
      duration: binding.duration ?? undefined,
    };
  }
  return { effect: effect(binding) ?? { effect: binding.effect, params: {} }, duration: undefined };
};

export const makeRecordCue = (
  value: JsonRecord,
  bindings: Bindings,
  locale: string,
  readLines: ReadonlySet<string>,
  cast: Cast,
): Cue | undefined => {
  const kind = kindOf(value);
  if (!kind) return undefined;
  const timing = timingOf(value, kind);
  const duration = timing.duration;
  switch (kind) {
    case "line": {
      const line = lineView(value, locale, readLines, cast);
      const voice = voiceFile(bindings, line.voiceKey);
      return cueBase(
        "line",
        timing,
        false,
        voice ? [voice] : [],
        `line ${line.lineId}`,
        (ctx) =>
          Effect.gen(function* () {
            if (voice) {
              const played = ctx.audio.play("voice", {
                file: voice,
                loop: false,
                volume: 1,
                fade: 0,
                restart: true,
              });
              yield* Effect.forkDetach(
                ctx.voiceEnded === undefined
                  ? played
                  : played.pipe(Effect.ensuring(ctx.voiceEnded(line.lineId))),
              );
            }
            yield* ctx.presenter.showLine(line, "normal");
          }),
        (ctx) => ctx.presenter.showLine(line, "skip"),
        line,
      );
    }
    case "bg": {
      const bg = optionalStage(
        {
          _tag: "Background" as const,
          bg: {
            ...(string(value.location) ? { location: value.location } : {}),
            ...(string(value.time) ? { time: value.time } : {}),
            ...(string(value.assetId) ? { assetId: value.assetId } : {}),
          },
          transition: bindingEffect(bindings.transitions, value.transition),
          duration,
        },
        duration,
        bindingEffect(bindings.transitions, value.transition),
      );
      const file = backgroundFile(bindings, value);
      return cueBase(
        "bg",
        timing,
        true,
        file ? [file] : [],
        `background ${String(value.location ?? "")}`,
        (ctx) => ctx.presenter.stage(bg, "normal"),
        (ctx) => ctx.presenter.stage(bg, "skip"),
      );
    }
    case "actor": {
      const character = string(value.character) ? value.character : "";
      const actor: StageCue =
        value.exit === true
          ? optionalStage(
              {
                _tag: "ActorExit" as const,
                character,
                action: bindingEffect(bindings.actions, value.action),
                duration,
              },
              duration,
              undefined,
            )
          : optionalStage(
              {
                _tag: "ActorShow" as const,
                actor: {
                  character,
                  ...(string(value.anchor) ? { anchor: value.anchor } : {}),
                  ...(string(value.emotion) ? { emotion: value.emotion } : {}),
                  ...(string(value.costume) ? { costume: value.costume } : {}),
                },
                action: bindingEffect(bindings.actions, value.action),
                duration,
              },
              duration,
              undefined,
            );
      const file = spriteFile(bindings, value);
      return cueBase(
        "actor",
        timing,
        true,
        file ? [file] : [],
        `actor ${character}`,
        (ctx) => ctx.presenter.stage(actor, "normal"),
        (ctx) => ctx.presenter.stage(actor, "skip"),
      );
    }
    case "music": {
      const file = musicFile(bindings, value);
      const playback = string(value.playback) ? value.playback : undefined;
      // Spec 0.41.0 §7.7: `fadeOut` stops over `duration ?? 1`, also with the
      // `stop: true` a `stops:` member carries; `stop: true` / `stop` stop at
      // once (or over `duration`); `start` plays from the start; anything else
      // changes to the file (the file already playing only changes volume).
      const stopFade =
        playback === "fadeOut"
          ? (duration ?? 1)
          : value.stop === true || playback === "stop"
            ? (duration ?? 0)
            : undefined;
      const audio: AudioPlay | undefined = file
        ? {
            file,
            loop: true,
            volume: musicVolume(bindings, value.volume),
            fade: duration ?? 0,
            restart: playback === "start",
          }
        : undefined;
      const describe = `music ${stopFade !== undefined ? "stop" : (playback ?? String(value.mood ?? value.assetId ?? ""))}`;
      return cueBase(
        "music",
        timing,
        true,
        stopFade === undefined && file ? [file] : [],
        describe,
        (ctx) =>
          stopFade !== undefined
            ? ctx.audio.stop("music", stopFade)
            : audio
              ? ctx.audio.play("music", audio)
              : Effect.void,
        (ctx) =>
          stopFade !== undefined
            ? ctx.audio.stop("music", 0)
            : audio
              ? ctx.audio.play("music", { ...audio, fade: 0 })
              : Effect.void,
      );
    }
    case "sfx": {
      const file = string(value.assetId)
        ? assetFile(bindings, value.assetId)
        : string(value.sound)
          ? bindings.sfx?.[value.sound]
          : undefined;
      const audio: AudioPlay | undefined = file
        ? { file, loop: false, volume: 1, fade: 0, restart: true }
        : undefined;
      return cueBase(
        "sfx",
        timing,
        false,
        file ? [file] : [],
        `sfx ${String(value.sound ?? "")}`,
        (ctx) => (audio ? ctx.audio.play("sfx", audio) : Effect.void),
        noop,
      );
    }
    case "vfx": {
      const type = string(value.type) ? value.type : "";
      const { effect: vfx, duration: bound } = vfxEffect(bindings, type);
      const vfxDuration = duration ?? bound;
      const stage: StageCue = optionalStage(
        { _tag: "Vfx" as const, effect: vfx, duration: vfxDuration },
        vfxDuration,
        undefined,
      );
      return cueBase(
        "vfx",
        timing,
        false,
        [],
        `vfx ${type}`,
        (ctx) => ctx.presenter.stage(stage, "normal"),
        (ctx) => ctx.presenter.stage(stage, "skip"),
      );
    }
    case "camera": {
      const camera: StageCue = optionalStage(
        {
          _tag: "Camera" as const,
          focus: string(value.focus) ? value.focus : undefined,
          framing: string(value.framing) ? value.framing : undefined,
          move: bindingEffect(bindings.cameraMove, value.move),
          transition: bindingEffect(bindings.transitions, value.transition),
          duration,
        },
        duration,
        undefined,
      );
      return cueBase(
        "camera",
        timing,
        false,
        [],
        "camera",
        (ctx) => ctx.presenter.stage(camera, "normal"),
        (ctx) => ctx.presenter.stage(camera, "skip"),
      );
    }
    case "cg": {
      const shown = value.display !== "hide";
      const cg: StageCue = optionalStage(
        {
          _tag: "Cg" as const,
          cg: shown
            ? {
                assetId: String(value.assetId),
                ...(string(value.layout) ? { layout: value.layout } : {}),
              }
            : null,
          transition: bindingEffect(bindings.transitions, value.transition),
          duration,
        },
        duration,
        bindingEffect(bindings.transitions, value.transition),
      );
      return cueBase(
        "cg",
        timing,
        true,
        shown ? filesForAsset(bindings, value.assetId) : [],
        `cg ${shown ? "show" : "hide"}`,
        (ctx) => ctx.presenter.stage(cg, "normal"),
        (ctx) => ctx.presenter.stage(cg, "skip"),
      );
    }
    case "video": {
      const shown = value.display !== "hide";
      const video: StageCue = {
        _tag: "Video",
        video: shown ? { assetId: String(value.assetId) } : null,
        blocking: timing.wait,
      };
      return cueBase(
        "video",
        timing,
        true,
        shown ? filesForAsset(bindings, value.assetId) : [],
        `video ${shown ? "show" : "hide"}`,
        (ctx) => ctx.presenter.stage(video, "normal"),
        (ctx) => ctx.presenter.stage(video, "skip"),
      );
    }
    case "sequence": {
      const name = string(value.name) ? value.name : "";
      const sequence: StageCue = {
        _tag: "Sequence",
        name,
        video: bindings.sequences?.[name]?.video,
      };
      const files = sequence.video ? [sequence.video] : [];
      return cueBase(
        "sequence",
        timing,
        false,
        files,
        `sequence ${name}`,
        (ctx) => ctx.presenter.stage(sequence, "normal"),
        (ctx) => ctx.presenter.stage(sequence, "skip"),
      );
    }
    case "barrier":
      return cueBase("barrier", timing, false, [], `barrier ${String(value.timeline)}`, noop, noop);
    case "set":
    case "assert":
    case "retract":
    case "choice":
    case "match":
    case "hub":
    case "jump":
    case "end":
    case "quest":
    case "on":
    case "entry":
    case "accept":
    case "beat":
    case "plugin":
      return cueBase("bookkeeping", timing, false, [], `bookkeeping ${kind}`, noop, noop);
    default:
      return undefined;
  }
};

export const makeEventCue = (event: Exclude<Event, { readonly type: "record" }>): Cue => {
  if (event.type === "presentation")
    return cueBase(
      "presentation",
      timingOf({}, "presentation"),
      false,
      [],
      `presentation ${event.beat}`,
      (ctx) => ctx.presenter.clearLine,
      (ctx) => ctx.presenter.clearLine,
    );
  if (event.type === "presentationEnd")
    return cueBase(
      "presentationEnd",
      timingOf({}, "presentationEnd"),
      false,
      [],
      `presentation end ${event.beat}`,
      noop,
      noop,
    );
  // `quest` and `clock`: a new event type is not a cue kind, so it stops the type check here.
  return cueBase(event.type, timingOf({}, event.type), false, [], event.type, noop, noop);
};
