// Checks that the browser suites of player-web run every test once and that CI
// runs every suite:
//
//   bun scripts/check-browser-suites.ts
//
// Each file `packages/player-web/test/browser/suites.ts` names exists and is
// in one suite, or in two that split its tests by the same name; the matrix of
// `player-browser` in `.github/workflows/test.yml` is exactly those suites and
// `rest`. Prints one line per fault and exits 1 if there is any.
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { suites } from "../packages/player-web/test/browser/suites.ts";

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
  readonly jobs: Record<string, { readonly strategy: { readonly matrix: { suite: string[] } } }>;
};
const run = workflow.jobs["player-browser"]!.strategy.matrix.suite;
const wanted = [...Object.keys(suites), "rest"];
for (const name of wanted)
  if (run.filter((other) => other === name).length !== 1)
    faults.push(`test.yml: player-browser must run \`${name}\` once`);
for (const name of run)
  if (!wanted.includes(name)) faults.push(`test.yml: player-browser runs \`${name}\`, no suite`);

for (const fault of faults) console.error(`check-browser-suites: ${fault}`);
if (faults.length > 0) process.exit(1);
console.log(`check-browser-suites: OK (${wanted.length} suites, ${users.size} files named)`);
