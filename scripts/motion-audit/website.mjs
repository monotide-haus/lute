// Website motion audit scenarios (packages/website: Starlight docs + landing +
// playground). Run against a static build (`astro build`, served from any
// static server) so Pagefind search works:
//
//   const { runWebsite } = await import("/abs/scripts/motion-audit/website.mjs")
//   await runWebsite(page, { base: "http://localhost:4341", outDir })
//
// Every scenario is one direction of one change (open, then close), so the
// frame-difference metric in analyze.mjs measures a single transition.

import { record, sleep } from "./capture.mjs"

const DESKTOP = { width: 1280, height: 800 }
const LANDING = { width: 1536, height: 960 }
const MOBILE = { width: 390, height: 844, isMobile: false, hasTouch: false }

const reduce = (page, on) => page.emulateMediaFeatures([{ name: "prefers-reduced-motion", value: on ? "reduce" : "no-preference" }])

const open = async (page, base, path, viewport, { theme, reduced = false } = {}) => {
  await page.setViewport(viewport)
  await reduce(page, reduced)
  await page.goto(`${base}/`, { waitUntil: "load" })
  await page.evaluate((value) => {
    localStorage.setItem("starlight-theme", value)
  }, theme ?? "light")
  await page.goto(`${base}${path}`, { waitUntil: "networkidle0" })
  await sleep(400)
}

const clickText = (page, selector) => page.click(selector)

/** Scenario table: id, surface element, where, what the user does. */
export const scenarios = (base) => [
  {
    name: "docs-page-navigation",
    element: "docs page -> docs page (sidebar link)",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP),
    act: (page) => clickText(page, '#starlight__sidebar a[href$="/getting-started/first-scene/"]')
  },
  {
    name: "docs-page-navigation-reduced",
    element: "docs page -> docs page (prefers-reduced-motion)",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP, { reduced: true }),
    act: (page) => clickText(page, '#starlight__sidebar a[href$="/getting-started/first-scene/"]')
  },
  {
    name: "landing-to-docs",
    element: "landing -> docs page (Get started)",
    setup: (page) => open(page, base, "/", LANDING),
    act: (page) => clickText(page, ".gb-install__go")
  },
  {
    name: "docs-to-landing",
    element: "docs page -> landing (site title)",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP),
    act: (page) => clickText(page, "a.site-title")
  },
  {
    name: "language-switch",
    element: "language switch en -> ko",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP),
    act: (page) => page.select("starlight-lang-select select", "/ko/getting-started/installation/")
  },
  {
    name: "theme-toggle",
    element: "theme toggle light -> dark",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP, { theme: "light" }),
    act: (page) => page.select("starlight-theme-select select", "dark")
  },
  {
    name: "sidebar-group-expand",
    element: "sidebar group expand (details)",
    setup: async (page) => {
      await open(page, base, "/getting-started/installation/", DESKTOP)
      await page.click("#starlight__sidebar details[open] > summary")
      await sleep(900)
    },
    clip: { x: 0, y: 60, width: 340, height: 740 },
    act: (page) => page.click("#starlight__sidebar details:not([open]) > summary")
  },
  {
    name: "sidebar-group-collapse",
    element: "sidebar group collapse (details)",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP),
    clip: { x: 0, y: 60, width: 340, height: 740 },
    act: (page) => page.click("#starlight__sidebar details[open] > summary")
  },
  {
    name: "search-open",
    element: "search dialog open",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP),
    act: (page) => page.click("site-search button[data-open-modal]")
  },
  {
    name: "search-close",
    element: "search dialog close",
    setup: async (page) => {
      await open(page, base, "/getting-started/installation/", DESKTOP)
      await page.click("site-search button[data-open-modal]")
      await sleep(900)
    },
    act: (page) => page.keyboard.press("Escape")
  },
  {
    name: "search-results-in",
    element: "search results appear while typing",
    setup: async (page) => {
      await open(page, base, "/getting-started/installation/", DESKTOP)
      await page.click("site-search button[data-open-modal]")
      await page.waitForSelector("#starlight__search input", { timeout: 15000 })
      await sleep(600)
    },
    clip: { x: 300, y: 0, width: 680, height: 800 },
    act: async (page) => {
      await page.type("#starlight__search input", "choice", { delay: 0 })
      await sleep(900)
    }
  },
  {
    name: "search-results-out",
    element: "search results clear",
    setup: async (page) => {
      await open(page, base, "/getting-started/installation/", DESKTOP)
      await page.click("site-search button[data-open-modal]")
      await page.waitForSelector("#starlight__search input", { timeout: 15000 })
      await page.type("#starlight__search input", "choice", { delay: 0 })
      await sleep(1500)
    },
    clip: { x: 300, y: 0, width: 680, height: 800 },
    act: async (page) => {
      await page.click("#starlight__search input", { clickCount: 3 })
      await page.keyboard.press("Backspace")
    }
  },
  {
    name: "mobile-menu-open",
    element: "mobile menu (sidebar) open",
    setup: (page) => open(page, base, "/getting-started/installation/", MOBILE),
    act: (page) => page.click(".sl-menu-button")
  },
  {
    name: "mobile-menu-close",
    element: "mobile menu (sidebar) close",
    setup: async (page) => {
      await open(page, base, "/getting-started/installation/", MOBILE)
      await page.click(".sl-menu-button")
      await sleep(900)
    },
    act: (page) => page.click(".sl-menu-button")
  },
  {
    name: "mobile-toc-open",
    element: "mobile table-of-contents dropdown open",
    setup: (page) => open(page, base, "/getting-started/installation/", MOBILE),
    act: (page) => page.click("mobile-starlight-toc summary")
  },
  {
    name: "mobile-toc-close",
    element: "mobile table-of-contents dropdown close",
    setup: async (page) => {
      await open(page, base, "/getting-started/installation/", MOBILE)
      await page.click("mobile-starlight-toc summary")
      await sleep(900)
    },
    act: (page) => page.click("mobile-starlight-toc summary")
  },
  {
    name: "sidebar-group-collapse-reduced",
    element: "sidebar group collapse (prefers-reduced-motion)",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP, { reduced: true }),
    clip: { x: 0, y: 60, width: 340, height: 740 },
    act: (page) => page.click("#starlight__sidebar details[open] > summary")
  },
  {
    name: "search-open-reduced",
    element: "search dialog open (prefers-reduced-motion)",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP, { reduced: true }),
    act: (page) => page.click("site-search button[data-open-modal]")
  },
  {
    name: "theme-toggle-reduced",
    element: "theme toggle (prefers-reduced-motion)",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP, { theme: "light", reduced: true }),
    act: (page) => page.select("starlight-theme-select select", "dark")
  },
  {
    name: "mobile-menu-open-reduced",
    element: "mobile menu open (prefers-reduced-motion)",
    setup: (page) => open(page, base, "/getting-started/installation/", MOBILE, { reduced: true }),
    act: (page) => page.click(".sl-menu-button")
  },
  {
    name: "landing-spine-nav",
    element: "landing: spine section link (smooth scroll)",
    setup: (page) => open(page, base, "/", LANDING),
    act: (page) => page.click(".gb-nav li:nth-child(3) a")
  },
  {
    name: "landing-spine-nav-reduced",
    element: "landing: spine section link (prefers-reduced-motion)",
    setup: (page) => open(page, base, "/", LANDING, { reduced: true }),
    act: (page) => page.click(".gb-nav li:nth-child(3) a")
  },
  {
    name: "landing-mobile-sheet",
    element: "landing (mobile): adventure-sheet bar appears after section 1",
    setup: (page) => open(page, base, "/", MOBILE),
    clip: { x: 0, y: 600, width: 390, height: 244 },
    act: (page) => page.evaluate(() => document.querySelector('[data-section="2"]')?.scrollIntoView({ behavior: "instant", block: "start" }))
  },
  {
    name: "code-copy-feedback",
    element: "code block copy button feedback",
    setup: async (page) => {
      await open(page, base, "/getting-started/installation/", DESKTOP)
      await page.browserContext().overridePermissions(base, ["clipboard-read", "clipboard-write", "clipboard-sanitized-write"])
      await page.evaluate(() => document.querySelector(".expressive-code")?.scrollIntoView({ block: "center", behavior: "instant" }))
      await sleep(300)
      await page.hover(".expressive-code .frame")
      await sleep(600)
    },
    clip: async (page) => page.evaluate(() => {
      const box = document.querySelector(".expressive-code .frame")?.getBoundingClientRect()
      return box === undefined ? undefined : { x: box.x, y: box.y - 8, width: box.width, height: box.height + 16 }
    }),
    act: (page) => page.click(".expressive-code .copy button")
  },
  {
    name: "skip-link-focus",
    element: "skip link appears on first Tab",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP),
    clip: { x: 0, y: 0, width: 640, height: 200 },
    act: (page) => page.keyboard.press("Tab")
  },
  {
    name: "in-page-anchor-jump",
    element: "in-page anchor (on-this-page link) scroll",
    setup: (page) => open(page, base, "/getting-started/installation/", DESKTOP),
    clip: { x: 300, y: 60, width: 700, height: 740 },
    act: async (page) => {
      const href = await page.evaluate(() => [...document.querySelectorAll("starlight-toc a")].at(-1)?.getAttribute("href"))
      await page.click(`starlight-toc a[href="${href}"]`)
    }
  },
  {
    name: "landing-turn-to-section",
    element: "landing: turn-to choice (page-turn cut)",
    setup: (page) => open(page, base, "/", LANDING),
    act: (page) => page.click("a[data-choose]")
  },
  {
    name: "landing-turn-to-section-reduced",
    element: "landing: turn-to choice (prefers-reduced-motion)",
    setup: (page) => open(page, base, "/", LANDING, { reduced: true }),
    act: (page) => page.click("a[data-choose]")
  },
  {
    name: "landing-sheet-follows-scroll",
    element: "landing: adventure sheet seal/note/section number swap on scroll",
    setup: (page) => open(page, base, "/", LANDING),
    clips: { seal: async (page) => page.evaluate((selector) => {
      const box = document.querySelector(selector)?.getBoundingClientRect()
      return box === undefined ? undefined : { x: box.x - 6, y: box.y - 6, width: box.width + 12, height: box.height + 12 }
    }, ".gb-sheet [data-seal]"), note: async (page) => page.evaluate((selector) => {
      const box = document.querySelector(selector)?.getBoundingClientRect()
      return box === undefined ? undefined : { x: box.x - 6, y: box.y - 6, width: box.width + 12, height: box.height + 12 }
    }, ".gb-sheet [data-note]") },
    act: (page) => page.evaluate(() => document.querySelector('[data-section="3"]')?.scrollIntoView({ behavior: "instant", block: "start" }))
  },
  {
    name: "landing-sheet-follows-scroll-reduced",
    element: "landing: adventure sheet swap on scroll (prefers-reduced-motion)",
    setup: (page) => open(page, base, "/", LANDING, { reduced: true }),
    clips: { seal: async (page) => page.evaluate((selector) => {
      const box = document.querySelector(selector)?.getBoundingClientRect()
      return box === undefined ? undefined : { x: box.x - 6, y: box.y - 6, width: box.width + 12, height: box.height + 12 }
    }, ".gb-sheet [data-seal]"), note: async (page) => page.evaluate((selector) => {
      const box = document.querySelector(selector)?.getBoundingClientRect()
      return box === undefined ? undefined : { x: box.x - 6, y: box.y - 6, width: box.width + 12, height: box.height + 12 }
    }, ".gb-sheet [data-note]") },
    act: (page) => page.evaluate(() => document.querySelector('[data-section="3"]')?.scrollIntoView({ behavior: "instant", block: "start" }))
  },
  {
    name: "landing-install-copy",
    element: "landing: install command copied feedback",
    setup: async (page) => {
      await open(page, base, "/", LANDING)
      // A headless page is never focused, so the real clipboard refuses; the control only needs the write to resolve.
      await page.evaluate(() => { navigator.clipboard.writeText = () => Promise.resolve() })
    },
    clip: (page) => page.evaluate(() => {
      const box = document.querySelector(".gb-install__cmd").getBoundingClientRect()
      return { x: box.x, y: box.y, width: box.width, height: box.height }
    }),
    act: (page) => page.click(".gb-install__cmd")
  },
  {
    name: "playground-tab-switch",
    element: "playground: Diagnostics -> Compiled IR tab panel",
    setup: async (page) => {
      await open(page, base, "/playground/", DESKTOP)
      await sleep(2500)
    },
    clip: { x: 640, y: 120, width: 640, height: 680 },
    act: (page) => page.click('.pg-tab[data-tab="ir"]')
  }
]

/** Run every scenario (or those whose name includes `only`); returns the reports. */
export const runWebsite = async (page, { base, outDir, only }) => {
  const results = []
  for (const scenario of scenarios(base)) {
    if (only !== undefined && !only.includes(scenario.name)) continue
    try {
      await scenario.setup(page)
      const clip = typeof scenario.clip === "function" ? await scenario.clip(page) : scenario.clip
      let clips
      if (scenario.clips !== undefined) {
        clips = {}
        for (const [key, value] of Object.entries(scenario.clips)) clips[key] = typeof value === "function" ? await value(page) : value
      }
      const result = await record(page, { outDir, name: scenario.name, element: scenario.element, clip, clips, act: () => scenario.act(page) })
      results.push(result)
    } catch (error) {
      results.push({ name: scenario.name, element: scenario.element, verdict: "ERROR", error: String(error).slice(0, 300) })
    }
  }
  return results
}
