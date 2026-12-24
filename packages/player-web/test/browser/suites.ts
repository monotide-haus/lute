/** Part of the browser tests: `files`, or only the tests of them whose name matches `only` / does not match `except`, a regular expression. */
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
  "camera-demo": { files: [real("camera-transition")], only: "over the compiled demo" },
  "camera-stage": { files: [real("camera-transition")], except: "over the compiled demo" },
  "input-keys": { files: [real("input")], only: "D-pad|key" },
  "input-pointer": { files: [real("input")], except: "D-pad|key" },
  lineage: { files: [real("lineage")] },
  music: { files: [real("music-host-batch"), real("music-unlock")] },
  saves: { files: [real("save-load"), real("locale")] },
};
