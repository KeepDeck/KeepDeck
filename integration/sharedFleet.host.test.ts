// @vitest-environment happy-dom
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { API_VERSION, type KeepDeckPlugin, type SharedClientPlan } from "@keepdeck/plugin-api";
import { describe, expect, it } from "vitest";
import { CODEX_SERVICE, connectCodex, validateCodex } from "../plugins/codex/src/service";
import type { PluginInstall } from "../src/plugins/host/host";
import { startDeck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";

// The launcher replaces process paths and profiles. Codex uses the shipped
// client adapter. OpenCode and Native exercise their respective transports.
const clients = {
  codex: process.env.KEEPDECK_TEST_CODEX,
  opencode: process.env.KEEPDECK_TEST_OPENCODE,
  "opencode-native": process.env.KEEPDECK_TEST_OPENCODE_NATIVE,
};
const ids = ["codex", "opencode", "opencode-native"] as const;

function adapter(id: keyof typeof clients, work: string, other: string, log: string): PluginInstall {
  const home = join(work, "fixture-" + id);
  mkdirSync(home);
  const launcher = join(home, "launch.cjs");
  const codex = id === "codex";
  const config = {
    provider: { synthetic: {
      npm: "@ai-sdk/openai-compatible", name: "Synthetic",
      options: { baseURL: "http://127.0.0.1:1/v1", apiKey: "fixture" },
      models: { synthetic: { name: "Synthetic", limit: { context: 65536, output: 2000 } } },
    } },
    model: "synthetic/synthetic", enabled_providers: ["synthetic"],
  };
  if (codex) writeFileSync(join(home, "config.toml"), [
    'model = "gpt-5.4"', 'model_provider = "fixture"', "check_for_update_on_startup = false",
    "[model_providers.fixture]", 'name = "Fixture"', 'base_url = "http://127.0.0.1:1/v1"',
    'wire_api = "responses"', "requires_openai_auth = false",
    ...[work, other].flatMap((root) => ["[projects." + JSON.stringify(root) + "]", 'trust_level = "trusted"']),
  ].join("\n"));
  writeFileSync(launcher, `
    const args = process.argv.slice(2);
    const home = ${JSON.stringify(home)};
    const serving = args[0] === "serve" || args[0] === "app-server";
    const env = {
      PATH: "/usr/bin:/bin", TERM: "xterm-256color", HOME: home, TMPDIR: home, CODEX_HOME: home,
      XDG_CONFIG_HOME: home+"/config", XDG_DATA_HOME: home+"/data",
      XDG_CACHE_HOME: home+"/cache", XDG_STATE_HOME: home+"/state",
      OPENCODE_CONFIG_CONTENT: ${JSON.stringify(JSON.stringify(config))},
      OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_DISABLE_AUTOUPDATE: "1",
      ...(process.env.OPENCODE_PASSWORD && { OPENCODE_PASSWORD: process.env.OPENCODE_PASSWORD }),
    };
    if (serving) {
      if (process.env.KEEPDECK_BRIDGE) process.exit(21);
      require("node:fs").appendFileSync(${JSON.stringify(log)}, JSON.stringify([${JSON.stringify(id)},process.pid])+"\\n");
    } else if (args[0] !== ${JSON.stringify(codex ? "--remote" : "--server")}) process.exit(22);
    if (args[0] === "--remote" && args.at(-2) !== "resume") process.exit(23);
    const exe = serving ? ${JSON.stringify(codex ? clients.codex : clients.opencode)} : ${JSON.stringify(clients[id])};
    const policy = '(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*") (remote unix-socket))';
    process.execve("/usr/bin/sandbox-exec", ["sandbox-exec","-p",policy,exe,...args], env);
  `);
  const plan: SharedClientPlan = {
    command: "node", args: [launcher],
    service: {
      key: id, command: "node", env: [],
      args: [launcher, ...(codex ? CODEX_SERVICE.args : ["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"])],
      ready: codex ? CODEX_SERVICE.ready : { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
      clientFlag: codex ? "--remote" : "--server", clientArgIndex: 1,
    },
  };
  const plugin: KeepDeckPlugin = {
    activate(ctx) {
      ctx.agents.register({
        id, label: id, detect: { bin: "node" },
        hooks: {
          "spawn.plan": async () => {},
          // Detection sees the Node launcher. The native adapter verifies the server version.
          "service.validate": async (input) => {
            if (codex) await validateCodex({ ...input, cliVersion: undefined });
          },
          "service.connect": async (input, direct) => {
            if (!codex) return plan;
            const connected = await connectCodex({ ...input, cliVersion: undefined }, direct);
            if (!connected) throw new Error("Missing Codex service");
            return {
              ...plan,
              args: [launcher, "--cd", input.cwd],
              service: { ...connected.service, command: "node", args: plan.service.args, clientArgIndex: 1 },
            };
          },
        },
      });
    },
  };
  return {
    manifest: {
      id: "keepdeck." + id, name: id, version: "1.0.0", minApiVersion: API_VERSION, category: "cli",
      description: "Isolated process fixture", capabilities: [{ kind: "exec", commands: ["node"] }],
      contributes: { agents: [{ id, label: id, bin: "node", features: [{ id: "session.new", label: "New", group: "sessions" }, { id: "integration.mcp", label: "MCP servers", group: "integration" }] }] },
    },
    load: async () => plugin,
  };
}

function alive(pid: number) {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

describe("service pool with synthetic adapters", () => {
  const host = useHost();
  it.skipIf(process.platform !== "darwin" || ids.some((id) => !clients[id]))(
    "keeps exactly one process per plugin across two workspaces and releases all three", async () => {
      const h = host();
      const log = join(h.work, "starts");
      const d = await startDeck(h, {}, {
        plugins: ids.map((id) => adapter(id, h.work, h.trees, log)), lay: "tiles", stage: { width: 3600, height: 1600 },
      });
      try {
        const first = await d.workspaceUp();
        await h.until("MCP listening", () => !!d.runtime.mcp.status().socket);
        const second = await d.anotherWorkspace("two", h.trees);
        const groups = [];
        for (const workspace of [first, second]) {
          const panes = [];
          for (const agentType of ids) {
            const pane = await d.addAgent({ role: "lead", asker: "user", agentType, workspace });
            panes.push(pane);
            await h.until(agentType + " ready", () => d.output(pane).includes(agentType === "codex" ? "gpt-5.4" : "Synthetic"), 30000);
          }
          groups.push(panes);
        }
        const starts = readFileSync(log, "utf8");
        const rows: [string, number][] = starts.trim().split("\n").map((line) => JSON.parse(line));
        expect(rows.map(([id]) => id).sort()).toEqual([...ids].sort());
        const pids = rows.map(([, pid]) => pid);
        expect(new Set(pids).size).toBe(3);
        expect(pids.every(alive)).toBe(true);
        for (const pane of groups[0]) await d.closeAgent(pane);
        expect(pids.every(alive)).toBe(true);
        for (const pane of groups[1]) await d.closeAgent(pane);
        await h.until("all servers reaped", () => pids.every((pid) => !alive(pid)), 15000);
        expect(readFileSync(log, "utf8")).toBe(starts);
      } finally {
        d.dispose();
      }
    }, 210000,
  );
});
