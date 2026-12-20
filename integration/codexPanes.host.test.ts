// @vitest-environment happy-dom
import { copyFileSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { API_VERSION, isJsonRecord, yoloSwitch } from "@keepdeck/plugin-api";
import { describe, expect, it } from "vitest";
import { pluginRpcRequest } from "../src/ipc/rpc";
import { STUB_PLUGIN_ID } from "../src/testing/host/stubPlugin";
import { activateCodex } from "../plugins/codex/src/index.testSupport";
import { CODEX_SERVICE } from "../plugins/codex/src/service";
import type { PluginInstall } from "../src/plugins/host/host";
import { keys, startDeck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";
import { memoryFixture } from "./memoryFixture";

// Opt in with KEEPDECK_TEST_CODEX=/path/to/native/codex (0.179.0).
// Also set KEEPDECK_TEST_CODEX_TRIAL=1 to run T3 with the trial host.
// Only the copied executable and a loopback Responses fixture are used.
const binary = process.env.KEEPDECK_TEST_CODEX;

function alive(pid: number) {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

// Inspect the saved decisions of this fixture's server. Separate input
// flags alone would not demonstrate that the two policies stayed isolated.
function savedPolicy(home: string, marker: string) {
  const sessions = join(home, "sessions");
  for (const file of readdirSync(sessions, { recursive: true, encoding: "utf8" })) {
    if (!file.endsWith(".jsonl")) continue;
    const raw = readFileSync(join(sessions, file), "utf8");
    if (!raw.includes(marker)) continue;
    const context = raw.split("\n").find((line) => line.includes('"type":"turn_context"'));
    if (context) {
      const event: unknown = JSON.parse(context);
      if (isJsonRecord(event)) return event.payload;
    }
  }
  return undefined;
}

const recipeFor = (launcher: string) => ({
  ...CODEX_SERVICE, command: "node", args: [launcher, ...CODEX_SERVICE.args],
});

// Only direct panes use the plugin's staging hook. For T3 the test host
// creates the thread and appends "resume" and its id to the client args.
function fixture(launcher: string, base: string, trial: boolean): PluginInstall {
  const agent = activateCodex(null);
  const spawn = agent.hooks["spawn.plan"];
  if (!spawn) throw new Error("Missing Codex launch plan");
  return {
    manifest: {
      id: "keepdeck.codex", name: "Codex", version: "1.0.0", minApiVersion: API_VERSION, category: "cli",
      description: "Isolated Codex", capabilities: [{ kind: "exec", commands: ["node"] }],
      contributes: { agents: [{ id: "codex", label: "Codex", bin: "node", features: [
        { id: "session.new", label: "New", group: "sessions" },
        { id: "execution.yolo", label: "YOLO", group: "execution" },
        { id: "integration.mcp", label: "MCP servers", group: "integration" },
      ] }] },
    },
    load: async () => ({
      activate(ctx) {
        ctx.agents.register({
          id: "codex", label: "Codex", detect: { bin: "node" },
          ...(trial && { binding: agent.binding, status: agent.status }),
          hooks: trial ? {
            "spawn.plan"(input, output) {
              output.args.push(launcher, "--cd", base, "-c", "disable_paste_burst=true");
              yoloSwitch(input, output, []);
            },
            async "service.connect"(input, direct) {
              if (!input.mcp?.servers.length) throw new Error("Missing trial MCP servers");
              return {
                command: "node", args: direct.args,
                env: [["KD_TRIAL_SERVERS", JSON.stringify(input.mcp.servers)], ["KD_TRIAL_AUTO", String(!!input.yolo)]],
                service: { ...recipeFor(launcher), clientFlag: "--remote", clientArgIndex: 1 },
              };
            },
          } : {
            async "spawn.plan"(input, output) {
              await spawn({ ...input, cliVersion: "0.179.0" }, output);
              output.args.unshift(launcher);
            },
          },
        });
      },
    }),
  };
}

describe.each([
  { mode: "direct", trial: false },
  { mode: "T3", trial: true },
])("Codex panes ($mode)", ({ trial }) => {
  const host = useHost();
  const enabled = binary && process.platform === "darwin" && (!trial || process.env.KEEPDECK_TEST_CODEX_TRIAL === "1");
  it.skipIf(!enabled)("preserves each PTY's identity, tools and role through the standard MCP shim", async () => {
    if (!binary) return;
    const h = host();
    const base = h.work;
    const home = join(base, "profile");
    const exe = join(base, "codex");
    const launcher = join(base, "fixture.cjs");
    mkdirSync(home);
    copyFileSync(binary, exe);
    const catalogs = new Map<string, string[]>();
    const results = new Map<string, string>();
    const identities = new Map<string, string>();
    const prompts = new Map<string, string[]>();
    const leadMail = "private-note-for-first-pane";
    const memberMail = "private-note-for-second-pane";
    const model = createServer((req, res) => {
      let raw = "";
      req.on("data", (chunk) => { raw += chunk; });
      req.on("end", () => {
        const input: unknown = JSON.parse(raw);
        if (!isJsonRecord(input) || !Array.isArray(input.input)) {
          res.writeHead(400).end();
          return;
        }
        // Codex also asks for a title in a separate background thread.
        const tools = Array.isArray(input.tools)
          ? input.tools.filter(isJsonRecord).find((tool) => tool.name === "mcp__keepdeck")?.tools
          : undefined;
        const items = input.input.filter(isJsonRecord);
        const messages = items.flatMap((item) => item.role === "user" && Array.isArray(item.content)
          ? item.content.filter(isJsonRecord).map((part) => part.text) : []);
        const key = ["alpha", "bravo"].find((name) => messages.includes("fixture-" + name));
        const again = messages.includes("after-close");
        const answer = (id: string) => items.find((item) =>
          item.type === "function_call_output" && item.call_id === id);
        let name: string | undefined;
        if (key) {
          if (trial) {
            const requests = prompts.get(key) ?? [];
            const text = items.flatMap((item) => Array.isArray(item.content)
              ? item.content.filter(isJsonRecord).map((part) => part.text)
              : []).join("\n");
            requests.push(text);
            prompts.set(key, requests);
          }
          if (!catalogs.has(key)) catalogs.set(key, Array.isArray(tools)
            ? tools.filter(isJsonRecord).map((tool) => String(tool.name)).sort() : []);
          if (again) {
            if (!answer("after")) name = "workspace_list";
            else results.set("after", JSON.stringify(answer("after")?.output));
          } else if (!answer("workspace")) name = "workspace_list";
          else if (!answer("assign")) name = "task_create";
          else if (!answer("memory")) name = "read";
          else {
            results.set(key, JSON.stringify(answer("assign")?.output));
            const text = JSON.stringify(answer("memory")?.output);
            identities.set(key, text.match(/shared-\d+/)?.[0] ?? text);
          }
        }
        const item = name ? {
          type: "function_call", id: "fc_" + name, namespace: name === "read" ? "mcp__memory" : "mcp__keepdeck", name,
          call_id: again ? "after" : name === "read" ? "memory" : name === "task_create" ? "assign" : "workspace",
          arguments: name === "task_create" ? JSON.stringify({ title: "Test assignment", assignee: "lead" }) : "{}",
        } : {
          type: "message", id: "msg_done", role: "assistant", status: "completed",
          content: [{ type: "output_text", text: "fixture result", annotations: [] }],
        };
        res.writeHead(200, { "Content-Type": "text/event-stream" });
        for (const event of [
          { type: "response.created", response: { id: "resp_fixture", status: "in_progress" } },
          { type: "response.output_item.done", item, output_index: 0 },
          { type: "response.completed", response: { id: "resp_fixture", status: "completed", output: [item],
            usage: { input_tokens: 10, output_tokens: 10, total_tokens: 20 } } },
        ]) res.write("event: " + event.type + "\ndata: " + JSON.stringify(event) + "\n\n");
        res.end();
      });
    });
    const d = await startDeck(h, {}, { plugins: [fixture(launcher, base, trial)] });
    try {
      await new Promise<void>((ready) => model.listen(0, "127.0.0.1", ready));
      const address = model.address();
      if (!address || typeof address === "string") throw new Error("no local model");
      writeFileSync(join(home, "config.toml"), [
        'model = "gpt-5.4"', 'model_provider = "fixture"', "check_for_update_on_startup = false",
        "[model_providers.fixture]", 'name = "Fixture"',
        'base_url = "http://127.0.0.1:' + address.port + '/v1"',
        'wire_api = "responses"', "requires_openai_auth = false",
        "request_max_retries = 0", "stream_max_retries = 0",
        "[projects." + JSON.stringify(base) + "]", 'trust_level = "trusted"',
      ].join("\n"));
      await d.tasksOn();
      await h.until("MCP listening", () => !!d.runtime.mcp.status().socket);
      const baseline = await d.agentUp();
      const offered = (await d.tools(baseline.paneId)).sort();
      if (!trial) await d.closeAgent(baseline.paneId);
      await d.runtime.mcpLibrary.create({ kind: "global" }, memoryFixture(base, true)("shared"), null);
      const env = {
        PATH: base + ":/usr/bin:/bin", HOME: home, CODEX_HOME: home, TMPDIR: home,
        TERM: "xterm-256color", LANG: "en_US.UTF-8",
      };
      const starts = join(base, "starts");
      writeFileSync(launcher, `
        const args = process.argv.slice(2);
        const env = ${JSON.stringify(env)};
        if (args[0] === "app-server") {
          if (process.env.KEEPDECK_BRIDGE) process.exit(21);
          require("node:fs").appendFileSync(${JSON.stringify(starts)}, "1");
          require("node:fs").writeFileSync(${JSON.stringify(starts + ".pid")}, String(process.pid));
        } else {
          if (!process.env.KEEPDECK_BRIDGE) process.exit(22);
          if (${trial}) {
            if (args[0] !== "--remote" || args.includes("--no-daemon") || args.at(-2) !== "resume" || !args.at(-1)) process.exit(23);
          } else if (!args.includes("--no-daemon")) process.exit(24);
          env.KEEPDECK_BRIDGE = process.env.KEEPDECK_BRIDGE;
        }
        const sandbox = '(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*") (remote unix-socket))';
        process.execve("/usr/bin/sandbox-exec", ["sandbox-exec", "-p", sandbox, ${JSON.stringify(exe)}, ...args], env);
      `);
      const recipe = recipeFor(launcher);
      const request = (method: string) => pluginRpcRequest(STUB_PLUGIN_ID, {
        id: "app-server", command: "node", args: [launcher, "app-server"],
        methods: ["account/read", "account/rateLimits/read"],
        handshake: {
          method: "initialize", then: "initialized",
          params: { clientInfo: { name: "keepdeck", version: "0.1.0", title: "KeepDeck" } },
        },
        shared: recipe,
      }, method, method === "account/read" ? { refreshToken: false } : undefined);
      const account = () => request("account/read");
      if (!trial) {
        const cold = await Promise.all([account(), account()]);
        for (const result of cold) expect(JSON.parse(result.result)).toMatchObject({ account: null });
        expect(readFileSync(starts, "utf8")).toBe("1");
      }
      const a = await d.addAgent({ agentType: "codex", role: "lead", asker: "user" });
      await h.until("first Codex TUI ready", () => d.output(a).includes("gpt-5.4"), 15000);
      const b = await d.addAgent({ agentType: "codex", yolo: true, role: "impl-1", team: d.pane(a).team.teamId, asker: "user" });
      await h.until("both Codex TUIs ready", () => [a, b].every((id) => d.output(id).includes("gpt-5.4")), 15000);
      if (!trial) {
        expect(JSON.parse((await account()).result)).toMatchObject({ account: null });
        // The isolated profile has no account. A rejected limits request
        // must release only its own lease and leave both clients usable.
        await expect(request("account/rateLimits/read")).rejects.toContain("service rejected the RPC request");
      }
      expect(readFileSync(starts, "utf8")).toBe(trial ? "1" : "111");
      if (trial) {
        // Queue after startup but before either prompt. The first model
        // request must already include mail, before a tool or Stop can run.
        const team = d.pane(a).team.teamId;
        for (const [role, body] of [["lead", leadMail], ["impl-1", memberMail]]) {
          expect(await d.ask(baseline.paneId, "mail.send", { to: role + "@" + team, kind: "note", body }))
            .toMatchObject({ ok: true });
        }
      }
      await Promise.all([d.type(a, "fixture-alpha"), d.type(b, "fixture-bravo")]);
      // Only the normal pane should ask for confirmation. The other pane's
      // CLI permission mode has no effect on its KeepDeck team role.
      for (const [server, tool] of [["keepdeck", "workspace_list"], ["keepdeck", "task_create"], ["memory", "read"]]) {
        await h.until("Codex asks to run " + tool, () =>
          d.output(a).includes(`Allow the ${server} MCP server to run tool "${tool}"`), 15000);
        await d.press(a, keys.enter);
      }
      await h.until("both roles receive a tool result", () => results.size === 2, 15000);
      if (trial) {
        const [left, right] = await Promise.all([d.upAndBound(a), d.upAndBound(b)]);
        expect(left).toBeTruthy();
        expect(right).toBeTruthy();
        expect(left).not.toBe(right);
        for (const [key, role, other, own, foreign] of [
          ["alpha", "lead", "impl-1", leadMail, memberMail],
          ["bravo", "impl-1", "lead", memberMail, leadMail],
        ]) {
          const requests = prompts.get(key) ?? [];
          expect(requests[0]?.split(own).length, key + " one copy of UserPromptSubmit mail").toBe(2);
          expect(requests[0]?.includes(`as "${role}"`), key + " briefing").toBe(true);
          expect(requests.some((text) => text.includes(foreign)), key + " foreign mail").toBe(false);
          expect(requests.some((text) => text.includes(`as "${other}"`)), key + " foreign briefing").toBe(false);
        }
      }
      expect(catalogs.get("alpha")).toEqual(offered);
      expect(catalogs.get("bravo")).toEqual(offered);
      const calls = d.journal().filter((entry) => entry.commandId === "workspace.list");
      expect(calls).toHaveLength(2);
      for (const pane of [a, b]) {
        expect(calls).toContainEqual(expect.objectContaining({
          source: expect.objectContaining({ pane: expect.objectContaining({ id: pane }) }),
        }));
      }
      expect(results.get("alpha")).toContain("task-1");
      expect(identities.get("alpha")).toMatch(/shared-\d+/);
      expect(identities.get("bravo")).toBe(identities.get("alpha"));
      expect(results.get("bravo")).toContain("assignee is set by whoever runs");
      await h.until("two independent turn contexts", () =>
        !!savedPolicy(home, "fixture-alpha") && !!savedPolicy(home, "fixture-bravo"), 5000);
      expect(savedPolicy(home, "fixture-alpha")).toMatchObject({
        approval_policy: "on-request", sandbox_policy: { type: "workspace-write" },
      });
      expect(savedPolicy(home, "fixture-bravo")).toMatchObject({
        approval_policy: "never", sandbox_policy: { type: "danger-full-access" },
      });
      const pid = trial ? Number(readFileSync(starts + ".pid", "utf8")) : 0;
      if (trial) {
        await h.until("both responses complete", () =>
          [a, b].every((id) => d.output(id).includes("fixture result")), 10000);
        expect(alive(pid)).toBe(true);
      }
      await d.closeAgent(b);
      if (trial) {
        await d.type(a, "after-close");
        await h.until("the remaining pane asks for its own approval", () =>
          d.output(a).includes('Allow the keepdeck MCP server to run tool "workspace_list"'), 10000);
        await d.press(a, keys.enter);
        await h.until("the remaining pane receives the result", () => results.has("after"), 10000);
        expect(d.journal().filter((entry) => entry.commandId === "workspace.list")).toHaveLength(3);
        expect(alive(pid)).toBe(true);
      }
      await d.closeAgent(a);
      if (trial) await h.until("last lease releases app-server", () => !alive(pid), 10000);
      if (trial) await d.closeAgent(baseline.paneId);
      await h.until("both terminals closed", () => d.settled(), 10_000);
      if (!trial) expect(JSON.parse((await account()).result)).toMatchObject({ account: null });
      expect(readFileSync(starts, "utf8")).toBe(trial ? "1" : "1111");
    } finally {
      model.closeAllConnections();
      model.close();
      d.dispose();
    }
  }, 90000);
});
