/** A bundle's locales, and the text of a record in one of them. */

import { Option, Schema } from "effect";
import * as Runtime from "@lute-lang/runtime";
import { isRecord, string, field, record, commandsOf } from "./record.js";
import type { Bundle } from "./record.js";

/** The bundle index `cast`: cast id → display name. */
export type Cast = Readonly<Record<string, string>>;

/** A record's text for `locale`: its `texts[locale]` translation, else the source text. */
export const localizedText = (texts: unknown, locale: string, source: string): string => {
  const translated = isRecord(texts) ? texts[locale] : undefined;
  return string(translated) ? translated : source;
};

/** A line's display name: the index `cast` name of its speaker, empty for narration. */
export const speakerName = (cast: Cast, role: string, speaker: string): string =>
  role === "narration" || speaker === "narrator" ? "" : (cast[speaker] ?? speaker);

/** The locales a loaded bundle carries (spec 0.47.0 §2.2). */
export interface BundleLocales {
  /** The language the bundle's source text is written in. */
  readonly source: string;
  /** The source locale, then every compiled locale (sorted, without duplicates). */
  readonly locales: ReadonlyArray<string>;
}

/**
 * A bundle's source locale — the index's `contentLang`, else the
 * `contentLang` of the first artifact (in `index.documents` order) whose meta
 * declares one, else `"en"` — and its compiled locales: the keys of every
 * command's `texts`/`promptTexts`, every choice/hub option's `texts` and every
 * `plugin` command's `localized.<attr>.texts` (0.51.0 §5.6) — the IR's only
 * translation maps, read where the IR puts them: a `stamps` or `fields` map,
 * or a `text` attribute named `texts`, is never read as one.
 */
export const bundleLocales = (bundle: Bundle): BundleLocales => {
  const indexLang = bundle.index.contentLang;
  let source = indexLang !== undefined && indexLang.length > 0 ? indexLang : undefined;
  const compiled = new Set<string>();
  const addLocales = (translations: unknown): void => {
    if (isRecord(translations))
      for (const locale of Object.keys(translations)) compiled.add(locale);
  };
  const visit = (artifact: unknown): void => {
    for (const command of commandsOf(artifact)) {
      addLocales(command.texts);
      addLocales(command.promptTexts);
      if (Array.isArray(command.options))
        for (const option of command.options) addLocales(field(option, "texts"));
      if (command.kind === "plugin" && isRecord(command.localized)) {
        for (const entry of Object.values(command.localized)) addLocales(field(entry, "texts"));
      }
    }
  };
  for (const document of bundle.index.documents) {
    const artifact = bundle.artifacts[document.artifact];
    const contentLang = field(record(artifact, "meta"), "contentLang");
    if (source === undefined && string(contentLang) && contentLang.length > 0) source = contentLang;
    visit(artifact);
  }
  const sourceLocale = source ?? "en";
  compiled.delete(sourceLocale);
  return { source: sourceLocale, locales: [sourceLocale, ...[...compiled].sort()] };
};

/** A line record's translations, as a backlog entry keeps them. */
export interface LineTranslations {
  readonly texts?: Readonly<Record<string, string>>;
  readonly localeSegments?: Readonly<Record<string, Runtime.Ir.segments>>;
}

const decodeTranslations = Schema.decodeUnknownOption(
  Schema.Struct({
    texts: Schema.optionalKey(Schema.Record(Schema.String, Schema.String)),
    localeSegments: Schema.optionalKey(Schema.Record(Schema.String, Runtime.Ir.segments)),
  }),
);

/**
 * The translations a runtime `line` record carries: its `texts` and
 * `localeSegments`, each `{{…}}` marker already replaced by the value the
 * runtime rendered (spec 0.47.0 §2.2), when it has any.
 */
export const recordTranslations = (value: {
  readonly texts?: unknown;
  readonly localeSegments?: unknown;
}): LineTranslations | undefined => {
  const decoded = decodeTranslations({
    ...(value.texts === undefined ? {} : { texts: value.texts }),
    ...(value.localeSegments === undefined ? {} : { localeSegments: value.localeSegments }),
  });
  if (Option.isNone(decoded)) return undefined;
  const { texts, localeSegments } = decoded.value;
  if (texts === undefined && localeSegments === undefined) return undefined;
  return {
    ...(texts === undefined ? {} : { texts }),
    ...(localeSegments === undefined ? {} : { localeSegments }),
  };
};
