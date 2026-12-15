// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgentContribution,
  Capability,
  Disposable,
  SpawnSkillsInput,
  WorkspaceRef,
} from "@keepdeck/plugin-api";
import { EMPTY_SPAWN_CONTEXT, type SpawnPlan } from "./plans";
import { rejectedResumeNext } from "../../domain/agents";
import type { Workspace } from "../../domain/deck";
import { createSpawnPluginsFake, installedPlugin, ws } from "./planTestSupport";
import {
  bindPaneSpawnSpecSession,
  buildForkSpec,
  buildResumeSpec,
  dropPaneSpawnSpec,
  markPaneResumeOrigin,
  peekPaneSpawnSpec,
  resumeDiedSilently,
  buildLivePaneSpec,
  buildStartPlan,
  askedPlanOf,
  paneSpawnFacts,
} from ".";
// Straight from the module: the barrel deliberately does not carry it.
import { isPaneSpawnSpecPending, peekPanePlanError, resetPaneSpawnSpecs } from "./cache";
import { present } from "@keepdeck/plugin-api/testing";


// A fork's discard is the host removing paths as the plugin, held natively to
// its write roots — recorded here instead of touching a disk.
const removed = vi.hoisted(() => [] as Array<[string, string]>);
vi.mock("../../ipc/pluginsFsWrite", () => ({
  pluginsFsWriteRemove: async (pluginId: string, path: string) => {
    removed.push([pluginId, path]);
  },
}));

// Staged skills are a host fact the plan build ASKS for — the worktree manager
// resolves them (and owns which directories get armed), so here it is a thunk
// and tests pick what it answers.
const skillsState = vi.hoisted(() => ({
  views: null as SpawnSkillsInput | null,
}));
const stagedSkills = () => Promise.resolve(skillsState.views);
const fake = createSpawnPluginsFake();
const plugins = fake.plugins;
const pluginRegistries = fake.registries;
const hostState = fake.state;

const ctx = {
  ...EMPTY_SPAWN_CONTEXT,
  bridgeDir: "/bridge/run-1",
  paneBridgeDir: (paneId: string) => Promise.resolve(`/bridge/run-1/${paneId}`),
};
const W1: WorkspaceRef = { id: "ws-1", instance: "workspace-instance-1" };
/** The machine's command still stands. */
const STANDS = () => true;

/** A claude-shaped agent: reporter args on spawn, --resume on resume. */
const adopting: AgentContribution = {
  id: "claude",
  label: "Claude Code",
  detect: { bin: "claude" },
  hooks: {
    "spawn.plan": (_input, output) => {
      output.args = ["--settings", "{hook}"];
    },
    "resume.plan": (input, output) => {
      output.args = ["--resume", input.sessionId];
    },
  },
};

let seen: Record<string, SpawnPlan>;

/** Let the build→cache→tick chain settle. */
const settle = async () => {
  for (let i = 0; i < 4; i++) await act(async () => {});
};

describe("the plan builders — live pane, resume, fork", () => {
  let root: Root;
  let registered: Disposable[] = [];

  const register = (agent: AgentContribution) => {
    registered.push(pluginRegistries.agents.add("test-plugin", agent));
  };

  beforeEach(() => {
    resetPaneSpawnSpecs();
    hostState.installed = [];
    skillsState.views = null;
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
  });

  afterEach(() => {
    act(() => root.unmount());
    for (const d of registered) d.dispose();
    registered = [];
  });

  /** Build every live pane's plan, the way the orchestrator's reconcile does,
   *  and collect what landed in the cache. No render: deciding what a pane
   *  runs stopped needing one. */
  const mount = async (workspaces: Workspace[]) => {
    for (const workspace of workspaces) {
      for (const pane of workspace.panes) {
        await buildLivePaneSpec(
          plugins,
          workspace,
          pane,
          ctx,
          { stagedSkills },
        );
      }
    }
    seen = {};
    for (const workspace of workspaces) {
      for (const pane of workspace.panes) {
        const spec = peekPaneSpawnSpec(pane.id);
        if (spec) seen[pane.id] = spec;
      }
    }
  };



  it("builds no plan for a pane whose worktree is still being created", async () => {
    // The plan plants a CLI's config in the directory it names. With no
    // directory resolved yet, a plan built on the workspace cwd would put it
    // in the project root — so there is no plan until the worktree exists.
    register(adopting);
    await mount(
      ws(
        [{ id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
        [
          {
            id: "team-1",
            name: "making",
            location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt/ws-1", index: 1 } },
          },
        ],
      ),
    );
    expect(seen).toEqual({});
  });

  it("every member of a team plans in the team's directory — one cwd for the whole team", async () => {
    // The hook sees the directory the plan is built for; a plugin that
    // echoes it back into argv makes the directory observable per pane.
    register({
      ...adopting,
      hooks: {
        ...adopting.hooks,
        "spawn.plan": (input, output) => {
          output.args = ["--cwd", input.cwd];
        },
      },
    });
    await mount(
      ws(
        [
          { id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
          { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
          { id: "pane-3", agentType: "claude" },
        ],
        [{ id: "team-1", name: "one", location: { kind: "attached", cwd: "/wt/one" } }],
      ),
    );
    expect(seen["pane-1"]?.args).toEqual(["--cwd", "/wt/one"]);
    expect(seen["pane-2"]?.args).toEqual(["--cwd", "/wt/one"]);
    // A pane on the root team starts in the workspace root.
    expect(seen["pane-3"]?.args).toEqual(["--cwd", "/repo"]);
  });

  it("a resume whose plan cannot be built is never degraded to a fresh conversation", async () => {
    // H6b: the conversation is the point. A resume.plan that throws marks the
    // pane failed and caches nothing — and the fresh-plan sweep leaves a
    // failed pane alone, so no bare spawn args ever reach its terminal.
    register({
      ...adopting,
      hooks: {
        ...adopting.hooks,
        "resume.plan": () => {
          throw new Error("the transcript store moved");
        },
      },
    });
    await expect(
      buildResumeSpec(plugins, "claude", { paneId: "pane-9", workspace: W1, cwd: "/repo" }, ctx, "old-id", "manual"),
    ).rejects.toThrow("the transcript store moved");
    expect(peekPaneSpawnSpec("pane-9")).toBeUndefined();
    expect(peekPanePlanError("pane-9")).toBe(true);

    await mount(ws([{ id: "pane-9", agentType: "claude" }]));
    expect(seen["pane-9"]).toBeUndefined();
    expect(peekPaneSpawnSpec("pane-9")).toBeUndefined();
  });

  it("buildResumeSpec caches a resume plan the wake can read back", async () => {
    register(adopting);
    await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-9", workspace: W1, cwd: "/repo" },
      ctx,
      "old-id",
      "restore",
    );
    expect(peekPaneSpawnSpec("pane-9")?.args).toEqual(["--resume", "old-id"]);
    expect(peekPaneSpawnSpec("pane-9")?.token).toBeDefined();
    // The failure detector's bookkeeping rides the plan.
    expect(peekPaneSpawnSpec("pane-9")?.resumeOf).toBe("old-id");
    expect(peekPaneSpawnSpec("pane-9")?.resumeOrigin).toBe("restore");
    expect(peekPaneSpawnSpec("pane-9")?.postbackMark).toBe(0);
  });

  describe("a fork's discard", () => {
    const WRITES: Capability = { kind: "fsWrite", paths: ["~/.claude/projects"] };
    const forking = (discard: unknown) =>
      register({
        ...adopting,
        hooks: {
          ...adopting.hooks,
          "fork.plan": (_input, output) => {
            output.args = ["--fork"];
            Object.assign(output, { discard });
          },
        },
      });
    const installed = (capabilities: Capability[]) => {
      hostState.installed = [installedPlugin({ capabilities })];
    };
    const fork = (paneId: string) =>
      buildForkSpec(
        plugins,
        "claude",
        { paneId, workspace: W1, cwd: "/target" },
        ctx,
        { sessionId: "S", sourceCwd: "/source" },
      );
    const flushRemovals = async () => {
      for (let i = 0; i < 4; i++) await Promise.resolve();
    };

    beforeEach(() => {
      removed.length = 0;
    });

    it("answers the scaffolding the surgery declared, as data — removing it is the lifecycle's", async () => {
      installed([WRITES]);
      forking({ onceStarted: ["/p/t/S.jsonl"], ifNeverStarted: ["/p/t/F"] });
      expect(await fork("pane-a")).toEqual({ plugin: "test-plugin", onceStarted: ["/p/t/S.jsonl"], ifNeverStarted: ["/p/t/F"] });
      // The page removes nothing itself: not when the fork binds, not when
      // its pane goes.
      bindPaneSpawnSpecSession("pane-a", "F");
      dropPaneSpawnSpec("pane-a");
      await flushRemovals();
      expect(removed).toEqual([]);
    });

    it("answers empty lists for a fork that declared nothing", async () => {
      installed([WRITES]);
      forking(undefined);
      expect(await fork("pane-b")).toEqual({ plugin: "test-plugin", onceStarted: [], ifNeverStarted: [] });
    });

    it("answers what a build discarded mid-flight made, though its plan is not kept", async () => {
      installed([WRITES]);
      let release!: () => void;
      register({
        ...adopting,
        hooks: {
          ...adopting.hooks,
          "fork.plan": async (_input, output) => {
            await new Promise<void>((resolve) => (release = resolve));
            output.discard = { ifNeverStarted: ["/p/t/F"] };
          },
        },
      });
      const building = fork("pane-c");
      await flushRemovals();
      dropPaneSpawnSpec("pane-c");
      release();
      await expect(building).resolves.toEqual({ plugin: "test-plugin", onceStarted: [], ifNeverStarted: ["/p/t/F"] });
      expect(peekPaneSpawnSpec("pane-c")).toBeUndefined();
      expect(removed).toEqual([]);
    });

    it("removes nothing a resume declared — only a fork leaves scaffolding", async () => {
      installed([WRITES]);
      register({
        ...adopting,
        hooks: {
          ...adopting.hooks,
          "resume.plan": (_input, output) => {
            Object.assign(output, { discard: { ifNeverStarted: ["/p/t/F"] } });
          },
        },
      });
      await buildResumeSpec(plugins, "claude", { paneId: "pane-d", workspace: W1, cwd: "/target" }, ctx, "S", "restore");
      dropPaneSpawnSpec("pane-d");
      await flushRemovals();
      expect(removed).toEqual([]);
    });
  });

  it("records a fork's source and binds only its first reported session", async () => {
    register({
      ...adopting,
      hooks: {
        ...adopting.hooks,
        "fork.plan": (input, output) => {
          output.args = ["--fork", input.sessionId];
        },
      },
    });

    await buildForkSpec(
      plugins,
      "claude",
      { paneId: "pane-fork", workspace: W1, cwd: "/repo" },
      ctx,
      { sessionId: "source-id", sourceCwd: "/repo" },
    );

    expect(peekPaneSpawnSpec("pane-fork")).toMatchObject({
      forkOf: "source-id",
      args: ["--fork", "source-id"],
    });
    bindPaneSpawnSpecSession("pane-fork", "fork-id");
    bindPaneSpawnSpecSession("pane-fork", "later-new-id");
    expect(peekPaneSpawnSpec("pane-fork")?.forkSessionId).toBe("fork-id");
  });

  it("refuses to label a bare spawn as a manual resume", async () => {
    register({
      ...adopting,
      hooks: { "spawn.plan": adopting.hooks["spawn.plan"] },
    });

    const built = await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-unsupported", workspace: W1, cwd: "/repo" },
      ctx,
      "old-id",
      "manual",
    );

    expect(built).toBe(false);
    expect(peekPaneSpawnSpec("pane-unsupported")).toBeUndefined();
  });

  it("reserves a manual resume so the fresh-plan sweep cannot overwrite it", async () => {
    let releaseResume!: () => void;
    let spawnCalls = 0;
    register({
      ...adopting,
      hooks: {
        "spawn.plan": async (_input, output) => {
          spawnCalls += 1;
          // A racy second fresh build stays pending long enough to overwrite
          // the manual plan after it lands; the reservation prevents it from
          // starting in the first place.
          if (spawnCalls > 1) await new Promise<void>(() => {});
          output.args = ["--settings", "{hook}"];
        },
        "resume.plan": async (input, output) => {
          await new Promise<void>((resolve) => (releaseResume = resolve));
          output.args = ["--resume", input.sessionId];
        },
      },
    });
    const workspaces = ws([{ id: "pane-1", agentType: "claude" }]);
    await mount(workspaces);
    await settle();
    expect(spawnCalls).toBe(1);

    dropPaneSpawnSpec("pane-1");
    const manual = buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-1", workspace: W1, cwd: "/repo" },
      ctx,
      "old-id",
      "manual",
    );
    // An unrelated deck render re-runs the ordinary plan sweep while the
    // plugin's async resume hook is still waiting.
    await mount([...workspaces]);
    expect(spawnCalls).toBe(1);

    releaseResume();
    await manual;
    await settle();
    expect(peekPaneSpawnSpec("pane-1")).toMatchObject({
      args: ["--resume", "old-id"],
      resumeOf: "old-id",
      resumeOrigin: "manual",
    });
  });

  it("builds a plan for the machine's command, names it by that command, and says what it came to", async () => {
    const facts = { paneId: "pane-4", workspace: W1, cwd: "/repo" };
    const asked = { op: 5, index: 0 };
    const resume = { sessionId: "old-id", origin: "restore" as const, retry: false };
    expect(await buildStartPlan(plugins, "claude", facts, ctx, null, asked, STANDS)).toBe("unavailable");
    const spawnOnly = pluginRegistries.agents.add("test-plugin", { ...adopting, hooks: { "spawn.plan": adopting.hooks?.["spawn.plan"] } });
    expect(await buildStartPlan(plugins, "claude", facts, ctx, resume, asked, STANDS)).toBe("unsupported");
    expect(await buildStartPlan(plugins, "claude", facts, ctx, null, asked, STANDS)).toBe("ready");
    expect(askedPlanOf("pane-4")).toEqual({ command: asked, cwd: "/repo" });
    spawnOnly.dispose();
    register(adopting);
    expect(await buildStartPlan(plugins, "claude", facts, ctx, resume, { op: 6, index: 0 }, STANDS)).toBe("ready");
    expect(peekPaneSpawnSpec("pane-4")?.args).toEqual(["--resume", "old-id"]);
    expect(askedPlanOf("pane-4")).toEqual({ command: { op: 6, index: 0 }, cwd: "/repo" });
    // A plan the page builds by itself is no command's.
    await buildResumeSpec(plugins, "claude", facts, ctx, "old-id", "manual");
    expect(askedPlanOf("pane-4")).toBeNull();
    dropPaneSpawnSpec("pane-4");
  });

  it("names a continued pane's plan by the command that built it, in the folder it runs in — the same way as a start's", async () => {
    register(adopting);
    const recorded = { paneId: "pane-6", workspace: W1, cwd: "/repo/recorded" };
    expect(await buildResumeSpec(plugins, "claude", recorded, ctx, "old-id", "manual", false, { op: 9, index: 1 })).toBe(true);
    expect(askedPlanOf("pane-6")).toEqual({ command: { op: 9, index: 1 }, cwd: "/repo/recorded" });
    dropPaneSpawnSpec("pane-6");
  });

  it("installs nothing for a command taken back while its plan was built, and takes its own plan back when that happened while it was delivered", async () => {
    let taken = false;
    /** Each held spawn hook's go-ahead, in the order they were entered. */
    const releases: (() => void)[] = [];
    const entered = (count: number) =>
      vi.waitFor(() => {
        if (releases.length < count) throw new Error("hook not entered yet");
      });
    register({
      ...adopting,
      hooks: {
        ...adopting.hooks,
        "spawn.plan": async (_input, output) => {
          await new Promise<void>((resolve) => releases.push(resolve));
          output.args = ["--settings", "{hook}"];
        },
        "arm.plan": () => {},
      },
    });
    const facts = { paneId: "pane-7", workspace: W1, cwd: "/repo" };
    const building = buildStartPlan(plugins, "claude", facts, ctx, null, { op: 10, index: 0 }, () => !taken);
    await entered(1);
    taken = true;
    present(releases[0], "the held spawn hook")();
    expect(await building).toBe("superseded");
    expect(peekPaneSpawnSpec("pane-7")).toBeUndefined();
    expect(isPaneSpawnSpecPending("pane-7")).toBe(false);
    expect(askedPlanOf("pane-7")).toBeNull();

    // Taken back while its plantings are put down: the plan goes again.
    taken = false;
    const delivering = buildStartPlan(plugins, "claude", {
      ...facts,
      armCwd: () => {
        taken = true;
        return Promise.resolve();
      },
    }, ctx, null, { op: 11, index: 0 }, () => !taken);
    await entered(2);
    present(releases[1], "the held spawn hook")();
    expect(await delivering).toBe("superseded");
    expect(peekPaneSpawnSpec("pane-7")).toBeUndefined();
    expect(askedPlanOf("pane-7")).toBeNull();
  });

  it("tells a planting its plan no longer stands once a drop overtook the build on its way — a continuation's too", async () => {
    register({ ...adopting, hooks: { ...adopting.hooks, "arm.plan": () => {} } });
    let standsAtPlanting: boolean | null = null;
    const facts = {
      paneId: "pane-11",
      workspace: W1,
      cwd: "/repo",
      armCwd: (_agent: string, _request: unknown, stands?: () => boolean) => {
        dropPaneSpawnSpec("pane-11");
        standsAtPlanting = stands ? stands() : null;
        return Promise.resolve();
      },
    };
    await buildResumeSpec(plugins, "claude", facts, ctx, "old-id", "manual", false, { op: 13, index: 0 });
    expect(standsAtPlanting).toBe(false);
    expect(askedPlanOf("pane-11")).toBeNull();
  });

  it("publishes no failure of a build whose command was taken back while it was built", async () => {
    let taken = false;
    register({
      ...adopting,
      hooks: {
        ...adopting.hooks,
        "resume.plan": () => {
          taken = true;
          throw new Error("the transcript store moved");
        },
      },
    });
    const facts = { paneId: "pane-10", workspace: W1, cwd: "/repo" };
    const resume = { sessionId: "old-id", origin: "manual" as const, retry: false };
    expect(await buildStartPlan(plugins, "claude", facts, ctx, resume, { op: 12, index: 0 }, () => !taken)).toBe("failed");
    expect(peekPanePlanError("pane-10")).toBe(false);
    expect(isPaneSpawnSpecPending("pane-10")).toBe(false);
  });

  it("builds a remote pane's plan for its remote, never as a local one", () => {
    const [workspace] = ws([{ id: "pane-8", agentType: "claude", location: { kind: "remote", endpoint: "https://host:7" } }]);
    const pane = present(workspace.panes[0], "the remote pane");
    expect(paneSpawnFacts(workspace, pane, "/repo", { stagedSkills }).target).toEqual({ kind: "nativeServer", endpoint: "https://host:7" });
    const [local] = ws([{ id: "pane-9", agentType: "claude" }]);
    expect(paneSpawnFacts(local, present(local.panes[0], "the local pane"), "/repo", {}).target).toBeUndefined();
  });

  it("says a plan the machine asked for failed, or was overtaken before it was delivered", async () => {
    let release: (() => void) | undefined;
    register({
      ...adopting,
      hooks: {
        "resume.plan": async (input, output) => {
          if (input.sessionId === "gone") throw new Error("the transcript store moved");
          await new Promise<void>((resolve) => (release = resolve));
          output.args = ["--resume", input.sessionId];
        },
      },
    });
    const facts = { paneId: "pane-5", workspace: W1, cwd: "/repo" };
    expect(await buildStartPlan(plugins, "claude", facts, ctx, { sessionId: "gone", origin: "manual", retry: false }, { op: 7, index: 0 }, STANDS)).toBe("failed");
    const building = buildStartPlan(plugins, "claude", facts, ctx, { sessionId: "old-id", origin: "manual", retry: false }, { op: 8, index: 0 }, STANDS);
    await vi.waitFor(() => {
      if (!release) throw new Error("hook not entered yet");
    });
    dropPaneSpawnSpec("pane-5");
    present(release, "the held resume hook")();
    expect(await building).toBe("superseded");
    expect(askedPlanOf("pane-5")).toBeNull();
  });

  it("does not install an async resume plan invalidated while it was building", async () => {
    let releaseResume: (() => void) | undefined;
    register({
      ...adopting,
      hooks: {
        "resume.plan": async (input, output) => {
          await new Promise<void>((resolve) => (releaseResume = resolve));
          output.args = ["--resume", input.sessionId];
        },
      },
    });

    const building = buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-1", workspace: W1, cwd: "/repo" },
      ctx,
      "old-id",
      "manual",
    );
    // The plan build awaits host facts (staged skills) before entering the
    // hook — wait for the hook to be mid-flight, then invalidate under it.
    await vi.waitFor(() => {
      if (!releaseResume) throw new Error("hook not entered yet");
    });
    dropPaneSpawnSpec("pane-1");
    present(releaseResume, "the held resume hook")();
    await building;

    expect(peekPaneSpawnSpec("pane-1")).toBeUndefined();
  });

  it("resumeDiedSilently: a resume with ZERO new postbacks, whoever asked for it", () => {
    const restored = {
      args: [],
      env: [],
      resumeOf: "old",
      resumeOrigin: "restore" as const,
      postbackMark: 2,
    };
    // Exited with the count unmoved — the CLI refused the id.
    expect(resumeDiedSilently(restored, 2)).toBe(true);
    // A postback arrived — the session really started; a later exit is real.
    expect(resumeDiedSilently(restored, 3)).toBe(false);
    // A resume the person asked for died the same way: what it then earns
    // is the decision's, by its origin — not this reading's.
    expect(resumeDiedSilently({ ...restored, resumeOrigin: "manual" }, 2)).toBe(true);
    // Fresh plans and unknown panes never count.
    expect(resumeDiedSilently({ args: [], env: [] }, 0)).toBe(false);
    expect(resumeDiedSilently(undefined, 0)).toBe(false);
  });

  it("re-stamps a cached RESUME plan and leaves everything else about it alone", async () => {
    // The origin arms (or disarms) the one-shot fall back to a fresh
    // conversation, and it is the only field a mid-build change of requester
    // needs to alter — the agent's `resume.plan` hook never sees it, so
    // rebuilding would re-run a third party's code for nothing.
    register(adopting);
    await mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-1", workspace: W1, cwd: "/repo" },
      ctx,
      "old-id",
      "restore",
    );
    const before = present(peekPaneSpawnSpec("pane-1"), "the pane-1 spawn spec");
    expect(before.resumeOrigin).toBe("restore");

    markPaneResumeOrigin("pane-1", "manual");

    const after = present(peekPaneSpawnSpec("pane-1"), "the pane-1 spawn spec");
    expect(after.resumeOrigin).toBe("manual");
    // Same plan otherwise: the args the CLI runs, the bridge token its
    // reporter echoes, and the resume key all have to survive untouched.
    expect(after.args).toEqual(before.args);
    expect(after.token).toBe(before.token);
    expect(after.resumeOf).toBe(before.resumeOf);
    // And the flip disarms the auto-fresh fallback, which is the point: a
    // retried resume the person asked for is left down, where a restore
    // would have gone to the registry and on to a fresh start.
    expect(rejectedResumeNext(after.resumeOrigin ?? "manual", true, true)).toEqual({ kind: "leave" });
    expect(rejectedResumeNext(before.resumeOrigin ?? "manual", true, true)).toEqual({ kind: "ask-registry" });
  });

  it("refuses a plan that is not a resume, and a pane with no plan at all", async () => {
    // A fresh or forked plan has no requester to re-stamp; stamping one would
    // put a resume field on a plan that never resumes anything.
    register(adopting);
    await mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    const fresh = peekPaneSpawnSpec("pane-1");
    expect(fresh?.resumeOf).toBeUndefined();

    markPaneResumeOrigin("pane-1", "manual");
    expect(peekPaneSpawnSpec("pane-1")?.resumeOrigin).toBeUndefined();

    // A dropped (or never-built) plan must not be resurrected by a stamp.
    dropPaneSpawnSpec("pane-1");
    markPaneResumeOrigin("pane-1", "manual");
    expect(peekPaneSpawnSpec("pane-1")).toBeUndefined();
  });
});
