import { Effect } from "effect";
import { Container, Sprite } from "pixi.js";
import type { Bindings, EffectSpec, Stage } from "@lute-lang/player";
import { EffectCatalogue } from "../effects/catalogue.js";
import { tween } from "../engine/behaviours.js";
import { quadOut } from "../engine/easing.js";
import { appear, delayed, launch, vanish } from "../engine/presence.js";
import type { Behaviour, WorldShape, Theme } from "../engine/types.js";
import { reducedMotion, sceneMotion, swapMotion } from "../motion.js";
import {
  anchorPlacement,
  placeholder,
  spriteTexture,
  type Placement,
  type TextureAssets,
} from "./shared.js";

/** Resolve the character sprite using costume then emotion fallbacks. */
export const resolveActorTexture = spriteTexture;

export class ActorSprite {
  readonly target: Container;
  readonly actor: Stage["actors"][number];
  private readonly world: WorldShape;
  private readonly bindings: Bindings;
  private readonly assets: TextureAssets;
  private readonly design: { readonly width: number; readonly height: number };
  private readonly theme: Theme;
  private readonly logger: (message: string) => void;
  private readonly logged = new Set<string>();
  /** What the sprite shows now: the file and where it stands. Equal means nothing to change. */
  private shown:
    | { readonly file: string | undefined; readonly placement: Placement | undefined }
    | undefined;

  constructor(
    parent: Container,
    actor: Stage["actors"][number],
    world: WorldShape,
    bindings: Bindings,
    assets: TextureAssets,
    design: { readonly width: number; readonly height: number },
    theme: Theme,
    logger: (message: string) => void = console.warn,
  ) {
    this.actor = actor;
    this.world = world;
    this.bindings = bindings;
    this.assets = assets;
    this.design = design;
    this.theme = theme;
    this.logger = logger;
    this.target = new Container();
    this.target.label = `Actor:${actor.character}`;
    parent.addChild(this.target);
    this.updateTexture(actor);
  }

  private placementFor(
    actor: Stage["actors"][number],
    texture: { readonly width: number; readonly height: number },
  ): Placement {
    const anchor =
      actor.anchor === null || actor.anchor === undefined
        ? undefined
        : this.bindings.anchors?.[actor.anchor];
    const heightScale = Math.min(1, (this.design.height * 0.85) / Math.max(1, texture.height));
    return anchorPlacement(
      anchor === undefined
        ? { x: 0.5, y: 1, scale: heightScale }
        : { ...anchor, scale: anchor.scale ?? heightScale },
      this.design,
      { width: texture.width, height: texture.height },
    );
  }

  /**
   * Show the actor's current costume and emotion. With `animate`, what was
   * shown leaves in place (fading) while the new sprite arrives (fading in
   * and, when the actor stands somewhere else, moving there). Without it the
   * swap is at once.
   */
  updateTexture(actor: Stage["actors"][number], animate = false): void {
    const file = resolveActorTexture(this.bindings, actor);
    const texture = this.assets.texture(file ?? "");
    const placement = texture === undefined ? undefined : this.placementFor(actor, texture);
    const before = this.shown;
    const same =
      before !== undefined &&
      before.file === file &&
      before.placement?.x === placement?.x &&
      before.placement?.y === placement?.y &&
      before.placement?.scale === placement?.scale;
    if (animate && same) return;
    const old = this.target.removeChildren();
    this.shown = { file, placement };
    if (texture === undefined) {
      const key = `character:${actor.character}`;
      if (!this.logged.has(key)) {
        this.logged.add(key);
        this.logger(`Missing binding ${key}`);
      }
      placeholder(this.target, key, this.theme, this.design.width / 3, this.design.height * 0.8);
    } else if (placement !== undefined) {
      const sprite = new Sprite(texture);
      sprite.label = `Sprite:${file}`;
      sprite.position.set(placement.x, placement.y);
      sprite.scale.set(placement.scale);
      this.target.addChild(sprite);
    }
    if (!animate || old.length === 0) {
      for (const child of old) child.destroy({ children: true });
      return;
    }
    this.swap(old, before?.placement, placement);
  }

  /** Cross-fade from `old` (still drawn where it was) to what the target now holds. */
  private swap(
    old: ReadonlyArray<Container>,
    from: Placement | undefined,
    to: Placement | undefined,
  ): void {
    const swapping = swapMotion();
    const arriving = [...this.target.children];
    const parent = this.target.parent;
    const ghost = new Container();
    ghost.label = `Ghost:${this.actor.character}`;
    ghost.addChild(...old);
    if (parent === null) {
      ghost.destroy({ children: true });
      return;
    }
    parent.addChildAt(ghost, parent.getChildIndex(this.target));
    // The new sprite arrives over the old one, which leaves a beat later and quicker.
    launch(
      this.world,
      ghost,
      delayed(
        swapping.enter - swapping.exit,
        vanish(ghost, {
          duration: swapping.exit,
          restY: 0,
          onGone: () => ghost.destroy({ children: true }),
        }),
      ),
    );
    for (const node of arriving) {
      launch(this.world, node, appear(node, { duration: swapping.enter, restY: node.y }));
    }
    if (
      from === undefined ||
      to === undefined ||
      (from.x === to.x && from.y === to.y && from.scale === to.scale)
    )
      return;
    // Moving: the new sprite starts where the old one stood and walks to its place;
    // reduced motion lets it fade in at its place instead.
    if (reducedMotion()) return;
    const sprite = arriving[0];
    if (sprite === undefined) return;
    sprite.position.set(from.x, from.y);
    sprite.scale.set(from.scale);
    launch(
      this.world,
      sprite,
      tween(
        sprite,
        { x: from.x, y: from.y, scaleX: from.scale, scaleY: from.scale },
        { x: to.x, y: to.y, scaleX: to.scale, scaleY: to.scale },
        sceneMotion().enter,
        quadOut,
      ),
    );
  }

  /** The default arrival: no action was authored, so the actor fades in. Does not wait. */
  readonly arrive = (): void => {
    launch(
      this.world,
      this.target,
      appear(this.target, { duration: sceneMotion().enter, restY: this.target.y }),
    );
  };

  /** The default departure: no action was authored, so the actor fades out and is then removed. Does not wait. */
  readonly depart = (): void => {
    Effect.runSync(this.world.cancel(this.target));
    launch(
      this.world,
      this.target,
      vanish(this.target, {
        duration: sceneMotion().exit,
        restY: this.target.y,
        onGone: () => this.destroy(),
      }),
    );
  };

  readonly play = (
    action: EffectSpec | undefined,
    instant = false,
    durationOverride?: number,
  ): Effect.Effect<void> => {
    if (action === undefined || action.effect === "none" || action.effect === "cut" || instant)
      return Effect.void;
    return EffectCatalogue.build(
      action.effect,
      this.target,
      action.params,
      durationOverride ?? (typeof action.params.duration === "number" ? action.params.duration : 0),
    ).pipe(
      // failure-policy: logged; an effect that cannot be built is not played.
      Effect.catch((error) =>
        Effect.sync((): ReadonlyArray<Behaviour> => {
          this.logger(`Actor effect ${action.effect}: ${error.message}`);
          return [];
        }),
      ),
      Effect.flatMap((behaviours) =>
        Effect.forEach(behaviours, (behaviour) => this.world.run(this.target, behaviour), {
          discard: true,
        }),
      ),
    );
  };

  destroy(): void {
    this.target.destroy({ children: true });
  }
}

export const removeActor = (
  actor: ActorSprite,
  action: EffectSpec | undefined,
  instant = false,
): Effect.Effect<void> =>
  actor.play(action, instant).pipe(Effect.ensuring(Effect.sync(() => actor.destroy())));
