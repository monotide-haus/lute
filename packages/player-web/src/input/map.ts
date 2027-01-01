import { Duration, Effect, Queue, Stream } from "effect";
import type { FederatedPointerEvent } from "pixi.js";
import type { PlayerAction } from "@lute-lang/player";
import { GamepadEdgeDetector, pollGamepad, type PadInput } from "./gamepad.js";

/** A keyboard binding with optional modifier requirements. */
export interface KeyBinding {
  readonly action: PlayerAction;
  readonly ctrl?: boolean;
  readonly shift?: boolean;
  readonly alt?: boolean;
}

/** Device mapping table used by Input.layer. */
export interface InputMap {
  readonly keyboard: Readonly<Record<string, PlayerAction | KeyBinding>>;
  readonly pointer: Readonly<Record<string, PlayerAction>>;
}

/** Default keyboard, pointer and gesture table for visual-novel controls. */
export const defaultInputMap: InputMap = {
  keyboard: {
    Enter: { type: "advance" },
    " ": { type: "advance" },
    a: { type: "toggleAuto" },
    A: { type: "toggleAuto" },
    s: { type: "toggleSkip" },
    S: { type: "toggleSkip" },
    Escape: { type: "openMenu" },
    PageUp: { type: "openBacklog" },
    F5: { type: "quickSave" },
    F9: { type: "quickLoad" },
    h: { type: "hideUI" },
    H: { type: "hideUI" },
    Backspace: { type: "rollback" },
    // Digits are not mapped: the choice menu owns them (it knows which
    // option each number names).
  },
  pointer: {
    click: { type: "advance" },
    contextmenu: { type: "openMenu" },
    middle: { type: "hideUI" },
  },
};

/** Resolve a keyboard event through a mapping table. */
export function resolveKeyboardAction(
  event: KeyboardEvent,
  map: InputMap = defaultInputMap,
): PlayerAction | undefined {
  if (event.key === "Control") return undefined;
  const binding = map.keyboard[event.key];
  if (binding === undefined) return undefined;
  if (isKeyBinding(binding)) {
    if (binding.ctrl !== undefined && binding.ctrl !== event.ctrlKey) return undefined;
    if (binding.shift !== undefined && binding.shift !== event.shiftKey) return undefined;
    if (binding.alt !== undefined && binding.alt !== event.altKey) return undefined;
    return binding.action;
  }
  return binding;
}

/** The key a pad button stands for while a screen has the focus; other buttons do nothing there. */
const screenKeys: Partial<Record<PlayerAction["type"], string>> = {
  advance: "Enter",
  openMenu: "Escape",
  openBacklog: "PageUp",
};

/**
 * Take a canvas pointer event for what it landed on. The native event is marked
 * prevented, and the input layer leaves it: no advance, menu, long press or swipe.
 */
export function takePointer(event: FederatedPointerEvent): void {
  event.stopPropagation();
  if ("preventDefault" in event.nativeEvent) event.nativeEvent.preventDefault();
}

const longPressThreshold = Duration.millis(500);

/** Recognizes a pointer hold without allocating per move event. */
export class LongPressRecognizer {
  private started = -1;
  private emitted = false;
  /** Start a pointer gesture at timestamp milliseconds. */
  start(at: number): void {
    this.started = at;
    this.emitted = false;
  }
  /** End the gesture and return true when it was a long press. */
  end(at: number, threshold: Duration.Duration = longPressThreshold): boolean {
    const result =
      this.started >= 0 && at - this.started >= Duration.toMillis(threshold) && !this.emitted;
    this.started = -1;
    this.emitted = result;
    return result;
  }
  /** Check a held gesture and emit at most once. */
  check(at: number, threshold: Duration.Duration = longPressThreshold): boolean {
    if (this.started < 0 || this.emitted || at < this.started + Duration.toMillis(threshold))
      return false;
    this.emitted = true;
    return true;
  }
  /** Cancel an active gesture. */
  cancel(): void {
    this.started = -1;
    this.emitted = false;
  }
}

/** Recognizes a vertical swipe from pointer coordinates. */
export class SwipeRecognizer {
  private startY = 0;
  private active = false;
  /** Begin tracking a pointer. */
  start(y: number): void {
    this.startY = y;
    this.active = true;
  }
  /** End tracking and return swipe direction when threshold is crossed. */
  end(y: number, threshold = 48): "up" | "down" | undefined {
    if (!this.active) return undefined;
    this.active = false;
    const delta = y - this.startY;
    if (Math.abs(delta) < threshold) return undefined;
    return delta < 0 ? "up" : "down";
  }
}

/**
 * Attach DOM input listeners, poll the gamepad once a frame, and expose their
 * actions as a scoped stream. Keys and pad input have one route: while
 * `uiConsumes` a screen has the focus and `uiKey` gets them; otherwise an open
 * choice takes through `choiceKey` those it uses (and the pad's A), and the
 * rest are the story's.
 */
export function layer(
  element: HTMLElement,
  map: InputMap = defaultInputMap,
  uiConsumes?: () => boolean,
  uiKey?: (key: string) => boolean,
  choiceKey?: (key: string) => boolean,
): Stream.Stream<PlayerAction> {
  let emit: (action: PlayerAction) => void = () => {};
  return Stream.callback<PlayerAction>((queue) =>
    Effect.acquireRelease(
      Effect.sync(() => {
        emit = (action) => {
          Queue.offerUnsafe(queue, action);
        };
        const longPress = new LongPressRecognizer();
        const swipe = new SwipeRecognizer();
        let controlHeld = false;
        // A primary press the stage got and has not released: only that one is a
        // click, a long press or a swipe.
        let pressed = false;
        const down = (event: PointerEvent): void => {
          pressed = event.button === 0 && !event.defaultPrevented && uiConsumes?.() !== true;
          if (!pressed) {
            longPress.cancel();
            return;
          }
          longPress.start(event.timeStamp);
          swipe.start(event.clientY);
          // The timer's own due time, computed as `check` computes it: a timer an
          // earlier press left behind is due too early for this one.
          const hold = Duration.toMillis(longPressThreshold);
          const due = event.timeStamp + hold;
          window.setTimeout(() => {
            if (longPress.check(due)) emit({ type: "openMenu" });
          }, hold);
        };
        const up = (event: PointerEvent): void => {
          if (event.button !== 0) return;
          const click = pressed && !event.defaultPrevented && uiConsumes?.() !== true;
          pressed = false;
          if (!click) {
            longPress.cancel();
            return;
          }
          const long = longPress.end(event.timeStamp);
          if (long) emit({ type: "openMenu" });
          else if (swipe.end(event.clientY) === "down") emit({ type: "openBacklog" });
          else emit(map.pointer.click ?? { type: "advance" });
        };
        const key = (event: KeyboardEvent): void => {
          if (event.defaultPrevented) return;
          if (uiConsumes?.() === true) {
            event.preventDefault();
            uiKey?.(event.key);
            return;
          }
          if (choiceKey?.(event.key) === true) {
            event.preventDefault();
            return;
          }
          if (event.key === "Control" && !controlHeld) {
            controlHeld = true;
            emit({ type: "skipHold", held: true });
          }
          const action = resolveKeyboardAction(event, map);
          if (action !== undefined) {
            event.preventDefault();
            emit(action);
          }
        };
        const keyup = (event: KeyboardEvent): void => {
          if (event.key === "Control" && controlHeld) {
            controlHeld = false;
            emit({ type: "skipHold", held: false });
          }
        };
        const wheel = (event: WheelEvent): void => {
          if (event.deltaY < 0) {
            event.preventDefault();
            emit({ type: "openBacklog" });
          }
          if (event.defaultPrevented) return;
        };
        const pointer = (event: PointerEvent): void => {
          if (event.defaultPrevented) return;
          if (event.button === 1) {
            event.preventDefault();
            emit(map.pointer.middle ?? { type: "hideUI" });
          }
          if (event.button === 2) {
            event.preventDefault();
            emit(map.pointer.contextmenu ?? { type: "openMenu" });
          }
        };
        const cancel = (): void => {
          pressed = false;
          longPress.cancel();
        };
        const context = (event: MouseEvent): void => event.preventDefault();
        const pad = new GamepadEdgeDetector();
        const padInput = (input: PadInput): void => {
          // A release always gets through, as the Control keyup does.
          if (input.type === "skipHold" && !input.held) {
            emit(input);
            return;
          }
          if (uiConsumes?.() === true) {
            // The screen takes the press, so no release is owed for it.
            if (input.type === "skipHold") pad.release();
            const screenKey = input.type === "key" ? input.key : screenKeys[input.type];
            if (screenKey !== undefined) uiKey?.(screenKey);
            return;
          }
          switch (input.type) {
            case "key":
              choiceKey?.(input.key);
              return;
            case "advance":
              if (choiceKey?.("Enter") !== true) emit(input);
              return;
            case "openMenu":
            case "openBacklog":
            case "rollback":
            case "skipHold":
              emit(input);
              return;
            default:
              input satisfies never;
          }
        };
        let frame: number | undefined;
        const poll = (): void => {
          let gamepads: readonly (Gamepad | null)[];
          try {
            gamepads = navigator.getGamepads();
            // failure-policy: the permissions policy denies the pad (an embedded frame), and
            // asking again cannot help.
          } catch {
            return;
          }
          frame = window.requestAnimationFrame(poll);
          pollGamepad(pad, gamepads).forEach(padInput);
        };
        // Not every browser has the Gamepad API.
        if (typeof navigator.getGamepads === "function") frame = window.requestAnimationFrame(poll);
        const blur = (): void => pad.release().forEach(emit);
        const stopPad = (): void => {
          if (frame !== undefined) window.cancelAnimationFrame(frame);
          window.removeEventListener("blur", blur);
        };
        window.addEventListener("blur", blur);
        element.addEventListener("keydown", key);
        element.addEventListener("keyup", keyup);
        element.addEventListener("pointerdown", down);
        element.addEventListener("pointerup", up);
        element.addEventListener("pointercancel", cancel);
        element.addEventListener("pointerup", pointer);
        element.addEventListener("wheel", wheel, { passive: false });
        element.addEventListener("contextmenu", context);
        return { key, keyup, down, up, pointer, wheel, cancel, context, longPress, stopPad };
      }),
      (registered) =>
        Effect.sync(() => {
          element.removeEventListener("keydown", registered.key);
          element.removeEventListener("keyup", registered.keyup);
          element.removeEventListener("pointerdown", registered.down);
          element.removeEventListener("pointerup", registered.up);
          element.removeEventListener("pointercancel", registered.cancel);
          element.removeEventListener("pointerup", registered.pointer);
          element.removeEventListener("wheel", registered.wheel);
          element.removeEventListener("contextmenu", registered.context);
          registered.longPress.cancel();
          registered.stopPad();
          emit = () => {};
        }),
    ),
  );
}

function isKeyBinding(value: PlayerAction | KeyBinding): value is KeyBinding {
  return "action" in value;
}
