import { expect, test } from "bun:test";
import { SCHEMAS, shippedSchema } from "../copy-schemas.js";

test("every reference of a shipped schema resolves in the extension", () => {
  const shipped = new Map(SCHEMAS.map((name) => [name, JSON.parse(shippedSchema(name))]));
  let across = 0;
  for (const [name, schema] of shipped) {
    expect(schema.$id).toBeUndefined();
    JSON.stringify(schema, (key, value) => {
      if (key === "$ref" && typeof value === "string") {
        const [file, pointer] = value.split("#");
        if (file !== "") across += 1;
        const found = pointer
          .split("/")
          .slice(1)
          .reduce((node, part) => node?.[part], shipped.get(file || name));
        expect(found, `${name}: ${value}`).toBeDefined();
      }
      return value;
    });
  }
  expect(across).toBeGreaterThan(0);
});
