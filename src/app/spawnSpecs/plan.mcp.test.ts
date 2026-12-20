// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MIN_COMPATIBLE_API_VERSION, type SpawnMcpInput } from "@keepdeck/plugin-api";
import { log } from "../../ipc/log";
import { buildResumeSpec, dropPaneSpawnSpec } from ".";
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
          args: ["--mcp-shim", "/sock", "--client", "pane-secret"],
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

  it("requires a bridge before preparing a shared cwd shim without --client", async () => {
    mcpState.entries = [
      { spec: { name: "keepdeck", transport: "stdio", command: "/bin/keepdeck",
        args: ["--mcp-shim", "/sock"], deckSocket: { path: "/sock" } }, env: [] },
      { ...github, spec: { ...github.spec, shareConnection: true } },
    ];
    const resume = vi.fn();
    h.register({ ...adopting, hooks: { "resume.plan": resume } });
    const build = (bridgeSocket: string) => buildResumeSpec(
      plugins, "claude",
      { paneId: "pane-9", workspace: W1, cwd: "/repo", stagedSkills, mcpAccess },
      { ...ctx, bridgeSocket }, "old-id", "restore",
    );
    await expect(build("")).rejects.toThrow("bridge is unavailable");
    expect(resume).not.toHaveBeenCalled();
    await expect(build("/bridge")).resolves.toBe(true);
    expect(resume).toHaveBeenCalledOnce();
    dropPaneSpawnSpec("pane-9");
  });

  it("keeps a file-based library reference usable after a failed launch hook", async () => {
    mcpState.entries = [
      { spec: { transport: "stdio", name: "keepdeck", command: "deck", args: ["--mcp-shim", "/sock", "--client", "pane"],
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
    expect(plan.library).toMatchObject([{ name: "github", bearerToken: GH_TOKEN[1] }]);
    expect(plan.env).not.toContainEqual(GH_TOKEN);
    expect(plan.mcpToken).toBeTruthy();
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
