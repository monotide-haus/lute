// Measure recorded motion-audit scenarios (see capture.mjs).
//
//   bun scripts/motion-audit/analyze.mjs <evidence-root> [--compare <other-root>]
//
// For every `<root>/<scenario>/capture.json` it writes `report.json` and
// `contact.png` next to the frames, then `<root>/summary.md` and
// `<root>/summary.json`.
//
// Per frame i the metric d_i is the mean absolute grey-level difference
// between frame i and frame i-1 inside the scenario's clip. share_i = d_i /
// sum(d): the fraction of the whole change that landed in that frame.
//   POP       the change is real (total >= MIN_TOTAL) and one frame carries at
//             least POP_SHARE of it, or no run of MIN_STEPS consecutive frames
//             (each at most MAX_GAP_MS after the previous, each carrying at
//             least RUN_SHARE of the change) exists. A 100+ ms fade or slide
//             spreads over 6+ such frames; a page load that repaints in two
//             or three jumps 100+ ms apart does not qualify.
//   ANIMATED  the change spans several frames.
//   NO-CHANGE total below MIN_TOTAL (nothing visibly moved in the clip).

import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs"
import { dirname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const here = dirname(fileURLToPath(import.meta.url))
const sharp = (await import(resolve(here, "../../packages/website/node_modules/sharp/lib/index.js"))).default

const MIN_TOTAL = 1.5
// One frame carrying (nearly) all of a change is a pop; a short ease-out fade
// legitimately puts well over half its change in its first frames.
const POP_SHARE = 0.85
const STEP_SHARE = 0.08
const MIN_STEPS = 3
// Frames of one tween arrive at display cadence; a page load or a slow
// repaint arrives 100+ ms apart and is not motion.
const MAX_GAP_MS = 70
const RUN_SHARE = 0.03
const WIDTH = 320

const gray = async (path, clip, scale) => {
  let image = sharp(path)
  if (clip !== null) {
    const meta = await image.metadata()
    const left = Math.max(0, Math.round(clip.x * scale))
    const top = Math.max(0, Math.round(clip.y * scale))
    image = image.extract({
      left,
      top,
      width: Math.max(1, Math.min(meta.width - left, Math.round(clip.width * scale))),
      height: Math.max(1, Math.min(meta.height - top, Math.round(clip.height * scale)))
    })
  }
  const { data } = await image.resize({ width: WIDTH, fit: "fill" }).grayscale().raw().toBuffer({ resolveWithObject: true })
  return data
}

const meanAbsDiff = (a, b) => {
  const n = Math.min(a.length, b.length)
  let sum = 0
  for (let i = 0; i < n; i += 1) sum += Math.abs(a[i] - b[i])
  return sum / n
}

const classify = ({ total, maxShare, run }) => {
  if (total < MIN_TOTAL) return "NO-CHANGE"
  if (maxShare >= POP_SHARE || run < MIN_STEPS) return "POP"
  return "ANIMATED"
}

const contactSheet = async (dir, files) => {
  const cols = 6
  const cell = 240
  const shown = files.length > 36 ? files.filter((_, i) => i % Math.ceil(files.length / 36) === 0) : files
  const rows = Math.ceil(shown.length / cols)
  const meta = await sharp(join(dir, shown[0].file)).metadata()
  const height = Math.round((cell * meta.height) / meta.width)
  const composites = []
  for (const [i, frame] of shown.entries()) {
    const left = (i % cols) * cell
    const top = Math.floor(i / cols) * (height + 16)
    composites.push({ input: await sharp(join(dir, frame.file)).resize({ width: cell, height, fit: "fill" }).png().toBuffer(), left, top: top + 16 })
    const label = `<svg xmlns="http://www.w3.org/2000/svg" width="${cell}" height="16"><rect width="100%" height="100%" fill="#222"/><text x="4" y="12" font-size="11" font-family="monospace" fill="#fff">${frame.ms} ms</text></svg>`
    composites.push({ input: Buffer.from(label), left, top })
  }
  await sharp({ create: { width: cols * cell, height: rows * (height + 16), channels: 3, background: "#000" } })
    .composite(composites)
    .png()
    .toFile(join(dir, "contact.png"))
}

const analyzeClip = (files, grays, label, capture, clipName) => {
  const steps = []
  for (let i = 1; i < grays.length; i += 1) steps.push(meanAbsDiff(grays[i], grays[i - 1]))
  const total = steps.reduce((sum, value) => sum + value, 0)
  const shares = steps.map((value) => (total === 0 ? 0 : value / total))
  const maxShare = shares.reduce((max, value) => Math.max(max, value), 0)
  const visibleSteps = shares.filter((value) => value >= STEP_SHARE).length
  let run = 0
  let longest = 0
  for (let i = 1; i < files.length; i += 1) {
    if (shares[i - 1] >= RUN_SHARE && files[i].ms - files[i - 1].ms <= MAX_GAP_MS) {
      run += 1
      longest = Math.max(longest, run)
    } else run = shares[i - 1] >= RUN_SHARE ? 1 : 0
  }
  const moving = files.filter((_, i) => i > 0 && shares[i - 1] >= 0.005).map((frame) => frame.ms)
  return {
    name: label,
    scenario: capture.name,
    clip: clipName,
    element: capture.element,
    verdict: classify({ total, maxShare, run: longest }),
    total: Number(total.toFixed(2)),
    maxShare: Number(maxShare.toFixed(2)),
    visibleSteps,
    smoothRun: longest,
    changedFrames: moving.length,
    spanMs: moving.length === 0 ? 0 : moving.at(-1) - moving[0],
    frames: files.length,
    timeline: files.map((frame, i) => ({ ms: frame.ms, share: Number((i === 0 ? 0 : shares[i - 1]).toFixed(3)) }))
  }
}

const analyzeScenario = async (root, name) => {
  const dir = join(root, name)
  const capture = JSON.parse(readFileSync(join(dir, "capture.json"), "utf8"))
  const files = capture.frames
  if (files.length === 0) return [{ name, element: capture.element, verdict: "NO-FRAMES" }]
  const first = await sharp(join(dir, files[0].file)).metadata()
  const scale = first.width / files[0].deviceWidth
  const clips = Object.keys(capture.clips ?? {}).length === 0 ? { stage: null } : capture.clips
  const results = []
  for (const [clipName, clip] of Object.entries(clips)) {
    const grays = []
    for (const frame of files) grays.push(await gray(join(dir, frame.file), clip, scale))
    const label = Object.keys(clips).length === 1 && clipName === "region" ? name : `${name} [${clipName}]`
    results.push(analyzeClip(files, grays, label, capture, clipName))
  }
  writeFileSync(join(dir, "report.json"), `${JSON.stringify(results, null, 2)}\n`)
  await contactSheet(dir, files)
  return results
}

const root = resolve(process.argv[2] ?? ".")
const names = readdirSync(root, { withFileTypes: true })
  .filter((entry) => entry.isDirectory() && existsSync(join(root, entry.name, "capture.json")))
  .map((entry) => entry.name)
  .sort()
const results = []
for (const name of names) results.push(...await analyzeScenario(root, name))
const table = [
  "| scenario | element | verdict | frames that changed | span | biggest single-frame share |",
  "| --- | --- | --- | --- | --- | --- |",
  ...results.map((r) => `| ${r.name} | ${r.element} | ${r.verdict} | ${r.changedFrames ?? "-"} | ${r.spanMs ?? "-"} ms | ${r.maxShare ?? "-"} |`)
]
writeFileSync(join(root, "summary.md"), `${table.join("\n")}\n`)
writeFileSync(join(root, "summary.json"), `${JSON.stringify(results.map(({ timeline: _timeline, ...rest }) => rest), null, 2)}\n`)
console.log(table.join("\n"))
