/** Tests that judge what the run before them did, so every part ends with them. */
export const everywhere = "logs no console errors";

const second = "quick save|mount parity";

/**
 * The demo's tests, by the part CI runs them in (`LUTE_DEMO_PART`). `ending`
 * is every test `rest` does not name, so a new test always runs.
 */
export const parts: Readonly<
  Record<string, { readonly grep?: RegExp; readonly grepInvert?: RegExp }>
> = {
  ending: { grepInvert: new RegExp(second) },
  rest: { grep: new RegExp(`${second}|${everywhere}`) },
};
