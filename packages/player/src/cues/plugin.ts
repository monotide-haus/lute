/** A `plugin` record as the call its host handler gets, and the cue that makes it. */

import { Effect, Option, Schema } from "effect";
import type { BridgeAwait, Cue, CueContext } from "../model.js";
import type { PluginCall } from "../ports/index.js";
import { timingOf, cueBase } from "./cue.js";
import { string, field, record } from "./record.js";
import type { JsonRecord } from "./record.js";
import { localizedText } from "./text.js";

export const decodeJsonRecord = Schema.decodeUnknownOption(
  Schema.Record(Schema.String, Schema.Json),
);

const decodeRaises = Schema.decodeUnknownOption(
  Schema.Array(
    Schema.Struct({ occasion: Schema.String, target: Schema.optionalKey(Schema.String) }),
  ),
);

/** A record's declared `raises` (0.51.0 §4.6), in list order; empty when it has none. */
export const declaredRaises = (
  raises: unknown,
): ReadonlyArray<{ readonly occasion: string; readonly target?: string }> =>
  Option.getOrElse(decodeRaises(raises), () => []);

/**
 * A `plugin` record's `text` attributes in `locale` (0.51.0 §5.6): each
 * `localized.<attr>.texts[locale]` translation, else the rendered source in
 * `attrs.<attr>`; `undefined` when the record carries no `localized`.
 */
const localizedAttrs = (
  runtimeRecord: JsonRecord,
  attrs: BridgeAwait["attrs"],
  locale: string,
): Readonly<Record<string, string>> | undefined => {
  const localized = record(runtimeRecord, "localized");
  if (localized === undefined) return undefined;
  const result: Record<string, string> = {};
  for (const [name, entry] of Object.entries(localized)) {
    const source = attrs[name];
    result[name] = localizedText(field(entry, "texts"), locale, string(source) ? source : "");
  }
  return result;
};

/**
 * A `plugin` record whose tag has a host `plugin` handler: a waiting cue that
 * runs the handler at the record's place, in skip mode too (a game action is
 * not presentation). Spec 0.41.0 §7.6.
 */
export const pluginCue = (
  handler: (call: PluginCall) => Effect.Effect<void>,
  runtimeRecord: JsonRecord,
  command: JsonRecord,
  document: string,
  position: string,
  locale: string,
): Cue => {
  const tag = string(runtimeRecord.tag) ? runtimeRecord.tag : String(command.tag);
  const attrs: BridgeAwait["attrs"] = Option.getOrElse(
    decodeJsonRecord(runtimeRecord.attrs),
    () => ({}),
  );
  // 0.49.0 §3.1: the record's plugin stamps ride beside `attrs`; the runtime
  // omits them when the command has none, and so does the call. So do the
  // 0.51 `raises` and `localized`.
  const stamps = Option.getOrUndefined(decodeJsonRecord(runtimeRecord.stamps));
  const raises = declaredRaises(runtimeRecord.raises);
  const localized = localizedAttrs(runtimeRecord, attrs, locale);
  const call: PluginCall = {
    tag,
    attrs,
    ...(stamps === undefined ? {} : { stamps }),
    ...(raises.length === 0 ? {} : { raises }),
    ...(localized === undefined ? {} : { localized }),
    document,
    position,
  };
  const run = (_ctx: CueContext): Effect.Effect<void> => handler(call);
  return cueBase(
    "plugin",
    { ...timingOf(command, "plugin"), wait: true },
    false,
    [],
    `plugin ${tag}`,
    run,
    run,
  );
};
