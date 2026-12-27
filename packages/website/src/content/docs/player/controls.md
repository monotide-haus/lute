---
title: Player controls
description: Default keyboard, mouse, touch, and gamepad mappings plus auto, skip, backlog, and save controls.
---

`@lute-lang/player-web` maps device events to the core's device-independent `PlayerAction` values. Supply a custom `InputMap` to the input layer when a game needs another mapping. UI widgets consume keyboard events while a menu is open.

## Default keyboard map

| Key | Action |
| --- | --- |
| `Enter`, `Space` | Advance; while typing, reveal the line; while shown, release it |
| `A` | Toggle auto mode |
| `S` | Toggle skip mode |
| `Control` (hold) | Hold skip; release to return to normal |
| `Escape` | Open menu |
| `PageUp`, mouse-wheel up | Open backlog |
| `F5` / `F9` | Quick save / quick load |
| `H` | Hide or show UI |
| `Backspace` | Roll back one input point |
| `1`–`9` | Choose option id `1`–`9` when offered |

Key matching includes both lower- and upper-case `A`, `S`, and `H`. A host can replace this table with `InputMap.keyboard` entries or modifier-aware `KeyBinding` values.

On a screen the arrow keys and `Tab` move the focus and `Enter` or `Space` presses the focused control. On a slider, `Left` and `Right` (`Home`, `End`) change the value; `Up` and `Down` move on. At a choice, `Up` and `Down` move between the open options and `Enter` takes the focused one. While a screen is open over a choice, keys go to the screen only. The player reads keys while its element has the focus.

## Mouse and touch

- Primary click or tap advances. It reveals a typing line first, then releases a shown line.
- A downward swipe opens the backlog. Wheel-up does the same.
- A long primary press (500 ms) opens the menu.
- Middle click hides the UI; right click opens the menu. The browser context menu is suppressed.
- Touch uses the same pointer events: tap, long press, and vertical swipe. Pointer cancellation cancels a long press.
- A click or tap on a button, a setting or a choice option goes to it alone: it does not advance, open the menu, or count as a long press or swipe. A click anywhere else on the stage advances.

## Gamepad

The mounted player reads the first connected standard-mapped gamepad once a frame and emits edge-triggered actions:

| Button | Action |
| --- | --- |
| A (0) | Advance; at a choice, take the focused option |
| B (1) | Open menu |
| Y (3) | Open backlog |
| LB (4) | Rollback |
| RB (5, hold) | Hold skip |
| Start (9) | Open menu |
| D-pad (12–15), left stick | At a choice, move between the options |

A button already down when the player first reads a gamepad does nothing, and holding a button does not repeatedly advance. A held RB stops skipping when the gamepad disconnects or the window loses focus. A disconnected gamepad resets edge detection.

The left stick moves one step per push: push it past halfway, and let it come back near the centre before the next step. Outside a choice and a screen, the D-pad and the stick do nothing.

While a screen is open the pad follows the keyboard: the D-pad and the left stick are the arrow keys (they move the focus, change a focused slider with left and right, and scroll the backlog with up and down), A activates the focused control (as `Enter`), B and Start close a modal (as `Escape`), and Y scrolls the backlog up a page (as `PageUp`). LB and RB do nothing there.

## Modes

Auto mode waits until voice ends (when present), then waits `settings.autoDelay` seconds before releasing a shown line. Any input or overlay cancels the pending auto action. Skip mode can be `read` (the default: stop on unread lines) or `all`. Both modes still stop at choices, bridges, and idle; skip snaps visual effects to their end state. Toggling skip during a batch takes effect at the next cue.

The machine's line progression is deliberately two-step: advance while typing emits `line.reveal`; advance after the line is fully shown emits `line.release`. This keeps input behavior deterministic across renderers. A presenter that takes the confirm itself can declare `confirmsLines: true` (an advance while typing is kept as the release once the line is shown), or the host can choose `linePacing: "presenter"`, where the presenter's `showLine` completion releases the line and advance and auto timers leave lines alone.

## Backlog and read history

Opening backlog pauses overlays and auto/countdown activity. A backlog entry contains `lineId`, the original `voiceKey`, speaker name, text, and `hasVoice`; replay resolves the voice file by that `voiceKey` (never by `lineId`) without changing runtime state. Close the backlog with the UI's close action, then input resumes.

## Saves and quick saves

`F5` sends `quickSave`; `F9` sends `quickLoad`. The save screen offers the numbered slots 1 to 24, six a page, with overwrite and delete confirmation. The load screen lists the existing saves, the quick and auto saves included, six a page. Both screens name a save that cannot be read, and the load screen offers no Load for it; when the list of saves itself cannot be read, the screen says so instead of showing empty slots. A save, delete or load that fails shows a short notice and the story goes on (see [When a save fails](/player/custom-hosts/#when-a-save-fails)). See [Custom hosts](/player/custom-hosts/#saves-and-profile-data) for the save format, project fingerprint, snapshot stage, and incompatibility behavior. `mountPlayer` persists browser saves under `storageKey` in local storage.

## Action names for custom UIs

The core accepts `advance`, `toggleAuto`, `toggleSkip`, `skipHold`, `rollback`, `openBacklog`, `openMenu`, `openSave`, `openLoad`, `openSettings`, `quickSave`, `quickLoad`, `hideUI`, `choose`, `close`, `newGame`, `continue`, `toTitle`, `saveSlot`, `loadSlot`, `deleteSlot`, `confirm`, `pickIdle`, `replayVoice`, `setSettings`, and `send` (a runtime input at idle or the ending; a refusal is logged and changes nothing). A custom renderer can emit these directly without using browser input listeners.
