import { describe, expect, it } from "vitest";
import { Effect, Fiber, Queue, Scope, Stream } from "effect";
import { Application, Container } from "pixi.js";
import { PixiApp } from "../../src/engine/app.js";
import { delay } from "../../src/engine/behaviours.js";
import { World } from "../../src/engine/world.js";
import { Camera } from "../../src/scene/camera.js";

const design = { width: 100, height: 100 };

const layers = () => ({
  stage: new Container(),
  background: new Container(),
  camera: new Container(),
  actors: new Container(),
  cg: new Container(),
  video: new Container(),
  effects: new Container(),
  dialogue: new Container(),
  choice: new Container(),
  overlay: new Container(),
  transition: new Container(),
});

describe("camera restore", () => {
  // A load's curtain and a fade's hiding half can end in one frame: the curtain's
  // waiter restores the camera while the hide still has to be disposed.
  it("leaves the layer drawn when it follows from the frame that ends a fade's hide", async () => {
    const frames = await Effect.runPromise(Queue.unbounded<number>());
    const stage = layers();
    const curtain = new Container();
    const program = Effect.gen(function* () {
      const world = yield* World;
      const scope = yield* Scope.Scope;
      const camera = new Camera(
        stage.camera,
        stage.actors,
        world,
        { bindingsVersion: "0.55", canvas: design },
        design,
        scope,
      );
      const running = (count: number) =>
        Effect.gen(function* () {
          while ((yield* world.size) < count) yield* Effect.yieldNow;
        });
      const cue = yield* Effect.forkChild(
        camera.stage(
          {
            framing: undefined,
            focus: undefined,
            move: undefined,
            transition: { effect: "fade", params: {} },
            duration: 0.6,
          },
          false,
        ),
      );
      yield* running(1);
      // Run after the hide, as a load's curtain is: the world ends it first.
      const restore = yield* Effect.forkChild(
        Effect.andThen(world.run(curtain, delay(0.3)), camera.restore),
      );
      yield* running(2);
      yield* Queue.offer(frames, 0.3);
      yield* Fiber.join(restore);
      yield* Fiber.join(cue);
      expect(stage.camera.alpha).toBe(1);
    });
    await Effect.runPromise(
      program.pipe(
        Effect.provide(World.layer),
        Effect.provideService(PixiApp, {
          app: new Application(),
          layers: stage,
          design,
          frames: Stream.fromQueue(frames),
        }),
        Effect.scoped,
      ),
    );
  });
});
