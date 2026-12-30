import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The `pty_open` wire contract with the PTY feature (crates/pty/impl). The
 * spec object's KEYS are serde struct fields (camelCase via the struct's
 * rename_all), NOT command parameters — Tauri's own case conversion never
 * touches them, and a mismatched key with a serde default fails silently
 * (the shipped `envDefaults` bug: opencode skills died without an error;
 * a lost `mode` would read as Bytes the same way). The Rust side pins the
 * same shape in its wire test (crates/pty/impl/src/domain/wire/tests.rs).
 */
const tauri = vi.hoisted(() => {
  const channels: { onmessage: ((event: unknown) => void) | null }[] = [];
  return {
    invoke: vi.fn(async (_command: string, _args?: Record<string, unknown>): Promise<unknown> => 7),
    channels,
    channel: class {
      onmessage: ((event: unknown) => void) | null = null;
      constructor() {
        channels.push(this);
      }
    },
  };
});
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, Channel: tauri.channel }));

import { openSession } from "./session";

const PANE = { kind: "pane", pane: "pane-3" } as const;

describe("the pty_open wire contract", () => {
  beforeEach(() => {
    tauri.invoke.mockClear();
    tauri.invoke.mockResolvedValue(7);
  });

  it("pins the spec's exact field keys, envDefaults and the mode included, beside the permit and the owner", async () => {
    await openSession(
      {
        command: "opencode",
        args: ["-s", "x"],
        env: [["A", "1"]],
        envDefaults: [["OPENCODE_CONFIG_DIR", "/kd/opencode/ws-1"]],
        cwd: "/repo",
        cols: 80,
        rows: 24,
        secret: "s-pane",
        mode: "pane",
      },
      41,
      PANE,
      () => {},
    );
    expect(tauri.invoke).toHaveBeenCalledWith("pty_open", {
      spec: {
        command: "opencode",
        args: ["-s", "x"],
        env: [["A", "1"]],
        envDefaults: [["OPENCODE_CONFIG_DIR", "/kd/opencode/ws-1"]],
        cwd: "/repo",
        cols: 80,
        rows: 24,
        secret: "s-pane",
        mode: "pane",
      },
      permit: 41,
      owner: PANE,
      onEvent: expect.anything(),
    });
  });

  it("carries the model asked for and the one the plan names side by side, each as it came", async () => {
    const base = { cols: 1, rows: 1, mode: "pane" as const };
    const asked = { id: "asked", effort: "high" };
    const said = { choice: { id: "said" }, via: "process" as const };
    const sent = async (over: object) => {
      tauri.invoke.mockClear();
      await openSession({ ...base, ...over }, 1, PANE, () => {});
      return tauri.invoke.mock.calls[0][1]?.spec;
    };
    const plain = { ...base, command: null, args: [], env: [], envDefaults: [], cwd: null };
    expect(await sent({ modelChoice: asked, modelDelivery: said })).toStrictEqual({ ...plain, modelChoice: asked, modelDelivery: said });
    expect(await sent({ modelChoice: asked })).toStrictEqual({ ...plain, modelChoice: asked });
    expect(await sent({ modelDelivery: said })).toStrictEqual({ ...plain, modelDelivery: said });
    expect(await sent({})).toStrictEqual(plain);
  });

  it("omitted optionals cross the wire as their explicit defaults", async () => {
    await openSession({ cols: 1, rows: 1, mode: "bytes" }, 1, PANE, () => {});
    expect(tauri.invoke.mock.calls[0][1]?.spec).toEqual({
      command: null,
      args: [],
      env: [],
      envDefaults: [],
      cwd: null,
      cols: 1,
      rows: 1,
      mode: "bytes",
    });
  });

  it("addresses the session it opened for input, size, the exact stop and the release", async () => {
    const session = await openSession({ cols: 1, rows: 1, mode: "pane" }, 1, PANE, () => {});
    await session.write("hi");
    await session.resize(100, 30);
    await session.stop();
    expect(tauri.invoke).toHaveBeenCalledWith("pty_write", { id: 7, data: [104, 105] });
    expect(tauri.invoke).toHaveBeenCalledWith("pty_resize", { id: 7, cols: 100, rows: 30 });
    expect(tauri.invoke).toHaveBeenLastCalledWith("pty_stop", { id: 7 });
    tauri.invoke.mockResolvedValueOnce("freed");
    expect(await session.release()).toBe("freed");
    expect(tauri.invoke).toHaveBeenLastCalledWith("pty_release", { session: 7 });
  });
});

describe("a session's output on the wire", () => {
  it("arrives as base64 and reaches the consumer as the bytes it encodes", async () => {
    const seen: unknown[] = [];
    await openSession({ cols: 80, rows: 24, mode: "bytes" }, 1, PANE, (event) => seen.push(event));
    const deliver = tauri.channels[tauri.channels.length - 1]?.onmessage;
    if (!deliver) throw new Error("openSession opened no channel");
    deliver({ type: "output", data: btoa("\u001b[31mhi") });
    deliver({ type: "exit", success: true, code: 0 });
    expect(seen).toEqual([
      { type: "output", bytes: Uint8Array.from([0x1b, 0x5b, 0x33, 0x31, 0x6d, 0x68, 0x69]) },
      { type: "exit", success: true, code: 0 },
    ]);
  });
});
