import type { PlayerAction } from "@lute-lang/player";

/** Logical gamepad buttons and the left stick used by the visual-novel input layer. */
export interface GamepadState {
  readonly a: boolean;
  readonly b: boolean;
  readonly y: boolean;
  readonly rb: boolean;
  readonly lb: boolean;
  readonly start: boolean;
  readonly up: boolean;
  readonly down: boolean;
  readonly left: boolean;
  readonly right: boolean;
  /** Left stick, −1 to 1: right and down are positive. */
  readonly stickX: number;
  readonly stickY: number;
}

/** The arrow key a D-pad button or a push of the left stick stands for. */
export type PadKey = "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight";

/** The player actions a gamepad has a button for. */
type PadAction = Extract<
  PlayerAction,
  { readonly type: "advance" | "openMenu" | "openBacklog" | "rollback" | "skipHold" }
>;

/** What a gamepad reading gives: a player action, or a direction to move in. */
export type PadInput = PadAction | { readonly type: "key"; readonly key: PadKey };

/** Read the standard mapping indices into the portable gamepad state. */
export function readGamepadState(gamepad: Gamepad): GamepadState {
  return {
    a: gamepad.buttons[0]?.pressed ?? false,
    b: gamepad.buttons[1]?.pressed ?? false,
    y: gamepad.buttons[3]?.pressed ?? false,
    rb: gamepad.buttons[5]?.pressed ?? false,
    lb: gamepad.buttons[4]?.pressed ?? false,
    start: gamepad.buttons[9]?.pressed ?? false,
    up: gamepad.buttons[12]?.pressed ?? false,
    down: gamepad.buttons[13]?.pressed ?? false,
    left: gamepad.buttons[14]?.pressed ?? false,
    right: gamepad.buttons[15]?.pressed ?? false,
    stickX: gamepad.axes[0] ?? 0,
    stickY: gamepad.axes[1] ?? 0,
  };
}

/** How far the stick goes for one step, and how close to rest it comes before the next. */
const stickPush = 0.5;
const stickRest = 0.3;

const none: ReadonlyArray<PadAction> = [];

/**
 * Poll the first connected gamepad with the standard mapping (other layouts put
 * other buttons at these indices) and return edge-triggered input.
 */
export function pollGamepad(
  detector: GamepadEdgeDetector,
  gamepads: readonly (Gamepad | null)[],
): ReadonlyArray<PadInput> {
  const gamepad = gamepads.find(
    (candidate) => candidate?.connected === true && candidate.mapping === "standard",
  );
  if (!gamepad) return detector.reset();
  // Another pad took the place of the one read last: what that one held is released.
  const released = gamepad.index === detector.device ? none : detector.reset();
  detector.device = gamepad.index;
  const inputs = detector.poll(readGamepadState(gamepad));
  return released.length === 0 ? inputs : [...released, ...inputs];
}

/** Emits input only on button press and stick push edges, while allowing RB hold state. */
export class GamepadEdgeDetector {
  /** The index of the gamepad being read, while one is. */
  device: number | undefined;
  private previous: GamepadState | undefined;
  private holdingSkip = false;
  private stickPushed = false;

  /** Poll a state and return newly pressed input. */
  poll(current: GamepadState): ReadonlyArray<PadInput> {
    // The first reading is the baseline: a button already down was not pressed here.
    const baseline = this.previous === undefined;
    const previous = this.previous ?? current;
    this.previous = current;
    const inputs: PadInput[] = [];
    // Directions come first: a move and an A in one reading take the option moved to.
    if (current.up && !previous.up) inputs.push({ type: "key", key: "ArrowUp" });
    if (current.down && !previous.down) inputs.push({ type: "key", key: "ArrowDown" });
    if (current.left && !previous.left) inputs.push({ type: "key", key: "ArrowLeft" });
    if (current.right && !previous.right) inputs.push({ type: "key", key: "ArrowRight" });
    // One step per push: the stick comes back to rest before it steps again.
    const x = Math.abs(current.stickX);
    const y = Math.abs(current.stickY);
    if (Math.max(x, y) < stickRest) this.stickPushed = false;
    else if (!this.stickPushed && Math.max(x, y) >= stickPush) {
      this.stickPushed = true;
      const key: PadKey =
        x > y
          ? current.stickX > 0
            ? "ArrowRight"
            : "ArrowLeft"
          : current.stickY > 0
            ? "ArrowDown"
            : "ArrowUp";
      if (!baseline) inputs.push({ type: "key", key });
    }
    if (current.a && !previous.a) inputs.push({ type: "advance" });
    if (current.b && !previous.b) inputs.push({ type: "openMenu" });
    if (current.y && !previous.y) inputs.push({ type: "openBacklog" });
    if (current.lb && !previous.lb) inputs.push({ type: "rollback" });
    if (current.start && !previous.start) inputs.push({ type: "openMenu" });
    if (current.rb && !previous.rb) {
      this.holdingSkip = true;
      inputs.push({ type: "skipHold", held: true });
    } else if (!current.rb) inputs.push(...this.release());
    return inputs;
  }

  /** End the skip a held RB started, if one did. */
  release(): ReadonlyArray<PadAction> {
    if (!this.holdingSkip) return none;
    this.holdingSkip = false;
    return [{ type: "skipHold", held: false }];
  }

  /** Forget the device after a disconnect; returns the release a held RB owes. */
  reset(): ReadonlyArray<PadAction> {
    this.device = undefined;
    this.previous = undefined;
    this.stickPushed = false;
    return this.release();
  }
}
