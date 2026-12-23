import { resolve } from "node:path";
import { playwright } from "@vitest/browser-playwright";
import { defineConfig } from "vitest/config";

const packageRoot = resolve(import.meta.dirname);
const repositoryRoot = resolve(packageRoot, "../..");

/** Real-bundle files: each plays compiled projects through a mounted player. */
const realSuite = "test/browser/real/**/*.browser.test.ts";

/**
 * The long real-bundle files, by the suite CI runs them in. `LUTE_BROWSER_SUITE`
 * selects one, or `rest`: every browser test file not named here, so a new
 * file always runs. Unset, everything runs.
 */
const suites: Readonly<Record<string, ReadonlyArray<string>>> = {
  endings: ["test/browser/real/ended.browser.test.ts"],
  camera: [
    "test/browser/real/camera-transition.browser.test.ts",
    "test/browser/real/locale.browser.test.ts",
  ],
  input: ["test/browser/real/input.browser.test.ts", "test/browser/real/save-load.browser.test.ts"],
};
const suite = process.env.LUTE_BROWSER_SUITE;
const named = suite === undefined || suite === "rest" ? undefined : suites[suite];
if (suite !== undefined && suite !== "rest" && named === undefined)
  throw new Error(`LUTE_BROWSER_SUITE: no suite \`${suite}\` (${Object.keys(suites)}, rest)`);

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
          include: named === undefined ? [realSuite] : [...named],
          exclude: suite === "rest" ? Object.values(suites).flat() : [],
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
