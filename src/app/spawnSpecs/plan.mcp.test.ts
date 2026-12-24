// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MIN_COMPATIBLE_API_VERSION, type SpawnMcpInput } from "@keepdeck/plugin-api";
import { log } from "../../ipc/log";
import { present } from "@keepdeck/plugin-api/testing";
import { buildResumeSpec, dropPaneSpawnSpec, peekPaneSpawnSpec } from ".";
import { BRIDGE_ENV } from "./plans";
import {
  hostState,
  stagedSkills,
  mcpState,
  local,
  GH_TOKEN,
  github,
  specsOf,
  mcpAccess,
  plugins,
  installedPlugin,
  ctx,
  W1,
  adopting,
  ws,
  settle,
  planHarness,
} from "./planTestSupport";

/**
 * MCP through the plan: what the hook is told, what the pane's environment
 * carries, and when the file-fed delivery is taken. The rest of the build is
 * `plan.test.ts`; the harness is shared.
 */
describe("MCP servers through the plan", () => {
  const h = planHarness();

  beforeEach(() => h.reset());
  afterEach(() => h.teardown());

  it("MCP servers reach the hook input as a LIST, on spawn AND resume", async () => {
    // A list, not a server: the hook must loop, because the planned bank
    // contributes more members than the built-in transport. Each spec whole:
    // the deck's socket rides on its own server for a plugin that dials it
    // (opencode 2.x), and a rebuild that dropped it would cost that pane its
    // tools.
    mcpState.entries = [
      {
        spec: {
          name: "keepdeck",
          transport: "stdio",
          command: "/bin/keepdeck",
          args: ["--mcp-shim", "/sock"],
          deckSocket: { path: "/sock", client: "pane-secret" },
        },
        env: [],
      },
      local("mnemo", "/bin/mnemo"),
    ];
    const inputs: Array<SpawnMcpInput | undefined> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          inputs.push(input.mcp);
        },
        "resume.plan": (input) => {
          inputs.push(input.mcp);
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-9", workspace: W1, cwd: "/repo", stagedSkills, mcpAccess },
      ctx,
      "old-id",
      "restore",
    );
    const expected = { servers: specsOf(mcpState.entries) };
    expect(inputs).toEqual([expected, expected]);
  });

  it("hands an external plugin every server, the remote ones and their tokens included — the host loads none built before them", async () => {
    mcpState.entries = [local("keepdeck", "/bin/keepdeck"), github];
    const inputs: Array<SpawnMcpInput | undefined> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          inputs.push(input.mcp);
        },
      },
    });
    const external = (minApiVersion: number) =>
      installedPlugin({
        source: "external",
        minApiVersion,
        capabilities: [{ kind: "exec", commands: ["claude"] }],
      });

    hostState.installed = [external(MIN_COMPATIBLE_API_VERSION)];
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(inputs).toEqual([{ servers: specsOf(mcpState.entries) }]);
    expect(h.seen["pane-1"].env).toContainEqual(GH_TOKEN);
  });

  it("every agent's plugin is handed the servers — one fed by a file renders that file itself", async () => {
    // The host renders no CLI's config: argv, env or a file in the cwd is
    // the plugin's to make from the same list. What the specs only NAME is
    // owed to the pane's environment all the same.
    mcpState.entries = [github];
    const inputs: Array<SpawnMcpInput | undefined> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": () => {},
        "arm.plan": (input) => {
          inputs.push(input.mcp);
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(inputs).toEqual([{ servers: [github.spec] }]);
    expect(h.seen["pane-1"].env).toContainEqual(GH_TOKEN);
  });

  it("the pane's own variables win over a server's, and the clash is logged", async () => {
    // The plugin's and the host's variables carry the pane's identity and
    // config. A server whose file happens to name one of them must not
    // displace it for the whole pane — the PTY applies pairs last-wins, so
    // the server's pair goes first.
    const warned = vi.spyOn(log, "warn").mockImplementation(() => {});
    mcpState.entries = [{ ...github, env: [["CLAUDE_CONFIG_DIR", "/from-server"]] }];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (_input, output) => {
          output.env = [["CLAUDE_CONFIG_DIR", "/from-plugin"]];
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    const names = h.seen["pane-1"].env.map(([name]) => name);
    expect(names.indexOf("CLAUDE_CONFIG_DIR")).toBeLessThan(
      names.lastIndexOf("CLAUDE_CONFIG_DIR"),
    );
    const dirs = h.seen["pane-1"].env.filter(([name]) => name === "CLAUDE_CONFIG_DIR");
    expect(dirs[dirs.length - 1]).toEqual(["CLAUDE_CONFIG_DIR", "/from-plugin"]);
    expect(warned).toHaveBeenCalledWith(
      "web:agents",
      expect.stringContaining("CLAUDE_CONFIG_DIR"),
    );
    warned.mockRestore();
  });

  it("what the servers need in the environment reaches the plan — even a bare one", async () => {
    // The values a spec only NAMES live nowhere but here, and a file-fed CLI
    // reads its servers from its cwd whatever argv it got: a hook that threw
    // still yields a plan whose environment carries them.
    mcpState.entries = [github];
    h.register(adopting);
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(h.seen["pane-1"].env).toContainEqual(["GH_TOKEN", "ghp_secret"]);

    dropPaneSpawnSpec("pane-1");
    h.disposeAgents();
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": () => {
          throw new Error("hook broke");
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(h.seen["pane-1"].args).toEqual([]);
    expect(h.seen["pane-1"].env).toContainEqual(["GH_TOKEN", "ghp_secret"]);
  });

  it("asks for the servers with the secret its bridge carries, and with none when it has no bridge", async () => {
    // One secret: what a pane's reporters and its MCP clients are known by is
    // the same value, read from the same variable. A pane without a bridge
    // still starts, and says it is unheard.
    const asked: (string | null)[] = [];
    h.register({ ...adopting, hooks: { "resume.plan": () => {} } });
    const build = async (over: Partial<typeof ctx>) => {
      dropPaneSpawnSpec("pane-9");
      await buildResumeSpec(
        plugins, "claude",
        { paneId: "pane-9", workspace: W1, cwd: "/repo", stagedSkills,
          mcpAccess: async ({ client }) => { asked.push(client); return { entries: [] }; } },
        { ...ctx, ...over }, "old-id", "restore",
      );
      return present(peekPaneSpawnSpec("pane-9"), "the plan");
    };

    const plan = await build({});
    const bridge = present(plan.env.find(([name]) => name === BRIDGE_ENV), "the bridge")[1];
    expect(asked).toEqual([plan.token]);
    expect(JSON.parse(bridge)).toMatchObject({ token: plan.token });

    const down = await build({ bridgeSocket: "" });
    const noDir = await build({ paneBridgeDir: () => Promise.reject(new Error("disk full")) });
    expect(asked.slice(1)).toEqual([null, null]);
    expect(down.unconnected?.cause).toBe("bridge-down");
    expect(noDir.unconnected?.cause).toBe("pane-dir-failed");
    dropPaneSpawnSpec("pane-9");
  });

  it("starts a pane without a bridge on the servers its CLI reaches itself, and says which it went without", async () => {
    const warned = vi.spyOn(log, "warn").mockImplementation(() => {});
    const inputs: Array<SpawnMcpInput | undefined> = [];
    h.register({ ...adopting, hooks: { "resume.plan": (input) => { inputs.push(input.mcp); } } });
    const own = local("mnemo", "/bin/mnemo");
    const entries = [
      { spec: { transport: "stdio" as const, name: "keepdeck", command: "deck", args: ["--mcp-shim", "/sock"],
        deckSocket: { path: "/sock" } }, env: [] },
      { ...github, spec: { ...github.spec, shareConnection: true } },
      own,
    ];
    dropPaneSpawnSpec("pane-9");
    await buildResumeSpec(
      plugins, "claude",
      { paneId: "pane-9", workspace: W1, cwd: "/repo", stagedSkills, mcpAccess: async () => ({ entries }) },
      { ...ctx, bridgeSocket: "" }, "old-id", "restore",
    );
    const plan = present(peekPaneSpawnSpec("pane-9"), "the plan");
    expect(inputs).toEqual([{ servers: [own.spec] }]);
    expect(plan.library).toBeUndefined();
    expect(plan.env).not.toContainEqual(GH_TOKEN);
    expect(warned).toHaveBeenCalledWith("web:mcp", expect.stringContaining("keepdeck, github"));
    warned.mockRestore();
    dropPaneSpawnSpec("pane-9");
  });

  it("holds no library connection for a bare launch, which has no bridge to use one by", async () => {
    mcpState.entries = [
      { spec: { transport: "stdio", name: "keepdeck", command: "deck", args: ["--mcp-shim", "/sock"],
        deckSocket: { path: "/sock", client: "pane" } }, env: [] },
      { ...github, spec: { ...github.spec, shareConnection: true } },
    ];
    h.register({
      ...adopting,
      hooks: { "spawn.plan": () => { throw new Error("hook broke"); } },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    const plan = h.seen["pane-1"];
    expect(plan.unconnected?.cause).toBe("plan-failed");
    expect(plan.library).toBeUndefined();
    expect(plan.env).toEqual([]);
  });

  it("no MCP servers leaves the hook input sparse — nothing to tell apart", async () => {
    // Absent, not an empty list: a hook must not have to tell "the transport
    // is off" apart from "this host is too old to say".
    const inputs: Array<SpawnMcpInput | undefined> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          inputs.push(input.mcp);
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(inputs).toEqual([undefined]);
  });

});
