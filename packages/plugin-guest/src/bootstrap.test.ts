// @vitest-environment happy-dom
import { PLUGIN_WIRE_VERSION } from "./protocol";
import { describe, expect, it, vi } from "vitest";
import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { bootstrapPluginRealm } from "./bootstrap";
import { bootstrapPluginView } from "./view";

it("answers a view challenge of its own wire revision and ignores the one before it", () => {
  const post = vi.spyOn(window.parent, "postMessage").mockImplementation((...args: unknown[]) => {
    const ports = args[2];
    if (Array.isArray(ports)) for (const port of ports) port.close();
  });
  const view = bootstrapPluginView({ init: vi.fn(), update: vi.fn() });
  try {
    for (const apiVersion of [100, PLUGIN_WIRE_VERSION]) {
      window.dispatchEvent(new MessageEvent("message", {
        source: window.parent, origin: "https://host", data: { kind: "kd-view", apiVersion, nonce: "load" },
      }));
    }
    expect(post).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ kind: "kd-view", apiVersion: PLUGIN_WIRE_VERSION, nonce: "load" }),
      "https://host", expect.any(Array),
    );
  } finally {
    view.dispose();
    post.mockRestore();
  }
});

/** The handshake's guest half: the FIRST window message carrying a port
 * connects the plugin; port-less noise before it is ignored. */
describe("bootstrapPluginRealm", () => {
  const plugin = (): KeepDeckPlugin => ({ activate: vi.fn() });

  it("connects on the first message that carries a port, ignoring noise", async () => {
    bootstrapPluginRealm(plugin());
    const stray = new MessageChannel();
    window.dispatchEvent(new MessageEvent("message", { data: "kd-connect", ports: [stray.port2] }));
    window.dispatchEvent(new MessageEvent("message", {
      source: window.parent, data: "kd-view", ports: [stray.port2],
    }));
    stray.port1.close();
    stray.port2.close();
    window.dispatchEvent(new MessageEvent("message", { data: "noise" }));

    const channel = new MessageChannel();
    const ready = new Promise((resolve) => {
      channel.port1.onmessage = (e) => resolve(e.data);
    });
    window.dispatchEvent(
      new MessageEvent("message", { source: window.parent, data: "kd-connect", ports: [channel.port2] }),
    );
    // connectPluginGuest announces itself with `ready` on the delivered port.
    expect(await ready).toEqual({ kind: "ready", apiVersion: PLUGIN_WIRE_VERSION });
    channel.port1.close();
    channel.port2.close();
  });

  it("hands the port to exactly one connection — later messages are ignored", async () => {
    bootstrapPluginRealm(plugin());
    const first = new MessageChannel();
    const second = new MessageChannel();
    const firstReady = new Promise((resolve) => {
      first.port1.onmessage = (e) => resolve(e.data);
    });
    window.dispatchEvent(new MessageEvent("message", { source: window.parent, data: "kd-connect", ports: [first.port2] }));
    window.dispatchEvent(new MessageEvent("message", { source: window.parent, data: "kd-connect", ports: [second.port2] }));

    expect(await firstReady).toEqual({ kind: "ready", apiVersion: PLUGIN_WIRE_VERSION });
    expect(second.port2.onmessage).toBeNull();
    first.port1.close();
    first.port2.close();
    second.port1.close();
    second.port2.close();
  });
});
