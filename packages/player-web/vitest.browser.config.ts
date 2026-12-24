import { resolve } from "node:path";
import { playwright } from "@vitest/browser-playwright";
import { defineConfig } from "vitest/config";
import { suites } from "./test/browser/suites.js";

const packageRoot = resolve(import.meta.dirname);
const repositoryRoot = resolve(packageRoot, "../..");

/** Real-bundle files: each plays compiled projects through a mounted player. */
const realSuite = "test/browser/real/**/*.browser.test.ts";

/** `LUTE_BROWSER_SUITE`: one of `suites`, or `rest`, every file they leave out. Unset, everything runs. */
const suite = process.env.LUTE_BROWSER_SUITE;
const named = suite === undefined || suite === "rest" ? undefined : suites[suite];
if (suite !== undefined && suite !== "rest" && named === undefined)
  throw new Error(`LUTE_BROWSER_SUITE: no suite \`${suite}\` (${Object.keys(suites)}, rest)`);
const testNamePattern = named?.only ?? (named?.except && `^(?!.*(?:${named.except}))`);

export default defineConfig({
  root: packageRoot,
  resolve: {
    alias: {
      "@lute-lang/runtime/browser": resolve(packageRoot, "../runtime/src/browser.ts"),
      "@lute-lang/runtime": resolve(packageRoot, "../runtime/src/index.ts"),
      "@lute-lang/player": resolve(packageRoot, "../player/src/index.ts"),
    },
  },
  server: {
    fs: { allow: [repositoryRoot] },
  },
  test: {
    ...(testNamePattern ? { testNamePattern } : {}),
    browser: {
      enabled: true,
      headless: true,
      provider: playwright({
        launchOptions: {
          headless: true,
          args: [
            "--use-gl=swiftshader",
            "--enable-unsafe-swiftshader",
            "--autoplay-policy=no-user-gesture-required",
          ],
        },
      }),
      instances: [{ browser: "chromium" }],
    },
    projects: [
      ...(named === undefined
        ? [
            {
              extends: true as const,
              test: {
                name: "browser",
                include: ["test/browser/**/*.browser.test.ts"],
                exclude: [realSuite],
              },
            },
          ]
        : []),
      {
        extends: true,
        test: {
          name: "real",
          include: named === undefined ? [realSuite] : [...named.files],
          exclude: suite === "rest" ? Object.values(suites).flatMap(({ files }) => files) : [],
          // Compiles the real fixtures (examples/player-demo) the suite mounts.
          globalSetup: ["test/browser/globalSetup.ts"],
          // One file at a time: their players animate on the per-frame clock
          // (at most 0.1s a frame), so files rendering side by side on a few
          // CPUs (SwiftShader) slow every playthrough past its deadlines.
          fileParallelism: false,
          // Software rendering makes a mount alone take seconds: the default 15 s
          // left a passing test 2 s to spare.
          testTimeout: 120_000,
        },
      },
    ],
  },
});
