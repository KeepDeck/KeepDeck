// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import type { SharedClientPlan } from "@keepdeck/plugin-api";
import { paneSpawnFacts } from ".";
import { buildPlan } from "./plan";
import { planReports } from "./plans";
import { agentContribution, ctx, installedPlugin, spawnPluginsWith, ws } from "./planTestSupport";

const client: SharedClientPlan = {
  service: {
    key: "v1",
    command: "helper",
    args: ["listen"],
    env: [],
    ready: { kind: "unixSocket", prefix: "unix://" },
    clientFlag: "--connect",
  },
  args: ["--root", "/repo"],
  envDefaults: [["TABS", "off"]],
};

function setup(source: "builtin" | "external" = "builtin", commands = ["cli", "helper"]) {
  const shared = vi.fn(async (): Promise<SharedClientPlan | null> => client);
  const spawn = vi.fn();
  const entry = agentContribution({ id: "cli", hooks: { "service.plan": shared, "spawn.plan": spawn } });
  const pluginId = "test.agent";
  const { plugins, state } = spawnPluginsWith([entry], pluginId);
  state.versions.set(entry.id, "1.2.3");
  state.installed.push(installedPlugin({ id: pluginId, source, capabilities: [{ kind: "exec", commands }] }));
  const [workspace] = ws([{ id: "pane-1", agentType: entry.id }]);
  const mcpAccess = vi.fn(async () => ({ entries: [] }));
  const facts = paneSpawnFacts(workspace, workspace.panes[0], "/repo", { mcpAccess });
  return { plugins, agent: { entry, pluginId }, facts, shared, spawn, mcpAccess };
}

describe("shared server launch", () => {
  it("scopes the recipe to the host and never prepares pane credentials", async () => {
    const { plugins, agent, facts, shared, spawn, mcpAccess } = setup();
    const paneBridgeDir = vi.fn(ctx.paneBridgeDir);
    const { plan, deliver } = await buildPlan(plugins, agent, facts, { ...ctx, paneBridgeDir });
    await deliver();
    expect(shared).toHaveBeenCalledWith({ cwd: "/repo", cliVersion: "1.2.3" });
    expect(plan).toEqual({
      ...client,
      command: "cli",
      env: [],
      service: { ...client.service, plugin: agent.pluginId, workspace: facts.workspace.instance, team: "root-ws-1" },
      unconnected: { cause: "shared-service" },
    });
    expect(planReports(plan)).toBe(false);
    for (const hook of [mcpAccess, paneBridgeDir, spawn]) expect(hook).not.toHaveBeenCalled();
  });

  it.each([["cli"], ["helper"]])("requires both exec grants when only %s is allowed", async (command) => {
    const { plugins, agent, facts } = setup("builtin", [command]);
    await expect(buildPlan(plugins, agent, facts, ctx)).rejects.toThrow("exec grants");
  });

  it("keeps the normal plan for an external owner, an opt-out or an ineligible launch", async () => {
    const external = setup("external");
    const result = await buildPlan(external.plugins, external.agent, external.facts, ctx);
    expect(external.shared).not.toHaveBeenCalled();
    expect(planReports(result.plan)).toBe(true);
    const { plugins, agent, facts, shared, spawn } = setup();
    await buildPlan(plugins, agent, { ...facts, yolo: true }, ctx);
    await buildPlan(plugins, agent, { ...facts, target: { kind: "nativeServer", endpoint: "https://example.test" } }, ctx);
    await buildPlan(plugins, agent, facts, ctx, { kind: "resume", sessionId: "s", origin: "manual" });
    await buildPlan(plugins, agent, facts, ctx, { kind: "fork", sessionId: "s", sourceCwd: "/repo" });
    expect(shared).not.toHaveBeenCalled();
    shared.mockResolvedValue(null);
    const normal = await buildPlan(plugins, agent, facts, ctx);
    expect(spawn).toHaveBeenCalledTimes(3);
    expect(normal.plan.service).toBeUndefined();
    expect(planReports(normal.plan)).toBe(true);
  });
});
