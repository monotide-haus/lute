// Player motion audit scenarios (packages/player-web, driven through the demo
// project with the audit host: scripts/motion-audit/player/server.ts).
//
//   const { runPlayer } = await import("/abs/scripts/motion-audit/player/scenarios.mjs")
//   await runPlayer(page, { base: "http://localhost:4333", outDir })
//
// Each scenario reloads the page, plays to a known point with real key
// presses, then records the one change under test. Stage regions are in the
// 1280x720 design resolution, which the 1280x720 viewport shows 1:1.

import { record, sleep } from "../capture.mjs"

const VIEWPORT = { width: 1280, height: 720 }

const CLIPS = {
  stage: null,
  "dialogue-box": { x: 50, y: 455, width: 1180, height: 240 },
  "dialogue-text": { x: 70, y: 540, width: 1100, height: 110 },
  "name-plate": { x: 70, y: 455, width: 210, height: 45 },
  "actor-left": { x: 150, y: 150, width: 340, height: 360 },
  "actor-right": { x: 790, y: 150, width: 340, height: 360 },
  "choice-menu": { x: 300, y: 0, width: 680, height: 470 },
  hud: { x: 300, y: 680, width: 980, height: 40 },
  centre: { x: 190, y: 60, width: 900, height: 600 }
}
const pick = (...names) => Object.fromEntries(names.map((name) => [name, CLIPS[name]]))

const reduce = (page, on) => page.emulateMediaFeatures([{ name: "prefers-reduced-motion", value: on ? "reduce" : "no-preference" }])

/** Page-side helpers. */
const view = (page) => page.evaluate(() => window.luteProbe?.view())
const stage = (page) => page.evaluate(() => window.luteProbe?.stage())
const act = (page, action) => page.evaluate((a) => window.luteProbe.act(a), action)

const until = async (page, predicate, label, timeout = 30000) => {
  const start = Date.now()
  for (;;) {
    const state = { view: await view(page), stage: await stage(page) }
    if (predicate(state)) return state
    if (Date.now() - start > timeout) throw new Error(`timed out waiting for ${label}: ${JSON.stringify(state)}`)
    await sleep(40)
  }
}

const open = async (base, page, { reduced = false } = {}) => {
  await page.setViewport(VIEWPORT)
  await reduce(page, reduced)
  await page.goto(`${base}/`, { waitUntil: "load" })
  await page.evaluate(() => localStorage.clear())
  await page.reload({ waitUntil: "load" })
  await until(page, (s) => s.view?.flow === "title", "title")
  await sleep(1200)
  await page.focus("#player")
}

/** Title -> new game -> the idle menu's first entry -> chapter one starts. */
const newGame = async (page) => {
  await page.keyboard.press("Enter")
  await until(page, (s) => s.view?.flow === "playing", "playing")
  await sleep(500)
  await page.keyboard.press("Enter")
  await until(page, (s) => s.view?.story === "typing" || s.view?.story === "shown", "first line")
}

/** Let the current line type out, then wait for the player to be idle again. */
const shown = async (page) => {
  await until(page, (s) => s.view?.story === "shown" || s.view?.story === "choice", "line shown")
  await sleep(250)
}

/** One reader step: finish the line, release it, and wait until the next line has begun. */
const next = async (page) => {
  await shown(page)
  await page.keyboard.press("Enter")
  await until(page, (s) => s.view?.story !== "shown", "the line to be released")
}

const toLine = async (page, index) => {
  for (let line = 1; line < index; line += 1) await next(page)
  await shown(page)
  await sleep(1200)
}

const toChoice = async (page) => {
  await until(page, (s) => s.view?.story === "choice" && s.stage?.choice?.visible === true && s.stage.choice.alpha >= 1, "choice menu", 60000)
  await sleep(900)
}

/** Scenario table. `setup` runs before recording; `act` is the change under test. */
export const scenarios = (base) => [
  {
    name: "new-game",
    element: "title screen out, idle menu in/out, background, actors, dialogue box, HUD (title -> chapter one)",
    clips: pick("stage", "dialogue-box", "actor-left", "actor-right", "hud"),
    settle: 3000,
    setup: (page) => open(base, page),
    act: async (page) => {
      await page.keyboard.press("Enter")
      await until(page, (s) => s.view?.flow === "playing", "playing")
      await sleep(900)
      await page.keyboard.press("Enter")
    }
  },
  {
    name: "line-next",
    element: "dialogue text: line released, next line starts (same speaker)",
    clips: pick("dialogue-text", "name-plate", "dialogue-box"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 1) },
    act: (page) => page.keyboard.press("Enter")
  },
  {
    name: "name-plate-appear",
    element: "speaker name plate: narrator (none) -> Mara",
    clips: pick("name-plate", "dialogue-text", "actor-left"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 2) },
    act: (page) => page.keyboard.press("Enter")
  },
  {
    name: "name-plate-change",
    element: "speaker name: Mara -> Elio",
    clips: pick("name-plate", "dialogue-text", "actor-left", "actor-right"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 3) },
    act: (page) => page.keyboard.press("Enter")
  },
  {
    name: "emotion-swap",
    element: "character sprite: emotion/costume change with no action (Elio -> Mara, worried -> angry)",
    clips: pick("actor-left", "name-plate"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 4) },
    act: (page) => page.keyboard.press("Enter")
  },
  {
    name: "name-plate-disappear",
    element: "speaker name plate: Mara -> narrator (none)",
    clips: pick("name-plate", "dialogue-text"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 5) },
    act: (page) => page.keyboard.press("Enter")
  },
  {
    name: "choice-open",
    element: "choice menu in (branch prompt + options + countdown)",
    clips: pick("choice-menu", "dialogue-box", "stage"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 6) },
    act: async (page) => {
      await page.keyboard.press("Enter")
      await until(page, (s) => s.view?.story === "choice" && s.stage?.choice?.visible === true, "choice menu", 60000)
    }
  },
  {
    name: "choice-close",
    element: "choice menu out (option chosen)",
    clips: pick("choice-menu", "dialogue-box", "stage"),
    settle: 1500,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 6); await page.keyboard.press("Enter"); await toChoice(page) },
    act: (page) => page.keyboard.press("1")
  },
  {
    name: "indicator-appear",
    element: "dialogue advance indicator (▼) appears when the line finished typing",
    clips: { indicator: { x: 1150, y: 640, width: 70, height: 50 } },
    settle: 400,
    setup: async (page) => { await open(base, page); await newGame(page); await until(page, (s) => s.view?.story === "typing", "typing") },
    act: async (page) => { await until(page, (s) => s.view?.story === "shown", "shown") }
  },
  {
    name: "menu-open",
    element: "pause menu modal in (Escape)",
    clips: pick("stage", "centre"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 2) },
    act: (page) => page.keyboard.press("Escape")
  },
  {
    name: "menu-close",
    element: "pause menu modal out (Escape)",
    clips: pick("stage", "centre"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 2); await page.keyboard.press("Escape"); await until(page, (s) => s.view?.overlay === "menu", "menu"); await sleep(900) },
    act: (page) => page.keyboard.press("Escape")
  },
  {
    name: "menu-to-settings",
    element: "modal replaced by another modal (menu -> settings)",
    clips: pick("stage", "centre"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 2); await page.keyboard.press("Escape"); await until(page, (s) => s.view?.overlay === "menu", "menu"); await sleep(900) },
    act: (page) => act(page, { type: "openSettings" })
  },
  {
    name: "backlog-open",
    element: "backlog modal in (PageUp)",
    clips: pick("stage", "centre"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 3) },
    act: (page) => page.keyboard.press("PageUp")
  },
  {
    name: "ui-hide",
    element: "dialogue box and HUD hide (H)",
    clips: pick("dialogue-box", "hud", "stage"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 2) },
    act: (page) => page.keyboard.press("h")
  },
  {
    name: "ui-show",
    element: "dialogue box and HUD show again (H)",
    clips: pick("dialogue-box", "hud", "stage"),
    settle: 900,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 2); await page.keyboard.press("h"); await until(page, (s) => s.view?.uiHidden, "ui hidden"); await sleep(900) },
    act: (page) => page.keyboard.press("h")
  },
  {
    name: "to-title",
    element: "menu -> Title: confirm modal, title screen in",
    clips: pick("stage"),
    settle: 2000,
    setup: async (page) => { await open(base, page); await newGame(page); await toLine(page, 2); await page.keyboard.press("Escape"); await until(page, (s) => s.view?.overlay === "menu", "menu"); await sleep(900) },
    act: (page) => act(page, { type: "toTitle" })
  },
  {
    name: "new-game-reduced",
    element: "title -> chapter one with prefers-reduced-motion",
    clips: pick("stage", "dialogue-box", "actor-left"),
    settle: 3000,
    setup: (page) => open(base, page, { reduced: true }),
    act: async (page) => {
      await page.keyboard.press("Enter")
      await until(page, (s) => s.view?.flow === "playing", "playing")
      await sleep(900)
      await page.keyboard.press("Enter")
    }
  },
  {
    name: "choice-open-reduced",
    element: "choice menu in with prefers-reduced-motion",
    clips: pick("choice-menu", "stage"),
    settle: 900,
    setup: async (page) => { await open(base, page, { reduced: true }); await newGame(page); await toLine(page, 6) },
    act: async (page) => {
      await page.keyboard.press("Enter")
      await until(page, (s) => s.view?.story === "choice" && s.stage?.choice?.visible === true, "choice menu", 60000)
    }
  },
  {
    name: "menu-open-reduced",
    element: "pause menu in with prefers-reduced-motion",
    clips: pick("stage", "centre"),
    settle: 900,
    setup: async (page) => { await open(base, page, { reduced: true }); await newGame(page); await toLine(page, 2) },
    act: (page) => page.keyboard.press("Escape")
  }
]

export const runPlayer = async (page, { base, outDir, only }) => {
  const results = []
  for (const scenario of scenarios(base)) {
    if (only !== undefined && !only.includes(scenario.name)) continue
    try {
      await scenario.setup(page)
      results.push(await record(page, { outDir, name: scenario.name, element: scenario.element, clips: scenario.clips, settle: scenario.settle, act: () => scenario.act(page) }))
    } catch (error) {
      results.push({ name: scenario.name, error: String(error).slice(0, 400) })
    }
  }
  return results
}
