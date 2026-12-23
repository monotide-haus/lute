import { test, expect } from "bun:test";
import { readFileSync } from "node:fs";
import gr from "../syntaxes/lute.tmLanguage.json";

test("tag rule scopes every tag of the tree-sitter grammar", () => {
  const source = readFileSync(`${import.meta.dir}/../../../tree-sitter-lute/grammar.js`, "utf8");
  const tags = [...new Set([...source.matchAll(/"<([a-z]+)"/g)].map((m) => m[1]))];
  expect(tags.length).toBeGreaterThan(0);
  const tagBegin = new RegExp(gr.repository.tag.begin);
  for (const tag of tags) {
    expect(tagBegin.exec(`<${tag} id="x">`)?.[2], tag).toBe(tag);
    expect(tagBegin.exec(`</${tag}>`)?.[2], tag).toBe(tag);
  }
});

test("`//` is a comment only where it starts a line", () => {
  const [line] = gr.repository.comment.patterns;
  const re = new RegExp(line.match);
  expect(re.test("  // note")).toBe(true);
  expect(re.test("@narrator: Visit http://example.com now.")).toBe(false);
  expect(re.test('::sfx{sound="a // b"}')).toBe(false);
});

test("dialogue text is opaque: no comment opens inside it", () => {
  const dialogue = gr.repository.line.patterns.find((p) => p.begin === ":");
  expect(dialogue.patterns).toBeUndefined();
});

test("line rule matches modern @speaker: content lines", () => {
  const begin = new RegExp(gr.repository.line.begin);
  expect(begin.test("@narrator:")).toBe(true);
  expect(begin.test('@marina{code="0010"}:')).toBe(true);
});

test("line rule does not swallow :: directives", () => {
  const begin = new RegExp(gr.repository.line.begin);
  expect(begin.test("::set{")).toBe(false);
  expect(begin.test("::auto")).toBe(false);
  expect(begin.test(":narrator:")).toBe(false);
});

test("directive rule scopes ::assert/::retract as a fact directive before the generic fallthrough (0.3.0 T3)", () => {
  const patterns = gr.repository.directive.patterns;
  const factIdx = patterns.findIndex((p) => p.name === "meta.directive.fact.lute");
  const genericIdx = patterns.findIndex((p) => p.name === "meta.directive.lute");
  expect(factIdx).toBeGreaterThan(-1);
  expect(factIdx).toBeLessThan(genericIdx);

  const begin = new RegExp(patterns[factIdx].begin);
  expect(begin.test("::assert{")).toBe(true);
  expect(begin.test("::retract{")).toBe(true);
  expect(begin.test("::camera{")).toBe(false);

  const wildcard = patterns[factIdx].patterns.find((p) => p.name === "constant.language.wildcard.lute");
  expect(new RegExp(wildcard.match).test("_")).toBe(true);
});
