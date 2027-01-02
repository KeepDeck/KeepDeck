// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { AgentContribution, CwdArm, SpawnArmOutput } from "@keepdeck/plugin-api";
import { buildForkSpec, buildResumeSpec, buildStartPlan, deliverContinuation, dropPaneSpawnSpec, paneSpawnFacts } from ".";
import {
  adopting,
  armCwd,
  armState,
  ctx,
  mcpAccess,
  planHarness,
  plugins,
  skillsState,
  stagedSkills,
  W1,
  project as makeProject,
} from "./planTestSupport";

/**
 * What an agent's plugin plants in a pane's cwd (`arm.plan`) through the
 * plan: asked once a plan exists and is kept, for every launch that produced
 * one, and handed to the arming port whole. The rest of the build is
 * `plan.test.ts`; the harness is shared.
 */
describe("cwd plantings through the plan", () => {
  const h = planHarness();
  beforeEach(() => h.reset());
  afterEach(() => h.teardown());

  const planted: CwdArm[] = [{ kind: "file", path: ".agent/conf.json", content: "{}" }];
  const arming = (over: Partial<AgentContribution["hooks"]> = {}): AgentContribution => ({
    ...adopting,
    hooks: {
      ...adopting.hooks,
      "fork.plan": (_input, output) => {
        output.args = ["--fork"];
      },
      "arm.plan": (_input, output: SpawnArmOutput) => {
        output.cwd.push(...planted);
      },
      ...over,
    },
  });
  const facts = { paneId: "pane-9", project: W1, cwd: "/repo", stagedSkills, mcpAccess, armCwd };

  it("plants what the plugin declares for a spawn, as one complete set for that cwd", async () => {
    skillsState.views = {
      dir: "/staged/skills",
      skills: [{ name: "a", content: "---\ndescription: A\n---\n" }],
    };
    h.register(arming());
    await h.mount(makeProject([{ id: "pane-1", agentType: "claude" }]));
    expect(armState.calls).toEqual([
      [
        "claude",
        { pluginId: "test-plugin", projectId: "ws-1", cwd: "/repo", arms: planted, skillsDir: "/staged/skills" },
      ],
    ]);
  });

  it("plants for a resume and a fork that produced a plan", async () => {
    h.register(arming());
    await buildResumeSpec(plugins, "claude", facts, ctx, "old-id", "restore");
    dropPaneSpawnSpec("pane-9");
    await buildForkSpec(plugins, "claude", facts, ctx, { sessionId: "src", sourceCwd: "/elsewhere" });
    expect(armState.calls.map(([, request]) => request.arms)).toEqual([planted, planted]);
  });

  it.each(["resume", "fork"])("delivers a prepared %s only to the landing for its own plan", async (mode) => {
    const seen: string[] = [];
    h.register(arming({ "arm.plan": (input) => { seen.push(input.cwd); } }));
    const plan = { op: 4, index: 1 };
    const measure = { op: 9, index: 0 };
    if (mode === "resume") await buildResumeSpec(plugins, "claude", facts, ctx, "old-id", "manual", false, plan);
    else await buildForkSpec(plugins, "claude", facts, ctx, { sessionId: "src", sourceCwd: "/old" }, plan);
    await deliverContinuation("pane-9", measure, measure, () => "/other", () => true);
    await deliverContinuation("pane-9", plan, measure, () => "/closed", () => false);
    expect(seen).toEqual([]);
    await deliverContinuation("pane-9", plan, measure, () => "/landing", () => true);
    await deliverContinuation("pane-9", plan, measure, () => "/landing", () => true);
    expect(seen).toEqual(["/landing"]);
    expect(armState.calls.map(([, request]) => request.cwd)).toEqual(["/landing"]);
  });

  it("plants for the bare launch a throwing spawn.plan degrades to", async () => {
    h.register(
      arming({
        "spawn.plan": () => {
          throw new Error("plan broke");
        },
      }),
    );
    await h.mount(makeProject([{ id: "pane-1", agentType: "claude" }]));
    expect(armState.calls).toHaveLength(1);
  });

  it("plants NOTHING for a resume whose hook rejected the plan", async () => {
    h.register(
      arming({
        "resume.plan": () => {
          throw new Error("no such session");
        },
      }),
    );
    await expect(buildResumeSpec(plugins, "claude", facts, ctx, "old-id", "restore")).rejects.toThrow();
    expect(armState.calls).toEqual([]);
  });

  it("never plants for a remote pane — its agent's directory is on the remote host", async () => {
    h.register(arming());
    await h.mount(
      makeProject([{ id: "pane-1", agentType: "claude", location: { kind: "remote", endpoint: "ws://vps:4500" } }]),
    );
    expect(armState.calls).toEqual([]);
  });

  it("leaves the cwd as it was when the hook throws — nothing new, nothing taken back", async () => {
    h.register(
      arming({
        "arm.plan": () => {
          throw new Error("arm broke");
        },
      }),
    );
    await h.mount(makeProject([{ id: "pane-1", agentType: "claude" }]));
    expect(armState.calls).toEqual([]);
  });

  it("asks nothing of an agent that declares no plantings", async () => {
    h.register(adopting);
    await h.mount(makeProject([{ id: "pane-1", agentType: "claude" }]));
    expect(armState.calls).toEqual([]);
  });

  it("hands over an empty set too — it takes back what an earlier launch planted", async () => {
    h.register(arming({ "arm.plan": () => {} }));
    await h.mount(makeProject([{ id: "pane-1", agentType: "claude" }]));
    expect(armState.calls.map(([, request]) => request.arms)).toEqual([[]]);
  });

  it("plants only once the plan is kept — a build dropped mid-flight plants nothing", async () => {
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    h.register(arming({ "spawn.plan": async () => held }));
    const [project] = makeProject([{ id: "pane-1", agentType: "claude" }]);
    const facts = paneSpawnFacts(project, project.panes[0], "/repo", { stagedSkills, mcpAccess, armCwd });
    const building = buildStartPlan(plugins, "claude", facts, ctx, null, null, { op: 1, index: 0 }, () => true);
    dropPaneSpawnSpec("pane-1");
    release();
    expect(await building).toBe("superseded");
    expect(armState.calls).toEqual([]);
  });
});
