import { describe, expect, it } from "vitest";
import type { ForkPlanInput } from "@keepdeck/plugin-api";
import { kimiForkPlan, wdKey, type ForkPorts } from "./fork";
import { present } from "@keepdeck/plugin-api/testing";

const HOME = "/Users/u/.kimi-code";
const SRC_DIR = `${HOME}/sessions/wd_a_3c3646ae2a28/session_orig-1`;

const STATE = {
  createdAt: "2026-07-18T18:22:16.068Z",
  title: "auth investigation",
  isCustomTitle: false,
  agents: {
    main: {
      homedir: `${SRC_DIR}/agents/main`,
      type: "main",
      parentAgentId: null,
    },
  },
  custom: {},
  workDir: "/old/place",
  lastPrompt: "hi",
};

interface Fx {
  ctx: ForkPorts;
  writes: Map<string, string>;
  copies: [string, string][];
  appends: [string, string][];
  removed: string[];
}

/** A realistic session tree: wire + blobs (pasted image) + a subagent's own
 * wire + logs — the store shape a fork must clone WHOLE. */
const TREE: Record<string, { name: string; kind: "file" | "dir" }[]> = {
  [SRC_DIR]: [
    { name: "state.json", kind: "file" },
    { name: "agents", kind: "dir" },
    { name: "logs", kind: "dir" },
  ],
  [`${SRC_DIR}/agents`]: [
    { name: "main", kind: "dir" },
    { name: "agent-2", kind: "dir" },
  ],
  [`${SRC_DIR}/agents/main`]: [
    { name: "wire.jsonl", kind: "file" },
    { name: "blobs", kind: "dir" },
  ],
  [`${SRC_DIR}/agents/main/blobs`]: [{ name: "img1", kind: "file" }],
  [`${SRC_DIR}/agents/agent-2`]: [{ name: "wire.jsonl", kind: "file" }],
  [`${SRC_DIR}/logs`]: [{ name: "kimi-code.log", kind: "file" }],
};

/** Each agent's wire as the store holds it: a runtime binding to the OLD
 * workspace, and on main the saved prompt of the old directory. */
const OLD_WS = "wd_a_3c3646ae2a28";
const WIRES: Record<string, string> = {
  [`${SRC_DIR}/agents/main/wire.jsonl`]: [
    { type: "metadata", protocol_version: "1.5" },
    { type: "profile.bind", agentId: "main", modelAlias: "k3", thinkingEffort: "high", systemPrompt: "dir is /old/place", time: 1 },
    { type: "runtime.set_binding", workspaceId: OLD_WS, runtimeId: "local", agentId: "main", time: 2 },
    { type: "turn.prompt", input: "hi", time: 3 },
  ].map((r) => JSON.stringify(r)).join("\n") + "\n",
  [`${SRC_DIR}/agents/agent-2/wire.jsonl`]:
    [
      { type: "runtime.set_binding", workspaceId: OLD_WS, runtimeId: "local", time: 4 },
      { type: "profile.bind", modelAlias: "the-subagents", thinkingEffort: "low", time: 5 },
    ].map((r) => JSON.stringify(r)).join("\n") + "\n",
};

function fixture(
  stateText: string | null = JSON.stringify(STATE),
  /** Makes a read of a written file disagree with what was written. Unset,
   * reads serve the written bytes — what the landing guard checks against. */
  landedOverride?: string,
  /** The host's window size for a wire read — small, it makes the fork walk
   * a wire window by window. */
  windowBytes = Infinity,
): Fx {
  const writes = new Map<string, string>();
  const copies: [string, string][] = [];
  const appends: [string, string][] = [];
  const removed: string[] = [];
  const ctx: ForkPorts = {
    services: {
      fs: {
        readFile: async (path, opts) => {
          const wire = WIRES[path];
          if (wire !== undefined) {
            const offset = opts?.offset ?? 0;
            const text = wire.slice(offset, offset + windowBytes);
            return {
              path,
              text,
              isBinary: false,
              size: wire.length,
              truncated: offset + text.length < wire.length,
              readBytes: text.length,
            };
          }
          const written =
            landedOverride !== undefined && writes.has(path)
              ? landedOverride
              : (writes.get(path) ?? stateText);
          return {
            path,
            text: written,
            isBinary: written === null,
            size: written?.length ?? 0,
            truncated: false,
            readBytes: written?.length ?? 0,
          };
        },
        readDir: async (path) =>
          (TREE[path] ?? []).map((entry) => ({
            ...entry,
            path: `${path}/${entry.name}`,
          })),
      },
      fsWrite: {
        writeFile: async (path, text) => {
          writes.set(path, text);
        },
        copyFile: async (src, dst) => {
          copies.push([src, dst]);
        },
        appendLine: async (path, line) => {
          appends.push([path, line]);
        },
        remove: async (path) => {
          removed.push(path);
        },
      },
    },
  };
  return { ctx, writes, copies, appends, removed };
}

const forkInput = (cwd: string): ForkPlanInput => ({
  paneId: "pane-1",
  workspace: { id: "ws-1", instance: "wsi-1" } as ForkPlanInput["workspace"],
  cwd,
  sessionId: "session_orig-1",
  sourceCwd: "/old/place",
  transcriptPath: `${SRC_DIR}/agents/main/wire.jsonl`,
});

describe("wdKey", () => {
  it("matches kimi's real store folder for a probed directory", async () => {
    // Golden pair observed live on kimi 0.27: this exact directory files
    // under this exact wd key (sha256 prefix + lowercased basename).
    expect(await wdKey("/Users/artem/Projects/KeepDeck/Workspace")).toBe(
      "wd_workspace_7dfa19e1d90d",
    );
  });
});

  it("derives every key exactly as kimi's own encodeWorkDirKey does", async () => {
    // Each pair computed by running kimi 2.7.2's own
    // `_base/utils/workdir-slug.ts` on the path — not by this plugin's rule.
    const kimis: [string, string][] = [
      ["/Users/u/a  b", "wd_a-b_0ab72c7b99d7"],
      ["/Users/u/(wip)", "wd_wip_d4733882dacb"],
      ["/Users/u/Пример", "wd_workspace_b9c63975d53b"],
      ["/Users/u/C++ Projects", "wd_c-projects_c90214fc7722"],
      ["/Users/u/My Project", "wd_my-project_9ff7252fa05d"],
      ["/Users/u/проект", "wd_workspace_0f1775ad2896"],
      [`/Users/u/${"a".repeat(60)}`, `wd_${"a".repeat(40)}_e2b624f7618f`],
      [`/Users/u/${"x".repeat(39)}-tail`, `wd_${"x".repeat(39)}_599e7e5f980a`],
      // Leading dashes go before the cut, so forty letters survive it.
      [`/Users/u/((${"b".repeat(45)}`, `wd_${"b".repeat(40)}_84bf020baffc`],
      ["C:\\Users\\u\\Win Dir\\", "wd_win-dir_1ecca2a8fbd1"],
      ["/Users/u/kd-KeepDeck-11", "wd_kd-keepdeck-11_90a896739319"],
      ["/Users/u/..", "wd_workspace_eca51d1bd9ba"],
      ["/", "wd_workspace_e3b0c44298fc"],
    ];
    for (const [cwd, key] of kimis) expect(await wdKey(cwd), cwd).toBe(key);
  });

  it("files a directory named with a trailing slash where it files without one", async () => {
    expect(await wdKey("/Users/u/kd-KeepDeck-11/")).toBe("wd_kd-keepdeck-11_90a896739319");
  });

describe("kimiForkPlan", () => {
  it("clones the session under a fresh id: patched state, wire copy, index line", async () => {
    const fx = fixture();
    const { sessionId: newId, pair } = await kimiForkPlan(fx.ctx, forkInput("/new/target"));

    // The main agent's pair, which the clone itself no longer binds.
    expect(pair).toEqual({ id: "k3", effort: "high" });
    expect(newId).toMatch(/^session_[0-9a-f-]{36}$/);
    const dstDir = `${HOME}/sessions/${await wdKey("/new/target")}/${newId}`;

    const state = JSON.parse(present(fx.writes.get(`${dstDir}/state.json`), "the entry for `${dstDir}/state.json`"));
    expect(state.workDir).toBe("/new/target"); // the resume gate
    expect(state.agents.main.homedir).toBe(`${dstDir}/agents/main`);
    expect(state.title).toBe("auth investigation"); // everything else survives

    // The wire is rewritten, not copied: it names the old workspace.
    expect(fx.writes.has(`${dstDir}/agents/main/wire.jsonl`)).toBe(true);

    expect(fx.appends).toHaveLength(1);
    expect(fx.appends[0][0]).toBe(`${HOME}/session_index.jsonl`);
    expect(JSON.parse(fx.appends[0][1])).toEqual({
      sessionId: newId,
      sessionDir: dstDir,
      workDir: "/new/target",
    });
  });

  it("forks a session of the NEWER schema, which names the directory `cwd`", async () => {
    // Every session kimi has written since 0.38 is this shape: no `workDir`,
    // a top-level `cwd` instead. Requiring the old key made all of them
    // unforkable — the layout gate fired, correctly and uselessly, on a
    // field that had merely been renamed.
    const { workDir: _gone, ...rest } = STATE;
    const fx = fixture(JSON.stringify({ ...rest, cwd: "/old/place" }));

    const { sessionId: newId } = await kimiForkPlan(fx.ctx, forkInput("/new/target"));
    const dstDir = `${HOME}/sessions/${await wdKey("/new/target")}/${newId}`;
    const state = JSON.parse(present(fx.writes.get(`${dstDir}/state.json`), "the entry for `${dstDir}/state.json`"));

    // Patched under the key this session actually uses...
    expect(state.cwd).toBe("/new/target");
    // ...and the older key is NOT invented: a clone carrying a field its own
    // era never wrote would lie about which era it is.
    expect("workDir" in state).toBe(false);
    expect(state.agents.main.homedir).toBe(`${dstDir}/agents/main`);

    // The index line keeps its own name whatever the state file calls it —
    // kimi refuses a line that does not carry `workDir`.
    expect(JSON.parse(fx.appends[0][1])).toEqual({
      sessionId: newId,
      sessionDir: dstDir,
      workDir: "/new/target",
    });
  });

  it("still refuses a state file that names the directory in NEITHER key", async () => {
    // The gate is not weakened, only widened: a layout that names the
    // working directory some third way must still fail loudly rather than
    // fork a session that opens somewhere unknown.
    const { workDir: _gone, ...rest } = STATE;
    const fx = fixture(JSON.stringify(rest));

    await expect(kimiForkPlan(fx.ctx, forkInput("/t"))).rejects.toThrow(
      "layout changed",
    );
    expect(fx.writes.size).toBe(0);
    expect(fx.appends).toHaveLength(0);
  });

  it("rejects without a transcript path or on a foreign layout — zero writes", async () => {
    const fx = fixture();
    await expect(
      kimiForkPlan(fx.ctx, { ...forkInput("/t"), transcriptPath: undefined }),
    ).rejects.toThrow("no recorded transcript path");
    await expect(
      kimiForkPlan(fx.ctx, {
        ...forkInput("/t"),
        transcriptPath: "/odd/place/wire.jsonl",
      }),
    ).rejects.toThrow("unexpected store layout");
    // A WELL-FORMED store path whose embedded session id belongs to a
    // DIFFERENT session — the guard's second branch. Cloning it would fork
    // someone else's history under this session's name.
    await expect(
      kimiForkPlan(fx.ctx, {
        ...forkInput("/t"),
        transcriptPath: `${HOME}/sessions/wd_a_3c3646ae2a28/session_OTHER/agents/main/wire.jsonl`,
      }),
    ).rejects.toThrow("unexpected store layout");
    expect(fx.writes.size).toBe(0);
    expect(fx.appends).toHaveLength(0);
  });

  it("takes a source filed in an app-made workspace's wm_ bucket past its layout gate", async () => {
    const fx = fixture();
    const outcome = await kimiForkPlan(fx.ctx, {
      ...forkInput("/t"),
      transcriptPath: `${HOME}/sessions/wm_0b9d5c1e-2f4a-4c55-9a51-2a8f0f6f1c11/session_orig-1/agents/main/wire.jsonl`,
    }).then(
      () => "forked",
      (error: unknown) => String(error),
    );
    expect(outcome).not.toContain("unexpected store layout");
  });

  it("refuses a state.json that is JSON but no object — zero writes", async () => {
    for (const text of ["null", "[]", "7", '"state"']) {
      const fx = fixture(text);
      await expect(kimiForkPlan(fx.ctx, forkInput("/t"))).rejects.toThrow("state.json is not a JSON object");
      expect(fx.writes.size).toBe(0);
    }
  });

  it("rejects when state.json lost the fields the gate depends on", async () => {
    const fx = fixture(JSON.stringify({ title: "x" }));
    await expect(kimiForkPlan(fx.ctx, forkInput("/t"))).rejects.toThrow(
      "layout changed",
    );
    expect(fx.writes.size).toBe(0);
  });

  it("clones the WHOLE session tree — blobs, subagents, logs — never a fixed file list", async () => {
    const fx = fixture();
    const { sessionId: newId } = await kimiForkPlan(fx.ctx, forkInput("/new/target"));
    const dstDir = `${HOME}/sessions/${await wdKey("/new/target")}/${newId}`;
    const dsts = fx.copies.map(([, dst]) => dst);
    expect(dsts).toContain(`${dstDir}/agents/main/blobs/img1`);
    expect(dsts).toContain(`${dstDir}/logs/kimi-code.log`);
    expect(fx.writes.has(`${dstDir}/agents/agent-2/wire.jsonl`)).toBe(true);
    // The source state.json is NOT copied — its patched version is written.
    expect(dsts).not.toContain(`${dstDir}/state.json`);
    expect(fx.writes.has(`${dstDir}/state.json`)).toBe(true);
  });

  it("rebases every agent's wire onto the clone, the main one's prompt dropped", async () => {
    const fx = fixture(JSON.stringify(STATE), undefined, 7);
    const { sessionId: newId } = await kimiForkPlan(fx.ctx, forkInput("/new/target"));
    const ws = await wdKey("/new/target");
    const dstDir = `${HOME}/sessions/${ws}/${newId}`;
    const records = (agent: string) =>
      present(fx.writes.get(`${dstDir}/agents/${agent}/wire.jsonl`), "the entry for `${dstDir}/agents/${agent}/wire.jsonl`").trimEnd().split("\n").map((l) => JSON.parse(l));

    // Read window by window (7 bytes here), written back whole and in order.
    const main = records("main");
    expect(main.map((r) => r.type)).toEqual(["metadata", "config.update", "runtime.set_binding", "turn.prompt"]);
    expect(main[2].workspaceId).toBe(ws);
    expect(JSON.stringify(main)).not.toContain("/old/place");
    expect(records("agent-2")[0].workspaceId).toBe(ws);
  });

  it("refuses a wire it cannot read rather than cloning half of it", async () => {
    const fx = fixture();
    const fs = fx.ctx.services.fs;
    const original = fs.readFile;
    fs.readFile = async (path, opts) =>
      path.endsWith("wire.jsonl")
        ? { path, text: null, isBinary: true, size: 9, truncated: false, readBytes: 0 }
        : original(path, opts);
    await expect(kimiForkPlan(fx.ctx, forkInput("/t"))).rejects.toThrow("is unreadable");
    expect(fx.appends).toHaveLength(0);
  });

  it("a state-write failure leaves the index un-appended — activation lands last", async () => {
    const fx = fixture();
    fx.ctx.services.fsWrite.writeFile = async () => {
      throw new Error("disk full at state");
    };
    await expect(kimiForkPlan(fx.ctx, forkInput("/t"))).rejects.toThrow(
      "disk full at state",
    );
    // Inert conversation files may exist; the ACTIVATING index line must not.
    expect(fx.appends).toHaveLength(0);
  });

  it("a mid-sequence write failure leaves nothing resumable — state and index land last", async () => {
    const fx = fixture();
    // A conversation-file copy fails midway: the clone must stay inert.
    fx.ctx.services.fsWrite.copyFile = async () => {
      throw new Error("disk full");
    };

    await expect(kimiForkPlan(fx.ctx, forkInput("/t"))).rejects.toThrow("disk full");
    // The activation artifacts never landed: no state.json, no index line.
    expect([...fx.writes.keys()].some((path) => path.endsWith("/state.json"))).toBe(false);
    expect(fx.appends).toHaveLength(0);
    // And the throw leaves the store as it was: the half-made clone goes.
    expect(fx.removed).toHaveLength(1);
    expect(fx.removed[0]).toMatch(new RegExp(`^${HOME}/sessions/${await wdKey("/t")}/session_[0-9a-f-]{36}$`));
  });

  it("refuses a clone that landed anywhere but the requested target", async () => {
    // The store reports a different workDir than the one we wrote — our
    // operation failed, however healthy the return value would look.
    const fx = fixture(
      JSON.stringify(STATE),
      JSON.stringify({ ...STATE, workDir: "/somewhere/else" }),
    );

    await expect(kimiForkPlan(fx.ctx, forkInput("/t"))).rejects.toThrow(
      "landed in /somewhere/else, not /t",
    );
    // Never activated: no index line, so kimi never lists the bad clone.
    expect(fx.appends).toHaveLength(0);
  });

  it("refuses when the clone's state is unreadable rather than trusting the write", async () => {
    const fx = fixture(JSON.stringify(STATE), "{ not json");

    await expect(kimiForkPlan(fx.ctx, forkInput("/t"))).rejects.toThrow(
      "an unreadable state",
    );
    expect(fx.appends).toHaveLength(0);
  });
});
