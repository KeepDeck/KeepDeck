// @vitest-environment happy-dom
import { copyFileSync, cpSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";
import { isJsonRecord } from "@keepdeck/plugin-api";
import { describe, expect, it } from "vitest";
import { useHost } from "../src/testing/host/host";
import { startDeck } from "../src/testing/host/deck";
import { memoryFixture } from "./memoryFixture";
import { channelPath } from "../plugins/opencode-common/resources/keepdeck-plugin/shared-channel.js";

// Opt-in, with a copy of the binary and a local deterministic provider.
// KEEPDECK_TEST_OPENCODE=/absolute/path/to/opencode pnpm test:host ...
const binary = process.env.KEEPDECK_TEST_OPENCODE;
describe("OpenCode service", () => {
  const host = useHost();
  it.skipIf(!binary || process.platform !== "darwin")("routes two project directories through independent PTYs on one OpenCode server", async () => {
    if (!binary) return;
    const h = host();
    const base = h.work;
    const plugin = join(base, "plugin");
    cpSync(resolve("plugins/opencode-common/resources/keepdeck-plugin"), plugin, { recursive: true });
    const exe = join(base, "opencode");
    copyFileSync(binary, exe);
    const home = join(base, "profile");
    mkdirSync(home);
    const catalogs = new Map<string, string[]>();
    const asked = new Set<string>();
    const assigned = new Set<string>();
    const results = new Map<string, string>();
    const firstSkills = new Map<string, string[]>();
    const requested = new Set<string>();
    const loaded = new Map<string, string>();
    const sentLibrary = new Set<string>();
    const toolResults = new Map<string, string>();
    const model = createServer((req, res) => {
      let raw = "";
      req.on("data", (chunk) => { raw += chunk; });
      req.on("end", () => {
        const input: unknown = JSON.parse(raw);
        if (!isJsonRecord(input)) return res.end();
        const probe = ["alpha", "bravo"].find((key) => raw.includes("fixture-" + key));
        const call = probe && !asked.has(probe) && raw.includes("keepdeck_workspace_list");
        if (call) {
          firstSkills.set(probe, raw.match(/local-(?:alpha|bravo)-description/g) ?? []);
          const tools = Array.isArray(input.tools) ? input.tools.filter(isJsonRecord) : [];
          catalogs.set(probe, tools.map((t) => isJsonRecord(t.function) ? String(t.function.name) : "")
            .filter((name) => name.startsWith("keepdeck_")).map((name) => name.slice("keepdeck_".length)).sort());
          asked.add(probe);
        }
        const assign = !call && probe && asked.has(probe) && !assigned.has(probe) && raw.includes("keepdeck_task_create");
        if (assign) assigned.add(probe);
        else if (probe && assigned.has(probe)) {
          const messages = Array.isArray(input.messages) ? input.messages.filter(isJsonRecord) : [];
          const answer = messages.find((item) => item.role === "tool" && item.tool_call_id === "call_2");
          if (answer) results.set(probe, JSON.stringify(answer.content));
        }
        const skill = probe && results.has(probe) && !requested.has(probe);
        if (skill) requested.add(probe);
        else if (probe && requested.has(probe)) {
          const messages = Array.isArray(input.messages) ? input.messages.filter(isJsonRecord) : [];
          const answer = messages.find((item) => item.role === "tool" && item.tool_call_id === "call_3");
          if (answer) loaded.set(probe, JSON.stringify(answer.content));
        }
        const library = probe && loaded.has(probe) && !sentLibrary.has(probe);
        if (library) sentLibrary.add(probe);
        else if (probe && sentLibrary.has(probe)) {
          const messages = Array.isArray(input.messages) ? input.messages.filter(isJsonRecord) : [];
          const answer = messages.find((item) => item.role === "tool" && item.tool_call_id === "call_4");
          if (answer) toolResults.set(probe, JSON.stringify(answer.content));
        }
        const delta = library ? { role: "assistant", tool_calls: [{
          id: "call_4", index: 0, type: "function", function: { name: "keepdeck_library_call",
            arguments: JSON.stringify({ server: "memory", tool: "read", arguments: {} }) },
        }] } : skill ? { role: "assistant", tool_calls: [{
          id: "call_3", index: 0, type: "function", function: { name: "skill", arguments: '{"id":"local"}' },
        }] } : assign ? { role: "assistant", tool_calls: [{
          id: "call_2", index: 0, type: "function", function: { name: "keepdeck_task_create",
            arguments: JSON.stringify({ title: "Test assignment", assignee: "lead" }) },
        }] } : call ? { role: "assistant", tool_calls: [{
          id: "call_1", index: 0, type: "function", function: { name: "keepdeck_workspace_list", arguments: "{}" },
        }] } : { role: "assistant", content: "fixture result" };
        const entry = { id: "chatcmpl-demo", created: 1, model: "synthetic", object: "chat.completion.chunk" };
        res.writeHead(200, { "Content-Type": "text/event-stream" });
        for (const [part, finish] of [[delta, null], [{}, (call || assign || skill || library) ? "tool_calls" : "stop"]]) {
          res.write("data: " + JSON.stringify({ ...entry, choices: [{ index: 0, delta: part, finish_reason: finish }] }) + "\n\n");
        }
        res.end("data: [DONE]\n\n");
      });
    });
    const d = await startDeck(h);
    try {
      await new Promise<void>((ready) => model.listen(0, "127.0.0.1", ready));
      const address = model.address();
      if (!address || typeof address === "string") throw new Error("no local model");
      const config = JSON.stringify({
        plugin: [plugin], permission: { "*": "allow" },
        provider: { synthetic: {
          npm: "@ai-sdk/openai-compatible", name: "Synthetic",
          options: { baseURL: "http://127.0.0.1:" + address.port + "/v1", apiKey: "fixture" },
          models: { synthetic: { name: "Synthetic", limit: { context: 65536, output: 2000 } } },
        } },
        model: "synthetic/synthetic", small_model: "synthetic/synthetic", enabled_providers: ["synthetic"],
      });
      await d.tasksOn();
      await h.until("MCP listening", () => !!d.runtime.mcp.status().socket);
      const baseline = await d.agentUp();
      const offered = [...await d.tools(baseline.paneId), "library_list", "library_call"].sort();
      const entry = memoryFixture(base);
      await d.runtime.mcpLibrary.create({ kind: "global" }, entry("global-bravo"), null);
      const launcher = join(base, "fixture.cjs");
      const starts = join(base, "starts");
      const clients = join(base, "clients");
      for (const key of ["alpha", "bravo"]) {
        const folder = join(base, "staging", key, "skills", "local");
        mkdirSync(folder, { recursive: true });
        writeFileSync(join(folder, "SKILL.md"),
          `---\nname: local\ndescription: local-${key}-description\n---\nlocal-${key}-body\n`);
      }
      // Run in the real PTY. Never forward the test runner's profile.
      writeFileSync(launcher, `
        const args = process.argv.slice(2);
        const fs = require("node:fs");
        const env = {
          PATH: "/usr/bin:/bin", OPENCODE_CONFIG_CONTENT: ${JSON.stringify(config)},
          TERM: "xterm-256color", HOME: ${JSON.stringify(home)}, TMPDIR: ${JSON.stringify(home)},
          OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_DISABLE_AUTOUPDATE: "1",
          OPENCODE_PASSWORD: process.env.OPENCODE_PASSWORD,
          OPENCODE_KEEPDECK_CHANNEL: process.env.OPENCODE_KEEPDECK_CHANNEL,
        };
        if (args[0] === "serve") {
          if (process.env.KEEPDECK_BRIDGE) process.exit(21);
          fs.appendFileSync(${JSON.stringify(starts)}, process.pid + "\\n");
        } else {
          const project = process.cwd() === ${JSON.stringify(base)} ? "bravo" : "alpha";
          env.OPENCODE_KEEPDECK_SKILLS = JSON.stringify({
            cwd: process.cwd(), dir: require("node:path").join(${JSON.stringify(base)}, "staging", project, "skills")
          });
          env.KEEPDECK_BRIDGE = process.env.KEEPDECK_BRIDGE;
          env.OPENCODE_KEEPDECK_LIBRARY = '["memory"]';
          env.KEEPDECK_OPENCODE_DECK = JSON.stringify({path:${JSON.stringify(d.runtime.mcp.status().socket)}});
          const screen = JSON.parse(env.KEEPDECK_BRIDGE).dir;
          fs.appendFileSync(${JSON.stringify(clients)}, JSON.stringify({
            cwd: process.cwd(), channel: env.OPENCODE_KEEPDECK_CHANNEL, screen
          }) + "\\n");
        }
        const sandbox = "(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip \\"localhost:*\\") (remote unix-socket))";
        process.execve("/usr/bin/sandbox-exec", ["sandbox-exec","-p",sandbox,${JSON.stringify(exe)}, ...args], env);
      `);
      d.stub.shared = {
        command: "node", args: [launcher],
        service: {
          key: "opencode-fixture", command: "node", env: [],
          args: [launcher, "serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"],
          ready: { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
          channelEnv: "OPENCODE_KEEPDECK_CHANNEL", clientFlag: "--server", clientArgIndex: 1,
        },
      };
      const b = await d.addAgent({ role: "impl-1", team: d.pane(baseline.paneId).team.teamId, asker: "user" });
      await h.until("first TUI ready", () => d.output(b).includes("Synthetic"), 35000);
      const workspace = await d.anotherWorkspace("two", h.trees);
      await d.runtime.mcpLibrary.create({ kind: "workspace", wsId: workspace.id }, entry("workspace-alpha"), null);
      const a = await d.addAgent({ role: "lead", workspace, asker: "user" });
      await h.until("second TUI ready", () => d.output(a).includes("Synthetic"), 35000);
      const server = readFileSync(starts, "utf8").trim();
      expect(server).toMatch(/^\d+$/);
      const panels = readFileSync(clients, "utf8").trim().split("\n").map((line) => {
        const panel: unknown = JSON.parse(line);
        if (!isJsonRecord(panel) || typeof panel.cwd !== "string" ||
            typeof panel.channel !== "string" || typeof panel.screen !== "string") throw new Error("Missing panel");
        return { cwd: panel.cwd, channel: panel.channel, screen: panel.screen };
      });
      expect(panels).toHaveLength(2);
      expect(panels[0].channel).toBe(panels[1].channel);
      const sockets = panels.map(({ cwd, channel }) => channelPath(cwd, channel));
      expect(new Set(sockets).size).toBe(2);
      await h.until("both location sockets", () => sockets.every((path) =>
        path && statSync(path, { throwIfNoEntry: false })?.isSocket()));
      await Promise.all([d.type(a, "fixture-alpha"), d.type(b, "fixture-bravo")]);
      const calls = () => d.journal().filter((item) => item.commandId === "workspace.list");
      await h.until("two independent calls", () => calls().length >= 2, 15000);
      expect(catalogs.get("alpha")).toEqual(offered);
      expect(catalogs.get("bravo")).toEqual(offered);
      expect(calls()).toHaveLength(2);
      for (const pane of [a,b]) {
        expect(calls()).toContainEqual(expect.objectContaining({
          source: expect.objectContaining({ pane: expect.objectContaining({ id: pane }) }),
        }));
      }
      await h.until("both roles receive a tool result", () => results.size === 2, 15000);
      expect(results.get("alpha")).toContain("task-1");
      expect(results.get("bravo")).toContain("assignee is set by whoever runs");
      expect(firstSkills.get("alpha")).toEqual(["local-alpha-description"]);
      expect(firstSkills.get("bravo")).toEqual(["local-bravo-description"]);
      await h.until("both skill bodies", () => loaded.size === 2, 15000);
      await h.until("both library MCP calls", () => toolResults.size === 2, 20000);
      expect(toolResults.get("alpha")).toContain("workspace-alpha");
      expect(toolResults.get("bravo")).toContain("global-bravo");
      for (const [key, other] of [["alpha", "bravo"], ["bravo", "alpha"]]) {
        expect(loaded.get(key)).toContain("local-" + key + "-body");
        expect(loaded.get(key)).toContain(join(base, "staging", key, "skills", "local"));
        expect(loaded.get(key)).not.toContain("local-" + other);
      }
      const sessions = panels.map(({ screen }) => {
        const page: unknown = JSON.parse(readFileSync(join(screen, "foreground.json"), "utf8"));
        return isJsonRecord(page) ? page.sessionID : null;
      });
      expect(sessions).toEqual([expect.stringMatching(/^ses_/), expect.stringMatching(/^ses_/)]);
      expect(new Set(sessions).size).toBe(2);
      expect(readFileSync(starts, "utf8").trim()).toBe(server);
      await d.closeAgent(a);
      await d.closeAgent(b);
      await d.closeAgent(baseline.paneId);
    } finally {
      model.closeAllConnections();
      model.close();
      d.dispose();
    }
  }, 100000);
});
