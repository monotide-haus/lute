// Page navigation in a browser without cross-document view transitions
// (Firefox). Firefox has no CDP screencast, so each step is recorded as a
// Playwright video (25 fps) cut into frames the analyzer reads, and the page
// logs its own <html> opacity on every animation frame across the navigation,
// which shows exactly how the old page left and the new one arrived.
//
//   bun scripts/motion-audit/firefox-nav.mjs <base-url> <out-dir>
//   bun scripts/motion-audit/analyze.mjs <out-dir>
//
// Needs playwright and its Firefox (`bun add --no-save playwright`, then
// `bunx playwright install firefox`) and a full ffmpeg on PATH.

import { execFileSync } from "node:child_process"
import { mkdirSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { firefox } from "playwright"

const [base, outRoot] = process.argv.slice(2)
if (base === undefined || outRoot === undefined) {
  console.error("usage: firefox-nav.mjs <base-url> <out-dir>")
  process.exit(2)
}

// Playwright's bundled ffmpeg encodes VP8 only; frame extraction needs a full ffmpeg on PATH (or FFMPEG).
const ffmpeg = process.env.FFMPEG ?? "ffmpeg"
const sleep = (ms) => new Promise((done) => setTimeout(done, ms))
const VIEWPORT = { width: 1280, height: 800 }
const BEFORE_MS = 120
const AFTER_MS = 900

const STEPS = [
  { name: "docs-to-docs-link", element: "docs page -> docs page (sidebar link)", from: "/getting-started/installation/", click: '#starlight__sidebar a[href$="/getting-started/first-scene/"]' },
  { name: "docs-to-landing-link", element: "docs page -> landing (site title)", from: "/getting-started/installation/", click: "a.site-title" },
  { name: "landing-to-docs-link", element: "landing -> docs page (Get started)", from: "/", click: ".gb-install__go" },
  { name: "language-switch", element: "language switch en -> ko", from: "/getting-started/installation/", select: ["starlight-lang-select select", "/ko/getting-started/installation/"] }
]

// The page logs its own opacity (and when it left) so the evidence does not
// depend on the video's frame rate.
const TRACE = () => {
  const key = "lute-trace"
  const root = document.documentElement
  const samples = []
  const flush = () => {
    const old = JSON.parse(sessionStorage.getItem(key) ?? "[]")
    sessionStorage.setItem(key, JSON.stringify(old.concat(samples.splice(0))))
  }
  const tick = () => {
    samples.push([Math.round(performance.timeOrigin + performance.now()), Number(getComputedStyle(root).opacity), location.pathname])
    requestAnimationFrame(tick)
  }
  // The first sample is taken in an animation frame: before then the page has not had a chance to paint.
  requestAnimationFrame(tick)
  setInterval(flush, 40)
  addEventListener("pagehide", flush)
}

const steps = (trace, clickAt, fromPath) => {
  const after = trace.filter(([at]) => at >= clickAt)
  const values = after.map(([, opacity]) => opacity)
  const fading = after.filter(([, opacity]) => opacity < 1 && opacity > 0)
  // The new page's own samples: the first one must already be transparent, and
  // none may be fully opaque before its fade has begun.
  const arrived = after.filter(([, , path]) => path !== fromPath)
  const firstFade = arrived.findIndex(([, opacity]) => opacity < 1)
  return {
    samples: after.length,
    distinctOpacities: new Set(values.map((v) => Number(v.toFixed(2)))).size,
    intermediate: fading.length,
    first: after[0]?.[0] - clickAt,
    arrivalFirstOpacity: arrived[0]?.[1],
    arrivalOpaqueBeforeFade: firstFade === -1 ? arrived.length : firstFade,
    series: after.map(([at, opacity, path]) => [at - clickAt, Number(opacity.toFixed(3)), path])
  }
}

const browser = await firefox.launch()
const report = []
try {
  for (const reduced of [false, true]) {
    for (const step of STEPS) {
      const name = reduced ? `${step.name}-reduced` : step.name
      const dir = join(resolve(outRoot), name)
      rmSync(dir, { recursive: true, force: true })
      mkdirSync(dir, { recursive: true })
      const context = await browser.newContext({ viewport: VIEWPORT, reducedMotion: reduced ? "reduce" : "no-preference", recordVideo: { dir, size: VIEWPORT } })
      await context.addInitScript(TRACE)
      const page = await context.newPage()
      const videoStart = Date.now()
      await page.goto(`${base}${step.from}`, { waitUntil: "load" })
      await sleep(1200)
      await page.evaluate(() => sessionStorage.removeItem("lute-trace"))
      const clickAt = Date.now()
      const navigated = page.waitForNavigation({ waitUntil: "load" })
      if (step.click) await page.click(step.click)
      else await page.selectOption(...step.select)
      await navigated
      await sleep(AFTER_MS)
      const trace = JSON.parse(await page.evaluate(() => sessionStorage.getItem("lute-trace") ?? "[]"))
      // Back must show the page it left, not a faded one.
      await page.goBack({ waitUntil: "load" })
      await sleep(600)
      const backOpacity = await page.evaluate(() => Number(getComputedStyle(document.documentElement).opacity))
      const video = page.video()
      await context.close()
      const videoPath = await video.path()

      const frames = []
      const all = join(dir, "all")
      mkdirSync(all)
      execFileSync(ffmpeg, ["-loglevel", "error", "-i", videoPath, "-vf", `fps=25,scale=${VIEWPORT.width}:${VIEWPORT.height}`, "-q:v", "3", join(all, "f-%04d.jpg")])
      const offset = clickAt - videoStart
      for (const file of readdirSync(all).sort()) {
        const ms = (Number(file.slice(2, 6)) - 1) * 40 - offset
        if (ms < -BEFORE_MS || ms > AFTER_MS) continue
        const target = `frame-${String(frames.length).padStart(3, "0")}-${String(ms + BEFORE_MS).padStart(4, "0")}ms.jpg`
        renameSync(join(all, file), join(dir, target))
        frames.push({ file: target, ms: ms + BEFORE_MS, deviceWidth: VIEWPORT.width })
      }
      rmSync(all, { recursive: true, force: true })
      writeFileSync(join(dir, "capture.json"), `${JSON.stringify({ name, element: `Firefox: ${step.element}${reduced ? " (prefers-reduced-motion)" : ""}`, frames }, null, 2)}\n`)

      const summary = { name, reducedMotion: reduced, backOpacity, ...steps(trace, clickAt, new URL(step.from, base).pathname) }
      const { series: _series, ...short } = summary
      writeFileSync(join(dir, "opacity-trace.json"), `${JSON.stringify(summary, null, 2)}\n`)
      report.push(short)
      console.log(JSON.stringify(short))
    }
  }
} finally {
  await browser.close()
}
writeFileSync(join(resolve(outRoot), "opacity-summary.json"), `${JSON.stringify(report, null, 2)}\n`)
