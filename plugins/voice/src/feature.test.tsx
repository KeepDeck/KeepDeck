// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import type { VisibleView } from "@keepdeck/plugin-api";
import { describe, expect, it, vi } from "vitest";
import { createFakeHost, fakeManifest } from "../../../packages/plugin-guest/src/fakeHost";
import { startVoiceFeature } from "./feature";
import { runtime } from "./runtime";

describe("startVoiceFeature", () => {
  it("stops the panel meter but keeps recording, hotkeys, overlay and model downloads alive", async () => {
    const host = createFakeHost({ manifest: fakeManifest("keepdeck.voice") });
    host.ctx.services.downloads.exists = async () => true;
    const cancelDownload = vi.spyOn(host.ctx.services.downloads, "cancel");
    let finish = () => {};
    const transfer = new Promise<void>((resolve) => { finish = resolve; });
    host.ctx.services.downloads.start = async function* ({ id }) {
      await transfer;
      yield { id, phase: "completed", received: 10, total: 10 };
    };
    const feature = startVoiceFeature(host.ctx);
    const { controller, downloads, models } = runtime();
    const panel: VisibleView = {
      place: "panel", interactive: true, selectedPaneId: null,
      workspace: { id: "ws", instance: "one", cwd: "/repo", name: "app", panes: [], teams: [] },
    };
    const view = host.views[0].create(panel);
    const pill = host.overlays[0];
    if (!("Component" in pill)) throw new Error("expected the built-in pill");
    const stage = document.body.appendChild(document.createElement("div"));
    const root = createRoot(stage);
    const key = (type: string) => {
      window.dispatchEvent(new KeyboardEvent(type, { code: "Space", key: " ", altKey: true }));
    };
    const cancelFrame = vi.spyOn(globalThis, "cancelAnimationFrame");
    const job = downloads.start("whisper-small");
    try {
      await models.current();
      await act(async () => root.render(<><view.Component /><pill.Component /></>));
      expect(stage.querySelector(".voice__downloads")).not.toBeNull();
      await act(async () => key("keydown"));
      expect(controller.snapshot().phase).toBe("listening");
      expect(stage.querySelector(".voice__meter")).not.toBeNull();
      cancelFrame.mockClear();
      act(() => view.update({ place: "hidden" }));
      expect(cancelFrame).toHaveBeenCalled();
      expect(stage.querySelector(".voice")).toBeNull();
      expect(stage.querySelector(".voice-pill")).not.toBeNull();
      expect(controller.snapshot().phase).toBe("listening");
      expect(downloads.anyActive()).toBe(true);
      await act(async () => key("keyup"));
      expect(controller.snapshot().phase).toBe("idle");
      await act(async () => key("keydown"));
      expect(controller.snapshot().phase).toBe("listening");
      expect(stage.querySelector(".voice-pill")).not.toBeNull();
      finish();
      expect(await job).toBe(true);
      await models.current();
      expect(cancelDownload).not.toHaveBeenCalled();
      await act(async () => view.update(panel));
      expect(stage.querySelector(".voice__downloads")).toBeNull();
      expect(stage.querySelector(".voice__meter")).not.toBeNull();
      expect(stage.querySelector(".voice__entry")).not.toBeNull();
    } finally {
      finish();
      act(() => root.unmount());
      stage.remove();
      view.dispose();
      cancelFrame.mockRestore();
      await feature.dispose();
    }
  });

  it("dispose takes everything down: hotkeys, the runtime, a capture in flight", async () => {
    const host = createFakeHost({ manifest: fakeManifest("keepdeck.voice") });
    const feature = startVoiceFeature(host.ctx);
    const { controller } = runtime();
    const cancel = vi.spyOn(controller, "cancel");
    const start = vi.spyOn(controller, "start").mockResolvedValue();
    const chord = () =>
      window.dispatchEvent(new KeyboardEvent("keydown", { code: "Space", key: " ", altKey: true }));
    chord();
    expect(start).toHaveBeenCalledOnce(); // the default command chord is live

    await feature.dispose();

    expect(cancel).toHaveBeenCalledOnce();
    expect(() => runtime()).toThrow(/not active/);
    chord();
    expect(start).toHaveBeenCalledOnce(); // …and gone after dispose
  });

  it("dispose twice is harmless", async () => {
    const host = createFakeHost({ manifest: fakeManifest("keepdeck.voice") });
    const feature = startVoiceFeature(host.ctx);
    await feature.dispose();
    await expect(feature.dispose()).resolves.toBeUndefined();
  });
});
