import { CommandRefusal } from "../../presentation/commandFailure";
// FIRST, before anything that reaches the mocked IPC — see testSupport.
import {
  PERSON,
  resetCoreCommandTestState,
  setup,
  twoWorkspaces,
  workspace,
} from "./testSupport";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CommandRegistry, CommandSource } from "../../domain/commands";
import { readMcpReply, handleMcpLine, type McpServerBody } from "../../domain/mcp";
import type { McpLibraryRow } from "../mcpLibrary";
import { recordsOf, recordOf, stringOf } from "../../testing/values.test-support";

beforeEach(() => {
  resetCoreCommandTestState();
});

/** An agent calling from its own pane, in `wsId`. */
const paneIn = (wsId: string): CommandSource => ({
  kind: "external",
  client: "claude",
  pane: { id: "p1", workspaceId: wsId, label: "Claude 1" },
});

const github: McpServerBody = {
  transport: "stdio",
  command: "npx",
  args: ["-y", "@modelcontextprotocol/server-github"],
  env: { GITHUB_PERSONAL_ACCESS_TOKEN: "ghp_secret" },
};

const row = (over: Partial<McpLibraryRow> = {}): McpLibraryRow => ({
  scope: { kind: "global" },
  name: "github",
  verdict: { kind: "ok", body: github },
  ...over,
});

/** The MCP-library tools as an MCP client sees them, driven through the real
 * projection over the real registry — `inputSchema` by tool name. */
async function projectMcpTools(registry: CommandRegistry): Promise<Map<string, unknown>> {
  const reply = await handleMcpLine(
    {
      bind: () => ({ list: registry.list, execute: (id, args) => registry.execute(id, args, PERSON) }),
    },
    () => ({ name: "KeepDeck", version: "test" }),
    JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
    { pane: "pane-1" },
  ).then(readMcpReply);
  const parsed = recordOf(JSON.parse(reply ?? "{}"), "tools reply");
  const tools = recordsOf(recordOf(parsed.result, "tools result").tools, "tools");
  return new Map(
    tools
      .filter((tool) => stringOf(tool.name, "tool name").startsWith("mcp_"))
      .map((tool) => [stringOf(tool.name, "tool name"), tool.inputSchema]),
  );
}

describe("the MCP-library set as MCP tools", () => {
  it("projects every command, with the args an agent has to send", async () => {
    const { registry } = setup([workspace({})]);
    const tools = await projectMcpTools(registry);

    expect([...tools.keys()].sort()).toEqual([
      "mcp_create",
      "mcp_delete",
      "mcp_list",
      "mcp_read",
      "mcp_rename",
      "mcp_update",
    ]);
    // ONE spec argument carries the whole definition: the transports differ
    // in their fields and the projection's arguments are flat primitives.
    expect(tools.get("mcp_create")).toEqual({
      type: "object",
      additionalProperties: false,
      properties: {
        scope: { type: "string", description: expect.stringContaining("global") },
        name: { type: "string", description: expect.any(String) },
        spec: { type: "string", description: expect.stringContaining('"transport"') },
      },
      required: ["scope", "name", "spec"],
    });
    // The default an agent is told is the one a spec without the flag gets.
    for (const tool of ["mcp_create", "mcp_update"]) {
      expect(JSON.stringify(tools.get(tool))).toContain(
        String.raw`Left out, it is true for a new server and unchanged on update.`,
      );
    }
  });
});

describe("mcp.list and mcp.read", () => {
  it("keeps all connection material private in both commands and MCP replies", async () => {
    const { registry, mcpLibrary } = setup([workspace({})]);
    const servers: { name: string; body: McpServerBody }[] = [
      { name: "local", body: { transport: "stdio", command: "secret-command",
        args: ["secret-arg"], env: { "secret-key": "secret-value" } } },
      { name: "remote", body: { transport: "http", url: "https://example.test/secret-path",
        headers: { "secret-header": "secret-value" }, bearerToken: "secret-token", shareConnection: true } },
    ];
    vi.mocked(mcpLibrary.list).mockResolvedValue([
      ...servers.map(({ name, body }) => row({ name, verdict: { kind: "ok", body } })),
      row({ name: "broken", verdict: { kind: "malformed", reason: "unknown field" } }),
    ]);
    const expected = [
      { name: "local", transport: "stdio", shareConnection: false },
      { name: "remote", transport: "http", shareConnection: true, bearerToken: true },
      { name: "broken", malformed: "unknown field" },
    ];
    async function check(method: string, args: Record<string, string>, value: unknown) {
      expect(await registry.execute("mcp." + method, args, PERSON)).toEqual({ ok: true, value });
      const reply = await handleMcpLine(
        { bind: () => ({ list: registry.list, execute: (id, params) => registry.execute(id, params, paneIn("ws-1")) }) },
        () => ({ name: "KeepDeck", version: "test" }),
        JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/call",
          params: { name: "mcp_" + method, arguments: args } }),
        { pane: "p1" },
      ).then(readMcpReply);
      const result = recordOf(recordOf(JSON.parse(reply ?? "{}"), "reply").result, "tool result");
      expect(result.isError).not.toBe(true);
      expect(reply).toContain("shareConnection");
      expect(reply).not.toContain("secret-");
    }
    await check("list", { scope: "global" }, expected);
    for (const [i, server] of servers.entries()) {
      vi.mocked(mcpLibrary.read).mockResolvedValue(server);
      await check("read", { scope: "global", name: server.name }, expected[i]);
    }
    expect(JSON.stringify(registry.journal())).not.toContain("secret-");
  });

  it("reports the login state without exposing its reference or custom headers", async () => {
    const { registry, mcpLibrary } = setup(twoWorkspaces());
    const body = { transport: "http" as const, url: "https://example.test", headers: { Key: "secret" }, oauth: "private-id" };
    vi.mocked(mcpLibrary.list).mockResolvedValue([row({ name: "remote", login: "expired", verdict: { kind: "ok", body } })]);
    vi.mocked(mcpLibrary.read).mockResolvedValue({ name: "remote", body, login: "expired" });
    const summary = { name: "remote", transport: "http", login: "expired",
      shareConnection: false, bearerToken: false, browserSignIn: true };
    const list = await registry.execute("mcp.list", { scope: "workspace" }, paneIn("ws-2"));
    const read = await registry.execute("mcp.read", { scope: "workspace", name: "remote" }, paneIn("ws-2"));
    expect(list).toMatchObject({ ok: true, value: [summary] });
    expect(read).toMatchObject({ ok: true, value: summary });
    expect(JSON.stringify([list, read])).not.toMatch(/secret|private-id/);
  });

  it("reads one server the same way, in the scope asked", async () => {
    const { registry, mcpLibrary } = setup(twoWorkspaces());
    vi.mocked(mcpLibrary.read).mockResolvedValue({
      name: "remote",
      body: { transport: "http", url: "https://mcp.example/", headers: {}, bearerToken: "t" },
    });

    const result = await registry.execute(
      "mcp.read",
      { scope: "workspace", name: "remote" },
      paneIn("ws-2"),
    );

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.value).toEqual({
        name: "remote",
        transport: "http",
        bearerToken: true,
        shareConnection: false,
      });
    }
    // The caller's OWN workspace, not the one on screen (ws-1 is active).
    expect(mcpLibrary.read).toHaveBeenCalledWith({ kind: "workspace", wsId: "ws-2" }, "remote");
  });
});

describe("mcp.create and mcp.update", () => {
  it("reads the spec with the file's own codec and hands the library a draft", async () => {
    const { registry, mcpLibrary } = setup([workspace({})]);

    const result = await registry.execute(
      "mcp.create",
      { scope: "global", name: "github", spec: JSON.stringify(github) },
      PERSON,
    );

    expect(result.ok).toBe(true);
    if (result.ok) expect(result.value).toEqual({ name: "github" });
    expect(mcpLibrary.create).toHaveBeenCalledWith(
      { kind: "global" },
      { name: "github", body: { ...github, shareConnection: true } },
      null,
    );
  });

  it("creates a server shared unless the spec says otherwise", async () => {
    const { registry, mcpLibrary } = setup([workspace({})]);
    const spec = JSON.stringify({ ...github, shareConnection: false });

    await registry.execute("mcp.create", { scope: "global", name: "github", spec }, PERSON);

    expect(mcpLibrary.create).toHaveBeenCalledWith({ kind: "global" }, { name: "github", body: github }, null);
  });

  it.each([true, false])("changes only connection sharing to %s without needing the launch spec", async shareConnection => {
    const { registry, mcpLibrary } = setup([workspace({})]);
    const args = { scope: "global", name: "github", spec: JSON.stringify({ shareConnection }) };
    expect(await registry.execute("mcp.update", args, PERSON)).toEqual({ ok: true, value: { name: "github" } });
    expect(mcpLibrary.update).toHaveBeenCalledWith({ kind: "global" }, { name: "github", shareConnection }, null);
    expect(mcpLibrary.read).not.toHaveBeenCalled();
    expect((await registry.execute("mcp.create", args, PERSON)).ok).toBe(false);
    const partial = { ...args, spec: JSON.stringify({ shareConnection, env: {} }) };
    expect((await registry.execute("mcp.update", partial, PERSON)).ok).toBe(false);
    expect(mcpLibrary.update).toHaveBeenCalledTimes(1);
  });

  // A full replacement that omits sharing preserves the current setting.
  it.each([
    ["a private server", github, undefined, github],
    ["a shared server", { ...github, shareConnection: true }, undefined, { ...github, shareConnection: true }],
    ["a server the spec turns off", { ...github, shareConnection: true }, false, github],
  ])("keeps the sharing of %s on update unless the spec states it", async (_, stored, stated, written) => {
    const { registry, mcpLibrary } = setup([workspace({})]);
    vi.mocked(mcpLibrary.read).mockResolvedValue({ name: "github", body: stored });
    const spec = JSON.stringify({ ...github, ...(stated === undefined ? {} : { shareConnection: stated }) });

    await registry.execute("mcp.update", { scope: "global", name: "github", spec }, PERSON);

    expect(mcpLibrary.read).toHaveBeenCalledWith({ kind: "global" }, "github");
    expect(mcpLibrary.update).toHaveBeenCalledWith({ kind: "global" }, { name: "github", body: written }, null);
  });

  it("refuses a spec the codec cannot carry, in the codec's words, before any call", async () => {
    const { registry, mcpLibrary } = setup([workspace({})]);

    const result = await registry.execute(
      "mcp.create",
      {
        scope: "global",
        name: "github",
        spec: '{"transport":"stdio","command":"npx","startup_timeout_sec":"30"}',
      },
      PERSON,
    );

    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toBe('spec: unknown field');
    expect(mcpLibrary.create).not.toHaveBeenCalled();
  });

  it("keeps private configuration out of rejected calls and audit events", async () => {
    const { registry, mcpLibrary } = setup([workspace({})]);
    const marker = "private-configuration-41f";
    const draft = { name: "example", scope: "global", spec: JSON.stringify(github) };
    vi.mocked(mcpLibrary.create).mockRejectedValueOnce(new Error(marker));
    for (const args of [
      { ...draft, [marker]: true },
      { ...draft, scope: marker },
      { ...draft, spec: JSON.stringify({ ...github, [marker]: marker }) },
      { ...draft, spec: JSON.stringify({ transport: "http", url: "https://example.invalid", bearerToken: marker }) },
    ]) {
      const result = await registry.execute("mcp.create", args, PERSON);
      expect(result.ok).toBe(false);
      expect(JSON.stringify(result)).not.toContain(marker);
    }
    expect(mcpLibrary.create).toHaveBeenCalledTimes(1);
    expect(JSON.stringify(registry.journal())).not.toContain(marker);
  });

  it("updates through the library, which refuses what is not there", async () => {
    const { registry, mcpLibrary } = setup([workspace({})]);
    vi.mocked(mcpLibrary.read).mockRejectedValue(new CommandRefusal('No server "github" in the global library'));
    vi.mocked(mcpLibrary.update).mockRejectedValue(new CommandRefusal('No server "github" in the global library'));

    const result = await registry.execute(
      "mcp.update",
      { scope: "global", name: "github", spec: JSON.stringify(github) },
      PERSON,
    );

    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toContain('No server "github"');
    // Nothing to keep: the spec gets a new server's default.
    expect(mcpLibrary.update).toHaveBeenCalledWith(
      { kind: "global" }, { name: "github", body: { ...github, shareConnection: true } }, null,
    );
  });
});

/**
 * The library's door refuses a writer the lifecycle has forgotten, under its
 * own lock (integration row B26) — so an agent's write names its pane, and a
 * person's names nobody.
 */
describe("an agent's MCP library write names its writer", () => {
  it("create and delete from a pane carry that pane; the host's carry no writer", async () => {
    const { registry, mcpLibrary } = setup([workspace({})]);

    await registry.execute("mcp.create", { scope: "global", name: "github", spec: JSON.stringify(github) }, paneIn("ws-1"));
    await registry.execute("mcp.delete", { scope: "global", name: "github" }, paneIn("ws-1"));
    await registry.execute("mcp.delete", { scope: "global", name: "github" }, PERSON);

    const writer = expect.objectContaining({ workspace: "ws-1", pane: "p1" });
    expect(mcpLibrary.create).toHaveBeenCalledWith(
      { kind: "global" }, { name: "github", body: { ...github, shareConnection: true } }, writer,
    );
    expect(mcpLibrary.remove).toHaveBeenNthCalledWith(1, { kind: "global" }, "github", writer);
    expect(mcpLibrary.remove).toHaveBeenNthCalledWith(2, { kind: "global" }, "github", null);
  });
});

describe("mcp.rename and mcp.delete", () => {
  it("rename moves within the scope and answers the new name", async () => {
    const { registry, mcpLibrary } = setup([workspace({})]);

    const result = await registry.execute(
      "mcp.rename",
      { scope: "global", from: "github", to: "gh" },
      PERSON,
    );

    expect(result.ok).toBe(true);
    if (result.ok) expect(result.value).toEqual({ name: "gh" });
    expect(mcpLibrary.rename).toHaveBeenCalledWith({ kind: "global" }, "github", "gh", null);
  });

  it("delete removes within the scope and echoes the name", async () => {
    const { registry, mcpLibrary } = setup(twoWorkspaces());

    const result = await registry.execute(
      "mcp.delete",
      { scope: "workspace", name: "github" },
      PERSON,
    );

    expect(result.ok).toBe(true);
    if (result.ok) expect(result.value).toEqual({ name: "github" });
    // A host caller's "this workspace" is the one on screen.
    expect(mcpLibrary.remove).toHaveBeenCalledWith({ kind: "workspace", wsId: "ws-1" }, "github", null);
  });
});
