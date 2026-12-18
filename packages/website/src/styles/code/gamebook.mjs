// The gamebook's code inks for Expressive Code, one black ink with green words,
// red strings and blue data. Shiki and Expressive Code need concrete colours
// when they build a page, not CSS variables, so the colours are the roles of
// the product theme (`../lute.theme.css`), read here and converted to sRGB:
// `gamebook.json` names a role for every colour and this file resolves it for
// one scheme. Nothing about an ink is written down twice.
import { readFileSync } from "node:fs";

const themeCss = readFileSync(new URL("../lute.theme.css", import.meta.url), "utf8");
const template = JSON.parse(readFileSync(new URL("./gamebook.json", import.meta.url), "utf8"));

/** The `--role: oklch(…)` declarations of the block whose selector matches. */
function rolesOf(selector) {
  const block = new RegExp(`^${selector}\\s*\\{([^}]*)\\}`, "m").exec(themeCss);
  if (block === null) throw new Error(`lute.theme.css has no block for ${selector}`);
  return Object.fromEntries(
    [...block[1].matchAll(/--([\w-]+):\s*oklch\(([^)]*)\);/g)].map(([, role, value]) => [
      role,
      value,
    ]),
  );
}

const SCHEMES = {
  light: rolesOf(":root"),
  dark: rolesOf(':root\\[data-theme="dark"\\][^{]*'),
};

const byte = (channel) => {
  const x = Math.min(1, Math.max(0, channel));
  const encoded = x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055;
  return Math.round(255 * encoded)
    .toString(16)
    .padStart(2, "0");
};

/** `oklch(L C H)` (the CSS body, without alpha) to `#rrggbb`. */
function hex(oklch) {
  const [L, C, H] = oklch.split("/")[0].trim().split(/\s+/).map(Number);
  const a = C * Math.cos((H * Math.PI) / 180);
  const b = C * Math.sin((H * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return (
    "#" +
    byte(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s) +
    byte(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s) +
    byte(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s)
  );
}

/** `role` or `role@aa` (an alpha byte, as VS Code themes write it) to a colour. */
function colour(roles, reference) {
  const [role, alpha = ""] = reference.split("@");
  const value = roles[role];
  if (value === undefined) throw new Error(`gamebook.json names the unknown role ${role}`);
  return hex(value) + alpha;
}

/** The VS Code theme object Expressive Code reads, for `light` or `dark`. */
export function gamebookTheme(scheme) {
  const roles = SCHEMES[scheme];
  return {
    name: `gamebook-${scheme}`,
    type: scheme,
    colors: Object.fromEntries(
      Object.entries(template.colors).map(([key, reference]) => [key, colour(roles, reference)]),
    ),
    tokenColors: template.tokenColors.map((entry) =>
      entry.settings.foreground === undefined
        ? entry
        : {
            ...entry,
            settings: { ...entry.settings, foreground: colour(roles, entry.settings.foreground) },
          },
    ),
  };
}
