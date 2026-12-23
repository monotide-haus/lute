// Build the runtime binding (and its test-panic variant) before the suite:
// cargo is incremental, so an up-to-date build is a no-op. With
// `LUTE_WASM_PREBUILT=1` both are already in place and nothing is built.
import { existsSync } from "node:fs";
import { resolve } from "node:path";

const runtime = resolve(import.meta.dirname, "..");
const bindings = ["src/wasm", "test/wasm-panic"].map((directory) =>
  resolve(runtime, directory, "lute_runtime_wasm_bg.wasm"),
);

const run = (args: ReadonlyArray<string>, cwd: string) => {
  const result = Bun.spawnSync([...args], { cwd, stdout: "inherit", stderr: "inherit" });
  if (result.exitCode !== 0) throw new Error(`${args.join(" ")} failed with ${result.exitCode}`);
};

export default function setup() {
  if (process.env.LUTE_WASM_PREBUILT === "1") {
    const missing = bindings.filter((file) => !existsSync(file));
    if (missing.length > 0) throw new Error(`LUTE_WASM_PREBUILT=1, but missing: ${missing}`);
    return;
  }
  run(["bun", "run", "wasm:build"], runtime);
  run(["bun", "run", "wasm:build:test-panic"], runtime);
}
