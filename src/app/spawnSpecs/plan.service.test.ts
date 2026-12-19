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
  const entry = agentContribution({ id: "cli", hooks: { "service.connect": shared, "spawn.plan": spawn } });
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
  it("scopes only the service to the group and keeps tools on each PTY", async () => {
    const { plugins, agent, facts, shared, spawn, mcpAccess } = setup();
    const paneBridgeDir = vi.fn(ctx.paneBridgeDir);
    const { plan, deliver } = await buildPlan(plugins, agent, facts, { ...ctx, paneBridgeDir });
    await deliver();
    expect(shared).toHaveBeenCalledWith(expect.objectContaining({ cwd: "/repo", cliVersion: "1.2.3" }), expect.anything());
    expect(plan).toMatchObject({
      ...client,
      command: "cli",
      service: { ...client.service, plugin: agent.pluginId },
    });
    expect(plan.unconnected).toBeUndefined();
    expect(planReports(plan)).toBe(true);
    expect(plan.mcpToken).toBeTruthy();
    expect(JSON.stringify(plan.service)).not.toContain(plan.token);
    expect(JSON.stringify(plan.service)).not.toContain(plan.mcpToken);
    for (const hook of [mcpAccess, paneBridgeDir, spawn]) expect(hook).toHaveBeenCalledOnce();
  });

  it("can forward the bridge to a terminal worker that filters its environment", async () => {
    const { plugins, agent, facts, shared } = setup();
    shared.mockResolvedValue({ ...client, clientBridgeEnv: "CLI_BRIDGE" });
    const { plan } = await buildPlan(plugins, agent, facts, ctx);
    const env = Object.fromEntries(plan.env);
    expect(env.CLI_BRIDGE).toBeTruthy();
    expect(env.CLI_BRIDGE).toBe(env.KEEPDECK_BRIDGE);
    expect(JSON.stringify(plan.service)).not.toContain("CLI_BRIDGE");
    shared.mockResolvedValue({ ...client, clientBridgeEnv: "PATH" });
    await expect(buildPlan(plugins, agent, facts, ctx)).rejects.toThrow("bridge variable");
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
    expect(shared).not.toHaveBeenCalled();
    const resumed = await buildPlan(plugins, agent, facts, ctx, { kind: "resume", sessionId: "s", origin: "manual" });
    expect(resumed.plan.resumeOf).toBe("s");
    expect(resumed.plan.service).toBeDefined();
    await buildPlan(plugins, agent, facts, ctx, { kind: "fork", sessionId: "s", sourceCwd: "/repo" });
    expect(shared).toHaveBeenCalledTimes(2);
    shared.mockResolvedValue(null);
    const normal = await buildPlan(plugins, agent, facts, ctx);
    expect(spawn).toHaveBeenCalledTimes(3);
    expect(normal.plan.service).toBeUndefined();
    expect(planReports(normal.plan)).toBe(true);
  });
});
