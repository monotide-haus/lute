// @ts-check
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "astro/config";
import { unified } from "@astrojs/markdown-remark";
import starlight from "@astrojs/starlight";
import remarkCjkFriendly from "remark-cjk-friendly";
import { buildPageReveal } from "./src/lib/page-reveal.mjs";
import { sidebar } from "./src/lib/sidebar.mjs";
import { gamebookTheme } from "./src/styles/code/gamebook.mjs";

const pageReveal = buildPageReveal(
  readFileSync(fileURLToPath(new URL("./src/styles/motion.css", import.meta.url)), "utf8"),
);

// The SAME TextMate grammar the VS Code extension ships, read rather than copied, so
// the site can never highlight a dialect the editor does not. `editors/vscode`
// owns it and `tmgrammar.test.js` guards it; this file only renames the scope's
// display name (`Lute`) to the lowercase id authors type in a fence (```lute).
const luteGrammar = {
  ...JSON.parse(
    readFileSync(
      fileURLToPath(new URL("../../editors/vscode/syntaxes/lute.tmLanguage.json", import.meta.url)),
      "utf8",
    ),
  ),
  name: "lute",
};

/** Matches the `lute-diagnostics` marker and nothing else. */
const DIAGNOSTIC_MARKER = /^<!--\s*lute-diagnostics\b[\s\S]*?-->$/;

/** Remove `<!-- lute-diagnostics … -->` marker nodes from the mdast. */
function stripDiagnosticMarkers() {
  return (tree) => {
    const walk = (node) => {
      if (!Array.isArray(node.children)) return;
      node.children = node.children.filter(
        (child) => !(child.type === "html" && DIAGNOSTIC_MARKER.test(child.value.trim())),
      );
      node.children.forEach(walk);
    };
    walk(tree);
  };
}

// https://astro.build/config
export default defineConfig({
  site: "https://lute-lang.vercel.app",
  // Our styles count on component styles without added specificity, and our
  // templates on the space a line break leaves between two inline elements.
  scopedStyleStrategy: "where",
  compressHTML: true,
  // The dev toolbar paints over the page bottom in every review capture.
  devToolbar: { enabled: false },
  integrations: [
    starlight({
      title: "Lute",
      description:
        "A statically analyzable narrative language for branching games. It compiles to a versioned JSON IR plus CEL.",
      defaultLocale: "root",
      locales: {
        root: { label: "English", lang: "en" },
        ko: { label: "한국어", lang: "ko" },
      },
      social: [
        {
          icon: "github",
          label: "GitHub",
          href: "https://github.com/journeyWorker/lute",
        },
      ],
      head: [{ tag: "script", content: pageReveal }],
      customCss: ["./src/styles/theme.css", "./src/styles/motion.css", "./src/styles/docs.css"],
      components: {
        PageFrame: "./src/components/overrides/PageFrame.astro",
        ContentPanel: "./src/components/overrides/ContentPanel.astro",
        MarkdownContent: "./src/components/overrides/MarkdownContent.astro",
        PageTitle: "./src/components/overrides/PageTitle.astro",
        Footer: "./src/components/overrides/Footer.astro",
        Pagination: "./src/components/docs/Pagination.astro",
      },
      favicon: "/favicon.png",
      sidebar,
      expressiveCode: {
        shiki: { langs: [luteGrammar] },
        // Light is the default: the landing always prints on paper (and on solid
        // cover-ink fields), so its frames carry their own opaque paper-2. Docs
        // switch to the dark inks with Starlight's theme; the landing never does.
        themes: [gamebookTheme("light"), gamebookTheme("dark")],
        themeCssSelector: (theme) =>
          theme.type === "dark" ? ':root[data-theme="dark"]:not(:has(.gb-book))' : false,
        // Only Starlight's `data-theme` switches inks; never the OS preference alone.
        useDarkModeMediaQuery: false,
        // Frame colours live in the theme files so each variant is self-contained.
        styleOverrides: {
          borderRadius: "0px",
          borderWidth: "1px",
          codeFontFamily: "var(--font-mono)",
          uiFontFamily: "var(--font-mono)",
          uiFontSize: "0.6875rem",
          uiFontWeight: "500",
          frames: {
            shadowColor: "transparent",
            frameBoxShadowCssValue: "none",
            editorActiveTabBorderColor: "transparent",
            editorActiveTabIndicatorHeight: "0px",
            editorTabBorderRadius: "0px",
            terminalTitlebarDotsOpacity: "0",
            terminalTitlebarBorderBottomColor: "var(--stage)",
            tooltipSuccessBackground: "var(--sidebar)",
            tooltipSuccessForeground: "var(--sidebar-foreground)",
          },
        },
      },
    }),
  ],
  markdown: {
    // `<!-- lute-diagnostics -->` declares to scripts/check-doc-snippets.py
    // that the fence below it quotes real CLI diagnostic output, so the
    // message text can be pinned against the `format!` literals in crates/**.
    // It is a build-time annotation for the repo, not content: strip it rather
    // than ship an internal review note (and, on an opted-out block, a
    // paragraph-long reason) inside every reader's HTML. `.mdx` needs no
    // handling: MDX comments never reach the tree.
    //
    // CommonMark's flanking rules refuse `**보간(interpolation)**입니다`
    // (emphasis closing before a Hangul particle) and print the asterisks;
    // remark-cjk-friendly relaxes them for CJK so Korean pages read like
    // English ones.
    processor: unified({ remarkPlugins: [stripDiagnosticMarkers, remarkCjkFriendly] }),
  },
});
