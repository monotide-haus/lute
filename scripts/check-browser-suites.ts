// Checks that the browser suites of player-web run every test once and that CI
// runs every suite, and every part of the demo's end-to-end tests:
//
//   bun scripts/check-browser-suites.ts
//
// Each file `packages/player-web/test/browser/suites.ts` names exists and is
// in one suite, or in two that split its tests by the same name; the matrix of
// `player-browser` in `.github/workflows/test.yml` is exactly those suites and
// `rest`. The matrix of `player-demo` is exactly the parts of
// `packages/player-web/test/e2e/parts.ts`: two, the first every test the second
// does not name, and both with the test meant for every part, which exists.
// Prints one line per fault and exits 1 if there is any.
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { suites } from "../packages/player-web/test/browser/suites.ts";
import { everywhere, parts } from "../packages/player-web/test/e2e/parts.ts";

const root = resolve(import.meta.dir, "..");
const faults: string[] = [];

const users = new Map<string, Array<string>>();
for (const [name, suite] of Object.entries(suites)) {
  if (suite.only !== undefined && suite.except !== undefined)
    faults.push(`${name}: has both \`only\` and \`except\``);
  for (const file of suite.files) users.set(file, [...(users.get(file) ?? []), name]);
}
for (const [file, names] of users) {
  if (!existsSync(join(root, "packages/player-web", file))) faults.push(`${file}: no such file`);
  const [first, second] = names.map((name) => suites[name]!);
  const whole = names.length === 1 && first!.only === undefined && first!.except === undefined;
  const halves =
    names.length === 2 &&
    [first!, second!].some((a, i, pair) => a.only !== undefined && a.only === pair[1 - i]!.except);
  if (!whole && !halves) faults.push(`${file}: ${names.join(", ")} do not run each test once`);
}

const workflow = Bun.YAML.parse(
  await Bun.file(join(root, ".github/workflows/test.yml")).text(),
) as {
  readonly jobs: Record<
    string,
    { readonly strategy: { readonly matrix: Record<string, string[]> } }
  >;
};
const wanted = [...Object.keys(suites), "rest"];
for (const [job, key, names] of [
  ["player-browser", "suite", wanted],
  ["player-demo", "part", Object.keys(parts)],
] as const) {
  const run = workflow.jobs[job]!.strategy.matrix[key]!;
  for (const name of names)
    if (run.filter((other) => other === name).length !== 1)
      faults.push(`test.yml: ${job} must run \`${name}\` once`);
  for (const name of run)
    if (!names.includes(name)) faults.push(`test.yml: ${job} runs \`${name}\`, no ${key}`);
}
const [first, second, ...more] = Object.values(parts);
const named = first?.grepInvert;
if (
  named === undefined ||
  first?.grep !== undefined ||
  second?.grepInvert !== undefined ||
  String(second?.grep) !== String(new RegExp(`${named.source}|${everywhere}`, named.flags)) ||
  named.test(everywhere) ||
  more.length > 0
)
  faults.push(`parts.ts: the parts do not run each test once and "${everywhere}" in both`);
const demo = join(root, "packages/player-web/test/e2e/demo.e2e.ts");
if (!(await Bun.file(demo).text()).includes(`test("${everywhere}"`))
  faults.push(`demo.e2e.ts: no test "${everywhere}", which every part ends with`);

for (const fault of faults) console.error(`check-browser-suites: ${fault}`);
if (faults.length > 0) process.exit(1);
console.log(
  `check-browser-suites: OK (${wanted.length} suites, ${users.size} files named, ${Object.keys(parts).length} parts of the demo)`,
);
