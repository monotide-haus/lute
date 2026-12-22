import type { PlayerAction } from "@lute-lang/player";

/** Logical gamepad buttons used by the visual-novel input layer. */
export interface GamepadState {
  readonly a: boolean;
  readonly b: boolean;
  readonly y: boolean;
  readonly rb: boolean;
  readonly lb: boolean;
  readonly start: boolean;
}

/** Read the standard mapping indices into the portable gamepad state. */
export function readGamepadState(gamepad: Gamepad): GamepadState {
  return {
    a: gamepad.buttons[0]?.pressed ?? false,
    b: gamepad.buttons[1]?.pressed ?? false,
    y: gamepad.buttons[3]?.pressed ?? false,
    rb: gamepad.buttons[5]?.pressed ?? false,
    lb: gamepad.buttons[4]?.pressed ?? false,
    start: gamepad.buttons[9]?.pressed ?? false,
  };
}

const none: ReadonlyArray<PlayerAction> = [];

/**
 * Poll the first connected gamepad with the standard mapping (other layouts put
 * other buttons at these indices) and return edge-triggered actions.
 */
export function pollGamepad(
  detector: GamepadEdgeDetector,
  gamepads: readonly (Gamepad | null)[],
): ReadonlyArray<PlayerAction> {
  const gamepad = gamepads.find(
    (candidate) => candidate?.connected === true && candidate.mapping === "standard",
  );
  if (!gamepad) return detector.reset();
  // Another pad took the place of the one read last: what that one held is released.
  const released = gamepad.index === detector.device ? none : detector.reset();
  detector.device = gamepad.index;
  const actions = detector.poll(readGamepadState(gamepad));
  return released.length === 0 ? actions : [...released, ...actions];
}

/** Emits actions only on button press edges, while allowing RB hold state. */
export class GamepadEdgeDetector {
  /** The index of the gamepad being read, while one is. */
  device: number | undefined;
  private previous: GamepadState | undefined;
  private holdingSkip = false;

  /** Poll a state and return newly pressed actions. */
  poll(current: GamepadState): ReadonlyArray<PlayerAction> {
    // The first reading is the baseline: a button already down was not pressed here.
    const previous = this.previous ?? current;
    this.previous = current;
    const actions: PlayerAction[] = [];
    if (current.a && !previous.a) actions.push({ type: "advance" });
    if (current.b && !previous.b) actions.push({ type: "openMenu" });
    if (current.y && !previous.y) actions.push({ type: "openBacklog" });
    if (current.lb && !previous.lb) actions.push({ type: "rollback" });
    if (current.start && !previous.start) actions.push({ type: "openMenu" });
    if (current.rb && !previous.rb) {
      this.holdingSkip = true;
      actions.push({ type: "skipHold", held: true });
    } else if (!current.rb) actions.push(...this.release());
    return actions;
  }

  /** End the skip a held RB started, if one did. */
  release(): ReadonlyArray<PlayerAction> {
    if (!this.holdingSkip) return none;
    this.holdingSkip = false;
    return [{ type: "skipHold", held: false }];
  }

  /** Forget the device after a disconnect; returns the release a held RB owes. */
  reset(): ReadonlyArray<PlayerAction> {
    this.device = undefined;
    this.previous = undefined;
    return this.release();
  }
}
