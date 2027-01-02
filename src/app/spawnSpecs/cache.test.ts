// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgentContribution,
  Disposable,
  SpawnSkillsInput,
  ProjectRef,
} from "@keepdeck/plugin-api";
import { EMPTY_SPAWN_CONTEXT } from "./plans";
import { createSpawnPluginsFake, project as makeProject } from "./planTestSupport";
import {
  buildForkSpec,
  buildResumeSpec,
  buildStartPlan,
  dropPaneSpawnSpec,
  markPaneResumeOrigin,
  paneSpawnFacts,
  peekPaneSpawnSpec,
  subscribeSpawnSpecs,
} from ".";
// Straight from the module: the barrel deliberately does not carry it.
import { resetPaneSpawnSpecs } from "./cache";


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

describe("subscribeSpawnSpecs — the cache tells its readers", () => {
  // Tested here, writer by writer: the orchestrator's own suite only sees a
  // plan it built reach a launch, so nothing there can prove each writer
  // notifies — and the writers reached through an await are exactly the
  // ones that silently did not, leaving a resumed pane with a live process
  // and a view that never learned its plan existed.
  let registered: Disposable[] = [];
  let heard: number;
  let stop: () => void;

  beforeEach(() => {
    resetPaneSpawnSpecs();
    hostState.installed = [];
    registered.push(pluginRegistries.agents.add("test-plugin", adopting));
    heard = 0;
    stop = subscribeSpawnSpecs(() => {
      heard += 1;
    });
  });

  afterEach(() => {
    stop();
    for (const entry of registered) entry.dispose();
    registered = [];
  });

  const facts = { paneId: "pane-1", project: W1, cwd: "/repo" };

  it("announces a plan built for the machine's start", async () => {
    const [project] = makeProject([{ id: "pane-1", agentType: "claude" }]);
    await buildStartPlan(plugins, "claude", paneSpawnFacts(project, project.panes[0], "/repo", { stagedSkills }), ctx, null, null, { op: 1, index: 0 }, () => true);
    expect(heard).toBeGreaterThan(0);
  });

  it("announces a RESUME plan — the path that regressed", async () => {
    // A resume fills the cache directly, so the sweep's own rebuild
    // short-circuits and cannot be the thing that publishes.
    await buildResumeSpec(plugins, "claude", facts, ctx, "s-1", "manual");
    expect(heard).toBeGreaterThan(0);
  });

  it("announces a FORK plan", async () => {
    registered.push(
      pluginRegistries.agents.add("test-plugin", {
        id: "forker",
        label: "Forker",
        detect: { bin: "forker" },
        hooks: {
          "fork.plan": (input, output) => {
            output.args = ["--fork", input.sessionId];
          },
        },
      }),
    );
    await buildForkSpec(plugins, "forker", facts, ctx, {
      sessionId: "s-1",
      sourceCwd: "/old",
    });
    expect(peekPaneSpawnSpec("pane-1")).toBeDefined();
    expect(heard).toBeGreaterThan(0);
  });

  it("stays SILENT when a plan could not be prepared at all", async () => {
    // No fork hook: the build refuses, nothing is cached, so there is nothing
    // to announce and a listener must not be woken to find the cache unchanged.
    await expect(
      buildForkSpec(plugins, "claude", facts, ctx, {
        sessionId: "s-1",
        sourceCwd: "/old",
      }),
    ).rejects.toThrow(/no fork\.plan hook/);
    expect(heard).toBe(0);
  });

  it("announces a plan being dropped", async () => {
    await buildResumeSpec(plugins, "claude", facts, ctx, "s-1", "manual");
    heard = 0;
    dropPaneSpawnSpec("pane-1");
    expect(heard).toBe(1);
  });

  it("announces a build FAILURE: the plan it was waiting on is no longer coming", async () => {
    registered.push(
      pluginRegistries.agents.add("test-plugin", {
        id: "throws",
        label: "Throws",
        detect: { bin: "throws" },
        hooks: {
          "resume.plan": () => {
            throw new Error("hook exploded");
          },
        },
      }),
    );
    await expect(
      buildResumeSpec(plugins, "throws", { ...facts, paneId: "pane-2" }, ctx, "s-2", "manual"),
    ).rejects.toThrow("hook exploded");
    expect(heard).toBeGreaterThan(0);
  });

  it("announces a re-stamped resume origin", async () => {
    await buildResumeSpec(plugins, "claude", facts, ctx, "s-1", "restore");
    heard = 0;
    markPaneResumeOrigin("pane-1", "manual");
    expect(heard).toBe(1);
  });

  it("lets a listener go, and forgets every listener on reset", async () => {
    stop();
    await buildResumeSpec(plugins, "claude", facts, ctx, "s-1", "manual");
    expect(heard).toBe(0);

    let after = 0;
    const again = subscribeSpawnSpecs(() => {
      after += 1;
    });
    // Reset drops listeners with the rest of the state: a subscriber that
    // outlived the cache would keep reacting to a later test's writes.
    resetPaneSpawnSpecs();
    dropPaneSpawnSpec("pane-1");
    expect(after).toBe(0);
    again();
  });
});
