/** Reading the untyped IR commands and runtime records that cues are built from. */

import * as Runtime from "@lute-lang/runtime";

export type Bundle = Runtime.Bundle.Bundle;

export type JsonRecord = { readonly [key: string]: unknown };

export const isRecord = (value: unknown): value is JsonRecord =>
  typeof value === "object" && value !== null && !Array.isArray(value);

export const string = (value: unknown): value is string => typeof value === "string";

export const number = (value: unknown): value is number =>
  typeof value === "number" && Number.isFinite(value);

export const boolean = (value: unknown): value is boolean => typeof value === "boolean";

export const field = (value: unknown, key: string): unknown =>
  isRecord(value) ? value[key] : undefined;

export const record = (value: unknown, key: string): JsonRecord | undefined => {
  const result = field(value, key);
  return isRecord(result) ? result : undefined;
};

export const kindOf = (value: unknown): string | undefined => {
  const kind = field(value, "kind");
  return string(kind) ? kind : undefined;
};

export const positionOf = (value: unknown): string | undefined => {
  const position = field(value, "position");
  return string(position) ? position : undefined;
};

/**
 * An artifact's IR commands: its top-level `commands` array, the only place
 * the IR schema puts a command (nested bodies are positions, not commands).
 * Never a recursive search: a `stamps` or plugin `fields` map may carry keys
 * such as `kind` and `position` (#200).
 */
export const commandsOf = (artifact: unknown): ReadonlyArray<JsonRecord> => {
  const commands = field(artifact, "commands");
  return Array.isArray(commands) ? commands.filter(isRecord) : [];
};
