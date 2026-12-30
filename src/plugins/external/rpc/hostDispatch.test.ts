import { describe, expect, it, vi } from "vitest";
import {
  MIN_COMPATIBLE_API_VERSION,
  type FileOpenHandler,
  type GitBlob,
  type GitDiff,
  type PluginKV,
  type PluginSessionHandle,
  type PluginSettings,
  type SpawnPlanOutput,
  type SpeechCapture,
  type WorkspaceRef,
} from "@keepdeck/plugin-api";
import { createHostDispatch } from "./hostDispatch";
import { dispatchHarness as harness } from "./hostDispatch.testSupport";
import { fakePluginContext } from "../../pluginContext.testSupport";
import type { WireAgentHistoryCall } from "./protocol";
import { decodeHookCall } from "./decode";
import { present, speechCapture, speechTranscript } from "@keepdeck/plugin-api/testing";

/**
 * The agent-hook proxy across the RPC seam: `agents.register` turns the
 * guest's declared hook NAMES into host-side proxies; invoking one pushes a
 * `hook:<id>` call into the realm and the correlated `agents.hookResult`
 * settles it — with the mutated output sanitized before it touches the
 * caller's object (the realm's word shapes a spawn).
 */

const entry = {
  id: "gemini",
  label: "Gemini",
  detect: { bin: "gemini" },
  hookNames: ["spawn.plan", "definitely.not.a.hook"],
};

const output = (): SpawnPlanOutput => ({ command: "gemini", args: [], env: [] });

describe("workspace storage over the RPC seam", () => {
  const ref: WorkspaceRef = { id: "ws-1", instance: "instance-1" };

  it("forwards the exact workspace lifetime on every operation", async () => {
    // `get<T>` lets its caller name T, so the one answer a typed fake can
    // give for every T is "nothing stored"; the seam under test is the ref.
    const kv: PluginKV = {
      get: vi.fn(async () => undefined),
      set: vi.fn(async () => {}),
      delete: vi.fn(async () => {}),
    };
    const workspace = vi.fn(() => kv);
    const dispatch = createHostDispatch(
      fakePluginContext({ storage: { workspace } }),
      () => {},
    );

    await expect(
      dispatch.call("storage.workspace.get", [ref, "key"]),
    ).resolves.toBeUndefined();
    expect(kv.get).toHaveBeenCalledWith("key", expect.any(Function));
    await dispatch.call("storage.workspace.set", [ref, "key", 42]);
    await dispatch.call("storage.workspace.delete", [ref, "key"]);

    expect(workspace).toHaveBeenCalledTimes(3);
    expect(workspace).toHaveBeenNthCalledWith(1, ref);
    expect(workspace).toHaveBeenNthCalledWith(2, ref);
    expect(workspace).toHaveBeenNthCalledWith(3, ref);
    expect(kv.set).toHaveBeenCalledWith("key", 42);
    expect(kv.delete).toHaveBeenCalledWith("key");
  });

  it("rejects the pre-API-21 wsId-only shape", async () => {
    const workspace = vi.fn();
    const dispatch = createHostDispatch(
      fakePluginContext({ storage: { workspace } }),
      () => {},
    );

    await expect(
      dispatch.call("storage.workspace.get", ["ws-1", "key"]),
    ).rejects.toThrow(/lifetime ref/);
    expect(workspace).not.toHaveBeenCalled();
  });
});

describe("workspace directories, moves and copies over the RPC seam", () => {
  it("asks for a directory by the exact workspace lifetime, and refuses a bare id", async () => {
    const dir = vi.fn(async () => "/home/plugin-workspaces/p/ws-1");
    const dispatch = createHostDispatch(fakePluginContext({ workspaces: { dir } }), () => {});
    const ref: WorkspaceRef = { id: "ws-1", instance: "instance-1" };
    await expect(dispatch.call("workspaces.dir", [ref])).resolves.toBe("/home/plugin-workspaces/p/ws-1");
    expect(dir).toHaveBeenCalledWith(ref);
    await expect(dispatch.call("workspaces.dir", ["ws-1"])).rejects.toThrow(/lifetime ref/);
    expect(dir).toHaveBeenCalledTimes(1);
  });

  it("carries a move's two paths, and only strings", async () => {
    const move = vi.fn(async () => {});
    const dispatch = createHostDispatch(fakePluginContext({ services: { fsWrite: { move } } }), () => {});
    await dispatch.call("services.fsWrite.move", ["/a", "/b"]);
    expect(move).toHaveBeenCalledWith("/a", "/b");
    await expect(dispatch.call("services.fsWrite.move", ["/a", 7])).rejects.toThrow();
    expect(move).toHaveBeenCalledTimes(1);
  });

  it("carries a directory copy's two paths, and only strings", async () => {
    const copyDir = vi.fn(async () => {});
    const dispatch = createHostDispatch(fakePluginContext({ services: { fsWrite: { copyDir } } }), () => {});
    await dispatch.call("services.fsWrite.copyDir", ["/staged/skills", "/built/skills"]);
    expect(copyDir).toHaveBeenCalledWith("/staged/skills", "/built/skills");
    await expect(dispatch.call("services.fsWrite.copyDir", [7, "/built/skills"])).rejects.toThrow();
    expect(copyDir).toHaveBeenCalledTimes(1);
  });
});

describe("agent hooks over the RPC seam", () => {
  it("proxies only the contract's hook names", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, entry]);
    expect(Object.keys(h.agent().hooks)).toEqual(["spawn.plan"]);
  });

  it("carries fork.plan as a first-class hook", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [
      1,
      { ...entry, hookNames: ["fork.plan"] },
    ]);
    expect(Object.keys(h.agent().hooks)).toEqual(["fork.plan"]);
  });

  it("carries bare.plan, so an external agent can declare its bare floor too", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [
      1,
      { ...entry, hookNames: ["bare.plan"] },
    ]);
    expect(Object.keys(h.agent().hooks)).toEqual(["bare.plan"]);
  });

  it("an icon crosses in the contract's exact shape, extras stripped", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [
      1,
      {
        ...entry,
        icon: {
          viewBox: "0 0 24 24",
          paths: [
            {
              d: "M0 0h24v24H0z",
              color: "#D97757",
              fillRule: "evenodd",
              onload: "alert(1)",
            },
          ],
          onload: "alert(1)",
        },
      },
    ]);
    expect(h.agent().icon).toEqual({
      viewBox: "0 0 24 24",
      paths: [{ d: "M0 0h24v24H0z", color: "#D97757", fillRule: "evenodd" }],
    });
  });

  it("an icon with no valid layer drops without refusing the registration", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [
      1,
      { ...entry, icon: { viewBox: "0 0 24 24", paths: [{ d: 42 }, "junk"] } },
    ]);
    expect(h.agent().icon).toBeUndefined();
    expect(h.agent().id).toBe("gemini");
  });

  it("off-shape layers and attributes drop, the valid layers stay", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [
      1,
      {
        ...entry,
        icon: {
          viewBox: "0 0 24 24",
          paths: [
            { d: "M0 0h24v24H0z", color: 0xd97757, fillRule: "inherit" },
            { d: 42 },
            { d: "M2 2h20v20H2z", color: "#F1ECEC" },
          ],
        },
      },
    ]);
    expect(h.agent().icon).toEqual({
      viewBox: "0 0 24 24",
      paths: [{ d: "M0 0h24v24H0z" }, { d: "M2 2h20v20H2z", color: "#F1ECEC" }],
    });
  });

  it("round-trips: push out, hookResult back, output mutated in place", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, entry]);

    const out = output();
    const running = present(h.agent().hooks["spawn.plan"], "the spawn.plan hook")(
      {
        paneId: "pane-1",
        workspace: { id: "ws-1", instance: "workspace-instance-1" },
        cwd: "/repo",
      },
      out,
    );
    expect(h.pushes).toHaveLength(1);
    const { channel, payload } = h.pushes[0];
    expect(channel).toMatch(/^hook:\d+$/);
    expect(decodeHookCall(payload).agentId).toBe("gemini");

    const id = Number(channel.slice("hook:".length));
    await h.dispatch.call("agents.hookResult", [
      id,
      { ok: true, output: { command: "gemini", args: ["--fast"], env: [["A", "1"]] } },
    ]);
    await running;
    expect(out.args).toEqual(["--fast"]);
    expect(out.env).toEqual([["A", "1"]]);
  });

  it("a fork's discard crosses as plain path lists; anything else is malformed", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, { ...entry, hookNames: ["fork.plan"] }]);
    const forkInput = {
      paneId: "pane-1",
      workspace: { id: "ws-1", instance: "workspace-instance-1" },
      cwd: "/repo",
      sessionId: "S",
      sourceCwd: "/old",
    };
    const answer = async (discard: unknown) => {
      const out = output();
      const running = present(h.agent().hooks["fork.plan"], "the fork.plan hook")(forkInput, out);
      const id = Number(h.pushes[h.pushes.length - 1].channel.slice("hook:".length));
      await h.dispatch.call("agents.hookResult", [
        id,
        { ok: true, output: { command: "gemini", args: [], env: [], discard } },
      ]);
      await running;
      return out;
    };
    const out = await answer({ onceStarted: ["/s/S.jsonl"], extra: "stripped" });
    expect(out.discard).toEqual({ onceStarted: ["/s/S.jsonl"] });
    await expect(answer({ ifNeverStarted: [{ path: "/" }] })).rejects.toThrow("malformed");
    await expect(answer("rm -rf /")).rejects.toThrow("malformed");
  });

  it("a plan's word that it starts in YOLO crosses as a boolean; anything else is malformed", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, entry]);
    const input = { paneId: "pane-1", workspace: { id: "ws-1", instance: "workspace-instance-1" }, cwd: "/repo" };
    const answer = async (yolo: unknown) => {
      const out = output();
      const running = present(h.agent().hooks["spawn.plan"], "the spawn.plan hook")(input, out);
      const id = Number(h.pushes[h.pushes.length - 1].channel.slice("hook:".length));
      await h.dispatch.call("agents.hookResult", [id, { ok: true, output: { command: "gemini", args: [], env: [], yolo } }]);
      await running;
      return out;
    };
    expect((await answer(true)).yolo).toBe(true);
    expect((await answer(false)).yolo).toBeUndefined();
    await expect(answer("yes")).rejects.toThrow("malformed");
  });

  it("returns only a recognised scope for a role installed by the guest", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, entry]);
    const input = { paneId: "pane-1", workspace: { id: "ws-1", instance: "workspace-instance-1" }, cwd: "/repo", role: "Review." };
    const answer = async (roleCoverage: unknown) => {
      const out = output();
      const running = present(h.agent().hooks["spawn.plan"], "the spawn.plan hook")(input, out);
      const id = Number(h.pushes[h.pushes.length - 1].channel.slice("hook:".length));
      await h.dispatch.call("agents.hookResult", [id, { ok: true, output: { ...out, roleCoverage } }]);
      await running;
      return out.roleCoverage;
    };
    expect(await answer("process")).toBe("process");
    expect(await answer("conversation")).toBe("conversation");
    await expect(answer(true)).rejects.toThrow("malformed");
  });

  it("carries a guest's word that its own process has the chosen model, and no other", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, entry]);
    const choice = { id: "alpha", effort: "high" };
    const input = { paneId: "pane-1", workspace: { id: "ws-1", instance: "workspace-instance-1" }, cwd: "/repo", modelChoice: choice };
    const answer = async (modelDelivery: unknown) => {
      const out = output();
      const running = present(h.agent().hooks["spawn.plan"], "the spawn.plan hook")(input, out);
      const id = Number(h.pushes[h.pushes.length - 1].channel.slice("hook:".length));
      await h.dispatch.call("agents.hookResult", [id, { ok: true, output: { ...out, modelDelivery } }]);
      await running;
      return out.modelDelivery;
    };
    expect(await answer({ choice: { ...choice, extra: 1 }, via: "process", extra: 1 })).toEqual({ choice, via: "process" });
    expect(await answer({ choice: { id: "alpha" }, via: "process" })).toEqual({ choice: { id: "alpha" }, via: "process" });
    // A native adapter belongs to a built-in plugin.
    await expect(answer({ choice, via: "native" })).rejects.toThrow("malformed");
    await expect(answer({ choice: { id: "" }, via: "process" })).rejects.toThrow("malformed");
    await expect(answer({ choice: { id: "alpha", effort: "" }, via: "process" })).rejects.toThrow("malformed");
  });

  it("a malformed realm output rejects instead of reaching the spawn", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, entry]);
    const running = present(h.agent().hooks["spawn.plan"], "the spawn.plan hook")(
      {
        paneId: "pane-1",
        workspace: { id: "ws-1", instance: "workspace-instance-1" },
        cwd: "/repo",
      },
      output(),
    );
    const id = Number(h.pushes[0].channel.slice("hook:".length));
    await h.dispatch.call("agents.hookResult", [
      id,
      // args smuggling a non-string — must never reach argv.
      { ok: true, output: { command: "gemini", args: [{ evil: true }], env: [] } },
    ]);
    await expect(running).rejects.toThrow("malformed");
  });

  it("dispose fails hooks still in flight", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, entry]);
    const running = present(h.agent().hooks["spawn.plan"], "the spawn.plan hook")(
      {
        paneId: "pane-1",
        workspace: { id: "ws-1", instance: "workspace-instance-1" },
        cwd: "/repo",
      },
      output(),
    );
    h.dispatch.dispose();
    await expect(running).rejects.toThrow("disposed");
  });
});

describe("agent history over the RPC seam", () => {
  it("round-trips every history method and sanitizes returned data", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, { ...entry, hasHistory: true }]);
    const history = present(h.agent().history, "the agent's history");

    const listing = history.listing();
    expect(h.pushes[0].payload).toEqual({
      agentId: "gemini",
      method: "listing",
      args: [],
    } satisfies WireAgentHistoryCall);
    const stub = { sessionId: "session-1", ref: "/store/session-1", mtime: 42, size: 7 };
    await h.settleHistory(0, { stubs: [{ ...stub, ignored: true }], complete: false });
    await expect(listing).resolves.toEqual({ stubs: [stub], complete: false });

    const describe = history.describe("/store/session-1");
    await h.dispatch.call("agents.historyResult", [
      Number(h.pushes[1].channel.slice("history:".length)),
      {
        ok: true,
        value: {
          cwd: "/repo",
          title: "Session",
          transcriptPath: "/transcript",
        },
      },
    ]);
    await expect(describe).resolves.toEqual({
      cwd: "/repo",
      title: "Session",
      transcriptPath: "/transcript",
    });

    const content = history.content("/store/session-1");
    await h.dispatch.call("agents.historyResult", [
      Number(h.pushes[2].channel.slice("history:".length)),
      { ok: true, value: "searchable text" },
    ]);
    await expect(content).resolves.toBe("searchable text");

    const page = { offset: 5, limit: 20 };
    const transcript = history.transcriptPage("/store/session-1", page);
    expect(h.pushes[3].payload).toEqual({
      agentId: "gemini",
      method: "transcriptPage",
      args: ["/store/session-1", page],
    } satisfies WireAgentHistoryCall);
    await h.settleHistory(3, { entries: [{ role: "assistant", text: "Hello", ignored: true }] });
    await expect(transcript).resolves.toEqual({ entries: [{ role: "assistant", text: "Hello" }] });
  });

  it("rejects malformed history data and fails reads still in flight on dispose", async () => {
    const malformed = harness();
    await malformed.dispatch.call("agents.register", [
      1,
      { ...entry, hasHistory: true },
    ]);
    const listing = present(malformed.agent().history, "the agent's history").listing();
    await malformed.dispatch.call("agents.historyResult", [
      Number(malformed.pushes[0].channel.slice("history:".length)),
      { ok: true, value: { stubs: [{ sessionId: "session-1" }], complete: true } },
    ]);
    await expect(listing).rejects.toThrow("malformed");

    // An unknown extra field in facts drops at the boundary — the answer
    // is rebuilt from known fields only, never passed through.
    const junkField = harness();
    await junkField.dispatch.call("agents.register", [
      1,
      { ...entry, hasHistory: true },
    ]);
    const describing = present(junkField.agent().history, "the agent's history").describe("/store/s");
    await junkField.dispatch.call("agents.historyResult", [
      Number(junkField.pushes[0].channel.slice("history:".length)),
      { ok: true, value: { cwd: "/repo", forkedAt: "yes" } },
    ]);
    await expect(describing).resolves.toEqual({ cwd: "/repo" });

    const disposed = harness();
    await disposed.dispatch.call("agents.register", [
      1,
      { ...entry, hasHistory: true },
    ]);
    const content = present(disposed.agent().history, "the agent's history").content("/store/session-1");
    disposed.dispatch.dispose();
    await expect(content).rejects.toThrow("disposed");
  });

  it("a listing answer with a non-boolean complete fails the boundary", async () => {
    // The realm's word may never turn junk into a prune permit: anything
    // but a literal boolean complete rejects as malformed.
    const h = harness();
    await h.dispatch.call("agents.register", [
      1,
      { ...entry, hasHistory: true },
    ]);
    const history = present(h.agent().history, "the agent's history");
    const asking = history.listing();
    await h.dispatch.call("agents.historyResult", [
      Number(h.pushes[0].channel.slice("history:".length)),
      { ok: true, value: { stubs: [], complete: "yes" } },
    ]);
    await expect(asking).rejects.toThrow("malformed");
  });

  it("liveSessions is proxied only under the guest's hasLiveSessions declaration", async () => {
    const silent = harness();
    await silent.dispatch.call("agents.register", [1, entry]);
    expect(silent.agent().liveSessions).toBeUndefined();

    const declared = harness();
    await declared.dispatch.call("agents.register", [
      1,
      { ...entry, hasLiveSessions: true },
    ]);
    const asking = present(declared.agent().liveSessions, "the live-sessions capability").list();
    expect(declared.pushes[0].channel).toMatch(/^livesessions:\d+$/);
    expect(declared.pushes[0].payload).toEqual({ agentId: "gemini" });
    await declared.dispatch.call("agents.liveResult", [
      Number(declared.pushes[0].channel.slice("livesessions:".length)),
      {
        ok: true,
        value: [
          {
            sessionId: "session-1",
            kind: "background",
            name: "Fix the build",
            state: "working",
            pid: 42,
          },
        ],
      },
    ]);
    await expect(asking).resolves.toEqual([
      { sessionId: "session-1", kind: "background", name: "Fix the build", state: "working" },
    ]);
  });

  it("a live-sessions answer with junk rows fails the whole boundary", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [
      1,
      { ...entry, hasLiveSessions: true },
    ]);
    const asking = present(h.agent().liveSessions, "the live-sessions capability").list();
    await h.dispatch.call("agents.liveResult", [
      Number(h.pushes[0].channel.slice("livesessions:".length)),
      { ok: true, value: [{ sessionId: 7, kind: "background" }] },
    ]);
    await expect(asking).rejects.toThrow("malformed");
  });
});

/** Harness over the file-open surface: `openers.register` proxies the realm's
 * handler. */
function openersHarness() {
  let registered: FileOpenHandler | undefined;
  const pushes: { channel: string; payload: unknown }[] = [];
  const ctx = fakePluginContext({
    openers: {
      register: vi.fn((handler: FileOpenHandler) => {
        registered = handler;
        return { dispose() {} };
      }),
    },
  });
  const dispatch = createHostDispatch(ctx, (channel, payload) =>
    pushes.push({ channel, payload }),
  );
  return {
    dispatch,
    pushes,
    handler: () => {
      if (!registered) throw new Error("nothing registered");
      return registered;
    },
  };
}

describe("file-open handlers over the RPC seam", () => {
  it("round-trips: push out, openResult back, boolean sanitized", async () => {
    const h = openersHarness();
    await h.dispatch.call("openers.register", [1, { id: "peek", label: "Peek" }]);
    expect(h.handler().id).toBe("peek");

    const asking = h.handler().open({ path: "/repo/readme.md" });
    expect(h.pushes[0].channel).toMatch(/^open:/);
    expect(h.pushes[0].payload).toEqual({
      handlerId: "peek",
      request: { path: "/repo/readme.md" },
    });
    const id = Number(h.pushes[0].channel.slice("open:".length));
    await h.dispatch.call("openers.openResult", [id, { ok: true, handled: true }]);
    await expect(asking).resolves.toBe(true);

    // A hostile realm's word only gets to be a boolean: truthy junk = decline.
    const lying = h.handler().open({ path: "/repo/x" });
    const id2 = Number(h.pushes[1].channel.slice("open:".length));
    await h.dispatch.call("openers.openResult", [id2, { ok: true, handled: "yes" }]);
    await expect(lying).resolves.toBe(false);
  });

  it("a hung realm times out into a rejection — the click's chain moves on", async () => {
    vi.useFakeTimers();
    try {
      const h = openersHarness();
      await h.dispatch.call("openers.register", [1, { id: "peek", label: "Peek" }]);
      const asking = h.handler().open({ path: "/repo/x" });
      const failed = expect(asking).rejects.toThrow("timed out");
      await vi.advanceTimersByTimeAsync(5_000);
      await failed;
    } finally {
      vi.useRealTimers();
    }
  });

  it("a malformed openResult settles as a failure — it must NEVER strand the click", async () => {
    // The settle runs after clearTimeout: junk throwing there would leave the
    // promise pending forever, past the very timeout meant to prevent hangs.
    for (const junk of [undefined, null, 42, {}, { ok: "yes" }]) {
      const h = openersHarness();
      await h.dispatch.call("openers.register", [1, { id: "peek", label: "Peek" }]);
      const asking = h.handler().open({ path: "/repo/x" });
      const id = Number(h.pushes[0].channel.slice("open:".length));
      await h.dispatch.call("openers.openResult", [id, junk]);
      await expect(asking).rejects.toThrow(/malformed|failure/);
    }
  });

  it("a malformed hookResult settles as a failure too — same stranding shape", async () => {
    const h = harness();
    await h.dispatch.call("agents.register", [1, entry]);
    const running = present(h.agent().hooks["spawn.plan"], "the spawn.plan hook")(
      {
        paneId: "pane-1",
        workspace: { id: "ws-1", instance: "workspace-instance-1" },
        cwd: "/repo",
      },
      output(),
    );
    const id = Number(h.pushes[0].channel.slice("hook:".length));
    await h.dispatch.call("agents.hookResult", [id]); // no result arg at all
    await expect(running).rejects.toThrow("malformed");
  });

  it("dispose fails opens still in flight; a late openResult is ignored", async () => {
    const h = openersHarness();
    await h.dispatch.call("openers.register", [1, { id: "peek", label: "Peek" }]);
    const asking = h.handler().open({ path: "/repo/x" });
    h.dispatch.dispose();
    await expect(asking).rejects.toThrow("disposed");
    const id = Number(h.pushes[0].channel.slice("open:".length));
    // Settled already — the straggler must be a no-op, not a crash.
    await h.dispatch.call("openers.openResult", [id, { ok: true, handled: true }]);
  });

  it("notify passes the wire value through to ctx.notify untouched", async () => {
    const notified: unknown[] = [];
    const ctx = fakePluginContext({
      notify: (input: unknown) => notified.push(input),
    });
    const dispatch = createHostDispatch(ctx, () => {});
    const input = { title: "hi", viewId: "panel", junk: 1 };
    await dispatch.call("notify", [input]);
    await expect(dispatch.call("notify", [{ ...input, viewId: 7 }])).rejects.toThrow("notification");
    expect(notified).toEqual([input]);
    dispatch.dispose();
  });
});

it("offers no private Git operations over external RPC", async () => {
  const dispatch = createHostDispatch(fakePluginContext(), () => {});
  for (const method of ["discover", "snapshot", "graph", "waitForChange", "close"]) {
    await expect(dispatch.call(`services.gitOperations.${method}`, [])).rejects.toThrow("unknown method");
  }
  dispatch.dispose();
});

it("a late watch refusal cannot retire or signal the replacement under the same id", async () => {
  let reject!: (reason: Error) => void;
  const ready = new Promise<void>((_, fail) => { reject = fail; });
  const old = vi.fn();
  const current = vi.fn();
  const push = vi.fn();
  let staleChange!: () => void;
  const dispatch = createHostDispatch(fakePluginContext({
    services: {
      fs: { watch: (_path, change) => {
        staleChange = change;
        return { ready, dispose: old };
      } },
      git: { watch: () => ({ ready: Promise.resolve(), dispose: current }) },
    },
  }), push);
  const first = dispatch.call("services.fs.watch", [7, "/old"]);
  await dispatch.call("services.git.watch", [7, "/new"]);
  reject(new Error("denied"));
  await expect(first).rejects.toThrow("denied");
  staleChange();
  expect(push).not.toHaveBeenCalled();
  expect(old).toHaveBeenCalledOnce();
  expect(current).not.toHaveBeenCalled();
  await dispatch.call("services.git.unwatch", [7]);
  dispatch.dispose();
  expect(current).toHaveBeenCalledOnce();
  expect(old).toHaveBeenCalledOnce();
});

describe("git diffs over the RPC seam", () => {
  const diff: GitDiff = { text: "@@ -1 +1 @@\n", truncated: true };

  it("hands every plugin the GitDiff — the host loads none built before it", async () => {
    const dispatch = createHostDispatch(
      fakePluginContext({ manifest: { minApiVersion: MIN_COMPATIBLE_API_VERSION }, services: { git: { diffFile: vi.fn(async () => diff) } } }),
      () => {},
    );
    await expect(dispatch.call("services.git.diffFile", ["/repo", "a.ts"])).resolves.toEqual(diff);
  });
});

describe("a stored file over the RPC seam", () => {
  it("passes the revision through, or none for the index, and answers the blob or null", async () => {
    const blob: GitBlob = { text: "x\n", isBinary: false, truncated: false };
    const fileAt = vi.fn(async (_repo: string, file: string) => (file === "a.ts" ? blob : null));
    const dispatch = createHostDispatch(
      fakePluginContext({ services: { git: { fileAt } } }),
      () => {},
    );
    await expect(dispatch.call("services.git.fileAt", ["/repo", "a.ts", "HEAD"])).resolves.toEqual(blob);
    await expect(dispatch.call("services.git.fileAt", ["/repo", "gone.ts"])).resolves.toBeNull();
    expect(fileAt.mock.calls).toEqual([
      ["/repo", "a.ts", "HEAD"],
      ["/repo", "gone.ts", undefined],
    ]);
    await expect(dispatch.call("services.git.fileAt", ["/repo", "a.ts", 7])).rejects.toThrow("git.fileAt rev");
    dispatch.dispose();
  });
});

describe("sessions over the RPC seam", () => {
  it("a PTY landing after dispose is closed, not stored", async () => {
    const close = vi.fn(async () => {});
    let releaseSpawn!: () => void;
    const spawn = vi.fn(
      () =>
        new Promise<PluginSessionHandle>((resolve) => {
          releaseSpawn = () =>
            resolve({ id: "s-1", write: vi.fn(async () => {}), resize: vi.fn(async () => {}), close });
        }),
    );
    const ctx = fakePluginContext({ services: { sessions: { spawn } } });
    const dispatch = createHostDispatch(ctx, () => {});

    const starting = dispatch.call("services.sessions.spawn", [{ command: "x", cols: 80, rows: 24 }]);
    // The realm dies while the PTY is spawning: the sweep already ran over a
    // map the handle isn't in yet. Storing it would orphan a live process
    // group — the exact leak the speech guard closed one handler over.
    dispatch.dispose();
    releaseSpawn();
    await expect(starting).rejects.toThrow("disposed");
    expect(close).toHaveBeenCalledTimes(1);
  });

  it("a guest plugin leaving stops each of its sessions once — one it closed itself is not stopped again", async () => {
    const closes = new Map<string, ReturnType<typeof vi.fn>>();
    let next = 0;
    const spawn = vi.fn(async () => {
      const id = `s-${++next}`;
      const close = vi.fn(async () => {});
      closes.set(id, close);
      return { id, write: vi.fn(async () => {}), resize: vi.fn(async () => {}), close };
    });
    const ctx = fakePluginContext({ services: { sessions: { spawn } } });
    const dispatch = createHostDispatch(ctx, () => {});
    const opts = [{ command: "x", cols: 80, rows: 24 }];
    await dispatch.call("services.sessions.spawn", opts);
    await dispatch.call("services.sessions.spawn", opts);

    await dispatch.call("services.sessions.close", ["s-1"]);
    dispatch.dispose();

    expect(closes.get("s-1")).toHaveBeenCalledTimes(1);
    expect(closes.get("s-2")).toHaveBeenCalledTimes(1);
  });
});

describe("speech captures over the RPC seam", () => {
  function speechHarness() {
    const cancel = vi.fn(async () => {});
    const stop = vi.fn(async () => speechTranscript({ text: "", seconds: 0, level: 0 }));
    let releaseStart!: () => void;
    const startCapture = vi.fn(
      () =>
        new Promise<SpeechCapture>((resolve) => {
          releaseStart = () => resolve(speechCapture({ stop, cancel }));
        }),
    );
    const ctx = fakePluginContext({ services: { speech: { startCapture } } });
    const dispatch = createHostDispatch(ctx, () => {});
    return { dispatch, cancel, stop, releaseStart: () => releaseStart() };
  }

  it("a capture landing after dispose is cancelled, not stored", async () => {
    const h = speechHarness();
    const starting = h.dispatch.call("services.speech.start", [1]);
    // The realm dies while the device is opening: the dispose sweep runs over
    // a map this capture isn't in yet. The app holds ONE capture slot
    // process-wide, so storing it here would park a live microphone where
    // nothing can ever cancel it.
    h.dispatch.dispose();
    h.releaseStart();
    await expect(starting).rejects.toThrow("disposed");
    expect(h.cancel).toHaveBeenCalledTimes(1);
  });

  it("a throwing registration disposer cannot strand the rest of the sweep", async () => {
    const cancel = vi.fn(async () => {});
    const goodDispose = vi.fn();
    const warns: string[] = [];
    const ctx = fakePluginContext({
      log: { warn: (m: string) => warns.push(m), info: vi.fn(), error: vi.fn() },
      services: {
        speech: {
          startCapture: vi.fn(async () => speechCapture({ cancel })),
        },
      },
      settings: {
        registerSection: vi
          .fn<PluginSettings["registerSection"]>()
          .mockReturnValueOnce({
            dispose: () => {
              throw new Error("broken brace");
            },
          })
          .mockReturnValueOnce({ dispose: goodDispose }),
      },
    });
    const dispatch = createHostDispatch(ctx, () => {});

    await dispatch.call("services.speech.start", [1]);
    await dispatch.call("settings.registerSection", [1, { label: "a", fields: [] }]);
    await dispatch.call("settings.registerSection", [2, { label: "b", fields: [] }]);

    // The first registration's disposer throws. The sweep must reach the
    // second one anyway — and the mic, the scarcest resource here, is
    // cancelled before any third-party brace gets a chance to throw.
    dispatch.dispose();
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(goodDispose).toHaveBeenCalledTimes(1);
    expect(warns.some((w) => w.includes("broken brace"))).toBe(true);
  });

  it("a capture landing before dispose is stored, and dispose cancels it", async () => {
    const h = speechHarness();
    const starting = h.dispatch.call("services.speech.start", [1]);
    h.releaseStart();
    await starting;
    expect(h.cancel).not.toHaveBeenCalled();
    h.dispatch.dispose();
    expect(h.cancel).toHaveBeenCalledTimes(1);
  });
});
