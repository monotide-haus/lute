// Smoke test for the committed lute-wasm playground pkg (built by build.sh).
// Reads the wasm bytes, initializes the wasm-bindgen `--target web` glue with
// them, exercises all four contract functions on valid + invalid inputs, and
// checks and traces every example the page offers. No throws expected for
// user-input errors.
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const pkgDir = fileURLToPath(
  new URL("../../packages/website/public/playground/pkg/", import.meta.url),
);
const glue = await import(pkgDir + "lute_wasm.js");
const bytes = readFileSync(pkgDir + "lute_wasm_bg.wasm");
await glue.default({ module_or_path: bytes });

// The three axes move independently (docs/versioning.md), so READ them from the
// crates that own each constant rather than hardcoding — a hardcoded triple
// silently rots into asserting a version behind, which is the exact failure this
// harness exists to catch in the committed blob.
const crates = fileURLToPath(new URL("../", import.meta.url));
const constOf = (file, name) =>
  readFileSync(crates + file, "utf8").match(
    new RegExp(`pub const ${name}: &str = "([^"]+)"`),
  )[1];
const EXPECT = {
  language: constOf("lute-check/src/lib.rs", "LUTE_LANG_VERSION"),
  ir: constOf("lute-compile/src/lib.rs", "LUTE_IR_VERSION"),
  toolchain: readFileSync(crates + "../Cargo.toml", "utf8").match(
    /^version = "([^"]+)"/m,
  )[1],
};

const VALID = `---
kind: scene
character: elena
season: 1
episode: 5
title: The gated line
state:
  run.metHelpfully: { type: bool, default: false }
---

# The gated line

## The Sugar Form

@elena{when="run.metHelpfully"}: You helped me back then.
`;

// Unknown directive + read of an undeclared state path -> structured diagnostics.
const INVALID = `---
kind: scene
character: elena
season: 1
episode: 5
title: Broken
---

## A Shot

@elena{when="run.doesNotExist"}: This reads an undeclared path.
`;

const MOCK = `state:
  run.metHelpfully: true
`;

function section(name, json) {
  const v = JSON.parse(json);
  console.log(`\n===== ${name} =====`);
  console.log(JSON.stringify(v, null, 2).slice(0, 1400));
  return v;
}

let failures = 0;
function assert(cond, msg) {
  if (!cond) {
    failures++;
    console.error("ASSERT FAILED: " + msg);
  }
}

// version()
const ver = section("version()", glue.version());
assert(
  ver.toolchain === EXPECT.toolchain &&
    ver.language === EXPECT.language &&
    ver.ir === EXPECT.ir,
  `version axes are toolchain ${EXPECT.toolchain} / language ${EXPECT.language} / IR ${EXPECT.ir}`,
);

// check_source — valid
const chkOk = section("check_source(VALID)", glue.check_source(VALID));
assert(chkOk.ok === true, "valid doc checks ok");
assert(Array.isArray(chkOk.diagnostics), "check has diagnostics[]");

// check_source — invalid (no throw, structured diagnostics)
const chkBad = section("check_source(INVALID)", glue.check_source(INVALID));
assert(chkBad.ok === false, "invalid doc is not ok");
assert(chkBad.diagnostics.length > 0, "invalid doc yields diagnostics");
assert(chkBad.diagnostics.every((d) => d.code && d.severity && d.message && d.span), "diagnostics carry code/severity/message/span");

// compile_source — valid (artifact stamps the language + IR axes above)
const cmpOk = section("compile_source(VALID)", glue.compile_source(VALID));
assert(cmpOk.ok === true, "valid doc compiles ok");
assert(cmpOk.artifact && typeof cmpOk.artifact === "object", "artifact is an object");
assert(cmpOk.artifact.lute === EXPECT.language, `artifact.lute is ${EXPECT.language}`);
assert(cmpOk.artifact.irVersion === EXPECT.ir, `artifact.irVersion is ${EXPECT.ir}`);

// compile_source — invalid (ok:false + diagnostics)
const cmpBad = section("compile_source(INVALID)", glue.compile_source(INVALID));
assert(cmpBad.ok === false, "invalid doc does not compile");
assert(Array.isArray(cmpBad.diagnostics) && cmpBad.diagnostics.length > 0, "compile failure carries diagnostics");

// trace_source — valid with mock
const trOk = section("trace_source(VALID, MOCK)", glue.trace_source(VALID, MOCK));
assert(["complete", "incomplete", "refused"].includes(trOk.exit), "trace exit is a contract string");
assert(trOk.report && typeof trOk.report === "object", "trace has a report object");

// trace_source — malformed mock -> refused, no throw
const trBadMock = section("trace_source(VALID, malformed mock)", glue.trace_source(VALID, "state: : : ["));
assert(trBadMock.exit === "refused", "malformed mock -> refused");
assert(Array.isArray(trBadMock.report.diagnostics) && trBadMock.report.diagnostics.length > 0, "malformed mock refusal carries diagnostics");

// trace_source — invalid doc -> refused (check gate)
const trBadDoc = section("trace_source(INVALID, MOCK)", glue.trace_source(INVALID, MOCK));
assert(trBadDoc.exit === "refused", "invalid doc trace -> refused");
assert(Array.isArray(trBadDoc.report.diagnostics), "invalid-doc refusal carries diagnostics");

// The page's examples: clean, without a warning, and played to the end by their
// own mock.
const exampleDir = fileURLToPath(
  new URL("../../packages/website/src/playground/", import.meta.url),
);
const examples = readdirSync(exampleDir).filter((file) => file.endsWith(".lute"));
assert(examples.length > 0, "the playground has examples");
for (const file of examples) {
  const source = readFileSync(exampleDir + file, "utf8");
  const mock = readFileSync(exampleDir + file.replace(/\.lute$/, ".mock.yaml"), "utf8");
  const checked = JSON.parse(glue.check_source(source));
  assert(
    checked.ok === true && checked.diagnostics.length === 0,
    `${file} checks clean: ${JSON.stringify(checked.diagnostics)}`,
  );
  const traced = JSON.parse(glue.trace_source(source, mock));
  assert(traced.exit === "complete", `${file} traces to the end, got ${traced.exit}`);
}

console.log(`\n===== SMOKE ${failures === 0 ? "PASS" : "FAIL (" + failures + ")"} =====`);
process.exit(failures === 0 ? 0 : 1);
