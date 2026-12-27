import { Application } from "pixi.js";
import { afterEach, describe, expect, it, vi } from "vitest";
import { pixiAppOf } from "../../src/engine/app.js";
import type { MountOptions } from "../../src/mount.js";
import { mountPlayer } from "../../src/mountPlayer.js";

// Neither the bundle nor the wasm is there: the mount fails once the app is open.
const options: MountOptions = {
  bindings: { bindingsVersion: "1", canvas: { width: 320, height: 180 } },
  bundleUrl: "/no-such-bundle/",
  wasmUrl: "/no-such.wasm",
};

const failedMount = async () => {
  const element = document.createElement("div");
  document.body.appendChild(element);
  const added: Array<Node> = [];
  const observer = new MutationObserver((records) => {
    for (const record of records) added.push(...record.addedNodes);
  });
  observer.observe(element, { childList: true });
  const error = await mountPlayer(element, options).then(
    () => expect.unreachable("the mount did not fail"),
    (cause: unknown) => cause,
  );
  observer.disconnect();
  expect(added.some((node) => node instanceof HTMLCanvasElement)).toBe(true);
  return { element, error };
};

describe("a mount that fails", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    document.body.replaceChildren();
  });

  it("has closed what it opened when it rejects", async () => {
    const { element } = await failedMount();
    expect(element.querySelector("canvas")).toBeNull();
    expect(pixiAppOf(element)).toBeUndefined();
  });

  it("rejects with its own error when closing fails too", async () => {
    const closing = new Error("destroy failed");
    const destroy = vi.spyOn(Application.prototype, "destroy").mockImplementation(() => {
      throw closing;
    });
    const { error } = await failedMount();
    expect(destroy).toHaveBeenCalled();
    expect(error).not.toBe(closing);
  });

  it("rejects with what PixiJS refused to start with", async () => {
    const refused = new Error("no renderer");
    vi.spyOn(Application.prototype, "init").mockRejectedValue(refused);
    const element = document.createElement("div");
    await expect(mountPlayer(element, options)).rejects.toBe(refused);
  });
});
