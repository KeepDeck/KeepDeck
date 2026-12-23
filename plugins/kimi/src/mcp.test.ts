import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { describe, expect, it, vi } from "vitest";
import type { McpServerSpec, McpStdioServerSpec } from "@keepdeck/plugin-api";
import { deckServedByPlugin, KIMI_MCP_ENV, KIMI_MCP_PATH, kimiMcpArms, kimiMcpConfig, kimiMcpEnv } from "./mcp";

const server = (name: string): McpStdioServerSpec => ({
  name,
  transport: "stdio",
  command: "/bin/keepdeck",
  args: ["--mcp-shim", "/home/mcp.sock"],
});

/** The golden bytes: what the host wrote for a pane before the renderer moved
 * here, byte for byte — the pane's own secret on the shim, and a remote server
 * whose token stays in the environment. */
const GOLDEN_PANE =
  "{\n" +
  '  "mcpServers": {\n' +
  '    "keepdeck": {\n' +
  '      "command": "/bin/keepdeck",\n' +
  '      "args": [\n' +
  '        "--mcp-shim",\n' +
  '        "/home/mcp.sock",\n' +
  '        "--client",\n' +
  '        "kd-mcp-pane-secret"\n' +
  "      ]\n" +
  "    },\n" +
  '    "github": {\n' +
  '      "transport": "http",\n' +
  '      "url": "https://api.githubcopilot.com/mcp/",\n' +
  '      "bearerTokenEnvVar": "GH_TOKEN"\n' +
  "    }\n" +
  "  }\n" +
  "}\n";

const github: McpServerSpec = {
  name: "github",
  transport: "http",
  url: "https://api.githubcopilot.com/mcp/",
  bearerTokenEnv: "GH_TOKEN",
};

describe("kimi's mcp.json — the golden bytes", () => {
  it("renders a pane's servers exactly as the host did before the move", () => {
    const keepdeck = { ...server("keepdeck"), args: [...server("keepdeck").args, "--client", "kd-mcp-pane-secret"] };
    expect(kimiMcpConfig([keepdeck, github])).toBe(GOLDEN_PANE);
  });

  it("renders a folder shared by two panes with no secret — the host withholds it", () => {
    // One file per folder: two panes there would both announce whichever
    // secret was written last. The host asks for none, the shim falls back
    // to the pane's bridge, and the file says nothing of either pane.
    const anonymous = kimiMcpConfig([server("keepdeck")]);
    expect(anonymous).toBe(
      '{\n  "mcpServers": {\n    "keepdeck": {\n      "command": "/bin/keepdeck",\n      "args": [\n        "--mcp-shim",\n        "/home/mcp.sock"\n      ]\n    }\n  }\n}\n',
    );
    expect(anonymous).not.toContain("--client");
  });
});

describe("kimi's mcp.json", () => {
  it("keys every server by name in the shape kimi's loader reads", () => {
    const written = JSON.parse(kimiMcpConfig([server("keepdeck"), server("mnemo")]));
    expect(written).toEqual({
      mcpServers: {
        keepdeck: { command: "/bin/keepdeck", args: ["--mcp-shim", "/home/mcp.sock"] },
        mnemo: { command: "/bin/keepdeck", args: ["--mcp-shim", "/home/mcp.sock"] },
      },
    });
  });

  it("keeps a passthrough name out of the file — kimi inherits", () => {
    const written = JSON.parse(kimiMcpConfig([{ ...server("gh"), envPassthrough: ["GH_TOKEN"] }]));
    expect(written.mcpServers.gh).toEqual({ command: "/bin/keepdeck", args: ["--mcp-shim", "/home/mcp.sock"] });
  });

  it("declares a remote server by transport, token through kimi's own field", () => {
    // kimi's loader discriminates on `transport` and reads the token from the
    // variable `bearerTokenEnvVar` names — its native way to keep a secret
    // out of a file on disk.
    const written = JSON.parse(
      kimiMcpConfig([{ ...github, headers: { "X-Org": "keepdeck" } }]),
    );
    expect(written.mcpServers.github).toEqual({
      transport: "http",
      url: "https://api.githubcopilot.com/mcp/",
      headers: { "X-Org": "keepdeck" },
      bearerTokenEnvVar: "GH_TOKEN",
    });
  });

  it("writes only what a remote server declares", () => {
    const written = JSON.parse(
      kimiMcpConfig([{ name: "plain", transport: "http", url: "https://mcp.example/" }]),
    );
    expect(written.mcpServers.plain).toEqual({ transport: "http", url: "https://mcp.example/" });
  });
});

const deck = (args: string[] = ["--mcp-shim", "/home/mcp.sock"]): McpStdioServerSpec => ({
  ...server("keepdeck"),
  args,
  deckSocket: { path: "/home/mcp.sock" },
});

describe("kimiMcpArms — what the pane's cwd is given", () => {
  it("declares the file kimi reads, rendered from the pane's servers", () => {
    expect(kimiMcpArms({ servers: [deck(), github] }, false)).toEqual([
      { kind: "file", path: KIMI_MCP_PATH, content: kimiMcpConfig([deck(), github]) },
    ]);
    expect(KIMI_MCP_PATH).toBe(".kimi-code/mcp.json");
  });

  it("leaves KeepDeck's server out once the companion serves it — and only that one", () => {
    expect(kimiMcpArms({ servers: [deck(), github] }, true)).toEqual([
      { kind: "file", path: KIMI_MCP_PATH, content: kimiMcpConfig([github]) },
    ]);
    // With nothing left there is no file: a cwd whose mcp.json is the user's
    // own is not even asked for.
    expect(kimiMcpArms({ servers: [deck()] }, true)).toEqual([]);
  });

  it("declares nothing without servers, so a file an earlier launch planted is taken back", () => {
    expect(kimiMcpArms(undefined, false)).toEqual([]);
    expect(kimiMcpArms({ servers: [] }, false)).toEqual([]);
  });
});

describe("deckServedByPlugin — whether kimi starts the companion", () => {
  const ask = (text: string | null, home: string | null = null) => {
    const readFile = vi.fn(async () => {
      if (text === null) throw new Error("no such file");
      return { path: "installed.json", text, truncated: false, isBinary: false, size: text.length, readBytes: text.length };
    });
    return { readFile, answer: deckServedByPlugin({ fs: { readFile }, env: { get: async () => home } }) };
  };
  const registry = (...plugins: unknown[]) => JSON.stringify({ version: 1, plugins });

  it("says yes for the companion installed and enabled, in kimi's own home", async () => {
    const usual = ask(registry({ id: "keepdeck-teams", enabled: true }, { id: "keepdeck", enabled: true }));
    expect(await usual.answer).toBe(true);
    expect(usual.readFile).toHaveBeenCalledWith("~/.kimi-code/plugins/installed.json");

    const moved = ask(registry({ id: "keepdeck", enabled: true }), "/elsewhere");
    expect(await moved.answer).toBe(true);
    expect(moved.readFile).toHaveBeenCalledWith("/elsewhere/plugins/installed.json");
  });

  it("says no when it is absent or disabled, or the registry cannot be read", async () => {
    for (const text of [
      registry({ id: "keepdeck-teams", enabled: true }),
      registry({ id: "keepdeck", enabled: false }),
      "{}",
      "not json",
      null,
    ]) {
      expect(await ask(text).answer, String(text)).toBe(false);
    }
  });
});

/** The launcher as kimi starts it: a real shell, the plugin's own folder. */
describe("the companion's launcher", () => {
  const launch = (env: Record<string, string>, stdin = "") =>
    spawnSync("sh", ["./mcp.sh"], {
      cwd: fileURLToPath(new URL("../resources/keepdeck", import.meta.url)),
      env: { PATH: process.env.PATH ?? "/usr/bin:/bin", ...env },
      input: stdin,
      encoding: "utf8",
    });

  it("runs the pane's server with exactly the words it was declared with", () => {
    // An app folder with spaces and a quote: what a shell line loses first.
    const args = ["-c", 'printf "%s\\n" "$@"', "sh", "--mcp-shim", "/it's here/mcp.sock", "$HOME", "--client", "s"];
    const env = kimiMcpEnv({ servers: [github, { ...deck(args), command: "/bin/sh" }] });
    expect(env.map(([name]) => name)).toEqual([KIMI_MCP_ENV]);
    const run = launch(Object.fromEntries(env));
    expect(run.stdout.trim().split("\n")).toEqual(args.slice(3));
  });

  it("names no server for a pane KeepDeck's is not among", () => {
    expect(kimiMcpEnv(undefined)).toEqual([]);
    expect(kimiMcpEnv({ servers: [github] })).toEqual([]);
  });

  it("is a server with no tools in a session KeepDeck did not start", () => {
    // Failing there would put an error in every kimi of the user's.
    const run = launch(
      {},
      [
        { method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "kimi", version: "2" } }, jsonrpc: "2.0", id: 0 },
        { method: "notifications/initialized", jsonrpc: "2.0" },
        { method: "tools/list", jsonrpc: "2.0", id: 1 },
        { jsonrpc: "2.0", id: "a-2", method: "ping" },
      ]
        .map((message) => `${JSON.stringify(message)}\n`)
        .join(""),
    );
    expect(run.status).toBe(0);
    expect(run.stdout.trim().split("\n").map((line) => JSON.parse(line))).toEqual([
      {
        jsonrpc: "2.0",
        id: 0,
        result: { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "keepdeck", version: "1.0.0" } },
      },
      { jsonrpc: "2.0", id: 1, result: { tools: [] } },
      { jsonrpc: "2.0", id: "a-2", result: {} },
    ]);
  });
});
