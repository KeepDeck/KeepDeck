import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { startDeck } from "../../../scripts/reporterHarness";
import { normalizeOpencodeStatus } from "./status";

// Resource JS — shipped to, and loaded by, the user's opencode process; loaded
// fresh per case, as a new pane's process would load it (the wire is one
// object per module instance).
let resource: typeof import("../resources/keepdeck-plugin/ready.js");
let drained: () => Promise<void>;

describe("the plugin saying its agent is at its prompt", () => {
  let deck: Awaited<ReturnType<typeof startDeck>>;

  beforeEach(async () => {
    vi.resetModules();
    resource = await import("../resources/keepdeck-plugin/ready.js");
    ({ drained } = await import("../resources/keepdeck-plugin/keepdeck-bridge.js"));
    deck = await startDeck();
    process.env.KEEPDECK_BRIDGE = JSON.stringify({ v: 3, dir: "/unused", pane: "pane-3", token: "tok", socket: deck.socket });
  });

  afterEach(async () => {
    vi.unstubAllEnvs();
    delete process.env.KEEPDECK_BRIDGE;
    await deck.close();
  });

  const posted = async () => {
    await drained();
    await deck.idle();
    return deck.envelopes;
  };

  it("states it once per start, on the status lane, and the deck reads it as ready", async () => {
    expect(resource.announceReady()).toEqual({});
    const envelopes = await posted();
    expect(envelopes).toHaveLength(1);
    const [envelope] = envelopes;
    expect(envelope).toMatchObject({ type: "agent.status", paneId: "pane-3", token: "tok" });
    expect(normalizeOpencodeStatus(envelope.payload, 5)).toEqual({ kind: "ready", at: 5 });
  });

  it("names its own process as the reporter, and Native's terminal when Native hosts it", async () => {
    resource.announceReady();
    expect((await posted()).map((envelope) => envelope.payload.reporter)).toEqual([String(process.pid)]);

    // Native replaces the process this runs in while the pane goes on: the
    // deck pins a pane to its first reporter, so the name must outlive it.
    vi.stubEnv("OPENCODE_KEEPDECK_SCREEN_DIR", "/unused/screen");
    vi.resetModules();
    const native = await import("../resources/keepdeck-plugin/ready.js");
    const wire = await import("../resources/keepdeck-plugin/keepdeck-bridge.js");
    native.announceReady();
    await wire.drained();
    await deck.idle();
    expect(deck.envelopes).toHaveLength(2);
    expect(deck.envelopes[1].payload).toMatchObject({ agent: "opencode-native", reporter: String(process.ppid) });
  });

  it("says nothing outside a KeepDeck pane", async () => {
    delete process.env.KEEPDECK_BRIDGE;
    expect(resource.announceReady()).toEqual({});
    expect(await posted()).toEqual([]);
  });
});
