import { describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/log", () => ({
  log: { warn: vi.fn() },
}));

import { log } from "../../ipc/log";
import type { McpRequest } from "../../ipc/mcpBridge";
import { createMcpRequestPump, type McpPumpPorts } from "./pump";

function ports() {
  let deliver: ((request: McpRequest) => void) | null = null;
  const unlisten = vi.fn();
  const respond = vi.fn((_id: number, _reply: string) => Promise.resolve());
  const subscribed = Promise.resolve(unlisten);
  const pump: McpPumpPorts = {
    subscribe(handler) {
      deliver = handler;
      return subscribed;
    },
    respond,
  };
  return {
    pump,
    respond,
    unlisten,
    subscribed,
    request: (id: number, line: string) => deliver?.({ id, line, pane: "pane-1", session: 8, viaService: true }),
  };
}

const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("createMcpRequestPump", () => {
  it("passes the bridge admission independently of any identity in the line", async () => {
    const p = ports();
    const handle = vi.fn(() => "ok");
    const pump = createMcpRequestPump(handle, p.pump);
    await pump.ready;
    const forged = '{"pane":"pane-2","session":7,"viaService":false}';
    p.request(1, forged);
    expect(handle).toHaveBeenCalledWith(forged, { pane: "pane-1", session: 8, viaService: true });
    pump.dispose();
  });

  it("answers a request through the handler, keyed by the transport id", async () => {
    const p = ports();
    createMcpRequestPump((line) => line.toUpperCase(), p.pump);
    await flush();
    p.request(5, '{"a":1}');
    await flush();
    expect(p.respond).toHaveBeenCalledWith(5, '{"A":1}');
  });

  it("a throwing handler still answers, echoing the request's own id", async () => {
    const p = ports();
    createMcpRequestPump(() => {
      throw new Error("projection exploded");
    }, p.pump);
    await flush();
    p.request(8, '{"id":41,"method":"tools/call"}');
    await flush();
    expect(p.respond).toHaveBeenCalledTimes(1);
    const [transportId, reply] = p.respond.mock.calls[0];
    expect(transportId).toBe(8);
    const parsed = JSON.parse(reply);
    expect(parsed.id).toBe(41);
    expect(parsed.error.code).toBe(-32603);
    expect(parsed.error.message).not.toContain("projection exploded");
  });

  it("a null reply for the notification sentinel (id 0) sends nothing back", async () => {
    const p = ports();
    createMcpRequestPump(() => null, p.pump);
    await flush();
    p.request(0, '{"method":"notifications/initialized"}');
    await flush();
    expect(p.respond).not.toHaveBeenCalled();
  });

  it("a null reply for a PARKED id still answers — silence would cost the timeout", async () => {
    const p = ports();
    createMcpRequestPump(() => null, p.pump);
    await flush();
    // The transport parked a slot (id ≠ 0) but the projection classified the
    // line as unanswerable — the classifiers CAN disagree (different JSON
    // parsers); the parked connection must not be left to the 30s timeout.
    p.request(6, '{"id":9,"method":"whatever"}');
    await flush();
    expect(p.respond).toHaveBeenCalledTimes(1);
    const [transportId, reply] = p.respond.mock.calls[0];
    expect(transportId).toBe(6);
    const parsed = JSON.parse(reply);
    expect(parsed.id).toBe(9);
    expect(parsed.error.code).toBe(-32603);
  });

  it("a failed delivery is logged, not thrown", async () => {
    const p = ports();
    p.respond.mockRejectedValueOnce(new Error("bridge gone"));
    createMcpRequestPump((line) => line, p.pump);
    await flush();
    p.request(1, "{}");
    await flush();
    expect(log.warn).toHaveBeenCalledWith("web:mcp", "reply 1 failed to deliver");
  });

  it("dispose stops handling and releases the subscription", async () => {
    const p = ports();
    const pump = createMcpRequestPump((line) => line, p.pump);
    await flush();
    pump.dispose();
    expect(p.unlisten).toHaveBeenCalled();
    p.request(2, "{}");
    await flush();
    expect(p.respond).not.toHaveBeenCalled();
  });

  it("ready resolves true only once the subscription has registered", async () => {
    let register!: (un: () => void) => void;
    const pump = createMcpRequestPump((line) => line, {
      subscribe: () => new Promise((resolve) => (register = resolve)),
      respond: vi.fn((_id: number, _reply: string) => Promise.resolve()),
    });
    let settled: boolean | "pending" = "pending";
    void pump.ready.then((value) => (settled = value));
    await flush();
    expect(settled).toBe("pending");
    register(() => {});
    await flush();
    expect(settled).toBe(true);
  });

  it("ready RESOLVES false on a failed subscription — never rejects", async () => {
    // The service awaits this to decide whether to serve at all; a
    // rejection here would be an unhandled one AND would strand it.
    const pump = createMcpRequestPump((line) => line, {
      subscribe: () => Promise.reject(new Error("no event channel")),
      respond: vi.fn((_id: number, _reply: string) => Promise.resolve()),
    });
    await expect(pump.ready).resolves.toBe(false);
  });

  it("a failed subscription is logged, never an unhandled rejection", async () => {
    createMcpRequestPump((line) => line, {
      subscribe: () => Promise.reject(new Error("no tauri window")),
      respond: vi.fn((_id: number, _reply: string) => Promise.resolve()),
    });
    await flush();
    expect(log.warn).toHaveBeenCalledWith(
      "web:mcp",
      "request subscription failed",
    );
  });

  it("contains failures while releasing an asynchronous event subscription", async () => {
    const pump = createMcpRequestPump((line) => line, {
      subscribe: async () => async () => { throw new Error("private transport detail"); },
      respond: vi.fn(async () => {}),
    });
    await pump.ready;
    pump.dispose();
    await flush();
    expect(log.warn).toHaveBeenCalledWith("web:mcp", "request subscription cleanup failed");
  });

  it("dispose before the subscription settles still releases it", async () => {
    const unlisten = vi.fn();
    let settle!: (un: () => void) => void;
    const pump = createMcpRequestPump((line) => line, {
      subscribe() {
        return new Promise((resolve) => (settle = resolve));
      },
      respond: vi.fn(() => Promise.resolve()),
    });
    pump.dispose();
    settle(unlisten);
    await flush();
    expect(unlisten).toHaveBeenCalled();
  });
});
