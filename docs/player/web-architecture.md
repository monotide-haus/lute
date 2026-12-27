# `@lute-lang/player-web` — architecture

Normative behaviour: `docs/proposals/scenario-dsl/0.40.0.md` §7, as amended by
`docs/proposals/scenario-dsl/0.41.0.md` §8. It implements the core's ports
(`@lute-lang/player` `ports/`) with PixiJS 8 (WebGL) and `@pixi/sound`, and
provides the screens, input and `mount`.

```text
mount ─► WebPlayer layer ─┬─ PixiApp (scoped Application, layers, letterbox, ticker)
                          ├─ World (entities + behaviours, systems run by the ticker)
                          ├─ PixiPresenter (implements Presenter; cue → entity ops)
                          ├─ PixiAudio (implements AudioPort; channels, fades)
                          ├─ PixiAssets (implements AssetLoader; manifest from bindings, refcounts)
                          ├─ Ui (screens: title, game HUD, backlog, save/load, settings, confirm, loading, halted)
                          └─ Input (devices → PlayerAction stream)
```

## Game patterns

- **Entity–behaviour (component) model.** A `World` holds entities (`Background`,
  `Actor`, `Cg`, `Video`, `DialogueWindow`, `ChoiceMenu`, `Camera`, `Overlay`),
  each a Pixi `Container` plus a list of behaviours. A **behaviour** is a small
  object `{ update(dt): "running" | "done"; finish(): void }` (tween, fade,
  crossfade, shake, hop, slide, wipe, typewriter, countdown, pulse). The
  ticker system steps all behaviours each frame; finished ones are removed and
  returned to a pool. Each behaviour has a `Deferred` the presenter awaits, so a
  cue's `Effect` completes exactly when its behaviours finish; `finish()` snaps
  to the end state (skip, `complete`).
- **Command pattern** (from the core): cues reach the presenter as data; the
  presenter maps each to entity operations (`EntityOps`), which attach
  behaviours.
- **State pattern for screens**: the core machine decides which screen is
  shown; `Ui` renders `ScreenModel`s and turns widget interactions into
  `PlayerAction`s — it holds no game state.
- **Object pools** for behaviours, tweens and text glyph runs: no allocation
  per frame in steady state.
- **Input mapping table** (device event → action), configurable.

## Module contracts (`src/`)

```ts
// app/
interface PixiApp {
  readonly app: Application                      // initialized with preference "webgl"
  readonly layers: Layers                        // bottom→top: stage(background, camera(actors), cg, video), effects, dialogue, choice, overlay, transition
  readonly design: { width: number; height: number }   // bindings.canvas
  readonly frames: Stream<number>                // dt seconds per tick
}
const PixiApp: Context.Service<PixiApp>          // Layer.scoped: init on acquire, destroy on release

// ecs/
interface Behaviour { update(dt: number): "running" | "done"; finish(): void; readonly done: Deferred<void> }
interface World {
  readonly attach: (target: Container, behaviour: Behaviour) => Effect<void>     // completes when done
  readonly finishAll: (target?: Container) => Effect<void>
  readonly step: (dt: number) => void            // called by the ticker system; pure w.r.t. Effect
}
// behaviours: Tween<T>(props, to, duration, easing), Fade, Crossfade(textures), Shake, Hop, Slide, Wipe(mask, dir),
//             Typewriter(text run), Countdown(bar), Pulse; easing functions (linear, quad, cubic in/out, back out)

// effects/
type EffectName = "fade" | "dissolve" | "wipeLeft" | "wipeRight" | "wipeUp" | "wipeDown" | "slideLeft" | "slideRight"
  | "cut" | "fadeIn" | "fadeOut" | "slideIn" | "slideOut" | "hop" | "shake" | "none" | "zoom" | "pan" | "flash" | "blur" | "tint"
// `custom` (a project vfx, 0.41.0 §7.7) is not a catalogue effect: the presenter handles it first.
interface EffectCatalogue {
  /** Behaviours for an effect on a target, with params from bindings and the cue's duration. */
  readonly build: (name: EffectName, target: Container, params: EffectParams, duration: number) => ReadonlyArray<Behaviour>
  /** Hide/show halves of a hiding effect (fade, dissolve, fadeOut, wipe*, slideLeft/Right, slideOut); undefined otherwise. */
  readonly hidingTransition: (name: EffectName, target: Container, params: EffectParams) => { hide(seconds): Behaviour; show(seconds): Behaviour } | undefined
}

// presenter/
interface EntityOps {                            // the vocabulary cues map to
  setBackground(bg: StageBg, transition: EffectSpec): Effect<void>
  upsertActor(actor: StageActor, action: EffectSpec | undefined): Effect<void>
  removeActor(character: string, action: EffectSpec | undefined): Effect<void>
  showCg(cg: StageCg | null, transition: EffectSpec): Effect<void>
  showVideo(video: StageVideo | null, wait: boolean): Effect<void>
  camera(op: CameraOp): Effect<void>             // framing/focus with a move or a transition; see "Camera transitions"
  vfx(op: VfxOp): Effect<void>
  restore(stage: Stage): Effect<void>            // rebuild everything at once; the camera rests (alpha 1, no mask, default framing)
}
class PixiPresenter implements Presenter          // uses EntityOps, DialogueWindow, ChoiceMenu, Ui; capture() via renderer.extract
// A StageCue.Vfx with effect.effect === "custom" plays nothing; the presenter logs effect.name once per name
// through PresenterOptions.debug (default console.debug).

// text/
interface DialogueWindow {
  show(line: LineView, settings: TextSettings, mode: PlayMode): Effect<void>   // typewriter over segments (styles, rate, pause), name plate
                                                                               // shows line.speakerName (index cast name); colour keyed by line.speaker
  reveal: Effect<void>; clear: Effect<void>; setOpacity(alpha: number): void; setHidden(hidden: boolean): void
  setUiHidden(hidden: boolean): void           // while hidden, lines come and go (and settle) without bringing the window back
}
interface ChoiceMenu { show(menu: MenuAwait, remaining: Stream<number>): Effect<string>; hide: Effect<void>; handleKey(key: string): boolean }

// audio/
class PixiAudio implements AudioPort             // channels music (crossfade), sfx, voice; fades as Effects; unlock on first gesture
                                                 // music: restart plays from the start; without it the file already
                                                 // playing only changes volume (fading over `fade`); a music play or
                                                 // stop supersedes every earlier music play still waiting (for unlock,
                                                 // its file or the backend), so while locked only the latest survives
                                                 // close (unmount): stops this player's sounds at once, never another's

// assets/
class PixiAssets implements AssetLoader          // keys = binding paths; Pixi Assets manifest/bundles; refcounted ensure/release; progress stream

// ui/
interface Ui {                                    // renders ScreenModel; emits PlayerAction
  readonly show: (screen: ScreenModel) => Effect<void>
  readonly hide: Effect<void>
  readonly actions: Stream<PlayerAction>
  readonly hasFullScreen: boolean               // a full screen (not a modal) is up: the dialogue window stays away
}
// screens: Title (heading = bound ui.title.text, none when unbound; backdrop/music only when ui.title.background/music are bound),
//          Backlog (scroll, voice replay), SaveLoad (slot grid, thumbnails, confirm overwrite/delete),
//          Settings (sliders/toggles, locale), Confirm, Loading (progress), Halted (message, back to title), Hud (quick menu buttons)
// widgets: Button, Slider, Toggle, ScrollList, Panel — keyboard focus ring + pointer
// Pointer: PixiJS hit testing is the only path for clicks. A canvas object that takes a press
// (widget, modal, choice menu) marks the native event prevented; `Input` leaves such events.
// Widgets take the primary button; a modal and the choice menu take every button.
// Keys and pad input have one route (`Input`): an open screen, else an open choice for the
// keys it uses, else the story's action map.

// input/
interface InputMap { readonly keyboard: Record<string, PlayerAction>; readonly pointer: …; readonly gamepad: … }
const Input: Layer<Stream<PlayerAction>>          // keyboard/pointer/touch (tap, long press, swipe)/gamepad (polled once a frame)

// mount.ts
LuteWeb.mount(element, options): Effect<WebPlayerHandle, MountError, Scope>   // WebPlayerHandle = LutePlayerHandle (send, restore, session, program)

// mountPlayer.ts
mountPlayer(element, options): Promise<{ act, view, unmount }>              // the only Promise API; options.host is the core's PlayerHost
```

## Camera transitions

Spec 0.47.1 §4. The `camera` layer (the actors) rests at alpha 1 with no
mask. A `::camera` cue supersedes a running move or transition of an earlier
one. With a `move` it then rests the layer, applies the framing and plays the
move (a move takes precedence over a transition); when the move ends the layer
rests again, also when the cue was interrupted before that. A cue with a
`transition`:

- **Hiding effect** (`fade`, `dissolve`, `fadeOut`, `wipeLeft`/`Right`/`Up`/`Down`,
  `slideLeft`, `slideRight`, `slideOut`): the effect hides the layer over the
  first half of the duration (the layer stays hidden once that half ended),
  the framing and focus are applied, and the layer is shown again over the
  second half: alpha back to 1, a wipe reveal in the same direction, or a
  slide back into place (`slideLeft`/`slideOut` leave to the left and come
  back from the right, `slideRight` the other way). A wipe sweeps the design
  stage (its mask lives in the camera layer's parent space), not the actors'
  span.
- **Any other effect**: the framing is applied, then the effect plays.

Whatever the effect, the cue ends with alpha 1, no mask and the new
framing's scale and position. `cut`, `none`, a zero duration and an instant
cue (skip) apply the framing at once. The transition runs on a fiber of the
camera's own, forked in the player's scope (`PresenterOptions.scope`; unmount
interrupts it), and the cue joins it: a cue the scheduler does not wait for is
interrupted when its batch ends (e.g. right before a choice), and a started
transition still plays out. Its behaviours run under their own world key. A
later camera cue (a transition or a move) supersedes it: its behaviours are
cancelled and it does no more. Skip supersedes it only when skip starts while
the cue still runs (the scheduler then stages the cue instantly); a transition
whose cue already ended finishes at normal speed until the next camera cue.
`restore` (load, rollback) supersedes it too, cancels every running camera
behaviour, sets alpha 1 and no mask, then applies the default framing, so a
load during a transition never leaves the actors hidden.

## Motion defaults

Nothing the player draws appears or disappears in a single frame: every enter
has an exit, the exit is shorter than the enter, and a thing that moves
animates its move. `src/motion.ts` holds every default duration (seconds) and
`src/engine/presence.ts` the helpers (`appear`, `vanish`, `delayed`, `ending`)
that play them on the world; nothing else carries a duration.

These are **defaults for what the player changes with no author action**. An
authored action decides for itself and never reads them: `fadeIn`, `slideOut`
and the rest of the catalogue, a `transition=`, a camera `move`, an explicit
`duration=`, and `cut`/`none` (which stay instant). Skip mode and `restore`
(load, rollback) change nothing slowly except that a restore dips the scene
under a black curtain (it covers the scene layers, not the UI) and lifts it.

| Change | Default |
| --- | --- |
| Dialogue window shown / hidden (screens, Hide) | fades and slides up 16 px in 0.28 s / out in 0.16 s |
| Speaker name plate in / out; the name replaced | plate fades in / out as a copy; the old name fades under the new one (0.2 s / 0.12 s) |
| Line replaced by the next | the old text stays and fades (0.12 s) while the next types over it |
| Advance indicator (▼) | fades in 0.2 s when the line is whole, out 0.12 s when the next begins |
| Choice menu in / out | fades and slides 16 px, 0.28 s / 0.16 s; it stops taking answers when it starts leaving |
| Actor with no `action=` enters / leaves | fades in 0.4 s / out 0.24 s |
| Actor emotion or costume swapped, or moved to another anchor | cross-fade 0.2 s / 0.12 s; a moved sprite walks to its anchor over 0.4 s |
| Background or CG with no transition | cross-fades (or fades in) 0.4 s; a CG hidden fades out 0.24 s |
| Video | fades in 0.4 s, out 0.24 s |
| Camera framing with no move, transition or duration | glides to the framing over 0.4 s |
| Screens and modals (title, menu, backlog, save/load, settings, confirm, ended…) | fade 0.28 s in / 0.16 s out; a modal opened over a modal keeps the dim and swaps only its panel |
| HUD bar | fades 0.28 s / 0.16 s |
| Focus ring | glides to the focused widget (0.28 s) and fades in when it first appears |

An authored `fadeIn` on a new actor now starts from alpha 0 (the actor used to
be opaque already, so the action did nothing).

**Reduced motion** (`prefers-reduced-motion: reduce`, read at each change):
nothing slides, scales or travels. Every change above is a fade, enters last
0.12 s and exits 0.08 s, a moved sprite fades in at its new anchor, the camera
default becomes a fade through black, and the focus ring fades in at the new
widget. Authored actions are untouched.

A leaving thing is a copy: the line text, the name plate, a swapped sprite
and a hidden video fade as `…Ghost` containers that fade where they stood,
while the state they left is already final (a test or a host that reads the
window sees the new line and speaker, not the fading ones).

## Testing

- Unit (no WebGL): easing, tween math, each behaviour's update/finish, pools,
  effect catalogue param decoding and behaviour lists, input mapping, asset
  manifest building/refcounts, text segmentation (graphemes, styles, pauses).
- Browser (Vitest browser mode, Playwright Chromium, WebGL via SwiftShader
  if needed): PixiApp init/destroy; presenter cue → scene graph assertions;
  restore(stage) equals the stage reached by cues; dialogue typewriter and
  reveal; choice menu click and countdown; screens render and emit actions;
  audio channel state (with a silent fake AudioContext if needed); screenshot
  of a fixed frame with tolerance.

## Package checks

`@lute-lang/player-web` uses `bun run typecheck` as its package typecheck; it
runs `bun check`. `bun run build` remains the declaration-emitting
`scripts/build.ts`/`tsc` path. CI uses the Bun version in the root `package.json` (`packageManager`).
