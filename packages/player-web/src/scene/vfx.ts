import { Duration, Effect } from "effect";
import { Container, Graphics } from "pixi.js";
import type { EffectSpec } from "@lute-lang/player";
import { EffectCatalogue } from "../effects/catalogue.js";
import type { WorldShape } from "../engine/types.js";

/** How long a vfx plays when neither its cue nor its binding says: one of no length shows nothing. */
const defaultDuration = Duration.millis(400);

interface Slot {
  /** The world key the effect's behaviour runs under. */
  readonly key: Container;
  /** What the effect acts on. */
  readonly target: Container;
}

/**
 * The screen effects (`::vfx`). `flash` and `tint` colour a shape over the
 * stage; `blur` and `shake` act on the stage itself. None touches the dialogue
 * window or the UI above. An effect's behaviour restores what it changed when
 * the world disposes it, so that also happens once the cue's fiber is gone (a
 * batch that ended before the effect did).
 */
export class Vfx {
  private readonly world: WorldShape;
  private readonly logger: (message: string) => void;
  private readonly slots: Readonly<Record<string, Slot>>;

  constructor(
    stage: Container,
    effects: Container,
    world: WorldShape,
    design: { readonly width: number; readonly height: number },
    logger: (message: string) => void = console.warn,
  ) {
    this.world = world;
    this.logger = logger;
    const colour = (name: string): Slot => {
      const shape = new Graphics().rect(0, 0, design.width, design.height).fill(0xffffff);
      shape.label = `Vfx:${name}`;
      shape.alpha = 0;
      shape.visible = false;
      shape.eventMode = "none";
      effects.addChild(shape);
      return { key: shape, target: shape };
    };
    this.slots = {
      tint: colour("tint"),
      flash: colour("flash"),
      blur: { key: new Container(), target: stage },
      shake: { key: new Container(), target: stage },
    };
  }

  /** Stop every running effect, restoring what each changed. */
  readonly clear: Effect.Effect<void> = Effect.suspend(() =>
    Effect.forEach(Object.values(this.slots), ({ key }) => this.world.cancel(key), {
      discard: true,
    }),
  );

  readonly play = (
    effect: EffectSpec,
    duration: number | undefined,
    instant = false,
  ): Effect.Effect<void> => {
    // A skipped cue plays nothing; the presenter clears what is still running.
    if (instant) return Effect.void;
    const slot = this.slots[effect.effect];
    if (slot === undefined) return Effect.void;
    const seconds =
      duration ??
      (typeof effect.params.duration === "number"
        ? effect.params.duration
        : Duration.toSeconds(defaultDuration));
    // A later effect of the same kind replaces the running one, which restores
    // first: a second shake must not take a shaken position for rest.
    return this.world.cancel(slot.key).pipe(
      Effect.andThen(
        EffectCatalogue.build(effect.effect, slot.target, effect.params, seconds, {
          overlay: slot.target,
        }),
      ),
      Effect.flatMap((behaviours) =>
        Effect.forEach(behaviours, (behaviour) => this.world.run(slot.key, behaviour), {
          discard: true,
        }),
      ),
      // failure-policy: logged; an effect that cannot be built is not run.
      Effect.catch((error) =>
        Effect.sync(() => this.logger(`Vfx ${effect.effect}: ${error.message}`)),
      ),
    );
  };
}
