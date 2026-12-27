import { Context, Effect, Layer, Option, Schema } from "effect";
import * as Runtime from "@lute-lang/runtime";
import type { Bindings } from "../bindings/schema.js";
import type { Cue, CueFactoryShape, Output, ChoiceAwait } from "../model.js";
import type { ChoiceView, PlayerHost } from "../ports/index.js";
import { timingOf, noop, cueBase, makeRecordCue, makeEventCue } from "./cue.js";
import { decodeJsonRecord, pluginCue } from "./plugin.js";
import { isRecord, string, field, record, kindOf, positionOf, commandsOf } from "./record.js";
import type { Bundle, JsonRecord } from "./record.js";
import { localizedText } from "./text.js";
import type { Cast } from "./text.js";

// This module is the package's `Cues` namespace: what it offers from the files beside it
// is named here. Code inside the package imports those from where they live.
export { assetFile, musicVolume, stageFiles, stageMusic, voiceFile } from "./files.js";
export { declaredRaises } from "./plugin.js";
export { bundleLocales, localizedText, recordTranslations, speakerName } from "./text.js";
export type { BundleLocales, LineTranslations } from "./text.js";

const decodeCommand = Schema.decodeUnknownOption(Runtime.Ir.Command);

/**
 * Document → position → IR command. A runtime record's `document` is the
 * source document path (`game.lute`), not the artifact file
 * (`game.lute.json`): the index `documents` rows map both the path and the
 * document key to the artifact.
 */
const commandIndexFrom = (bundle: Bundle): Map<string, Map<string, JsonRecord>> => {
  const result = new Map<string, Map<string, JsonRecord>>();
  for (const document of bundle.index.documents) {
    const artifact = bundle.artifacts[document.artifact];
    if (artifact === undefined) continue;
    const commands = new Map<string, JsonRecord>();
    for (const command of commandsOf(artifact)) {
      const position = positionOf(command);
      if (position && kindOf(command)) commands.set(position, command);
    }
    result.set(document.path, commands);
    result.set(document.key, commands);
  }
  return result;
};

// The record's rendered text, segments and translations replace the IR's
// `{{…}}` templates.
const LINE_RUNTIME_FIELDS = [
  "lineId",
  "role",
  "speaker",
  "text",
  "voiceKey",
  "segments",
  "texts",
  "localeSegments",
] as const;

const lineRuntimeFields = (value: JsonRecord): JsonRecord =>
  Object.fromEntries(
    LINE_RUNTIME_FIELDS.flatMap((key) => (key in value ? [[key, value[key]]] : [])),
  );

const decodeRecord = (value: JsonRecord): JsonRecord => {
  const decoded = decodeCommand(value);
  if (Option.isSome(decoded) && isRecord(decoded.value)) {
    return { ...decoded.value, kind: value.kind, family: value.family, position: value.position };
  }
  if (value.kind === "camera" && value.family === "staging" && string(value.position)) return value;
  throw new Error(
    `invalid runtime command at ${string(value.position) ? value.position : "<unknown>"}`,
  );
};

/** The options each `make` factory was built from, so host handlers can be merged in. */
const factoryOptions = new WeakMap<CueFactoryShape, CueFactoryOptions>();

const makeFactory = (options: CueFactoryOptions): CueFactoryShape => {
  const { bundle, bindings } = options;
  const commands = commandIndexFrom(bundle);
  const cast: Cast = bundle.index.cast ?? {};
  const plugins = options.plugin ?? {};
  const choiceView = (await_: ChoiceAwait, locale: string): ChoiceView => {
    // 0.52.0 §6.4: the labels and the prompt are the runtime's rendering on the
    // menu (`{{…}}` markers replaced, per locale); the source command gives
    // only the stamps.
    const source = commands.get(await_.menu.document)?.get(await_.menu.position);
    const authoredOptions = Array.isArray(source?.options) ? source.options : [];
    const authoredById: Record<string, JsonRecord> = {};
    for (const option of authoredOptions)
      if (isRecord(option) && string(option.id)) authoredById[option.id] = option;
    const menuPrompt = await_.menu.prompt;
    const prompt =
      menuPrompt === undefined || menuPrompt === null
        ? undefined
        : localizedText(await_.menu.promptTexts, locale, menuPrompt);
    // 0.50.0 §3.6: the element's and each option's plugin stamps, beside and
    // never merged into the authored fields; omitted when none is authored.
    const stampsOf = (value: JsonRecord | undefined) => {
      const stamps = Option.getOrUndefined(decodeJsonRecord(field(value, "stamps")));
      return stamps === undefined ? {} : { stamps };
    };
    return {
      id: await_.menu.id,
      construct: await_.menu.construct === "hub" ? "hub" : "branch",
      prompt,
      timeout: await_.menu.timeout ?? undefined,
      default: await_.menu.default ?? undefined,
      ...stampsOf(source),
      options: await_.menu.options.map((option) => ({
        id: option.id,
        text: localizedText(option.texts, locale, option.text),
        verdict: option.verdict,
        once: option.once,
        exit: option.exit,
        ...stampsOf(authoredById[option.id]),
      })),
    };
  };
  return {
    choiceView,
    fromOutput: Effect.fn("Lute.Player.CueFactory.fromOutput")(function* (
      output: Output,
      readLines: ReadonlySet<string>,
      locale: string,
    ) {
      const cues: Cue[] = [];
      for (const event of output.events) {
        if (event.type !== "record") {
          cues.push(makeEventCue(event));
          continue;
        }
        const runtimeRecord = isRecord(event.record) ? event.record : {};
        const position = positionOf(runtimeRecord);
        if (!position) {
          // Session bookkeeping (quest state, objective settlement) carries no
          // source position: nothing to present, kept for order.
          const kind = string(runtimeRecord.kind) ? runtimeRecord.kind : "record";
          cues.push(
            cueBase(
              "bookkeeping",
              timingOf(runtimeRecord, kind),
              false,
              [],
              `bookkeeping ${kind}`,
              noop,
              noop,
            ),
          );
          continue;
        }
        const documentCommands = commands.get(event.document);
        const source = documentCommands?.get(position);
        if (!source)
          return yield* Effect.die(
            new Error(`runtime record position not found: ${event.document}:${position}`),
          );
        // Staging records carry resolved fields in `attrs`; the artifact is
        // consulted only for the record kind/envelope (and line presentation
        // text/cast). Never recover a staging media field from the artifact.
        const decoded = decodeRecord(source);
        // Timing is not a record field: it stays on the artifact command.
        const command =
          decoded.kind === "line"
            ? { ...decoded, ...lineRuntimeFields(runtimeRecord) }
            : decoded.family === "staging"
              ? {
                  ...(record(runtimeRecord, "attrs") ?? {}),
                  kind: decoded.kind,
                  family: decoded.family,
                  position: decoded.position,
                  ...(decoded.timing === undefined ? {} : { timing: decoded.timing }),
                }
              : decoded;
        // Only the `plugin` record itself is a hook — not the effect records
        // (`set` … `effectOf`) that share its position — and never a call the
        // host answered through `awaitBridge`.
        const handler =
          runtimeRecord.kind === "plugin" &&
          command.kind === "plugin" &&
          !("answered" in runtimeRecord) &&
          string(command.tag)
            ? plugins[command.tag]
            : undefined;
        const cue =
          handler !== undefined
            ? pluginCue(handler, runtimeRecord, command, event.document, position, locale)
            : makeRecordCue(command, bindings, locale, readLines, cast);
        if (cue === undefined)
          return yield* Effect.die(
            new Error(`unknown runtime record kind: ${String(command.kind)}`),
          );
        cues.push(cue);
      }
      return cues;
    }),
  };
};

/**
 * A pre-composed factory with `plugin` handlers merged in; `plugin` wins a
 * duplicate tag. `undefined` when there are handlers to merge and the factory
 * was not built by {@link make}.
 */
export const mergePlugin = (
  factory: CueFactoryShape,
  plugin: PlayerHost["plugin"] | undefined,
): CueFactoryShape | undefined => {
  if (plugin === undefined) return factory;
  const built = factoryOptions.get(factory);
  return built === undefined
    ? undefined
    : make({ ...built, plugin: { ...built.plugin, ...plugin } });
};

export class CueFactory extends Context.Service<CueFactory, CueFactoryShape>()(
  "Lute.Player.CueFactory",
) {}

export interface CueFactoryOptions {
  readonly bundle: Bundle;
  readonly bindings: Bindings;
  /** Host `plugin` handlers: their records become waiting cues (spec 0.41.0 §7.6). */
  readonly plugin?: PlayerHost["plugin"];
}

/**
 * Installs a cue factory bound to a compiled bundle and player bindings.
 * `fromOutput` returns exactly one cue per output event, in event order
 * (normative: a host MAY wrap the factory relying on it).
 */
export const layer = (options: CueFactoryOptions): Layer.Layer<CueFactory> =>
  Layer.succeed(CueFactory, make(options));

/** Creates a cue factory value without installing an Effect layer (one cue per output event, in order). */
export const make = (options: CueFactoryOptions): CueFactoryShape => {
  const factory = makeFactory(options);
  factoryOptions.set(factory, options);
  return factory;
};
