import cli from "../../../cli/package.json";
import checker from "../../../../crates/lute-check/src/lib.rs?raw";
import compiler from "../../../../crates/lute-compile/src/lib.rs?raw";

/**
 * The three version axes `lute version` prints, read at build time from the
 * same sources scripts/check-docs-consistency.py pins (the Rust constants and
 * the CLI package), so the landing can never quote a stale release.
 */
function rustConst(source: string, name: string): string {
  const match = source.match(new RegExp(`${name}\\s*:\\s*&str\\s*=\\s*"([^"]+)"`));
  if (!match) throw new Error(`${name} not found`);
  return match[1];
}

export const versions = {
  toolchain: cli.version,
  language: rustConst(checker, "LUTE_LANG_VERSION"),
  ir: rustConst(compiler, "LUTE_IR_VERSION"),
};
