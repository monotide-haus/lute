import { CanvasTextMetrics, TextStyle, type TextStyleOptions } from "pixi.js";
import type { RevealGrapheme } from "./segments.js";

/** Binding values accepted by a named text style. */
export interface TextStyleBinding {
  readonly fontWeight?: TextStyleOptions["fontWeight"];
  readonly fontStyle?: TextStyleOptions["fontStyle"];
  readonly color?: number | string;
  readonly alpha?: number;
  readonly scale?: number;
  readonly letterSpacing?: number;
  readonly fontFamily?: string;
  readonly fontSize?: number;
}

/** The plain map supplied by the bindings decoder. */
export type TextStyleBindings = Readonly<Record<string, TextStyleBinding>>;

/** A piece of one visual line in one style, placed in the text box. */
export interface StyledRun {
  readonly text: string;
  /** How many reveal graphemes the run holds. */
  readonly length: number;
  readonly style: TextStyle;
  readonly alpha: number;
  readonly scale: number;
  readonly x: number;
  readonly y: number;
}

const noStart = new Set("、。！？」』）】〉》〕］｝，．：；…‥”’.,!?:;)]}");
const noEnd = new Set("「『（【〈《〔［｛“‘([{");
const cjk = /[\u2e80-\u2fff\u3000-\u30ff\u31a0-\u31bf\u3400-\u9fff\uf900-\ufaff]/u;
/** White space a line may break after (not the no-break spaces). */
const blank = /^[^\S\u00a0\u2007\u202f\ufeff]/u;
const newline = /[\n\r]/u;

/** True when a grapheme is forbidden at the beginning of a line. */
export const isForbiddenLineStart = (value: string): boolean => noStart.has(value);

/** True when a grapheme is forbidden at the end of a line. */
export const isForbiddenLineEnd = (value: string): boolean => noEnd.has(value);

/** Maps one named binding to Pixi's TextStyle options. */
export const mapTextStyle = (
  names: ReadonlyArray<string>,
  bindings: TextStyleBindings,
  base: TextStyleBinding = {},
): TextStyleBinding => {
  const result: TextStyleBinding = { ...base };
  for (const name of names) {
    const binding = bindings[name];
    if (binding !== undefined) Object.assign(result, binding);
  }
  return result;
};

/** One combination of styles, as it is measured and drawn. */
interface Look {
  readonly style: TextStyle;
  readonly alpha: number;
  readonly scale: number;
  readonly ascent: number;
  readonly descent: number;
}

const lookOf = (binding: TextStyleBinding): Look => {
  const options: TextStyleOptions = {
    fontFamily: binding.fontFamily ?? "sans-serif",
    fontSize: binding.fontSize ?? 24,
    fill: binding.color ?? 0xffffff,
    letterSpacing: binding.letterSpacing ?? 0,
  };
  if (binding.fontWeight !== undefined) options.fontWeight = binding.fontWeight;
  if (binding.fontStyle !== undefined) options.fontStyle = binding.fontStyle;
  const style = new TextStyle(options);
  const scale = binding.scale ?? 1;
  const font = CanvasTextMetrics.measureText("M", style).fontProperties;
  return {
    style,
    alpha: binding.alpha ?? 1,
    scale,
    ascent: font.ascent * scale,
    descent: font.descent * scale,
  };
};

/**
 * Whether a line may break between two neighbouring graphemes: after white
 * space, and next to a CJK grapheme unless kinsoku keeps the pair together.
 */
const breaksBetween = (before: string, after: string): boolean => {
  if (newline.test(before) || newline.test(after)) return true;
  if (blank.test(after)) return false;
  if (blank.test(before)) return true;
  return (
    (cjk.test(before) || cjk.test(after)) &&
    !isForbiddenLineEnd(before) &&
    !isForbiddenLineStart(after)
  );
};

type Grapheme = Pick<RevealGrapheme, "grapheme" | "styles">;

/** A run of the line being filled. */
interface Piece {
  readonly look: Look;
  readonly x: number;
  text: string;
  length: number;
}

/**
 * Lays a line's reveal graphemes out in a box `width` wide, as runs of one
 * style per visual line. Every grapheme lands in exactly one run, in order, so
 * the typewriter can count through them. Words wrap at white space, CJK text
 * between graphemes, and a word wider than the box breaks where it must. Runs
 * of one visual line share a baseline.
 */
export const layoutStyledRuns = (
  graphemes: ReadonlyArray<Grapheme>,
  width: number,
  bindings: TextStyleBindings,
  base: TextStyleBinding = {},
): ReadonlyArray<StyledRun> => {
  const looks = new Map<string, Look>();
  const lookFor = (styles: ReadonlyArray<string>): Look => {
    const key = styles.join(" ");
    let look = looks.get(key);
    if (look === undefined) {
      look = lookOf(mapTextStyle(styles, bindings, base));
      looks.set(key, look);
    }
    return look;
  };
  const plain = lookFor([]);

  const runs: StyledRun[] = [];
  const pieces: Piece[] = [];
  let top = 0;

  /** Where the next run on this line would start, before letter spacing. */
  const right = (): number => {
    const last = pieces.at(-1);
    if (last === undefined) return 0;
    const { width: advance } = CanvasTextMetrics.measureText(last.text, last.look.style);
    return last.x + advance * last.look.scale;
  };
  const append = ({ grapheme, styles }: Grapheme): void => {
    const look = lookFor(styles);
    const last = pieces.at(-1);
    if (last?.look === look) {
      last.text += grapheme;
      last.length += 1;
      return;
    }
    const x = last === undefined ? 0 : right() + last.look.style.letterSpacing * last.look.scale;
    pieces.push({ look, x, text: grapheme, length: 1 });
  };
  /** Appends `word` if the line then still fits; otherwise leaves the line as it was. */
  const fits = (word: ReadonlyArray<Grapheme>): boolean => {
    const count = pieces.length;
    const last = pieces.at(-1);
    const before = last === undefined ? undefined : { ...last };
    for (const item of word) append(item);
    if (right() <= width) return true;
    pieces.length = count;
    if (before !== undefined) pieces[count - 1] = before;
    return false;
  };
  const endLine = (): void => {
    let ascent = plain.ascent;
    let descent = plain.descent;
    for (const { look } of pieces) {
      ascent = Math.max(ascent, look.ascent);
      descent = Math.max(descent, look.descent);
    }
    for (const { look, x, text, length } of pieces) {
      const y = top + ascent - look.ascent;
      runs.push({ text, length, style: look.style, alpha: look.alpha, scale: look.scale, x, y });
    }
    top += ascent + descent;
    pieces.length = 0;
  };

  // The unbreakable words, each with the white space that follows it.
  const words: Grapheme[][] = [];
  let previous = "";
  for (const item of graphemes) {
    const word = words.at(-1);
    if (word === undefined || breaksBetween(previous, item.grapheme)) words.push([item]);
    else word.push(item);
    previous = item.grapheme;
  }

  for (const word of words) {
    let end = word.length;
    while (end > 0 && blank.test(word[end - 1]?.grapheme ?? "")) end -= 1;
    // White space never wraps a line: it hangs past the edge.
    const visible = word.slice(0, end);
    if (visible.length > 0 && !fits(visible)) {
      if (pieces.length > 0) endLine();
      if (!fits(visible)) {
        for (const item of visible) {
          if (fits([item])) continue;
          if (pieces.length > 0) endLine();
          append(item);
        }
      }
    }
    for (const item of word.slice(end)) {
      append(item);
      if (newline.test(item.grapheme)) endLine();
    }
  }
  if (pieces.length > 0) endLine();
  return runs;
};
