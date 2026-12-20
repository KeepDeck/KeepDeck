// @vitest-environment happy-dom
import { appendFileSync, copyFileSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { API_VERSION, isJsonRecord } from "@keepdeck/plugin-api";
import { describe, expect, it } from "vitest";
import { pluginRpcRequest } from "../src/ipc/rpc";
import { activateCodex } from "../plugins/codex/src/index.testSupport";
import remoteSchemas from "../plugins/codex/native/remote-tools-0.179.0.json";
import { CODEX_SERVICE } from "../plugins/codex/src/service";
import type { PluginInstall } from "../src/plugins/host/host";
import { keys, startDeck } from "../src/testing/host/deck";
import { type Host, useHost } from "../src/testing/host/host";
import { memoryFixture } from "./memoryFixture";

// Opt in with KEEPDECK_TEST_CODEX=/path/to/native/codex (0.177.0 or later).
// Only the copied executable and a loopback Responses fixture are used.
const binary = process.env.KEEPDECK_TEST_CODEX;

function alive(pid: number) {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

function savedPayload(home: string, marker: string, type: "turn_context" | "session_meta") {
  const sessions = join(home, "sessions");
  for (const file of readdirSync(sessions, { recursive: true, encoding: "utf8" })) {
    if (!file.endsWith(".jsonl")) continue;
    const raw = readFileSync(join(sessions, file), "utf8");
    if (!raw.includes(marker)) continue;
    const context = raw.split("\n").reverse().find((line) => line.includes(`"type":"${type}"`));
    if (context) {
      const event: unknown = JSON.parse(context);
      if (isJsonRecord(event) && isJsonRecord(event.payload)) return event.payload;
    }
  }
  return undefined;
}

// Compare the actual persisted decisions, independently of CLI flags.
const savedPolicy = (home: string, marker: string) => savedPayload(home, marker, "turn_context");

const remoteTools = [
  "list_archived_threads", "list_threads", "read_thread", "set_thread_archived", "set_thread_title", "wait_threads",
];
const directTools = [
  ...remoteTools, "create_thread", "create_worktree", "fork_thread", "get_worktree_creation_status",
  "list_worktrees", "open_in_codex", "send_message_to_thread",
].sort();

// Exercise the remaining remote tools only against the closed, disposable
// control thread. Give the two archive calls distinct IDs.
function nativeCalls(threadId: string) {
  return [
    { id: "read", name: "read_thread", args: { threadId } },
    { id: "wait", name: "wait_threads", args: { targets: [{ threadId }], timeoutMs: 0 } },
    { id: "title", name: "set_thread_title", args: { threadId, title: "Test control" } },
    { id: "archive", name: "set_thread_archived", args: { threadId, archived: true } },
    { id: "archived", name: "list_archived_threads", args: {} },
    { id: "restore", name: "set_thread_archived", args: { threadId, archived: false } },
  ];
}

async function checkHooks(h: Host, pane: string, id: string, source: "startup" | "resume" | "fork") {
  const observed = new Set<string>();
  let cursor = 0;
  await h.until(pane + " binding and turn hooks", () => {
    for (; cursor < h.tape.length; cursor++) {
      const { line } = h.tape[cursor];
      if (!line.startsWith('{"event":"deck://session/bound"') && !line.startsWith('{"event":"deck://agent/status"')) continue;
      const message: unknown = JSON.parse(line);
      if (!isJsonRecord(message) || !isJsonRecord(message.payload) || message.payload.paneId !== pane) continue;
      const data = message.payload;
      if (message.event === "deck://session/bound") {
        expect(data).toMatchObject({ sessionId: id, source });
        observed.add("bound");
      } else if (isJsonRecord(data.payload) && isJsonRecord(data.payload.event)) {
        const event = data.payload.event;
        expect(event.session_id).toBe(id);
        if (event.hook_event_name === "SessionStart") expect(event.source).toBe(source);
        observed.add(String(event.hook_event_name));
      }
    }
    return ["bound", "SessionStart", "UserPromptSubmit", "Stop"].every((key) => observed.has(key));
  });
}

const recipeFor = (launcher: string) => ({
  ...CODEX_SERVICE, command: "node", args: [launcher, ...CODEX_SERVICE.args],
});

type Launch = { mode: "start" | "delayed" | "native" } | { mode: "resume" | "fork"; id: string };

// Exercise the installed hooks. Substitute only the isolated launcher and
// the saved ID supplied by the test's pane recreation. Node version
// detection is suppressed so the adapter checks the actual CLI handshake.
function fixture(launcher: string, shared: boolean, next: () => Launch): PluginInstall {
  const agent = activateCodex(null);
  const spawn = agent.hooks["spawn.plan"];
  const validate = agent.hooks["service.validate"];
  const connect = agent.hooks["service.connect"];
  if (!spawn || !validate || !connect) throw new Error("Missing Codex launch plan");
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
          ...(shared && { binding: agent.binding, status: agent.status }),
          hooks: shared ? {
            "spawn.plan": spawn,
            async "service.validate"(input) {
              await validate({ ...input, cliVersion: undefined });
            },
            async "service.connect"(input, direct) {
              const launch = next();
              const native = launch.mode === "native";
              const plan = native ? { service: { ...CODEX_SERVICE, clientFlag: "--remote" } } :
                await connect({
                  ...input, cliVersion: undefined,
                  serviceOperation: "id" in launch ? { kind: launch.mode, id: launch.id } : input.serviceOperation,
                }, direct);
              if (!plan) throw new Error("Missing shared client");
              const { service } = plan;
              const env: [string, string][] = [];
              if (native) env.push(["KD_CONTROL_NATIVE", "1"]);
              if (launch.mode === "delayed") env.push(["KD_TEST_DELAY_ACTIVATION", "1"]);
              return {
                command: "node", args: [launcher, ...direct.args], env,
                service: { ...service, command: "node", args: [launcher, ...service.args], clientArgIndex: 1 },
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
  { mode: "direct", shared: false },
  { mode: "shared", shared: true },
])("Codex panes ($mode)", ({ shared }) => {
  const host = useHost();
  const enabled = binary && process.platform === "darwin";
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
    const nativeTools = new Map<string, string[]>();
    const deferred = new Set<string>();
    let launch: Launch = { mode: "start" };
    const results = new Map<string, string>();
    let controlId = "";
    const nativeResults = new Map<string, string>();
    const privateIds = new Map<string, string>();
    const identities = new Map<string, string>();
    const prompts = new Map<string, string[]>();
    const leadMail = "private-note-for-first-pane";
    const memberMail = "private-note-for-second-pane";
    const stopMail = "queued-while-replying";
    let releaseWarmReply: (() => void) | undefined;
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
        // Resume sends earlier prompts too. Match the latest fixture turn.
        const key = messages.filter((x): x is string =>
          typeof x === "string" && /^fixture-(alpha|bravo|warm|cold|native|dynamic|retrieved|forked|restarted)$/.test(x))
          .pop()?.slice("fixture-".length);
        if (key && !catalogs.has(key)) {
          const names = (Array.isArray(input.tools) ? input.tools.filter(isJsonRecord) : [])
            .filter((t) => t.name === "codex_tui" || t.name === "mcp__codex_tui")
            .flatMap((t) => Array.isArray(t.tools) ? t.tools.filter(isJsonRecord).map((tool) => String(tool.name)) : []);
          nativeTools.set(key, names.sort());
          if (raw.includes("- codex_tui:")) deferred.add(key);
        }
        const again = messages.includes("after-close");
        const prefix = (again ? "after" : key) + "-";
        const answer = (id: string) => items.find((item) =>
          item.type === "function_call_output" && item.call_id === prefix + id);
        let name: string | undefined;
        let nativeCall: ReturnType<typeof nativeCalls>[number] | undefined;
        if (key) {
          if (shared) {
            const requests = prompts.get(key) ?? [];
            const text = items.flatMap((item) => Array.isArray(item.content)
              ? item.content.filter(isJsonRecord).map((part) => part.text)
              : []).join("\n");
            requests.push(text);
            prompts.set(key, requests);
          }
          if (!catalogs.has(key)) catalogs.set(key, Array.isArray(tools)
            ? tools.filter(isJsonRecord).map((tool) => String(tool.name)).sort() : []);
          if (["native", "dynamic", "retrieved", "forked", "restarted"].includes(key)) {
            if (key === "restarted") {
              nativeCall = nativeCalls(controlId).find(({ id }) => {
                const result = answer(id);
                if (result) nativeResults.set(id, String(result.output));
                return !result;
              });
            }
            if (!answer("list")) name = "list_threads";
            else if (nativeCall) name = nativeCall.name;
            else if (key !== "native" && !answer("workspace")) name = "workspace_list";
            else results.set(key, JSON.stringify(answer("list")?.output));
          } else if (again) {
            if (!answer("after")) name = "workspace_list";
            else results.set("after", JSON.stringify(answer("after")?.output));
          } else if (!answer("workspace")) name = "workspace_list";
          else if (!answer("assign")) name = "task_create";
          else if (!answer("memory")) name = "read";
          else if (shared && !answer("private")) name = "read";
          else {
            results.set(key, JSON.stringify(answer("assign")?.output));
            const text = JSON.stringify(answer("memory")?.output);
            if (shared) privateIds.set(key, JSON.stringify(answer("private")?.output));
            identities.set(key, text.match(/shared-\d+/)?.[0] ?? text);
          }
        }
        const hold = key === "warm" && !name && !releaseWarmReply;
        const call = name === "list_threads" ? { id: "list", args: {} } : nativeCall;
        const privateRead = name === "read" && !!answer("memory");
        const callId = prefix + (call?.id ?? (again ? "after" : privateRead ? "private" : name === "read" ? "memory" : name === "task_create" ? "assign" : "workspace"));
        const item = name ? {
          type: "function_call", id: "fc_" + callId, name,
          namespace: call ? "codex_tui" : privateRead ? "mcp__personal" : name === "read" ? "mcp__memory" : "mcp__keepdeck",
          call_id: callId,
          arguments: JSON.stringify(call?.args ?? (name === "task_create" ? { title: "Test assignment", assignee: "lead" } : {})),
        } : {
          type: "message", id: "msg_" + prefix + (hold ? "held" : "done"), role: "assistant", status: "completed",
          content: [{ type: "output_text", text: hold ? "before Stop" : "fixture result " + (again ? "after" : key), annotations: [] }],
        };
        const reply = () => {
          res.writeHead(200, { "Content-Type": "text/event-stream" });
          for (const event of [
            { type: "response.created", response: { id: "resp_fixture", status: "in_progress" } },
            { type: "response.output_item.done", item, output_index: 0 },
            { type: "response.completed", response: { id: "resp_fixture", status: "completed", output: [item],
              usage: { input_tokens: 10, output_tokens: 10, total_tokens: 20 } } },
          ]) res.write("event: " + event.type + "\ndata: " + JSON.stringify(event) + "\n\n");
          res.end();
        };
        if (hold) releaseWarmReply = reply;
        else reply();
      });
    });
    const d = await startDeck(h, {}, { plugins: [fixture(launcher, shared, () => launch)] });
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
      if (!shared) await d.closeAgent(baseline.paneId);
      await d.runtime.mcpLibrary.create({ kind: "global" }, memoryFixture(base, true)("shared"), null);
      if (shared) await d.runtime.mcpLibrary.create(
        { kind: "workspace", wsId: (await d.workspaceUp()).id },
        { ...memoryFixture(base)("private"), name: "personal" }, null,
      );
      const env = {
        PATH: base + ":/usr/bin:/bin", HOME: home, CODEX_HOME: home, TMPDIR: home,
        TERM: "xterm-256color", LANG: "en_US.UTF-8",
      };
      const starts = join(base, "starts");
      const tracker = join(base, "tracker.cjs");
      const trackerStarts = join(base, "tracker-starts");
      const clients = join(base, "clients");
      writeFileSync(launcher, `
        const args = process.argv.slice(2);
        const env = ${JSON.stringify(env)};
        if (args[0] === "app-server") {
          if (process.env.KEEPDECK_BRIDGE) process.exit(21);
          require("node:fs").appendFileSync(${JSON.stringify(starts)}, "1");
          require("node:fs").writeFileSync(${JSON.stringify(starts + ".pid")}, String(process.pid));
        } else {
          if (!process.env.KEEPDECK_BRIDGE) process.exit(22);
          if (${shared}) {
            if (args[0] !== "--remote" || args.includes("--no-daemon")) process.exit(23);
            if (!process.env.KD_CONTROL_NATIVE && (args.at(-2) !== "resume" || !args.at(-1))) process.exit(25);
            require("node:fs").appendFileSync(${JSON.stringify(clients)}, "1");
          } else if (!args.includes("--no-daemon")) process.exit(24);
          env.KEEPDECK_BRIDGE = process.env.KEEPDECK_BRIDGE;
        }
        const sandbox = '(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*") (remote unix-socket))';
        process.execve("/usr/bin/sandbox-exec", ["sandbox-exec", "-p", sandbox, ${JSON.stringify(exe)}, ...args], env);
      `);
      const recipe = recipeFor(launcher);
      const request = (method: string) => pluginRpcRequest("keepdeck.codex", {
        id: "app-server", command: "node", args: [launcher, "app-server"],
        methods: ["account/read", "account/rateLimits/read"],
        handshake: {
          method: "initialize", then: "initialized",
          params: { clientInfo: { name: "keepdeck", version: "0.1.0", title: "KeepDeck" } },
        },
        shared: recipe,
      }, method, method === "account/read" ? { refreshToken: false } : undefined);
      const account = () => request("account/read");
      {
        const cold = await Promise.all([account(), account()]);
        for (const result of cold) expect(JSON.parse(result.result)).toMatchObject({ account: null });
        expect(readFileSync(starts, "utf8")).toBe("1");
      }
      const a = await d.addAgent({ agentType: "codex", role: "lead", asker: "user" });
      await h.until("first Codex TUI ready", () => d.output(a).includes("gpt-5.4"), 15000);
      const waiting = (pane: string) => h.until("PTY waits for activation", () =>
        h.tape.some(({ line }) => line.endsWith("service client waiting for activation pane=" + pane)), 10000);
      if (shared) {
        launch = { mode: "delayed" };
        const cancelled = await d.addAgent({ agentType: "codex", role: "lead", asker: "user" });
        await waiting(cancelled);
        await d.closeAgent(cancelled);
      }
      const b = await d.addAgent({ agentType: "codex", yolo: true, role: "impl-1", team: d.pane(a).team.teamId, asker: "user" });
      if (shared) {
        await waiting(b);
        expect(readFileSync(clients, "utf8")).toBe("1");
        expect(d.output(b)).not.toContain("gpt-5.4");
        expect(alive(Number(readFileSync(starts + ".pid", "utf8")))).toBe(true);
      }
      await h.until("both Codex TUIs ready", () => [a, b].every((id) => d.output(id).includes("gpt-5.4")), 15000);
      if (shared) expect(readFileSync(clients, "utf8")).toBe("11");
      {
        expect(JSON.parse((await account()).result)).toMatchObject({ account: null });
        // The isolated profile has no account. A rejected limits request
        // must release only its own lease and leave both clients usable.
        await expect(request("account/rateLimits/read")).rejects.toContain("service rejected the RPC request");
      }
      expect(readFileSync(starts, "utf8")).toBe(shared ? "11" : "111");
      if (shared) {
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
      async function approveTool(pane: string, server: string, tool: string) {
        await h.until("Codex asks to run " + tool, () =>
          d.output(pane).includes(`Allow the ${server} MCP server to run tool "${tool}"`), 15000);
        await d.press(pane, keys.enter);
      }
      async function approveTools(pane: string) {
        const tools = [["keepdeck", "workspace_list"], ["keepdeck", "task_create"], ["memory", "read"]];
        if (shared) tools.push(["personal", "read"]);
        for (const [server, tool] of tools) await approveTool(pane, server, tool);
      }
      await approveTools(a);
      await h.until("both roles receive a tool result", () => results.size === 2, 15000);
      let original = "";
      if (shared) {
        const [left, right] = await Promise.all([d.upAndBound(a), d.upAndBound(b)]);
        expect(left).toBeTruthy();
        expect(right).toBeTruthy();
        expect(left).not.toBe(right);
        original = right;
        await Promise.all([checkHooks(h, a, left, "startup"), checkHooks(h, b, right, "startup")]);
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
      for (const key of ["alpha", "bravo"]) {
        expect(catalogs.get(key)).toEqual(offered);
        expect(nativeTools.get(key)).toEqual(shared ? [] : directTools);
        if (shared) expect(deferred.has(key)).toBe(true);
      }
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
      if (shared) {
        expect(privateIds.get("alpha")).toMatch(/private-\d+/);
        expect(privateIds.get("bravo")).toMatch(/private-\d+/);
        expect(privateIds.get("alpha")).not.toBe(privateIds.get("bravo"));
      }
      expect(results.get("bravo")).toContain("assignee is set by whoever runs");
      await h.until("two independent turn contexts", () =>
        !!savedPolicy(home, "fixture-alpha") && !!savedPolicy(home, "fixture-bravo"), 5000);
      expect(savedPolicy(home, "fixture-alpha")).toMatchObject({
        approval_policy: "on-request", sandbox_policy: { type: "workspace-write" },
      });
      expect(savedPolicy(home, "fixture-bravo")).toMatchObject({
        approval_policy: "never", sandbox_policy: { type: "danger-full-access" },
      });
      const pid = shared ? Number(readFileSync(starts + ".pid", "utf8")) : 0;
      if (shared) {
        await h.until("both responses complete", () =>
          [a, b].every((id) => d.output(id).includes("fixture result")), 10000);
        expect(alive(pid)).toBe(true);
      }
      await d.closeAgent(b);
      function checkWorkspaceCall(pane: string) {
        expect(d.journal().filter((entry) => entry.commandId === "workspace.list").pop()).toMatchObject({
          source: { pane: { id: pane } },
        });
      }
      // Compare a native TUI-created thread with a prepared one using
      // the same schemas. Resume the latter without sending schemas again.
      let prepared = "";
      async function checkNative(key: "native" | "dynamic" | "retrieved" | "forked" | "restarted") {
        if (key === "native") launch = { mode: "native" };
        else if (key === "dynamic") launch = { mode: "start" };
        else launch = { mode: key === "forked" ? "fork" : "resume", id: prepared };
        const pane = await d.addAgent({ agentType: "codex", role: "lead", asker: "user", yolo: key !== "native" && key !== "forked" });
        await h.until(key + " ready", () => d.output(pane).includes("gpt-5.4"), 15000);
        await d.type(pane, "fixture-" + key);
        // A regular fork must not inherit the source pane's YOLO policy.
        if (key === "forked") await approveTool(pane, "keepdeck", "workspace_list");
        await h.until(key + " tools answered", () => results.has(key), 12000);
        await h.until(key + " finished", () => d.output(pane).includes("fixture result " + key), 10000);
        expect(deferred.has(key)).toBe(true);
        expect(results.get(key)).toContain("schemaVersion");
        expect(results.get(key)).toContain("navigationHint");
        if (key === "native" || key === "dynamic") {
          const meta = savedPayload(home, "fixture-" + key, "session_meta");
          expect(meta?.dynamic_tools).toEqual(remoteSchemas);
          if (key === "native" && typeof meta?.id === "string") controlId = meta.id;
        }
        if (key === "restarted") {
          expect(nativeResults.get("read")).toContain(controlId);
          expect(nativeResults.get("wait")).toContain(controlId);
          expect(nativeResults.get("wait")).not.toContain('"errors"');
          expect(nativeResults.get("title")).toContain("Test control");
          expect(nativeResults.get("archive")).toContain('"archived":true');
          expect(nativeResults.get("archived")).toContain(controlId);
          expect(nativeResults.get("restore")).toContain('"archived":false');
        }
        if (key !== "native") {
          expect(catalogs.get(key)).toEqual(offered);
          checkWorkspaceCall(pane);
          const bound = await d.upAndBound(pane);
          expect(bound).toBeTruthy();
          if (key === "dynamic") prepared = bound;
          else if (key === "forked") expect(bound).not.toBe(prepared);
          else expect(bound).toBe(prepared);
          await checkHooks(h, pane, bound, key === "dynamic" ? "startup" : key === "forked" ? "fork" : "resume");
        }
        await d.closeAgent(pane);
      }
      async function reopen(mode: "warm" | "cold") {
        launch = { mode: "resume", id: original };
        const lead = mode === "warm";
        const role = lead ? "lead" : "impl-1";
        const pane = await d.addAgent({
          agentType: "codex", asker: "user", role, yolo: lead,
          ...(!lead && { team: d.pane(baseline.paneId).team.teamId }),
        });
        await h.until(mode + " TUI ready", () => d.output(pane).includes("gpt-5.4"), 15000);
        const team = d.pane(pane).team.teamId;
        const body = "fresh-note-" + mode;
        expect(await d.ask(baseline.paneId, "mail.send", { to: role + "@" + team, kind: "note", body }))
          .toMatchObject({ ok: true });
        await d.type(pane, "fixture-" + mode);
        if (!lead) await approveTools(pane);
        await h.until(mode + " tools answered", () => results.has(mode), 15000);
        if (mode === "warm") {
          // All MCP calls finished. Only Stop can inject this note into
          // a continuation before the next user prompt.
          if (!releaseWarmReply) throw new Error("Missing pending reply");
          expect(await d.ask(baseline.paneId, "mail.send", { to: role + "@" + team, kind: "note", body: stopMail }))
            .toMatchObject({ ok: true });
          releaseWarmReply();
          await h.until("Stop continues the turn with mail", () =>
            !!prompts.get(mode)?.some((text) => text.includes(stopMail)), 10000);
        }
        // A saved transcript includes previous roles and mail. Inspect only
        // the newly appended context for delivery to this pane.
        const first = prompts.get(mode)?.[0] ?? "";
        const marker = "fixture result " + (lead ? "bravo" : "warm");
        expect(first).toContain("fixture-bravo");
        expect(first).toContain(marker);
        const fresh = first.slice(first.lastIndexOf(marker) + marker.length);
        expect(fresh).toContain(`as "${role}"`);
        expect(fresh).not.toContain(`as "${lead ? "impl-1" : "lead"}"`);
        expect(fresh.split(body)).toHaveLength(2);
        expect(fresh).not.toContain(memberMail);
        expect(fresh).not.toContain(leadMail);
        expect(fresh).not.toContain(stopMail);
        if (!lead) expect(fresh).not.toContain("fresh-note-warm");
        expect(await d.upAndBound(pane)).toBe(original);
        await checkHooks(h, pane, original, "resume");
        expect(catalogs.get(mode)).toEqual(offered);
        expect(nativeTools.get(mode)).toEqual([]);
        expect(deferred.has(mode)).toBe(true);
        if (lead) expect(results.get(mode)).toMatch(/task-\d+/);
        else expect(results.get(mode)).toContain("assignee is set by whoever runs");
        expect(identities.get(mode)).toMatch(/shared-\d+/);
        expect(identities.get(mode) === identities.get("bravo")).toBe(lead);
        const server = Number(readFileSync(starts + ".pid", "utf8"));
        expect(alive(server)).toBe(true);
        expect(server === pid).toBe(mode === "warm");
        checkWorkspaceCall(pane);
        await h.until(mode + " turn complete", () => d.output(pane).includes("fixture result " + mode), 10000);
        if (mode === "warm") {
          const continued = prompts.get(mode)?.filter((text) => text.includes(stopMail)) ?? [];
          expect(continued).toHaveLength(1);
          expect(continued[0].split(stopMail)).toHaveLength(2);
          expect(continued[0]).toContain("before Stop");
        }
        if (mode === "cold") {
          // The ephemeral permission probe must not launch profile MCP servers.
          expect(readFileSync(trackerStarts, "utf8")).toBe("1");
          expect(savedPolicy(home, "fixture-cold")).toMatchObject({
            approval_policy: "on-request", sandbox_policy: { type: "workspace-write" },
          });
          expect(controlId).toBeTruthy();
          await checkNative("restarted");
        }
        await d.closeAgent(pane);
        if (mode === "cold") await h.until("restarted server released", () => !alive(server), 10000);
      }
      if (shared) {
        await reopen("warm");
        await checkNative("dynamic");
        await checkNative("retrieved");
        await checkNative("forked");
        await checkNative("native");
        await d.type(a, "after-close");
        await h.until("the remaining pane asks for its own approval", () =>
          d.output(a).includes('Allow the keepdeck MCP server to run tool "workspace_list"'), 10000);
        await d.press(a, keys.enter);
        await h.until("the remaining pane receives the result", () => results.has("after"), 10000);
        expect(d.journal().filter((entry) => entry.commandId === "workspace.list")).toHaveLength(7);
        expect(alive(pid)).toBe(true);
      }
      await d.closeAgent(a);
      if (shared) {
        await h.until("last lease releases app-server", () => !alive(pid), 10000);
        // Add an ordinary Codex profile server for the new generation.
        writeFileSync(tracker, `require("node:fs").appendFileSync(${JSON.stringify(trackerStarts)}, "1"); require("./memory.cjs");`);
        appendFileSync(join(home, "config.toml"), [
          "", "[mcp_servers.tracker]", "command = " + JSON.stringify(process.execPath),
          "args = " + JSON.stringify([tracker]), "required = true", "",
        ].join("\n"));
        await reopen("cold");
        expect(h.tape.some(({ line }) => line.includes("Codex hook before terminal registration"))).toBe(false);
        await d.closeAgent(baseline.paneId);
      }
      await h.until("both terminals closed", () => d.settled(), 10_000);
      expect(JSON.parse((await account()).result)).toMatchObject({ account: null });
      expect(readFileSync(starts, "utf8")).toBe("1111");
    } finally {
      model.closeAllConnections();
      model.close();
      d.dispose();
    }
  }, 90000);
});
