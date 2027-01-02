// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgentContribution,
  Capability,
  Disposable,
  SpawnSkillsInput,
  ProjectRef,
} from "@keepdeck/plugin-api";
import { EMPTY_SPAWN_CONTEXT, type SpawnPlan } from "./plans";
import type { Project } from "../../domain/deck";
import { buildFreshPlans, createSpawnPluginsFake, installedPlugin, project as makeProject } from "./planTestSupport";
import {
  bindPaneSpawnSpecSession,
  buildForkSpec,
  buildResumeSpec,
  dropPaneSpawnSpec,
  deliverContinuation,
  markPaneResumeOrigin,
  peekPaneSpawnSpec,
  buildStartPlan,
  askedPlanOf,
  paneSpawnFacts,
} from ".";
// Straight from the module: the barrel deliberately does not carry it.
import { isPaneSpawnSpecPending, resetPaneSpawnSpecs, subscribeSpawnSpecs } from "./cache";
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
const W1: ProjectRef = { id: "ws-1", instance: "project-instance-1" };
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

  /** Build every pane's plan fresh, as the machine asks for a start, and
   *  collect what landed in the cache. */
  const mount = async (projects: Project[]) => {
    await buildFreshPlans(plugins, projects, ctx, { stagedSkills });
    seen = {};
    for (const project of projects) {
      for (const pane of project.panes) {
        const spec = peekPaneSpawnSpec(pane.id);
        if (spec) seen[pane.id] = spec;
      }
    }
  };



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
      makeProject(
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
    // A pane on the root team starts in the project root.
    expect(seen["pane-3"]?.args).toEqual(["--cwd", "/repo"]);
  });

  it("a resume whose plan cannot be built is never degraded to a fresh conversation", async () => {
    // H6b: the conversation is the point. A resume.plan that throws caches
    // nothing, so no bare spawn args ever reach its terminal; what comes of
    // the pane is the machine's.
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
      buildResumeSpec(plugins, "claude", { paneId: "pane-9", project: W1, cwd: "/repo" }, ctx, "old-id", "manual"),
    ).rejects.toThrow("the transcript store moved");
    expect(peekPaneSpawnSpec("pane-9")).toBeUndefined();
    expect(isPaneSpawnSpecPending("pane-9")).toBe(false);
  });

  it("buildResumeSpec caches a resume plan the wake can read back", async () => {
    register(adopting);
    await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-9", project: W1, cwd: "/repo" },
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
        { paneId, project: W1, cwd: "/target" },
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
      await buildResumeSpec(plugins, "claude", { paneId: "pane-d", project: W1, cwd: "/target" }, ctx, "S", "restore");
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
      { paneId: "pane-fork", project: W1, cwd: "/repo" },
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
      { paneId: "pane-unsupported", project: W1, cwd: "/repo" },
      ctx,
      "old-id",
      "manual",
    );

    expect(built).toBe(false);
    expect(peekPaneSpawnSpec("pane-unsupported")).toBeUndefined();
  });

  it("builds a plan for the machine's command, names it by that command, and says what it came to", async () => {
    const facts = { paneId: "pane-4", project: W1, cwd: "/repo" };
    const asked = { op: 5, index: 0 };
    const resume = { sessionId: "old-id", origin: "restore" as const, retry: false };
    expect(await buildStartPlan(plugins, "claude", facts, ctx, null, null, asked, STANDS)).toBe("unavailable");
    const spawnOnly = pluginRegistries.agents.add("test-plugin", { ...adopting, hooks: { "spawn.plan": adopting.hooks?.["spawn.plan"] } });
    expect(await buildStartPlan(plugins, "claude", facts, ctx, resume, null, asked, STANDS)).toBe("unsupported");
    expect(await buildStartPlan(plugins, "claude", facts, ctx, null, null, asked, STANDS)).toBe("ready");
    expect(askedPlanOf("pane-4")).toEqual({ command: asked, cwd: "/repo" });
    spawnOnly.dispose();
    register(adopting);
    let named = askedPlanOf("pane-4");
    const unsubscribe = subscribeSpawnSpecs(() => { named = askedPlanOf("pane-4"); });
    const replacing = buildStartPlan(plugins, "claude", facts, ctx, resume, null, { op: 6, index: 0 }, STANDS);
    expect(named).toBeNull();
    expect(await replacing).toBe("ready");
    unsubscribe();
    expect(peekPaneSpawnSpec("pane-4")?.args).toEqual(["--resume", "old-id"]);
    expect(askedPlanOf("pane-4")).toEqual({ command: { op: 6, index: 0 }, cwd: "/repo" });
    // A plan the page builds by itself is no command's.
    await buildResumeSpec(plugins, "claude", facts, ctx, "old-id", "manual");
    expect(askedPlanOf("pane-4")).toBeNull();
    dropPaneSpawnSpec("pane-4");
  });

  it("names a continued pane's plan by the command that built it, in the folder it runs in — the same way as a start's", async () => {
    register(adopting);
    const recorded = { paneId: "pane-6", project: W1, cwd: "/repo/recorded" };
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
    const facts = { paneId: "pane-7", project: W1, cwd: "/repo" };
    const building = buildStartPlan(plugins, "claude", facts, ctx, null, null, { op: 10, index: 0 }, () => !taken);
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
    }, ctx, null, null, { op: 11, index: 0 }, () => !taken);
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
      project: W1,
      cwd: "/repo",
      armCwd: (_agent: string, _request: unknown, stands?: () => boolean) => {
        dropPaneSpawnSpec("pane-11");
        standsAtPlanting = stands ? stands() : null;
        return Promise.resolve();
      },
    };
    await buildResumeSpec(plugins, "claude", facts, ctx, "old-id", "manual", false, { op: 13, index: 0 });
    expect(standsAtPlanting).toBeNull();
    await deliverContinuation("pane-11", { op: 13, index: 0 }, { op: 14, index: 0 }, () => "/repo", () => true);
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
    const facts = { paneId: "pane-10", project: W1, cwd: "/repo" };
    const resume = { sessionId: "old-id", origin: "manual" as const, retry: false };
    expect(await buildStartPlan(plugins, "claude", facts, ctx, resume, null, { op: 12, index: 0 }, () => !taken)).toEqual({ failed: expect.stringContaining("the transcript store moved") });
    expect(isPaneSpawnSpecPending("pane-10")).toBe(false);
  });

  it("builds a remote pane's plan for its remote, never as a local one", () => {
    const [project] = makeProject([{ id: "pane-8", agentType: "claude", location: { kind: "remote", endpoint: "https://host:7" } }]);
    const pane = present(project.panes[0], "the remote pane");
    expect(paneSpawnFacts(project, pane, "/repo", { stagedSkills }).target).toEqual({ kind: "nativeServer", endpoint: "https://host:7" });
    const [local] = makeProject([{ id: "pane-9", agentType: "claude" }]);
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
    const facts = { paneId: "pane-5", project: W1, cwd: "/repo" };
    // Its why, the hook's own words: what the card of a wake it fails says.
    expect(await buildStartPlan(plugins, "claude", facts, ctx, { sessionId: "gone", origin: "manual", retry: false }, null, { op: 7, index: 0 }, STANDS)).toEqual({ failed: expect.stringContaining("the transcript store moved") });
    const building = buildStartPlan(plugins, "claude", facts, ctx, { sessionId: "old-id", origin: "manual", retry: false }, null, { op: 8, index: 0 }, STANDS);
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
      { paneId: "pane-1", project: W1, cwd: "/repo" },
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

  it("re-stamps a cached RESUME plan and leaves everything else about it alone", async () => {
    // The origin is the only field a mid-build change of requester
    // needs to alter — the agent's `resume.plan` hook never sees it, so
    // rebuilding would re-run a third party's code for nothing.
    register(adopting);
    await mount(makeProject([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-1", project: W1, cwd: "/repo" },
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
  });

  it("refuses a plan that is not a resume, and a pane with no plan at all", async () => {
    // A fresh or forked plan has no requester to re-stamp; stamping one would
    // put a resume field on a plan that never resumes anything.
    register(adopting);
    await mount(makeProject([{ id: "pane-1", agentType: "claude" }]));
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
