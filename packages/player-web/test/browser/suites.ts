/** Part of the browser tests: `files`, or only the tests of them whose name contains `only` / does not contain `except`. */
export interface BrowserSuite {
  readonly files: ReadonlyArray<string>;
  readonly only?: string;
  readonly except?: string;
}

const real = (name: string): string => `test/browser/real/${name}.browser.test.ts`;

/**
 * The long real-bundle files, by the suite CI runs them in; one more suite,
 * `rest`, is every browser test file not named here, so a new file always
 * runs. `scripts/check-browser-suites.ts` checks that together they run
 * every test once and that CI runs each of them.
 */
export const suites: Readonly<Record<string, BrowserSuite>> = {
  "ending-dawn": { files: [real("ended")], only: "the dawn ending" },
  "ending-others": { files: [real("ended")], except: "the dawn ending" },
  camera: { files: [real("camera-transition")] },
  input: { files: [real("input")] },
  lineage: { files: [real("lineage")] },
  saves: { files: [real("save-load"), real("locale")] },
};
