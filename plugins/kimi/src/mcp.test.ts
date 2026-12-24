import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import type { McpServerSpec, McpStdioServerSpec } from "@keepdeck/plugin-api";
import mcpManifest from "../resources/keepdeck/kimi.plugin.json";
import { KIMI_LIBRARY_ENV, KIMI_MCP_ENV, kimiMcpEnv, kimiMcpWait } from "./mcp";

const github: McpServerSpec = {
  name: "github",
  transport: "http",
  url: "https://api.githubcopilot.com/mcp/",
  bearerTokenEnv: "GH_TOKEN",
};

const deck = (args: string[] = ["--mcp-shim", "/home/mcp.sock"]): McpStdioServerSpec => ({
  name: "keepdeck",
  transport: "stdio",
  command: "/bin/keepdeck",
  args,
  deckSocket: { path: "/home/mcp.sock" },
});

const library = (args: string[]): McpStdioServerSpec => ({
  name: "library",
  transport: "stdio",
  command: "/bin/sh",
  args,
  libraryToolServer: true,
});

/** The launcher as kimi starts it: a real shell, the plugin's own folder. */
describe("the companion's launcher", () => {
  /** One of the companion's servers, by the very command kimi is given. */
  const launch = (server: keyof typeof mcpManifest.mcpServers, env: Record<string, string>, stdin = "") =>
    spawnSync(mcpManifest.mcpServers[server].command, mcpManifest.mcpServers[server].args, {
      cwd: fileURLToPath(new URL("../resources/keepdeck", import.meta.url)),
      env: { PATH: process.env.PATH ?? "/usr/bin:/bin", ...env },
      input: stdin,
      encoding: "utf8",
    });

  it("runs the pane's server with exactly the words it was declared with", () => {
    // An app folder with spaces and a quote: what a shell line loses first.
    const args = ["-c", 'printf "%s\\n" "$@"', "sh", "--mcp-shim", "/it's here/mcp.sock", "$HOME", "--client", "s"];
    const env = kimiMcpEnv({ servers: [github, { ...deck(args), command: "/bin/sh" }, library([...args, "joined"])] });
    expect(env.map(([name]) => name)).toEqual([KIMI_MCP_ENV, KIMI_LIBRARY_ENV]);
    const words = (server: Parameters<typeof launch>[0]) =>
      launch(server, Object.fromEntries(env)).stdout.trim().split("\n");
    expect(words("keepdeck")).toEqual(args.slice(3));
    expect(words("library")).toEqual([...args.slice(3), "joined"]);
  });

  it("names no server that is not among the pane's", () => {
    expect(kimiMcpEnv(undefined)).toEqual([]);
    expect(kimiMcpEnv({ servers: [github] })).toEqual([]);
    expect(kimiMcpEnv({ servers: [deck()] }).map(([name]) => name)).toEqual([KIMI_MCP_ENV]);
  });

  it.each<{ server: Parameters<typeof launch>[0]; env: Record<string, string>; when: string }>([
    { server: "keepdeck", env: {}, when: "in a session KeepDeck did not start" },
    { server: "library", env: {}, when: "in a session KeepDeck did not start" },
    { server: "library", env: { [KIMI_MCP_ENV]: "exit 1" }, when: "in a pane without a library" },
  ])("$server is a server with no tools $when", ({ server, env }) => {
    // Failing there would put an error in every kimi of the user's.
    const run = launch(
      server,
      env,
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
        result: { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: server, version: mcpManifest.version } },
      },
      { jsonrpc: "2.0", id: 1, result: { tools: [] } },
      { jsonrpc: "2.0", id: "a-2", result: {} },
    ]);
  });
});

describe("how long kimi waits for a library", () => {
  it("is longer than KeepDeck takes to answer for one", () => {
    const rust = readFileSync(resolve("crates/mcp/impl/src/infrastructure/mod.rs"), "utf8");
    const listed = Number(/const JOINED_LIST: Duration = Duration::from_secs\((\d+)\)/.exec(rust)?.[1]) * 1000;
    const [[name, wait]] = kimiMcpWait(undefined);
    expect(name).toBe("KIMI_MCP_STARTUP_WAIT_MS");
    expect(Number(wait)).toBeGreaterThan(listed);
  });

  it("is the user's own when their config sets it, a zero too", () => {
    expect(kimiMcpWait({ mcp: { startup_wait_ms: 0 } })).toEqual([]);
    expect(kimiMcpWait({ mcp: { tool_timeout_ms: 1 } })).toHaveLength(1);
  });
});
