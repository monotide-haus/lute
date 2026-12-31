import { Effect } from "effect";
import { Container, Sprite } from "pixi.js";
import type { Bindings, EffectSpec, Stage } from "@lute-lang/player";
import { crossfade, fade } from "../engine/behaviours.js";
import { ending, launch, vanish } from "../engine/presence.js";
import { sceneMotion } from "../motion.js";
import type { WorldShape, Theme } from "../engine/types.js";
import {
  assetFile,
  cgPlacement,
  clearContainer,
  placeholder,
  textureFor,
  type TextureAssets,
  transitionDuration,
} from "./shared.js";

export { cgPlacement };

export class CgLayer {
  readonly target: Container;
  private readonly world: WorldShape;
  private readonly bindings: Bindings;
  private readonly assets: TextureAssets;
  private readonly design: { readonly width: number; readonly height: number };
  private readonly theme: Theme;
  private readonly logger: (message: string) => void;
  private current: Container | undefined;

  constructor(
    parent: Container,
    world: WorldShape,
    bindings: Bindings,
    assets: TextureAssets,
    design: { readonly width: number; readonly height: number },
    theme: Theme,
    logger: (message: string) => void = console.warn,
  ) {
    this.target = parent;
    this.world = world;
    this.bindings = bindings;
    this.assets = assets;
    this.design = design;
    this.theme = theme;
    this.logger = logger;
  }

  /**
   * Show or hide the CG. An authored transition (or duration) decides how it
   * changes, and the cue waits for it. With none, it cross-fades in and fades
   * out with the player's default motion, without holding the story.
   */
  readonly show = (
    cg: Stage["cg"],
    transition: EffectSpec | undefined,
    instant = false,
    durationOverride?: number,
  ): Effect.Effect<void> => {
    const authored = transition !== undefined || durationOverride !== undefined;
    const authoredSeconds = transitionDuration(
      durationOverride,
      typeof transition?.params.duration === "number" ? transition.params.duration : 0,
    );
    if (cg === null || cg === undefined) {
      const old = this.current;
      this.current = undefined;
      if (old === undefined) return Effect.void;
      const seconds = instant ? 0 : authored ? authoredSeconds : sceneMotion().exit;
      if (seconds <= 0)
        return Effect.sync(() => {
          clearContainer(this.target);
          old.destroy({ children: true });
        });
      const leaving = vanish(old, {
        duration: seconds,
        restY: old.y,
        onGone: () => old.destroy({ children: true }),
      });
      if (authored) return this.world.run(this.target, leaving);
      launch(this.world, this.target, leaving);
      return Effect.void;
    }
    const file = assetFile(this.bindings, cg.assetId);
    const texture = textureFor(this.assets, file);
    const next = new Container();
    next.label = `Cg:${cg.assetId}`;
    if (texture === undefined) {
      this.logger(`Missing binding cg:${cg.assetId}`);
      placeholder(next, `cg:${cg.assetId}`, this.theme, this.design.width, this.design.height);
    } else {
      const config =
        cg.layout === null || cg.layout === undefined
          ? undefined
          : this.bindings.cgLayouts?.[cg.layout];
      const placement = cgPlacement(
        config?.fit ?? "contain",
        this.design,
        { width: texture.width, height: texture.height },
        config?.scale ?? 1,
        config?.x,
        config?.y,
      );
      const sprite = new Sprite(texture);
      sprite.label = `Texture:${file}`;
      sprite.position.set(placement.x, placement.y);
      sprite.scale.set(placement.scale);
      next.addChild(sprite);
    }
    this.target.addChild(next);
    const previous = this.current;
    this.current = next;
    const duration = instant ? 0 : authored ? authoredSeconds : sceneMotion().enter;
    if (duration <= 0) {
      previous?.destroy({ children: true });
      return Effect.void;
    }
    let behaviour;
    if (previous === undefined) {
      next.alpha = 0;
      behaviour = fade(next, 1, duration);
    } else {
      behaviour = ending(crossfade(previous, next, duration), () =>
        previous.destroy({ children: true }),
      );
    }
    if (authored) return this.world.run(this.target, behaviour);
    launch(this.world, this.target, behaviour);
    return Effect.void;
  };
}
