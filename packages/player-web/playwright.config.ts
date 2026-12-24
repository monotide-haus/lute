import { defineConfig } from "playwright/test";
import { parts } from "./test/e2e/parts.js";

/** `LUTE_DEMO_PART`: one of `parts`. Unset, everything runs. */
const name = process.env.LUTE_DEMO_PART;
const part = name === undefined ? {} : parts[name];
if (part === undefined)
  throw new Error(`LUTE_DEMO_PART: no part \`${name}\` (${Object.keys(parts)})`);

export default defineConfig({
  testDir: "test",
  testMatch: "**/*.e2e.ts",
  timeout: 120_000,
  outputDir: "test-results",
  ...part,
});
