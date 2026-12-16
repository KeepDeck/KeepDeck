import { describe, expect, it } from "vitest";
import {
  BRIDGE_PROTOCOL,
  createWire,
  parseBridge,
} from "../resources/reporters/keepdeck-wire.js";

const BRIDGE = { dir: "/run/p-1", pane: "p-1", token: "secret", socket: "/home/bridge/a1b2c" };

/**
 * The next queued answer; a test that posts more than it queued fails here.
 * @template T
 * @param {T[]} queue
 * @returns {T}
 */
function next(queue) {
  const value = queue.shift();
  if (value === undefined) throw new Error("more posts than answers queued");
  return value;
}

describe("parseBridge", () => {
  it("reads the four fields a pane is armed with", () => {
    expect(parseBridge(JSON.stringify({ ...BRIDGE, v: 3 }))).toEqual(BRIDGE);
  });

  it("never resolves a bridge address against the agent's working directory", () => {
    for (const key of ["dir", "socket"]) {
      for (const value of ["relative", "./bridge", "../s", 1]) {
        expect(parseBridge(JSON.stringify({ ...BRIDGE, [key]: value })), key).toBeNull();
      }
    }
  });

  it("is absent, not half-armed, when anything is missing or unreadable", () => {
    for (const raw of [undefined, "", "not json", "null", JSON.stringify({ ...BRIDGE, socket: "" })]) {
      expect(parseBridge(raw)).toBeNull();
    }
    const { socket: _socket, ...noSocket } = BRIDGE;
    expect(parseBridge(JSON.stringify(noSocket))).toBeNull();
    // An address no longer handed out is no door.
    expect(parseBridge(JSON.stringify({ ...noSocket, v: 2, url: "http://127.0.0.1:9/envelope" }))).toBeNull();
  });
});

describe("createWire", () => {
  /** @param {import("../resources/reporters/keepdeck-wire.js").Post} post */
  const wireWith = (post) => createWire({ bridge: BRIDGE, agent: "claude", reporter: "42", post });

  it("addresses every envelope to the pane, with who is reporting", () => {
    const wire = wireWith(async () => ({ status: 204, body: "" }));
    expect(wire.makeEnvelope("agent.status", { event: { x: 1 } })).toEqual({
      v: BRIDGE_PROTOCOL,
      type: "agent.status",
      paneId: "p-1",
      token: "secret",
      payload: { agent: "claude", reporter: "42", event: { x: 1 } },
    });
  });

  it("answers only what a 200 carried, and whether the deck took it at all", async () => {
    /** @type {[string, unknown][]} */
    const sent = [];
    const answers = [
      { status: 200, body: "mail" },
      { status: 204, body: "" },
      { status: 403, body: "" },
      { status: 504, body: "late" },
      { status: 0, body: "" },
    ];
    const wire = wireWith(async (socket, body) => {
      sent.push([socket, JSON.parse(body)]);
      return next(answers);
    });
    const envelope = wire.makeEnvelope("agent.status", {});
    expect(await wire.send(envelope)).toEqual({ answer: "mail", accepted: true });
    expect(await wire.send(envelope)).toEqual({ answer: null, accepted: true });
    // Refused — a sender outside the pane's terminal — late, or unreached.
    for (let i = 0; i < 3; i++) {
      expect(await wire.send(envelope)).toEqual({ answer: null, accepted: false });
    }
    expect(sent[0]).toEqual([BRIDGE.socket, envelope]);

    const throwing = wireWith(() => {
      throw new Error("no network");
    });
    expect(await throwing.send(envelope)).toEqual({ answer: null, accepted: false });
    const rejecting = wireWith(async () => {
      throw new Error("refused");
    });
    expect(await rejecting.send(envelope)).toEqual({ answer: null, accepted: false });
  });

  it("tells a publisher what its own envelope got, in its turn", async () => {
    const answers = [{ status: 403, body: "" }, { status: 204, body: "" }];
    const wire = wireWith(async () => next(answers));
    const first = wire.publish(wire.makeEnvelope("companion.hello", {}));
    const second = wire.publish(wire.makeEnvelope("agent.status", {}));
    expect(await first).toEqual({ answer: null, accepted: false });
    expect(await second).toEqual({ answer: null, accepted: true });
  });

  it("publishes facts one after another, in the order they were stated, past a failure", async () => {
    /** @type {string[]} */
    const order = [];
    /** @type {(() => void)[]} */
    const releases = [];
    const wire = wireWith(
      (_socket, body) =>
        new Promise((resolve, reject) => {
          const n = JSON.parse(body).payload.n;
          order.push(`start ${n}`);
          releases.push(() => {
            order.push(`end ${n}`);
            if (n === 1) reject(new Error("lost"));
            else resolve({ status: 204, body: "" });
          });
        }),
    );
    wire.publish(wire.makeEnvelope("agent.status", { n: 1 }));
    wire.publish(wire.makeEnvelope("agent.status", { n: 2 }));
    await Promise.resolve();
    await Promise.resolve();
    // The second has not started while the first is out.
    expect(order).toEqual(["start 1"]);
    releases[0]();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(order).toEqual(["start 1", "end 1", "start 2"]);
    releases[1]();
    await wire.drained();
    expect(order).toEqual(["start 1", "end 1", "start 2", "end 2"]);
  });
});
