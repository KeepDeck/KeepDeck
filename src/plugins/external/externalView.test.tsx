// @vitest-environment happy-dom
import { PLUGIN_WIRE_VERSION } from "./rpc/protocol";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { type VisibleView } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { connectPluginGuest } from "../../../packages/plugin-guest/src/connect";
import { createFakeHost, fakeManifest } from "../../../packages/plugin-guest/src/fakeHost";
import { makeExternalPlugin } from "./realmPlugin";

function next(port: MessagePort): Promise<unknown> {
  return new Promise((resolve) => {
    port.onmessage = (event) => resolve(event.data);
  });
}

it("binds a fresh document to the current workspace and restores state from its logic realm", async () => {
  const manifest = fakeManifest("dev.test", {
    contributes: { views: [{ id: "panel", label: "Panel" }] },
  });
  const host = createFakeHost({ manifest });
  const origin = "kdplugin://dev.test";
  const url = origin + "/gen/panel.html";
  // Wait for the snapshot to arrive in the logic realm before reloading.
  let saved!: () => void;
  const stored = new Promise<void>((resolve) => { saved = resolve; });
  const plugin = makeExternalPlugin(manifest, "gen", {
    async openRealm() {
      return {
        post(port) {
          port.addEventListener("message", (event) => {
            event.ports[0]?.addEventListener("message", (message) => {
              if (typeof message.data === "string") saved();
            });
          });
          connectPluginGuest(port, { activate() {} });
        },
        close() {},
      };
    },
  });
  await plugin.activate(host.ctx);
  const initial: VisibleView = {
    place: "panel", interactive: true, selectedPaneId: null,
    workspace: { id: "w", instance: "one", name: "W", cwd: "/w", panes: [], teams: [] },
  };
  const view = host.views[0].create(initial);
  // Drive load and navigation explicitly. A detached frame keeps happy-dom
  // from attempting a network fetch for the native kdplugin scheme.
  const stage = document.createElement("div");
  const root = createRoot(stage);
  const post = vi.spyOn(window, "postMessage").mockImplementation(() => {});
  const first = new MessageChannel();
  const second = new MessageChannel();
  try {
    act(() => root.render(<view.Component />));
    const frame = present(stage.querySelector("iframe"), "view document");
    expect(frame.src).toBe(url);
    expect(frame.sandbox.length).toBe(2);
    // Stand in for the browser's cross-origin WindowProxy only.
    Object.defineProperty(frame, "contentWindow", { configurable: true, value: window });
    function load() {
      post.mockClear();
      frame.dispatchEvent(new Event("load"));
      expect(post).toHaveBeenCalledWith(
        expect.objectContaining({ kind: "kd-view", apiVersion: PLUGIN_WIRE_VERSION }), origin,
      );
      return post.mock.calls[0][0];
    }
    function answer(challenge: object, port: MessagePort, from = origin, href = url) {
      window.dispatchEvent(new MessageEvent("message", {
        source: window, origin: from, data: { ...challenge, url: href }, ports: [port],
      }));
    }
    const challenge = load();
    answer(challenge, second.port1, "kdplugin://another");
    answer(challenge, second.port1, origin, origin + "/other.html");
    answer(challenge, first.port1);
    view.update({ place: "hidden" });
    expect(await next(first.port2)).toEqual({ kind: "init", facts: { place: "hidden" }, state: null });
    view.update(initial);
    expect(await next(first.port2)).toEqual({ kind: "update", facts: initial });
    const state = JSON.stringify({ expanded: ["src"] });
    first.port2.postMessage(state);
    await stored;

    const replacement = load();
    first.port2.postMessage("stale");
    answer(challenge, first.port1);
    view.update({ ...initial, workspace: { ...initial.workspace, instance: "reused-id" } });
    answer(replacement, second.port1, origin, url + "#tree");
    expect(await next(second.port2)).toEqual({ kind: "init", facts: initial, state });
  } finally {
    view.dispose();
    first.port2.close();
    second.port2.close();
    post.mockRestore();
    act(() => root.unmount());
    plugin.deactivate?.();
  }
});
