import { describe, expect, it, vi } from "vitest";
import {
  declaredAgentBins,
  probeableAgentBins,
  readManifest,
  type AgentContribution,
  type AgentContributionSummary,
  type SpawnPlanOutput,
} from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import standardManifest from "../plugins/opencode/manifest.json";
import standard from "../plugins/opencode/src";
import nativeManifest from "../plugins/opencode-native/manifest.json";
import native from "../plugins/opencode-native/src";
import { fakeOpencode, fakeOpencodeSettings, v2Session } from "../plugins/opencode-common/src/fakeOpencode.test-support";
import { historyStores } from "../src/app/historyStores";
import { createSessionIndexManager } from "../src/app/sessionIndexManager";
import { createAgentBins } from "../src/app/plugins/agentBins";
import { fakePluginContext } from "../src/plugins/pluginContext.testSupport";
import { hydrateDeck, serializeDeck } from "../src/domain/deck/persist";
import { emptyJournal } from "../src/domain/journal";
import { createWorkspaceInstance } from "../src/domain/workspaceInstance";

const clients = [
  { module: standard, manifest: standardManifest },
  { module: native, manifest: nativeManifest },
];

describe("the two OpenCode clients", () => {
  it.each([
    { installed: ["opencode"] },
    { installed: ["opencode-native"] },
    { installed: ["opencode", "opencode-native"] },
    { installed: [] },
  ])("detects and activates the installed clients independently ($installed)", async ({ installed }) => {
    const bins = createAgentBins(async (names) => names.map((bin) => ({ bin, installed: installed.includes(bin) })));
    const agents: AgentContribution[] = [];
    const declarations: AgentContributionSummary[] = [];
    for (const client of clients) {
      const result = readManifest(client.manifest);
      if (!result.ok) throw new Error(JSON.stringify(result.errors));
      declarations.push(...(result.manifest.contributes.agents ?? []));
      const names = declaredAgentBins(result.manifest);
      expect(names).toHaveLength(1);
      expect(probeableAgentBins(result.manifest)).toEqual(names);
      await bins.detect(names);
      if (!names.every(bins.installed)) continue;
      const settings = fakeOpencodeSettings();
      await client.module.activate(fakePluginContext({
        settings,
        agents: {
          register(agent) {
            expect(agent.detect.bin).toBe(names[0]);
            expect(agent.id).toBe(agent.detect.bin);
            expect(agent.label).toBe(client.manifest.contributes.agents[0].label);
            agents.push(agent);
            return { dispose() {} };
          },
        },
      }));
      expect(client.manifest.contributes.settings).toBe(true);
      expect(await settings.read()).toMatchObject({ sessionTabs: false });
    }
    expect(agents.map((a) => a.id)).toEqual(installed);

    const stores = historyStores(declarations);
    const scan = vi.fn(async () => ({ dropped: [] }));
    const manager = createSessionIndexManager({
      list: () => agents.map((entry) => ({ entry })),
      subscribe: () => () => {},
    }, { stores: () => stores, scan });
    manager.ensureFresh();
    if (installed.length) {
      expect(scan).toHaveBeenCalledWith([{
        agentId: "opencode",
        aliases: ["opencode-native"],
        history: agents[0].history,
      }], expect.any(Function));
    } else {
      expect(scan).not.toHaveBeenCalled();
    }
    manager.dispose();
  });

  it("restores both agent choices and their bound sessions from the saved deck", () => {
    const panes = ["opencode", "opencode-native"].map((agentType, i) => ({
      id: `pane-${i + 1}`,
      agentType,
      team: { teamId: "team-1", role: i ? "tester-1" : "lead", roleId: null },
      session: { id: `ses_${i}`, boundAt: "2026-12-19T00:00:00Z" },
    }));
    const saved = serializeDeck({
      activeId: "ws-1", journal: emptyJournal, viewByWs: {}, recentTeams: [],
      workspaces: [{
        id: "ws-1", instance: createWorkspaceInstance(), name: "ws", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null,
        teams: [{ id: "team-1", name: "team", location: { kind: "attached", cwd: "/repo" } }],
        panes,
      }],
    });
    const restored = hydrateDeck(saved);
    if (restored.kind !== "ok") throw new Error(restored.kind);
    expect(restored.deck.state.workspaces[0].panes).toMatchObject(panes);
  });

  it("runs Native 0.x and the 2.x relocating fork commands with the same server recipe", async () => {
    const sessionId = "ses_0db9e24cbffej1WlbsRKynAHf3";
    const { services } = fakeOpencode({
      generation: 2,
      sessions: { [sessionId]: v2Session(sessionId, "/src") },
      answer: (run) => run.args[0] === "--version" ? { text: "opencode v2.6.4", code: 0 } : undefined,
    }).ports;
    const spawn = vi.spyOn(services.sessions, "spawn");
    const agents: AgentContribution[] = [];
    await native.activate(fakePluginContext({
      settings: fakeOpencodeSettings(),
      agents: { register(agent) { agents.push(agent); return { dispose() {} }; } },
      services: {
        ...services,
        env: { get: async () => null },
        fs: {
          ...services.fs,
          readDir: async (dir) => [{ name: "cli.json", path: `${dir}/cli.json`, kind: "file" }],
          readFile: async (path) => {
            const text = '{"plugins":["mine"]}';
            return { path, text, isBinary: false, size: text.length, truncated: false, readBytes: text.length };
          },
        },
      },
      log: { warn: vi.fn() },
      workspaces: { dir: async () => "/plugin/ws-1" },
      resources: { path: async (name) => `/resources/${name}` },
    }));
    const agent = present(agents[0], "the native agent");
    const plan = (): SpawnPlanOutput => ({ command: agent.detect.bin, args: [], env: [] });
    const input = {
      paneId: "pane-1", workspace: { id: "ws-1", instance: "i" }, cwd: "/target",
      cliVersion: "0.1.0", sessionId, sourceCwd: "/src",
      mcp: { servers: [{
        name: "keepdeck", transport: "stdio" as const, command: "/bin/keepdeck", args: [],
        deckSocket: { path: "/fixture/socket", client: "synthetic" },
      }] },
    };
    const fresh = plan(), resume = plan(), fork = plan();
    await present(agent.hooks["spawn.plan"], "spawn")(input, fresh);
    await present(agent.hooks["resume.plan"], "resume")(input, resume);
    await present(agent.hooks["fork.plan"], "fork")(input, fork);
    for (const out of [fresh, resume, fork]) {
      expect(out.command).toBe("opencode-native");
      // Named beside the user's own, or Native asks to approve it.
      expect(JSON.parse(Object.fromEntries(out.envDefaults ?? []).OPENCODE_CLI_CONFIG_CONTENT)).toEqual({
        tabs: { mode: "off" },
        plugins: ["mine", "/resources/keepdeck-plugin"],
      });
      expect(out.args).not.toContain("--standalone");
      expect(Object.fromEntries(out.env).OPENCODE_KEEPDECK_SCREEN_DIR).toBe("/plugin/ws-1/screen-pane-1");
    }
    expect(resume.args.slice(-2)).toEqual(["-s", sessionId]);
    expect(fork.args.slice(-2)).toEqual(["-s", expect.stringMatching(/^ses_/)]);
    expect(fork.args[fork.args.length - 1]).not.toBe(sessionId);
    const connect = present(agent.hooks["service.connect"], "service.connect");
    const client = present(await connect(input, fork), "Native server");
    expect(client.args).toEqual(fork.args.slice(-2));
    expect(client.service.handoff).toBeTruthy();
    const commands = spawn.mock.calls.map(([spec]) => spec).filter((spec) => spec.args?.[0] === "session");
    expect(commands.map((spec) => spec.args?.[1])).toEqual(["export", "export", "import"]);
    for (const spec of commands) {
      expect(spec).toMatchObject({ command: "opencode", service: client.service });
      expect(spec.args).not.toContain("--standalone");
    }

    // The TUI beside a remote server observes no pane's screen.
    const remote = plan();
    await present(agent.hooks["spawn.plan"], "spawn")(
      { ...input, target: { kind: "nativeServer", endpoint: "http://vps:4096" } },
      remote,
    );
    expect(remote.envDefaults).toEqual([["OPENCODE_CLI_CONFIG_CONTENT", '{"tabs":{"mode":"off"}}']]);
  });
});
