// @vitest-environment happy-dom
import { resolve } from "node:path";
import { API_VERSION, MIN_COMPATIBLE_API_VERSION, readManifest, type KeepDeckPlugin, type SharedClientPlan } from "@keepdeck/plugin-api";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { PluginInstall } from "../src/plugins/host/host";
import { startDeck, type Deck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";
import { flushed } from "../src/testing/host/stage";
import { alive } from "../src/testing/host/serviceProcess";

// Keep this independent of the three shipped plugins and their native adapters.
const agentType = "sample";
const cli = resolve("src/testing/host/serviceAgent.mjs");

function install(minApiVersion = MIN_COMPATIBLE_API_VERSION, mode: "normal" | "direct" | "native" = "normal") {
  const parsed = readManifest({
    id: "fixture.sample", name: "Sample", version: "1.0.0", minApiVersion, category: "cli",
    description: "Test a shared agent through the public plugin contract.",
    capabilities: [{ kind: "exec", commands: ["node"] }],
    contributes: { agents: [{
      id: agentType, label: "Sample", bin: "node",
      features: [
        { id: "session.new", label: "New", group: "sessions" },
        { id: "integration.mcp", label: "MCP servers", group: "integration" },
        { id: "target.remote", label: "Remote", group: "execution", parameters: { schemes: ["ws"] } },
      ],
    }] },
  });
  if (!parsed.ok) throw new Error(parsed.errors.join(", "));
  const validate = vi.fn(async () => {});
  const connect = vi.fn(async (): Promise<SharedClientPlan | null> => mode === "direct" ? null : ({
    service: {
      key: "sample", command: "node", args: [cli, "serve"], env: [],
      ready: { kind: "jsonLine", field: "url", passwordEnv: "FIXTURE_PASSWORD", probe: "tcp" },
      clientFlag: "--connect", clientArgIndex: 1,
      ...(mode === "native" && { clientConfig: "{}" }),
    },
  }));
  const load = vi.fn(async (): Promise<KeepDeckPlugin> => ({
    activate(ctx) {
      ctx.agents.register({
        id: agentType, label: "Sample", detect: { bin: "node" },
        hooks: {
          "spawn.plan"(input, output) {
            output.args = [cli, ...(input.target ? ["--target", input.target.endpoint] : mode === "direct" ? ["--direct"] : []), "--unbound"];
          },
          "service.validate": validate,
          "service.connect": connect,
        },
      });
    },
  }));
  return { manifest: parsed.manifest, load, validate, connect };
}

describe("a fourth built-in shared agent", () => {
  const host = useHost();
  let deck: Deck | undefined;
  afterEach(() => {
    deck?.dispose();
    deck = undefined;
  });
  async function open(plugin: PluginInstall) {
    deck = await startDeck(host(), {}, { plugins: [plugin] });
    return deck;
  }

  it("shares one authenticated service while each terminal keeps its tools and role", async () => {
    const plugin = install();
    const d = await open(plugin);
    const direct = (await d.agentUp()).paneId;
    const catalog = (await d.tools(direct)).sort();
    expect(catalog).toContain("task_create");
    const { paneUsesSharedService } = await import("../src/app/ptyManager");
    expect(paneUsesSharedService(direct)).toBe(false);
    async function connect(role: string, team?: string) {
      // A Share is refused if anything moves while it is checked: what the
      // earlier agents left is written, saved and decided on first.
      await flushed(host(), d);
      await d.saveHandled();
      await host().until("the machine has decided on the saved deck", () => d.decided(), 15_000);
      const pane = await d.addAgent({ agentType, role, team, share: true, asker: "user" });
      await host().until("the authenticated terminal is ready", () => d.slot(pane) === "live" && d.output(pane).includes("stub: ready"));
      const pid = Number(/connected to pid (\d+)/.exec(d.output(pane))?.[1]);
      expect(alive(pid)).toBe(true);
      expect(paneUsesSharedService(pane)).toBe(true);
      expect((await d.tools(pane)).sort()).toEqual(catalog);
      return { pane, pid };
    }
    const { pane: lead, pid } = await connect("lead");
    const team = d.pane(lead).team.teamId;
    const task = { title: "Assigned by the lead", assignee: "lead" };
    expect(await d.ask(lead, "task.create", task)).toMatchObject({ ok: true, value: { assignee: "lead" } });
    for (const role of ["impl-1", "reviewer-1", "tester-1", "analyst-1"]) {
      const { pane: member, pid: memberPid } = await connect(role, team);
      expect(memberPid).toBe(pid);
      expect(await d.ask(member, "task.create", task)).toMatchObject({
        ok: false, error: { message: expect.stringContaining("assignee is set by lead") },
      });
      expect(await d.ask(member, "task.create", { title: "My task", assignee: role })).toMatchObject({ ok: true });
      // The card leaves the deck before the close is over.
      const closing = host().tape.length;
      await d.closeAgent(member);
      await host().until("the member's close is over", () => d.over(closing), 15_000);
      expect(alive(pid)).toBe(true);
    }
    const { pane: peer, pid: peerPid } = await connect("peer");
    expect(peerPid).toBe(pid);
    expect(d.pane(peer).team.teamId).not.toBe(team);
    await d.closeAgent(lead);
    expect(alive(pid)).toBe(true);
    expect(await d.ask(peer, "task.create", { title: "Priority", priority: "high" })).toMatchObject({
      ok: true, value: { priority: "high" },
    });
    await d.closeAgent(peer);
    await host().until("the last client released the server", () => !alive(pid), 15_000);
    expect((await d.tools(direct)).sort()).toEqual(catalog);
  });

  it("keeps an explicit target and skips both local hooks", async () => {
    const plugin = install();
    const d = await open(plugin);
    const endpoint = "ws://127.0.0.1:9";
    const pane = await d.addAgent({ agentType, role: "lead", endpoint, asker: "user" });
    await host().until("the target reached the client", () => d.slot(pane) === "live" && d.output(pane).includes("explicit target " + endpoint));
    expect(plugin.validate).not.toHaveBeenCalled();
    expect(plugin.connect).not.toHaveBeenCalled();
    const { paneUsesSharedService } = await import("../src/app/ptyManager");
    expect(paneUsesSharedService(pane)).toBe(false);
  });

  it("starts a terminal that needs no service directly, with its tools", async () => {
    const d = await open(install(MIN_COMPATIBLE_API_VERSION, "direct"));
    const pane = await d.addAgent({ agentType, role: "lead", asker: "user" });
    await host().until("the terminal is ready", () => d.slot(pane) === "live" && d.output(pane).includes("stub: ready"));
    const { paneUsesSharedService } = await import("../src/app/ptyManager");
    expect(paneUsesSharedService(pane)).toBe(false);
    expect(await d.tools(pane)).toContain("project_list");
  });

  it("refuses clientConfig without a registered native adapter", async () => {
    const d = await open(install(MIN_COMPATIBLE_API_VERSION, "native"));
    const pane = await d.addAgent({ agentType, role: "lead", asker: "user" });
    const { paneSessionState } = await import("../src/app/ptyManager");
    await host().until("the host refused the client", () => d.slot(pane) === "failed");
    expect(paneSessionState(pane)).toMatchObject({ message: expect.stringContaining("no built-in adapter") });
  });

  it.each([MIN_COMPATIBLE_API_VERSION - 1, API_VERSION + 1])("rejects API %i before loading the plugin", async (version) => {
    const plugin = install(version);
    const d = await open(plugin);
    const status = () => d.runtime.plugins.pluginHost.getInstalled().find(p => p.manifest.id === plugin.manifest.id)?.status;
    await host().until("the plugin was rejected", () => status()?.kind === "failed");
    expect(status()).toMatchObject({ reason: expect.stringContaining("needs plugin API " + version) });
    expect(plugin.load).not.toHaveBeenCalled();
  });
});
