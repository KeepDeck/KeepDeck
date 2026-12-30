import { afterEach, describe, expect, it } from "vitest";
import type {
  Disposable,
  KeepDeckPlugin,
  ModelCatalog,
  ModelCatalogInput,
  PluginContext,
  PluginExecReadRequest,
  PluginSessionEvent,
  SpeechLevel,
  SpeechStartOptions,
  WorkspaceRef,
} from "@keepdeck/plugin-api";
import { speechErrorKind } from "@keepdeck/plugin-api";
import { present, speechCapture } from "@keepdeck/plugin-api/testing";
// The host bridge lives in the app (`src/`), the guest in this package; a
// round-trip test is the one place both ends meet, so it reaches across the
// boundary by relative path rather than adding a workspace dependency edge.
import {
  createHostBridge,
  type HostBridge,
} from "../../../src/plugins/external/rpc/hostBridge";
import { connectPluginGuest } from "./connect";
import { createFakeHost, type FakeHost } from "./fakeHost";

/**
 * Both ends of the bridge over a real `MessageChannel`: the guest runtime builds
 * a context that proxies every call to a fake host, and the tests assert the
 * data survives the crossing and the callbacks fan back out correctly.
 */

const openPorts: MessagePort[] = [];
afterEach(() => {
  for (const port of openPorts.splice(0)) port.close();
});

const tick = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null;
const isString = (value: unknown): value is string => typeof value === "string";
const isBoolean = (value: unknown): value is boolean => typeof value === "boolean";
const W1: WorkspaceRef = { id: "w1", instance: "instance-1" };
const W2: WorkspaceRef = { id: "w2", instance: "instance-2" };
async function flush(times = 4): Promise<void> {
  for (let i = 0; i < times; i++) await tick();
}

/** Wire a plugin to a (fresh or given) fake host over a channel. */
function wire(plugin: KeepDeckPlugin, host: FakeHost = createFakeHost()) {
  const channel = new MessageChannel();
  openPorts.push(channel.port1, channel.port2);
  const bridge = createHostBridge(channel.port1, host.ctx);
  connectPluginGuest(channel.port2, plugin);
  return { host, bridge };
}

/** Wire a plugin that does nothing but hand its context back to the test, so the
 * test can drive real `ctx` members after activation. */
function wireCapturingCtx(host: FakeHost = createFakeHost()): {
  host: FakeHost;
  bridge: HostBridge;
  ctxReady: Promise<PluginContext>;
} {
  let resolve!: (ctx: PluginContext) => void;
  const ctxReady = new Promise<PluginContext>((r) => (resolve = r));
  const { bridge } = wire({ activate: (ctx) => void resolve(ctx) }, host);
  return { host, bridge, ctxReady };
}

describe("external plugin bridge", () => {
  it("activates over the handshake and lands every registration in the host", async () => {
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        ctx.ui.registerTopBarAction({ id: "bar", title: "Bar", run: () => {} });
        ctx.ui.registerPaneAction({ id: "pane", title: "Pane", run: () => {} });
        ctx.settings.registerSection({ label: "Sec", fields: [] });
        ctx.agents.register({
          id: "ag",
          label: "Ag",
          detect: { bin: "ag" },
          hooks: {},
        });
      },
    };
    const { host, bridge } = wire(plugin);

    await bridge.activated;

    expect(host.topBarActions.map((a) => ({ id: a.id, title: a.title }))).toEqual([
      { id: "bar", title: "Bar" },
    ]);
    expect(host.paneActions.map((a) => ({ id: a.id, title: a.title }))).toEqual([
      { id: "pane", title: "Pane" },
    ]);
    expect(host.settingsSections).toEqual([{ label: "Sec", fields: [] }]);
    expect(host.agents).toEqual([
      { id: "ag", label: "Ag", detect: { bin: "ag" }, hooks: {} },
    ]);
  });

  it("carries a run to be read to the host whole, and refuses one that is malformed", async () => {
    const { ctxReady } = wireCapturingCtx();
    const { exec } = (await ctxReady).services;
    const request: PluginExecReadRequest = { command: "git", args: ["log"], env: [["A", "b"]], cwd: "/repo", input: "in" };
    const { ok, stdout } = await exec.read(request);
    expect([ok, JSON.parse(stdout)]).toEqual([true, request]);
    const malformed = { command: "git" };
    Reflect.set(malformed, "input", 7);
    await expect(exec.read(malformed)).rejects.toThrow("input");
  });

  it("reports `failed` when a guest attempts a second view registration", async () => {
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        ctx.ui.registerView({ id: "t", label: "T", create() { throw new Error("unreachable"); } });
      },
    };
    const { host, bridge } = wire(plugin);

    await expect(bridge.activated).rejects.toThrow("contributes.views");
    expect(host.views).toHaveLength(0);
  });

  it("round-trips storage values with nesting intact, at both scopes", async () => {
    const { host, ctxReady } = wireCapturingCtx();
    const ctx = await ctxReady;

    const nested = { a: { b: [1, 2, { c: "d" }] }, e: true };
    await ctx.storage.global.set("k", nested);
    expect(await ctx.storage.global.get("k", isObject)).toEqual(nested);
    expect(host.globalStore.get("k")).toEqual(nested);

    const wsValue = { list: [3, 4] };
    await ctx.storage.workspace(W1).set("x", wsValue);
    expect(await ctx.storage.workspace(W1).get("x", isObject)).toEqual(wsValue);
    // Namespaced by workspace: a different workspace does not see it.
    expect(await ctx.storage.workspace(W2).get("x", isObject)).toBeUndefined();

    // A stored value the caller's guard refuses reads as a missing one.
    await ctx.storage.global.set("bad", 42);
    expect(await ctx.storage.global.get("bad", isString)).toBeUndefined();
  });

  it("keeps a captured workspace handle bound to its exact lifetime", async () => {
    const { ctxReady } = wireCapturingCtx();
    const ctx = await ctxReady;
    const callerOwned = { ...W1 };
    const stale = ctx.storage.workspace(callerOwned);
    const replacement = { ...W1, instance: "replacement-instance" };

    await stale.set("value", "old lifetime");
    await ctx.storage.workspace(replacement).set("value", "replacement");
    // Runtime JavaScript can still mutate an object whose TypeScript surface
    // is readonly. The handle must retain the value captured at construction.
    callerOwned.instance = replacement.instance;
    await stale.set("late", true);

    expect(await stale.get("value", isString)).toBe("old lifetime");
    expect(await stale.get("late", isBoolean)).toBe(true);
    expect(await ctx.storage.workspace(replacement).get("value", isString)).toBe(
      "replacement",
    );
    expect(await ctx.storage.workspace(replacement).get("late", isBoolean)).toBeUndefined();
  });

  it("delivers a subscribed deck event and unsubscribes on the host when disposed", async () => {
    const host = createFakeHost();
    const received: { workspace: WorkspaceRef }[] = [];
    let disposable: Disposable | undefined;
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        disposable = ctx.events.onWorkspaceClosed((e) => received.push(e));
      },
    };
    const { bridge } = wire(plugin, host);
    await bridge.activated;
    await flush();

    host.fire.workspaceClosed({ workspace: W1 });
    await flush();
    expect(received).toEqual([{ workspace: W1 }]);

    disposable?.dispose();
    await flush();
    expect(host.unsubscribes.workspaceClosed).toBe(1);

    host.fire.workspaceClosed({ workspace: W2 });
    await flush();
    expect(received).toEqual([{ workspace: W1 }]);
  });

  it("delivers settings changes and unsubscribes on dispose", async () => {
    const host = createFakeHost();
    const seen: Record<string, unknown>[] = [];
    let disposable: Disposable | undefined;
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        // Declared first, as the host requires: a plugin is only ever handed
        // the keys its own section names.
        ctx.settings.registerSection({
          label: "Sec",
          fields: [{ kind: "string", key: "theme", label: "Theme", default: "" }],
        });
        disposable = ctx.settings.onChange((values) => seen.push(values));
      },
    };
    const { bridge } = wire(plugin, host);
    await bridge.activated;
    await flush();

    host.fire.settingsChanged({ theme: "dark" });
    await flush();
    expect(seen).toEqual([{ theme: "dark" }]);

    disposable?.dispose();
    await flush();
    expect(host.unsubscribes.settingsChanged).toBe(1);

    host.fire.settingsChanged({ theme: "light" });
    await flush();
    expect(seen).toHaveLength(1);
  });

  it("spawns a session, re-hydrates output to a Uint8Array, and routes write/close by id", async () => {
    const { host, ctxReady } = wireCapturingCtx();
    const ctx = await ctxReady;

    const events: PluginSessionEvent[] = [];
    const handle = await ctx.services.sessions.spawn(
      { cols: 80, rows: 24 },
      (event) => events.push(event),
    );
    expect(host.sessions).toHaveLength(1);
    expect(handle.id).toBe("s1");

    host.sessions[0].emit({ type: "output", bytes: new Uint8Array([1, 2, 3]) });
    await flush();
    const output = events[0];
    expect(output.type).toBe("output");
    if (output.type === "output") {
      expect(output.bytes).toBeInstanceOf(Uint8Array);
      expect(Array.from(output.bytes)).toEqual([1, 2, 3]);
    }

    host.sessions[0].emit({ type: "exit", code: 0 });
    await flush();
    expect(events[1]).toEqual({ type: "exit", code: 0 });

    await handle.write("hello");
    expect(host.sessions[0].writes).toEqual(["hello"]);
    await handle.resize(100, 40);
    expect(host.sessions[0].resizes).toEqual([[100, 40]]);
    await handle.close();
    expect(host.sessions[0].closed).toBe(1);
  });

  it("delivers output the backend emits before spawn resolves — no early loss", async () => {
    // A host whose spawn fires onEvent BEFORE it returns the handle — exactly
    // the Rust PTY that echoes immediately, before the id crosses back.
    const host = createFakeHost();
    const base = host.ctx.services.sessions.spawn;
    host.ctx.services.sessions.spawn = (opts, onEvent) => {
      onEvent({ type: "output", bytes: new Uint8Array([9, 9]) }); // pre-id
      return base(opts, onEvent);
    };
    const { ctxReady } = wireCapturingCtx(host);
    const ctx = await ctxReady;

    const events: PluginSessionEvent[] = [];
    await ctx.services.sessions.spawn({ cols: 80, rows: 24 }, (e) =>
      events.push(e),
    );
    await flush();

    // The pre-id event survived host-side and guest-side buffering.
    const first = events[0];
    expect(first?.type).toBe("output");
    if (first?.type === "output") expect(Array.from(first.bytes)).toEqual([9, 9]);
  });

  it("closes still-open session handles when the bridge is disposed", async () => {
    const { host, bridge, ctxReady } = wireCapturingCtx();
    const ctx = await ctxReady;

    await ctx.services.sessions.spawn({ cols: 80, rows: 24 }, () => {});
    expect(host.sessions[0].closed).toBe(0);

    bridge.dispose();
    await flush();
    expect(host.sessions[0].closed).toBe(1);
  });

  it("round-trips fs.readDir / fs.readFile with args and results intact", async () => {
    const host = createFakeHost();
    const readDirCalls: string[] = [];
    const readFileCalls: [string, unknown][] = [];
    host.ctx.services.fs.readDir = async (path) => {
      readDirCalls.push(path);
      return [{ name: "main.rs", path: `${path}/main.rs`, kind: "file", size: 12 }];
    };
    host.ctx.services.fs.readFile = async (path, opts) => {
      readFileCalls.push([path, opts]);
      return {
        path,
        text: "fn main() {}",
        isBinary: false,
        size: 12,
        truncated: false,
        readBytes: 12,
      };
    };
    const { ctxReady } = wireCapturingCtx(host);
    const ctx = await ctxReady;

    const entries = await ctx.services.fs.readDir("/repo/src");
    expect(readDirCalls).toEqual(["/repo/src"]);
    expect(entries).toEqual([
      { name: "main.rs", path: "/repo/src/main.rs", kind: "file", size: 12 },
    ]);

    const file = await ctx.services.fs.readFile("/repo/src/main.rs", {
      maxBytes: 500,
    });
    expect(readFileCalls).toEqual([["/repo/src/main.rs", { maxBytes: 500 }]]);
    expect(file.text).toBe("fn main() {}");
    expect(file.isBinary).toBe(false);
  });

  it("round-trips fsWrite.* and sqlite.query with args in host order", async () => {
    const host = createFakeHost();
    const calls: [string, unknown[]][] = [];
    host.ctx.services.fsWrite.mkdir = async (path) => {
      calls.push(["mkdir", [path]]);
    };
    host.ctx.services.fsWrite.copyFile = async (src, dst, options) => {
      calls.push(["copyFile", [src, dst, options]]);
    };
    host.ctx.services.fsWrite.remove = async (path) => {
      calls.push(["remove", [path]]);
    };
    host.ctx.services.fsWrite.writeFile = async (path, text) => {
      calls.push(["writeFile", [path, text]]);
    };
    host.ctx.services.fsWrite.appendLine = async (path, line) => {
      calls.push(["appendLine", [path, line]]);
    };
    host.ctx.services.sqlite.query = async (dbPath, sql, params) => {
      calls.push(["query", [dbPath, sql, params]]);
      return { rows: [["row", null]], stopped: "budget", payloadBytes: 9 };
    };
    const { ctxReady } = wireCapturingCtx(host);
    const ctx = await ctxReady;

    await ctx.services.fsWrite.mkdir("/store/dir");
    await ctx.services.fsWrite.copyFile("/a", "/b");
    await ctx.services.fsWrite.copyFile("/s", "/d", { replace: [["/S/", "/F/"]] });
    await ctx.services.fsWrite.remove("/gone");
    await ctx.services.fsWrite.writeFile("/p", "text");
    await ctx.services.fsWrite.appendLine("/idx", "line");
    const answer = await ctx.services.sqlite.query("/db", "SELECT 1", ["x"]);

    // A positional-argument regression between the guest proxy and
    // hostDispatch would land here as swapped/missing args.
    expect(calls).toEqual([
      ["mkdir", ["/store/dir"]],
      ["copyFile", ["/a", "/b", undefined]],
      ["copyFile", ["/s", "/d", { replace: [["/S/", "/F/"]] }]],
      ["remove", ["/gone"]],
      ["writeFile", ["/p", "text"]],
      ["appendLine", ["/idx", "line"]],
      ["query", ["/db", "SELECT 1", ["x"]]],
    ]);
    // The whole answer crosses, not just the rows — a guest that unwrapped it
    // would lose the very signal the cap exists to carry.
    expect(answer).toEqual({
      rows: [["row", null]],
      stopped: "budget",
      payloadBytes: 9,
    });
  });

  it("releases a refused Git watch across the bridge and permits a fresh subscription", async () => {
    const host = createFakeHost();
    const released: number[] = [];
    let attempts = 0;
    host.ctx.services.git.watch = () => {
      const attempt = ++attempts;
      return {
        ready: attempt === 1 ? Promise.reject(new Error("watch_unavailable")) : Promise.resolve(),
        dispose: () => { released.push(attempt); },
      };
    };
    const { ctxReady, bridge } = wireCapturingCtx(host);
    const ctx = await ctxReady;
    const refused = ctx.services.git.watch("/repo", () => {});
    await expect(refused.ready).rejects.toThrow("watch_unavailable");
    expect(released).toEqual([1]);
    const retry = ctx.services.git.watch("/repo", () => {});
    await retry.ready;
    expect(host.logs.warn).toContainEqual(expect.stringContaining("watch_unavailable"));
    expect(released).toEqual([1]);
    bridge.dispose();
    expect(released).toEqual([1, 2]);
  });

  it("round-trips an fs.watch subscription: change fans in, dispose unwatches", async () => {
    const host = createFakeHost();
    const unwatched: string[] = [];
    let fireHostChange: (() => void) | undefined;
    host.ctx.services.fs.watch = (path, onChange) => {
      fireHostChange = onChange;
      return { ready: Promise.resolve(), dispose: () => void unwatched.push(path) };
    };
    const { ctxReady } = wireCapturingCtx(host);
    const ctx = await ctxReady;

    let changes = 0;
    const sub = ctx.services.fs.watch("/repo", () => {
      changes += 1;
    });
    await flush();
    expect(typeof fireHostChange).toBe("function");

    present(fireHostChange, "the host-change handler")();
    await flush();
    expect(changes).toBe(1);

    sub.dispose();
    await flush();
    expect(unwatched).toEqual(["/repo"]);

    // A host change after dispose is not delivered to the plugin.
    present(fireHostChange, "the host-change handler")();
    await flush();
    expect(changes).toBe(1);
  });

  it("fans a top-bar action's host-side run back to the plugin's callback", async () => {
    const host = createFakeHost();
    let runs = 0;
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        ctx.ui.registerTopBarAction({ id: "a", title: "A", run: () => void (runs += 1) });
      },
    };
    const { bridge } = wire(plugin, host);
    await bridge.activated;

    expect(host.topBarActions).toHaveLength(1);
    host.topBarActions[0].run();
    await flush();
    expect(runs).toBe(1);
  });

  it("carries an exact workspace lifetime into an external pane action", async () => {
    const host = createFakeHost();
    let received:
      | { workspace: WorkspaceRef; paneId: string }
      | undefined;
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        ctx.ui.registerPaneAction({
          id: "inspect",
          title: "Inspect",
          run: (target) => {
            received = target;
          },
        });
      },
    };
    const { bridge } = wire(plugin, host);
    await bridge.activated;

    host.paneActions[0].run({ workspace: W1, paneId: "pane-1" });
    await flush();

    expect(received).toEqual({ workspace: W1, paneId: "pane-1" });
  });

  it("a realm plugin's capture gets the device choice, the meter reading and the error kind, as an in-process one does", async () => {
    const host = createFakeHost();
    let emit: ((rms: number, level: SpeechLevel) => void) | undefined;
    let asked: SpeechStartOptions | undefined;
    host.ctx.services.speech.startCapture = async (onLevel, options) => {
      emit = onLevel;
      asked = options;
      return speechCapture({
        device: "MacBook Pro Microphone",
        deviceMissing: true,
        stop: async () => {
          throw Object.assign(new Error("speech model is not downloaded"), { code: "model-missing" });
        },
      });
    };
    const { ctxReady } = wireCapturingCtx(host);
    const ctx = await ctxReady;

    const heard: [number, SpeechLevel][] = [];
    const capture = await ctx.services.speech.startCapture((rms, level) => heard.push([rms, level]), {
      deviceId: "coreaudio:usb-mic",
    });
    expect(asked).toEqual({ deviceId: "coreaudio:usb-mic" });
    expect(capture.device).toBe("MacBook Pro Microphone");
    expect(capture.deviceMissing).toBe(true);
    expect(await ctx.services.speech.devices()).toEqual(await host.ctx.services.speech.devices());
    const reading = { rms: 0.2, peak: 1, clipped: true, dcOffset: 0.25 };
    emit?.(0.2, reading);
    await flush();
    expect(heard).toEqual([[0.2, reading]]);

    const rejected = await capture
      .stop({ engine: "parakeet", modelPath: "models/x" })
      .catch((e: unknown) => e);
    expect(speechErrorKind(rejected)).toBe("model-missing");
  });

  it("a realm plugin writes a declared settings value and reads it back; an undeclared one is refused", async () => {
    const { ctxReady } = wireCapturingCtx();
    const ctx = await ctxReady;
    ctx.settings.registerSection({ label: "S", fields: [], stored: ["microphone"] });
    await flush();

    await ctx.settings.write("microphone", { id: "a", name: "A" });
    expect(await ctx.settings.read()).toEqual({ microphone: { id: "a", name: "A" } });
    await expect(ctx.settings.write("stray", 1)).rejects.toThrow(/not declared/);
  });

  it("rejects the guest promise with the message of a throwing host member", async () => {
    const host = createFakeHost();
    host.ctx.storage.global.get = () => {
      throw new Error("boom");
    };
    const { ctxReady } = wireCapturingCtx(host);
    const ctx = await ctxReady;

    await expect(ctx.storage.global.get("k", isObject)).rejects.toThrow("boom");
  });

  it("rejects in-flight guest calls when the bridge is disposed", async () => {
    const host = createFakeHost();
    host.ctx.services.ports.allocate = () => new Promise<number>(() => {});
    const { bridge, ctxReady } = wireCapturingCtx(host);
    const ctx = await ctxReady;

    const pending = ctx.services.ports.allocate("k");
    await flush();
    bridge.dispose();

    await expect(pending).rejects.toThrow(/disposed/);
  });

  it("proxies a file-open handler: the request crosses, the verdict comes back", async () => {
    const seen: string[] = [];
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        ctx.openers.register({
          id: "peek",
          label: "Peek",
          open: async ({ path }) => {
            seen.push(path);
            return path.endsWith(".md");
          },
        });
      },
    };
    const { host, bridge } = wire(plugin);
    await bridge.activated;

    // The host holds a PROXY tagged with the plugin's identity, not the fn.
    expect(host.fileOpeners.map((h) => ({ id: h.id, label: h.label }))).toEqual([
      { id: "peek", label: "Peek" },
    ]);
    await expect(host.fileOpeners[0].open({ path: "/a/readme.md" })).resolves.toBe(
      true,
    );
    await expect(host.fileOpeners[0].open({ path: "/a/logo.png" })).resolves.toBe(
      false,
    );
    expect(seen).toEqual(["/a/readme.md", "/a/logo.png"]);
  });

  it("a throwing realm handler rejects the proxy — the chain logs and declines", async () => {
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        ctx.openers.register({
          id: "boom",
          label: "Boom",
          open: async () => {
            throw new Error("realm broke");
          },
        });
      },
    };
    const { host, bridge } = wire(plugin);
    await bridge.activated;

    await expect(host.fileOpeners[0].open({ path: "/x" })).rejects.toThrow(
      "realm broke",
    );
  });

  it("asks a guest's agent for its models: the question crosses, the list comes back", async () => {
    const seen: ModelCatalogInput[] = [];
    let answer = (): ModelCatalog => ({ models: [] });
    const { host, bridge } = wire({
      activate(ctx) {
        ctx.agents.register({
          id: "ag",
          label: "Ag",
          detect: { bin: "ag" },
          hooks: {
            "models.list": async (input) => {
              seen.push(input);
              return answer();
            },
          },
        });
      },
    });
    await bridge.activated;
    const list = present(host.agents[0].hooks["models.list"], "the models.list hook");
    const input = { workspace: W1, cwd: "/repo", cliVersion: "1.2.3" };
    const alpha = { id: "alpha", label: "Alpha", version: "2", efforts: [{ id: "high", label: "High" }], defaultEffort: "high" };

    const kept = { ...alpha, apiKey: "secret" };
    answer = () => ({ models: [kept], defaultId: "alpha" });
    await expect(list(input)).resolves.toEqual({ models: [alpha], defaultId: "alpha" });
    expect(seen).toEqual([input]);
    answer = () => ({ models: [] });
    await expect(list(input)).resolves.toEqual({ models: [] });
    // Neither a malformed list nor a failure reads as an empty one.
    answer = () => ({ models: [{ ...alpha, label: "" }] });
    await expect(list(input)).rejects.toThrow("malformed");
    answer = () => {
      throw new Error("not signed in");
    };
    await expect(list(input)).rejects.toThrow("not signed in");
  });

  it("an external overlay crosses as an iframe document; visibility follows", async () => {
    const plugin: KeepDeckPlugin = {
      activate(ctx) {
        ctx.ui.registerOverlay({ id: "viewer", iframe: "ui/viewer.html" });
        ctx.ui.setOverlayVisible("viewer", true);
      },
    };
    const { host, bridge } = wire(plugin);
    await bridge.activated;
    await flush();

    expect(host.overlays).toEqual([{ id: "viewer", iframe: "ui/viewer.html" }]);
    expect(host.overlayVisibility).toEqual([["viewer", true]]);
  });

  it("an external overlay refuses the Component variant, synchronously", async () => {
    const { bridge, ctxReady } = wireCapturingCtx();
    await bridge.activated;
    const ctx = await ctxReady;

    expect(() =>
      ctx.ui.registerOverlay({ id: "viewer", Component: () => null }),
    ).toThrow("iframe");
  });
});
