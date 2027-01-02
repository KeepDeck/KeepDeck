// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import type { SharedClientPlan, SpawnPlanOutput } from "@keepdeck/plugin-api";
import { buildStartPlan, paneSpawnFacts, peekPaneSpawnSpec } from ".";
import { buildPlan } from "./plan";
import { planReports } from "./plans";
import { agentContribution, ctx, installedPlugin, spawnPluginsWith, project as makeProject } from "./planTestSupport";

const prepare = vi.hoisted(() => vi.fn(async () => {}));
vi.mock("../../ipc/session", () => ({ servicePreparation: prepare }));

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
  const [project] = makeProject([{ id: "pane-1", agentType: entry.id }]);
  const mcpAccess = vi.fn(async () => ({ entries: [] }));
  const facts = paneSpawnFacts(project, project.panes[0], "/repo", { mcpAccess });
  return { plugins, agent: { entry, pluginId }, facts, shared, spawn, mcpAccess };
}

describe("shared server launch", () => {
  it("only credits the final client for installing this pane's role", async () => {
    const { plugins, agent, facts, shared, spawn } = setup();
    const role = "<keepdeck_role>Review only.</keepdeck_role>";
    spawn.mockImplementation((_, output: SpawnPlanOutput) => { output.roleCoverage = "process"; });
    const build = () => buildPlan(plugins, agent, { ...facts, role }, ctx);
    expect((await build()).plan.roleCoverage).toBeUndefined();
    expect(shared).toHaveBeenCalledWith(expect.objectContaining({ role }), expect.anything());
    shared.mockResolvedValueOnce({ ...client, roleCoverage: "conversation" });
    expect((await build()).plan.roleCoverage).toBe("conversation");
    shared.mockResolvedValueOnce(null);
    expect((await build()).plan.roleCoverage).toBe("process");
    shared.mockResolvedValueOnce(null);
    expect((await buildPlan(plugins, agent, facts, ctx)).plan.roleCoverage).toBeUndefined();
  });

  it("credits only the final client with the model it carries", async () => {
    const { plugins, agent, facts, shared, spawn } = setup();
    const choice = { id: "m", effort: "high" };
    const said = { choice, via: "process" as const };
    spawn.mockImplementation((_, output: SpawnPlanOutput) => { output.modelDelivery = said; });
    const build = () => buildPlan(plugins, agent, facts, ctx, { kind: "spawn", choice });
    expect((await build()).plan.modelDelivery).toBeUndefined();
    expect(shared).toHaveBeenCalledWith(expect.objectContaining({ modelChoice: choice }), expect.anything());
    const native = { choice: { id: "other" }, via: "native" as const };
    shared.mockResolvedValueOnce({ ...client, modelDelivery: native });
    expect((await build()).plan.modelDelivery).toEqual(native);
    shared.mockResolvedValueOnce(null);
    expect((await build()).plan.modelDelivery).toEqual(said);
  });

  it("keeps installed instructions when only the hook bridge is unavailable", async () => {
    const { plugins, agent, facts, spawn } = setup("external");
    spawn.mockImplementation((_, output: SpawnPlanOutput) => { output.roleCoverage = "process"; });
    const { plan } = await buildPlan(plugins, agent, { ...facts, role: "Review." }, { ...ctx, bridgeSocket: "" });
    expect(plan.unconnected?.cause).toBe("bridge-down");
    expect(plan.roleCoverage).toBe("process");
  });

  it("passes the role on resume and fork but discards a refused plugin's claim", async () => {
    const { plugins, agent, facts } = setup("external");
    const role = "<keepdeck_role>Delegate.</keepdeck_role>";
    const install = vi.fn((input: { role?: string }, output: SpawnPlanOutput) => {
      if (input.role) output.roleCoverage = "process";
    });
    agent.entry.hooks["resume.plan"] = install;
    agent.entry.hooks["fork.plan"] = install;
    const pane = { ...facts, role };
    const resume = await buildPlan(plugins, agent, pane, ctx, { kind: "resume", sessionId: "s", origin: "restore", retry: false });
    const fork = await buildPlan(plugins, agent, pane, ctx, { kind: "fork", sessionId: "s", sourceCwd: "/repo" });
    expect(install.mock.calls.map(([input]) => input.role)).toEqual([role, role]);
    expect([resume.plan.roleCoverage, fork.plan.roleCoverage]).toEqual(["process", "process"]);
    agent.entry.hooks["spawn.plan"] = (input, output) => {
      install(input, output);
      output.command = "refused";
    };
    expect((await buildPlan(plugins, agent, pane, ctx)).plan.roleCoverage).toBeUndefined();
  });

  it.each(["builtin", "external"] as const)("limits live rollback to built-in local services (%s)", async (source) => {
    const { plugins, agent, facts } = setup(source);
    const preparation = { handoff: "key", cancelled: () => false, onRollback: vi.fn() };
    const onFinish = vi.fn<(release: () => Promise<void>) => void>();
    const seen = vi.fn();
    agent.entry.hooks["fork.plan"] = async (input) => { seen(input.preparation); };
    const { plan } = await buildPlan(plugins, agent, facts, ctx, {
      kind: "fork", sessionId: "session", sourceCwd: "/repo", preparation: { ...preparation, onFinish },
    });
    expect(seen).toHaveBeenCalledWith(source === "builtin" ? preparation : undefined);
    expect(plan).not.toHaveProperty("preparation");
    if (source === "builtin") {
      expect(prepare).toHaveBeenCalledWith("test.agent", "key", true);
      await onFinish.mock.calls[0][0]();
      expect(prepare).toHaveBeenLastCalledWith("test.agent", "key", false);
    } else expect(onFinish).not.toHaveBeenCalled();
  });

  it("scopes only the service to the group and keeps tools on each PTY", async () => {
    const { plugins, agent, facts, shared, spawn, mcpAccess } = setup();
    const paneBridgeDir = vi.fn(ctx.paneBridgeDir);
    const { plan, deliver } = await buildPlan(plugins, agent, facts, { ...ctx, paneBridgeDir });
    await deliver();
    expect(shared).toHaveBeenCalledWith(expect.objectContaining({ cwd: "/repo", cliVersion: "1.2.3", serviceOperation: { kind: "start" } }), expect.anything());
    expect(plan).toMatchObject({
      ...client,
      command: "cli",
      service: { ...client.service, plugin: agent.pluginId },
    });
    expect(plan.unconnected).toBeUndefined();
    expect(planReports(plan)).toBe(true);
    expect(plan.token).toBeTruthy();
    expect(JSON.stringify(plan.service)).not.toContain(plan.token);
    for (const hook of [mcpAccess, paneBridgeDir, spawn]) expect(hook).toHaveBeenCalledOnce();
  });

  it("identifies private terminal channels separately from managed adapters", async () => {
    const { plugins, agent, facts, shared } = setup();
    const service = { ...client.service, channelEnv: "CLI_CHANNEL" };
    const build = async () => (await buildPlan(plugins, agent, facts, ctx)).plan.panel;
    expect(await build()).toBeUndefined();
    shared.mockResolvedValueOnce({ ...client, service });
    expect(await build()).toBe("terminal");
    shared.mockResolvedValueOnce({ ...client, service, clientBridgeEnv: "CLI_BRIDGE" });
    expect(await build()).toBe("worker");
    shared.mockResolvedValueOnce({ ...client, service: { ...service, clientConfig: "managed" } });
    expect(await build()).toBeUndefined();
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

  it("leaves external agents and explicit remote targets outside the service hooks", async () => {
    const external = setup("external");
    const validate = vi.fn();
    external.agent.entry.hooks["service.validate"] = validate;
    const result = await buildPlan(external.plugins, external.agent, external.facts, ctx);
    expect(external.shared).not.toHaveBeenCalled();
    expect(planReports(result.plan)).toBe(true);
    const { plugins, agent, facts, shared } = setup();
    agent.entry.hooks["service.validate"] = validate;
    const remote = await buildPlan(plugins, agent, { ...facts, target: { kind: "nativeServer", endpoint: "https://example.test" } }, ctx);
    expect(remote.plan.service).toBeUndefined();
    expect(validate).not.toHaveBeenCalled();
    expect(shared).not.toHaveBeenCalled();
  });

  // Which servers go through the deck is `routeMcp`'s rule. Here: that the
  // plan tells it what kind of launch this is.
  it.each([
    { launch: "a managed CLI", source: "builtin", remote: false, throughDeck: ["own", "pooled"] },
    { launch: "a CLI of its own", source: "external", remote: false, throughDeck: ["pooled"] },
    { launch: "a remote agent", source: "builtin", remote: true, throughDeck: [] },
  ] as const)("sends through the deck the library servers of $launch: $throughDeck", async ({ source, remote, throughDeck }) => {
    const { plugins, agent, facts, spawn } = setup(source);
    const server = (name: string) => ({ name, transport: "stdio" as const, command: "/bin/" + name, args: [] });
    const entries = [
      { spec: { ...server("keepdeck"), deckSocket: { path: "/sock", client: "pane" } }, env: [] },
      { spec: server("own"), env: [] },
      { spec: { ...server("pooled"), shareConnection: true }, env: [] },
    ];
    const { plan } = await buildPlan(plugins, agent, {
      ...facts,
      mcpAccess: async () => ({ entries }),
      ...(remote && { target: { kind: "nativeServer", endpoint: "https://example.test" } }),
    }, ctx);
    expect((plan.library ?? []).map(({ name }) => name)).toEqual(throughDeck);
    const direct = entries.map(({ spec }) => spec).filter(({ name }) => !throughDeck.some((routed) => routed === name));
    expect(spawn.mock.calls[0][0].mcp.servers).toEqual(expect.arrayContaining(direct));
  });

  it("does not start a direct CLI if the service plugin has gone away", async () => {
    const { plugins, agent, facts, shared, spawn } = setup();
    await expect(buildPlan({ ...plugins, installed: () => undefined }, agent, facts, ctx)).rejects.toThrow("no longer available");
    expect(spawn).not.toHaveBeenCalled();
    expect(shared).not.toHaveBeenCalled();
  });

  it("lets a plugin validate YOLO and keeps an accepted launch on the service", async () => {
    const { plugins, agent, facts, shared } = setup();
    const validate = agent.entry.hooks["service.validate"] = vi.fn();
    const { plan } = await buildPlan(plugins, agent, { ...facts, yolo: true }, ctx);
    expect(validate).toHaveBeenCalledWith(expect.objectContaining({ yolo: true, paneId: facts.paneId }));
    expect(shared).toHaveBeenCalledWith(expect.objectContaining({ yolo: true }), expect.anything());
    expect(plan.service).toBeDefined();
  });

  it("preserves a plugin's own fork handoff alongside the host's preparation", async () => {
    const { plugins, agent, facts, shared } = setup();
    const resumed = await buildPlan(plugins, agent, facts, ctx, { kind: "resume", sessionId: "s", origin: "manual" });
    expect(shared).toHaveBeenLastCalledWith(expect.objectContaining({ serviceOperation: { kind: "resume", id: "s" } }), expect.anything());
    expect(resumed.plan.resumeOf).toBe("s");
    expect(resumed.plan.service).toBeDefined();
    shared.mockResolvedValue({ ...client, service: { ...client.service, handoff: "operation" } });
    const onFinish = vi.fn<(release: () => Promise<void>) => void>();
    const forked = await buildPlan(plugins, agent, facts, ctx, {
      kind: "fork", sessionId: "s", sourceCwd: "/repo",
      preparation: { handoff: "host", cancelled: () => false, onRollback: vi.fn(), onFinish },
    });
    expect(shared).toHaveBeenLastCalledWith(expect.objectContaining({ serviceOperation: { kind: "fork", id: "s" } }), expect.anything());
    expect(forked.plan.service?.handoff).toBe("operation");
    expect(prepare).toHaveBeenCalledWith(agent.pluginId, "host", true);
    await onFinish.mock.calls[0][0]();
    expect(prepare).toHaveBeenLastCalledWith(agent.pluginId, "host", false);
    expect(shared).toHaveBeenCalledTimes(2);
  });

  it.each([
    { kind: "spawn" },
    { kind: "resume", sessionId: "s", origin: "manual" },
    { kind: "fork", sessionId: "s", sourceCwd: "/repo" },
  ] as const)("refuses incompatible $kind before any launch hook", async (variant) => {
    const { plugins, agent, facts, shared, spawn } = setup();
    agent.entry.hooks["resume.plan"] = spawn;
    agent.entry.hooks["fork.plan"] = spawn;
    agent.entry.hooks["bare.plan"] = spawn;
    agent.entry.hooks["service.validate"] = async () => { throw new Error("Disable YOLO."); };
    await expect(buildPlan(plugins, agent, { ...facts, yolo: true }, ctx, variant)).rejects.toThrow("Disable YOLO.");
    expect(spawn).not.toHaveBeenCalled();
    expect(shared).not.toHaveBeenCalled();
  });

  it("checks the bridge before a fork can change the store", async () => {
    const { plugins, agent, facts, shared } = setup();
    const fork = agent.entry.hooks["fork.plan"] = vi.fn();
    const variant = { kind: "fork", sessionId: "s", sourceCwd: "/repo" } as const;
    for (const broken of [{ bridgeDir: "" }, { bridgeSocket: "" }, { paneBridgeDir: async () => "" }]) {
      await expect(buildPlan(plugins, agent, facts, { ...ctx, ...broken }, variant)).rejects.toThrow("bridge");
    }
    const paneBridgeDir = async () => { throw new Error("disk full"); };
    await expect(buildPlan(plugins, agent, facts, { ...ctx, paneBridgeDir }, variant)).rejects.toThrow("disk full");
    expect(fork).not.toHaveBeenCalled();
    expect(shared).not.toHaveBeenCalled();
  });

  it("starts the terminal on its own plan when the plugin names no service", async () => {
    const { plugins, agent, facts, shared, spawn } = setup();
    spawn.mockImplementation((_input: unknown, output: SpawnPlanOutput) => { output.args = ["--own"]; });
    shared.mockResolvedValue(null);
    const { plan } = await buildPlan(plugins, agent, facts, ctx);
    expect(plan).toMatchObject({ command: "cli", args: ["--own"] });
    expect(plan.service).toBeUndefined();
    expect(planReports(plan)).toBe(true);
    expect(plan.token).toBeTruthy();
  });

  it("never installs a direct or bare plan on refusal or hook failure", async () => {
    const { plugins, agent, facts, shared, spawn } = setup();
    const bare = agent.entry.hooks["bare.plan"] = vi.fn();
    const start = () => buildStartPlan(plugins, agent.entry.id, facts, ctx, null, null, { op: 1, index: 0 }, () => true);
    shared.mockRejectedValue(new Error("unsupported service"));
    expect(await start()).toEqual({ failed: "unsupported service" });
    spawn.mockRejectedValue(new Error("cannot prepare"));
    expect(await start()).toEqual({ failed: "cannot prepare" });
    expect(bare).not.toHaveBeenCalled();
    expect(peekPaneSpawnSpec(facts.paneId)).toBeUndefined();
  });
});
