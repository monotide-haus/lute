import { access, readFile, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import * as Schema from "effect/Schema";

/** A JSON Schema node: `true`, `false`, or an object of the keywords the schema files use. */
type JsonSchema = boolean | SchemaObject;
interface SchemaObject {
  readonly $ref?: string;
  readonly type?: string | ReadonlyArray<string>;
  readonly const?: Schema.Json;
  readonly enum?: ReadonlyArray<Schema.Json>;
  readonly oneOf?: ReadonlyArray<JsonSchema>;
  readonly anyOf?: ReadonlyArray<JsonSchema>;
  readonly properties?: Readonly<Record<string, JsonSchema>>;
  readonly required?: ReadonlyArray<string>;
  readonly additionalProperties?: JsonSchema;
  readonly items?: JsonSchema;
  readonly prefixItems?: ReadonlyArray<JsonSchema>;
  readonly uniqueItems?: boolean;
  readonly minimum?: number;
  readonly pattern?: string;
  readonly description?: string;
  // In the schema files, and no generated check comes from these.
  readonly $schema?: string;
  readonly $id?: string;
  readonly title?: string;
  readonly default?: Schema.Json;
  readonly allOf?: ReadonlyArray<JsonSchema>;
  readonly if?: JsonSchema;
  readonly then?: JsonSchema;
  readonly dependentRequired?: Readonly<Record<string, ReadonlyArray<string>>>;
  readonly exclusiveMinimum?: number;
  readonly maximum?: number;
  readonly minItems?: number;
  readonly maxItems?: number;
  readonly minLength?: number;
  readonly minProperties?: number;
}

const jsonSchema: Schema.Codec<JsonSchema> = Schema.suspend((): Schema.Codec<JsonSchema> =>
  Schema.Union([Schema.Boolean, Schema.Struct(keywords)]),
);
const subschemas = Schema.optionalKey(Schema.Array(jsonSchema));
const subschema = Schema.optionalKey(jsonSchema);
const text = Schema.optionalKey(Schema.String);
const numeric = Schema.optionalKey(Schema.Number);
const json = Schema.optionalKey(Schema.Json);
const names = Schema.Array(Schema.String);
const thenKeyword = "then" as const;
const keywords = {
  $ref: text,
  type: Schema.optionalKey(Schema.Union([Schema.String, names])),
  const: json,
  enum: Schema.optionalKey(Schema.Array(Schema.Json)),
  oneOf: subschemas,
  anyOf: subschemas,
  properties: Schema.optionalKey(Schema.Record(Schema.String, jsonSchema)),
  required: Schema.optionalKey(names),
  additionalProperties: subschema,
  items: subschema,
  prefixItems: subschemas,
  uniqueItems: Schema.optionalKey(Schema.Boolean),
  minimum: numeric,
  pattern: text,
  description: text,
  $schema: text,
  $id: text,
  title: text,
  default: json,
  allOf: subschemas,
  if: subschema,
  [thenKeyword]: subschema,
  dependentRequired: Schema.optionalKey(Schema.Record(Schema.String, names)),
  exclusiveMinimum: numeric,
  maximum: numeric,
  minItems: numeric,
  maxItems: numeric,
  minLength: numeric,
  minProperties: numeric,
};
const decodeSchemaFile = Schema.decodeUnknownSync(
  Schema.fromJsonString(
    Schema.Struct({ ...keywords, $defs: Schema.Record(Schema.String, jsonSchema) }),
  ),
);
/** A keyword that `keywords` does not list stops the run: none is dropped without a word. */
const readSchemaFile = async (path: string) =>
  decodeSchemaFile(await readFile(path, "utf8"), { onExcessProperty: "error" });
const root = resolve(import.meta.dir, "../../..");

const decodeCargoManifest = Schema.decodeUnknownSync(
  Schema.Struct({
    workspace: Schema.optionalKey(
      Schema.Struct({
        package: Schema.optionalKey(Schema.Struct({ version: Schema.optionalKey(Schema.Unknown) })),
      }),
    ),
  }),
);
const cargoManifest = decodeCargoManifest(
  Bun.TOML.parse(await readFile(resolve(root, "Cargo.toml"), "utf8")),
);
const workspaceVersion = cargoManifest.workspace?.package?.version;
const releaseLine =
  typeof workspaceVersion === "string" ? /^(\d+\.\d+)\.\d+/.exec(workspaceVersion)?.[1] : undefined;
if (releaseLine === undefined) {
  throw new Error(
    `root Cargo.toml [workspace.package] version is not major.minor.patch: ${String(workspaceVersion)}`,
  );
}
const schemaPath = (family: string): string =>
  resolve(root, `schemas/${family}-${releaseLine}.schema.json`);

const generationTable = [
  {
    inputPaths: [schemaPath("lute-events"), schemaPath("lute-snapshot")],
    outputPath: resolve(import.meta.dir, "../src/generated/Contract.ts"),
    rootNames: ["Snapshot"],
  },
  {
    inputPaths: [schemaPath("lute-ir")],
    outputPath: resolve(import.meta.dir, "../src/generated/Ir.ts"),
    rootNames: ["Command"],
  },
  {
    inputPaths: [schemaPath("lute-player-bindings")],
    outputPath: resolve(root, "packages/player/src/bindings/schema.ts"),
    rootNames: ["Bindings"],
  },
] as const;
for (const path of generationTable.flatMap((entry) => entry.inputPaths)) {
  try {
    await access(path);
  } catch (cause) {
    throw new Error(`missing contract schema input: ${path}`, { cause });
  }
}
const [eventsSchema, snapshotSchema] = await Promise.all([
  readSchemaFile(generationTable[0].inputPaths[0]),
  readSchemaFile(generationTable[0].inputPaths[1]),
]);
const defs = new Map<string, JsonSchema>();
const canonical = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value)
        .filter(([key]) => key !== "title")
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([key, entry]) => [key, canonical(entry)]),
    );
  }
  return value;
};
for (const schema of [eventsSchema, snapshotSchema]) {
  for (const [name, definition] of Object.entries(schema.$defs)) {
    const prior = defs.get(name);
    if (prior && JSON.stringify(canonical(prior)) !== JSON.stringify(canonical(definition))) {
      throw new Error(`conflicting shared definition: ${name}`);
    }
    defs.set(name, definition);
  }
}

const pointer = (path: string): never => {
  throw new Error(`unsupported JSON Schema shape at ${path}`);
};
const quote = (value: unknown): string => JSON.stringify(value);
const defName = (ref: string | undefined): string | undefined =>
  ref === undefined ? undefined : /^#\/\$defs\/([^/]+)$/.exec(ref)?.[1];
const refName = (ref: string | undefined, path: string): string =>
  defName(ref) ?? pointer(`${path}/$ref`);
const opaqueDefs: Record<string, true> = { exprNode: true, prereqFormula: true };
const refExpr = (ref: string, _path?: string): string => {
  const name = defName(ref);
  if (name === undefined || opaqueDefs[name]) return "Schema.Json";
  return `Schema.suspend(() => ${name})`;
};
function formatExpression(source: string): string[] {
  const lines: string[] = [];
  const stack: Array<{ close: string; multiline: boolean }> = [];
  let current = "";
  let indent = 0;
  let quoted: string | undefined;
  const pushLine = () => {
    if (current.trim()) lines.push(current.trimEnd());
    current = "  ".repeat(indent);
  };
  for (let index = 0; index < source.length; index += 1) {
    const character = source.charAt(index);
    if (quoted) {
      current += character;
      if (character === quoted && source[index - 1] !== "\\") quoted = undefined;
      continue;
    }
    if (character === '"' || character === "'") {
      quoted = character;
      current += character;
      continue;
    }
    if (current.trim() === "" && /\s/.test(character)) continue;
    if (source.startsWith(".pipe(", index) || source.startsWith(".annotate(", index)) {
      pushLine();
      const token = source.startsWith(".pipe(", index) ? ".pipe(" : ".annotate(";
      current += token;
      stack.push({ close: ")", multiline: true });
      indent += 1;
      pushLine();
      index += token.length - 1;
      continue;
    }
    if (character === "{" || character === "[") {
      current += character;
      stack.push({ close: character === "{" ? "}" : "]", multiline: true });
      indent += 1;
      if (source[index + 1] !== (character === "{" ? "}" : "]")) pushLine();
      continue;
    }
    if (character === "(") {
      current += character;
      stack.push({ close: ")", multiline: false });
      continue;
    }
    if (character === "," && stack.at(-1)?.multiline === true) {
      current += character;
      pushLine();
      continue;
    }
    if (character === "}" || character === "]" || character === ")") {
      const entry = stack.pop();
      if (!entry || entry.close !== character) {
        throw new Error(
          `formatter delimiter mismatch near ${source.slice(Math.max(0, index - 20), index + 20)}`,
        );
      }
      if (!entry.multiline) {
        current += character;
        continue;
      }
      pushLine();
      indent -= 1;
      current = `${"  ".repeat(indent)}${character}`;
      continue;
    }
    current += character;
  }
  pushLine();
  if (stack.length > 0) throw new Error(`formatter unclosed delimiter in ${source}`);
  return lines;
}

function nullable(schema: JsonSchema): { base: JsonSchema; isNullable: boolean } {
  if (typeof schema === "boolean") return { base: schema, isNullable: false };
  if (typeof schema.type === "object" && schema.type.includes("null")) {
    const [only, ...others] = schema.type.filter((type) => type !== "null");
    if (only === undefined || others.length > 0) return { base: schema, isNullable: false };
    return { base: { ...schema, type: only }, isNullable: true };
  }
  const choices = schema.anyOf;
  if (choices?.length === 2) {
    const nullIndex = choices.findIndex(
      (choice) => typeof choice === "object" && choice.type === "null",
    );
    const other = choices[1 - nullIndex];
    if (nullIndex >= 0 && other !== undefined) return { base: other, isNullable: true };
  }
  return { base: schema, isNullable: false };
}

function taggedUnion(branches: ReadonlyArray<JsonSchema>): string | undefined {
  for (const tag of ["type", "kind", "verdict", "premise"]) {
    if (
      branches.every((branch) => {
        if (typeof branch !== "object" || branch.type !== "object") return false;
        const property = branch.properties?.[tag];
        return typeof property === "object" && property.const !== undefined;
      })
    ) {
      return tag;
    }
  }
  return undefined;
}

/** The alternatives of a `oneOf`, else of an `anyOf`. */
function branchesOf(
  schema: JsonSchema,
): { readonly key: "oneOf" | "anyOf"; readonly branches: ReadonlyArray<JsonSchema> } | undefined {
  if (typeof schema === "boolean") return undefined;
  if (schema.oneOf !== undefined) return { key: "oneOf", branches: schema.oneOf };
  if (schema.anyOf !== undefined) return { key: "anyOf", branches: schema.anyOf };
  return undefined;
}

interface KeySets {
  readonly key: "oneOf" | "anyOf";
  readonly sets: ReadonlyArray<ReadonlyArray<string>>;
}

/**
 * An object schema whose `oneOf` / `anyOf` branches only name `required` key
 * sets (`{ properties, required, oneOf: [{ required: [a] }, { required: [b] }] }`):
 * the branches constrain which properties are present, they are not alternative shapes.
 */
function requiredKeySets(schema: JsonSchema): KeySets | undefined {
  const union = branchesOf(schema);
  if (typeof schema === "boolean" || schema.properties === undefined || union === undefined)
    return undefined;
  const sets: Array<ReadonlyArray<string>> = [];
  for (const branch of union.branches) {
    if (
      typeof branch !== "object" ||
      branch.required === undefined ||
      Object.keys(branch).some((name) => name !== "required")
    )
      return undefined;
    sets.push(branch.required);
  }
  return { key: union.key, sets };
}

const withoutBranches = (schema: SchemaObject): SchemaObject => {
  const { oneOf: _oneOf, anyOf: _anyOf, ...rest } = schema;
  return rest;
};

/** `struct` checked against `requiredKeySets`: exactly one (`oneOf`) or at least one (`anyOf`) set fully present. */
function keySetCheck(struct: string, keySets: KeySets): string {
  const exactlyOne = keySets.key === "oneOf";
  const message = `expected ${exactlyOne ? "exactly one" : "at least one"} of the key sets: ${keySets.sets.map((set) => set.join(" + ")).join(" | ")}`;
  const count = `${quote(keySets.sets)}.filter((keys) => keys.every((key) => key in value)).length`;
  return `${struct}.check(Schema.makeFilter((value) => ${count} ${exactlyOne ? "=== 1" : ">= 1"} || ${quote(message)}))`;
}

function expression(schema: JsonSchema, path: string): string {
  if (schema === true || Object.keys(schema).length === 0) return "Schema.Json";
  if (schema === false) return pointer(path);
  if (schema.$ref) return refExpr(schema.$ref, path);

  if (schema.const !== undefined) return `Schema.Literal(${quote(schema.const)})`;
  if (schema.enum !== undefined) return `Schema.Literals(${quote(schema.enum)})`;

  const keySets = requiredKeySets(schema);
  if (keySets !== undefined) return keySetCheck(expression(withoutBranches(schema), path), keySets);
  const union = branchesOf(schema);
  if (union !== undefined) {
    const { key, branches } = union;
    const maybeNullable = nullable(schema);
    if (maybeNullable.isNullable)
      return `Schema.NullOr(${expression(maybeNullable.base, `${path}/${key}`)})`;
    const members = branches.map((branch, index) => expression(branch, `${path}/${key}/${index}`));
    const tag = key === "oneOf" ? taggedUnion(branches) : undefined;
    const source = `Schema.Union([${members.join(", ")}])`;
    return tag ? `${source}.pipe(Schema.toTaggedUnion(${quote(tag)}))` : source;
  }

  if (typeof schema.type === "object") {
    const types = schema.type.filter((type) => type !== "null");
    if (schema.type.includes("null")) {
      const [only] = types;
      if (only === undefined) return "Schema.Null";
      if (types.length === 1)
        return `Schema.NullOr(${expression({ ...schema, type: only }, path)})`;
    }
    return `Schema.Union([${types.map((type) => expression({ ...schema, type }, path)).join(", ")}])`;
  }
  if (schema.type === undefined) {
    if (schema.required !== undefined) return expression({ ...schema, type: "object" }, path);
    return "Schema.Json";
  }
  switch (schema.type) {
    case "null":
      return "Schema.Null";
    case "string": {
      if (schema.pattern !== undefined) {
        return `Schema.String.pipe(Schema.check(Schema.isPattern(new RegExp(${quote(schema.pattern)}))))`;
      }
      return "Schema.String";
    }
    case "boolean":
      return "Schema.Boolean";
    case "number":
      return schema.minimum !== undefined
        ? `Schema.Number.pipe(Schema.check(Schema.isGreaterThanOrEqualTo(${quote(schema.minimum)})))`
        : "Schema.Number";
    case "integer":
      return schema.minimum !== undefined
        ? `Schema.Int.pipe(Schema.check(Schema.isGreaterThanOrEqualTo(${quote(schema.minimum)})))`
        : "Schema.Int";
    case "array": {
      if (schema.prefixItems !== undefined) {
        if (schema.items !== undefined && schema.items !== false) return pointer(`${path}/items`);
        return `Schema.Tuple([${schema.prefixItems.map((item, index) => expression(item, `${path}/prefixItems/${index}`)).join(", ")}])`;
      }
      if (schema.items === undefined) return pointer(`${path}/items`);
      const item = expression(schema.items, `${path}/items`);
      return schema.uniqueItems === true ? `Schema.UniqueArray(${item})` : `Schema.Array(${item})`;
    }
    case "object": {
      const properties = schema.properties;
      if (properties === undefined && schema.additionalProperties === undefined) {
        const required = schema.required ?? [];
        return required.length === 0
          ? "Schema.Json"
          : `Schema.Struct({${required.map((name) => `${quote(name)}: Schema.Json`).join(", ")}})`;
      }
      const propertyEntries = Object.entries(properties ?? {});
      const additional = schema.additionalProperties;
      const required = new Set(schema.required ?? []);
      if (propertyEntries.length === 0 && additional === true)
        return "Schema.Record(Schema.String, Schema.Json)";
      if (propertyEntries.length === 0 && additional && typeof additional === "object") {
        return `Schema.Record(Schema.String, ${expression(additional, `${path}/additionalProperties`)})`;
      }
      if (additional === true && propertyEntries.length > 0) {
        const struct = `Schema.Struct({${propertyEntries
          .map(([name, property]) => {
            const value = nullable(property);
            const inner = expression(value.base, `${path}/properties/${name}`);
            const field = value.isNullable ? `Schema.NullOr(${inner})` : inner;
            return `${quote(name)}: ${required.has(name) ? field : `Schema.optionalKey(${field})`}`;
          })
          .join(", ")}})`;
        return struct;
      }
      if (additional && typeof additional === "object" && propertyEntries.length > 0) {
        const struct = `Schema.Struct({${propertyEntries
          .map(([name, property]) => {
            const value = nullable(property);
            const inner = expression(value.base, `${path}/properties/${name}`);
            const field = value.isNullable ? `Schema.NullOr(${inner})` : inner;
            return `${quote(name)}: ${required.has(name) ? field : `Schema.optionalKey(${field})`}`;
          })
          .join(", ")}})`;
        return struct;
      }
      const fields = propertyEntries.map(([name, property]) => {
        const value = nullable(property);
        const inner = expression(value.base, `${path}/properties/${name}`);
        const field = value.isNullable ? `Schema.NullOr(${inner})` : inner;
        return `${quote(name)}: ${required.has(name) ? field : `Schema.optionalKey(${field})`}`;
      });
      const struct = `Schema.Struct({${fields.join(", ")}})`;
      return struct;
    }
    default:
      return pointer(path);
  }
}

function jsdoc(description: unknown): string[] {
  if (typeof description !== "string") return [];
  const clean = description.replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/\[([^\]]+)\]/g, "$1");
  return ["/**", ...clean.split("\n").map((line) => ` * ${line}`), " */"];
}

function refsOf(value: unknown, into: Set<string>): Set<string> {
  if (Array.isArray(value)) {
    for (const item of value) refsOf(item, into);
  } else if (value && typeof value === "object") {
    for (const [key, entry] of Object.entries(value)) {
      if (key === "$ref" && typeof entry === "string") {
        const name = defName(entry);
        if (name !== undefined && !opaqueDefs[name]) into.add(name);
      } else {
        refsOf(entry, into);
      }
    }
  }
  return into;
}

/** Definitions that reach themselves through `$ref`s; their consts need an explicit type. */
function recursiveDefinitions(definitions: Map<string, JsonSchema>): Set<string> {
  const edges = new Map(
    [...definitions].map(([name, definition]) => [name, refsOf(definition, new Set())]),
  );
  const recursive = new Set<string>();
  for (const name of definitions.keys()) {
    const seen = new Set<string>();
    const pending = [...(edges.get(name) ?? [])];
    for (const next of pending) {
      if (next === name) {
        recursive.add(name);
        break;
      }
      if (seen.has(next)) continue;
      seen.add(next);
      pending.push(...(edges.get(next) ?? []));
    }
  }
  return recursive;
}

/** The TypeScript `Type` of `expression(schema)`, spelled out for recursive definitions. */
function typeExpression(schema: JsonSchema, path: string): string {
  if (schema === true || Object.keys(schema).length === 0) return "Schema.Json";
  if (schema === false) return pointer(path);
  if (schema.$ref) {
    const name = refName(schema.$ref, path);
    return opaqueDefs[name] ? "Schema.Json" : name;
  }
  if (schema.const !== undefined) return quote(schema.const);
  if (schema.enum !== undefined) return `(${schema.enum.map(quote).join(" | ")})`;
  if (requiredKeySets(schema) !== undefined) return typeExpression(withoutBranches(schema), path);
  const union = branchesOf(schema);
  if (union !== undefined) {
    const { key, branches } = union;
    const maybeNullable = nullable(schema);
    if (maybeNullable.isNullable)
      return `(${typeExpression(maybeNullable.base, `${path}/${key}`)} | null)`;
    return `(${branches.map((branch, index) => typeExpression(branch, `${path}/${key}/${index}`)).join(" | ")})`;
  }
  if (typeof schema.type === "object") {
    const types = schema.type.filter((type) => type !== "null");
    if (schema.type.includes("null")) {
      const [only] = types;
      if (only === undefined) return "null";
      if (types.length === 1) return `(${typeExpression({ ...schema, type: only }, path)} | null)`;
    }
    return `(${types.map((type) => typeExpression({ ...schema, type }, path)).join(" | ")})`;
  }
  if (schema.type === undefined) {
    if (schema.required !== undefined) return typeExpression({ ...schema, type: "object" }, path);
    return "Schema.Json";
  }
  switch (schema.type) {
    case "null":
      return "null";
    case "string":
      return "string";
    case "boolean":
      return "boolean";
    case "number":
    case "integer":
      return "number";
    case "array": {
      if (schema.prefixItems !== undefined) {
        if (schema.items !== undefined && schema.items !== false) return pointer(`${path}/items`);
        return `readonly [${schema.prefixItems.map((item, index) => typeExpression(item, `${path}/prefixItems/${index}`)).join(", ")}]`;
      }
      if (schema.items === undefined) return pointer(`${path}/items`);
      return `ReadonlyArray<${typeExpression(schema.items, `${path}/items`)}>`;
    }
    case "object": {
      const properties = schema.properties;
      if (properties === undefined && schema.additionalProperties === undefined) {
        const required = schema.required ?? [];
        return required.length === 0
          ? "Schema.Json"
          : `{${required.map((name) => `readonly ${quote(name)}: Schema.Json`).join(", ")}}`;
      }
      const propertyEntries = Object.entries(properties ?? {});
      const additional = schema.additionalProperties;
      if (propertyEntries.length === 0 && additional === true)
        return "{readonly [x: string]: Schema.Json}";
      if (propertyEntries.length === 0 && additional && typeof additional === "object") {
        return `{readonly [x: string]: ${typeExpression(additional, `${path}/additionalProperties`)}}`;
      }
      const required = new Set(schema.required ?? []);
      return `{${propertyEntries
        .map(([name, property]) => {
          const value = nullable(property);
          const inner = typeExpression(value.base, `${path}/properties/${name}`);
          const field = value.isNullable ? `(${inner} | null)` : inner;
          return `readonly ${quote(name)}${required.has(name) ? "" : "?"}: ${field}`;
        })
        .join(", ")}}`;
    }
    default:
      return pointer(path);
  }
}

function definitionLines(
  name: string,
  schema: JsonSchema,
  path: string,
  recursive: boolean,
): string[] {
  const out = jsdoc(typeof schema === "object" ? schema.description : undefined);
  const formatted = formatExpression(expression(schema, path)).join("\n");
  if (!recursive) {
    out.push(`export const ${name} = ${formatted};`);
    out.push(`export type ${name} = typeof ${name}.Type;`, "");
    return out;
  }
  const union = branchesOf(schema);
  const members =
    union !== undefined && !nullable(schema).isNullable && requiredKeySets(schema) === undefined
      ? union.branches.map((branch, index) =>
          typeExpression(branch, `${path}/${union.key}/${index}`),
        )
      : [typeExpression(schema, path)];
  out.push(`export type ${name} =`);
  for (const member of members) out.push(`  | ${formatExpression(member).join("\n  ")}`);
  out[out.length - 1] += ";";
  out.push(`export const ${name}: Schema.Codec<${name}> = ${formatted};`);
  out.push("");
  return out;
}

const lines: string[] = [
  "// THIS FILE IS GENERATED — DO NOT EDIT.",
  "// Generator: packages/runtime/scripts/contract-codegen.ts",
  `// Sources: schemas/lute-events-${releaseLine}.schema.json, schemas/lute-snapshot-${releaseLine}.schema.json`,
  "",
  'import * as Schema from "effect/Schema";',
  'import type * as SchemaAST from "effect/SchemaAST";',
  "",
  'export const parseOptions = { onExcessProperty: "error" } as const satisfies SchemaAST.ParseOptions;',
  "",
];
const contractRecursive = recursiveDefinitions(defs);
for (const [name, definition] of defs) {
  lines.push(...definitionLines(name, definition, `#/$defs/${name}`, contractRecursive.has(name)));
}
lines.push(...definitionLines("Snapshot", snapshotSchema, "#", false));
await writeFile(generationTable[0].outputPath, `${lines.join("\n")}\n`, "utf8");
const irSchema = await readSchemaFile(generationTable[1].inputPaths[0]);
const irDefs = new Map(Object.entries(irSchema.$defs));
const irLines: string[] = [
  "// THIS FILE IS GENERATED — DO NOT EDIT.",
  "// Generator: packages/runtime/scripts/contract-codegen.ts",
  `// Source: schemas/lute-ir-${releaseLine}.schema.json`,
  "",
  'import * as Schema from "effect/Schema";',
  "",
];
const irRecursive = recursiveDefinitions(irDefs);
for (const [name, definition] of irDefs) {
  if (name === "command") continue;
  irLines.push(...definitionLines(name, definition, `#/$defs/${name}`, irRecursive.has(name)));
}
const command = irDefs.get("command");
if (typeof command !== "object" || command.oneOf === undefined) {
  throw new Error("IR schema does not define command union");
}
irLines.push(...jsdoc(command.description));
const commandExpression = `Schema.Union([${command.oneOf
  .map((branch, index) => {
    const ref = typeof branch === "object" ? branch.$ref : undefined;
    return `Schema.suspend(() => ${refName(ref, `#/$defs/command/oneOf/${index}`)})`;
  })
  .join(", ")}])`;
irLines.push(`export const Command = ${formatExpression(commandExpression).join("\n")};`);
irLines.push("export type Command = typeof Command.Type;", "");
await writeFile(generationTable[1].outputPath, `${irLines.join("\n")}\n`, "utf8");
const bindingsSchema = await readSchemaFile(generationTable[2].inputPaths[0]);
const bindingDefs = new Map(Object.entries(bindingsSchema.$defs));
const bindingLines: string[] = [
  "// THIS FILE IS GENERATED — DO NOT EDIT.",
  "// Generator: packages/runtime/scripts/contract-codegen.ts",
  `// Source: schemas/lute-player-bindings-${releaseLine}.schema.json`,
  "",
  'import * as Schema from "effect/Schema";',
  'import type * as SchemaAST from "effect/SchemaAST";',
  "",
  'export const parseOptions = { onExcessProperty: "error" } as const satisfies SchemaAST.ParseOptions;',
  "",
];
const bindingRecursive = recursiveDefinitions(bindingDefs);
for (const [name, definition] of bindingDefs) {
  bindingLines.push(
    ...definitionLines(name, definition, `#/$defs/${name}`, bindingRecursive.has(name)),
  );
}
bindingLines.push(...definitionLines("Bindings", bindingsSchema, "#", false));
await writeFile(generationTable[2].outputPath, `${bindingLines.join("\n")}\n`, "utf8");
