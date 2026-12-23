// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";
import { isJsonRecord } from "@keepdeck/plugin-api";
import { describe, expect, it } from "vitest";
import { keys, startDeck, type Deck } from "../src/testing/host/deck";
import { useHost, type Host } from "../src/testing/host/host";
import { memoryFixture } from "./memoryFixture";
import { opencodeBinding } from "../plugins/opencode-common/src/binding";
import { OPENCODE_MAIL_CHANNELS, renderOpencodeMail } from "../plugins/opencode-common/src/mail";
import { attributeOpencodeEvent, normalizeOpencodeStatus } from "../plugins/opencode-common/src/status";

// Set KEEPDECK_TEST_OPENCODE and KEEPDECK_TEST_OPENCODE_NATIVE to the two
// installed executables. Native uses its bundled JS host. A fresh copy can
// fail to find the worker on first launch, before /plugins is available.
const serverBinary = process.env.KEEPDECK_TEST_OPENCODE;
const nativeBinary = process.env.KEEPDECK_TEST_OPENCODE_NATIVE;
const waitForClient = 25_000;

function pluginDigest(dir: string) {
  const sha = createHash("sha256").update("opencode-ts-plugin\0");
  for (const name of readdirSync(dir).sort()) {
    const hash = createHash("sha256").update(readFileSync(join(dir, name))).digest("hex");
    sha.update(name + "\0" + hash);
  }
  return sha.digest("hex").slice(0, 16);
}

function generations(file: string) {
  return readFileSync(file, "utf8").trim().split("\n").map((line) => {
    const row: unknown = JSON.parse(line);
    if (!isJsonRecord(row) || typeof row.channel !== "string" ||
        typeof row.pid !== "number" || !Number.isSafeInteger(row.pid) || row.pid <= 1) {
      throw new Error("Missing test service");
    }
    return { channel: row.channel, pid: row.pid };
  });
}

/** The processes `parent` started and still has. */
function childrenOf(parent: number) {
  return execFileSync("/bin/ps", ["-axo", "pid=,ppid="], { encoding: "utf8" }).trim().split("\n")
    .map((line) => line.trim().split(/\s+/).map(Number))
    .filter(([, ppid]) => ppid === parent)
    .map(([pid]) => pid);
}

async function approve(h: Host, d: Deck, pane: string, plugin: string) {
  const screen = () => d.output(pane).replace(/\s+/g, " ");
  await h.until("Native requests approval", () => screen().includes("needs approval"), waitForClient);
  expect(existsSync(join(h.work, "screen-" + pane, "foreground.json"))).toBe(false);
  expect(d.pane(pane).session).toBeUndefined();
  await d.type(pane, "/plugins");
  await h.until("only the fixture is pending", () => screen().includes("plugin pending, local"));
  await d.press(pane, keys.enter);
  const digest = pluginDigest(plugin);
  await h.until("Native shows the copied module and its digest", () =>
    screen().replace(/\s/g, "").includes("Moduledirectory:" + plugin.replace(/\s/g, "")) &&
    screen().includes(digest) && screen().includes("Approve"));
  await d.press(pane, { ...keys.enter, key: "Right" });
  await d.press(pane, keys.enter);
  await h.until("approval accepted", () => !screen().includes(digest));
  await d.press(pane, { ...keys.enter, key: "Escape" });
}

// The harness supplies a Node launch grant. Register the actual client id
// and status dialect so the app attributes the plugin's bridge envelopes.
function registerClient(d: Deck, id: string) {
  const agents = d.runtime.plugins.pluginRegistries.agents;
  const stub = agents.list().find(({ entry }) => entry.id === "stub");
  if (!stub) throw new Error("Missing harness plugin");
  return agents.add(stub.pluginId, {
    id, label: id, detect: stub.entry.detect,
    hooks: stub.entry.hooks, binding: opencodeBinding,
    status: {
      normalize: normalizeOpencodeStatus, attribute: attributeOpencodeEvent,
      mail: { channels: OPENCODE_MAIL_CHANNELS, render: renderOpencodeMail }, wake: "bridge",
    },
  });
}

async function open(d: Deck, team: string, role: string, agentType: string) {
  const added = await d.runtime.orchestrator.createPane({
    workspace: await d.workspaceUp(), team, role, asker: "user", pane: { agentType },
  });
  if (added.kind !== "accepted") throw new Error(JSON.stringify(added));
  return added.minted.panes[0];
}

function provider() {
  let release: (() => void) | undefined;
  const gate = new Promise<void>((ready) => { release = ready; });
  const first = new Map<string, string>();
  const results = new Map<string, string>();
  const identities = new Map<string, string>();
  const requests: string[] = [];
  /** The tool names each of `requests` offered, in step with it. */
  const offered: string[][] = [];
  const server = createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => { raw += chunk; });
    req.on("end", async () => {
      const input: unknown = JSON.parse(raw);
      if (!isJsonRecord(input)) return res.end();
      const messages = Array.isArray(input.messages) ? input.messages.filter(isJsonRecord) : [];
      const tools = Array.isArray(input.tools) ? input.tools.filter(isJsonRecord) : [];
      const main = tools.length > 0;
      const text = JSON.stringify(messages);
      if (main) {
        requests.push(text);
        offered.push(tools.map((tool) => isJsonRecord(tool.function) ? String(tool.function.name) : ""));
      }
      // Leave this request outstanding when the service dies. The next
      // generation must wait for new user input instead of retrying it.
      if (main && text.includes("survives-close")) return;
      const key = main && ["late", "alpha", "bravo"].find((id) => text.includes("fixture-" + id));
      const call = key && !first.has(key);
      if (call) first.set(key, text);
      const id = "call_" + key;
      const answer = messages.find((m) => m.role === "tool" && m.tool_call_id === id);
      const readId = "read_" + key;
      const value = messages.find((m) => m.role === "tool" && m.tool_call_id === readId);
      if (key && value) {
        const output = JSON.stringify(value.content);
        identities.set(key, output.match(/session-\d+/)?.[0] ?? output);
      }
      const read = key && key !== "late" && answer && !value && !identities.has(key);
      if (key && answer) results.set(key, JSON.stringify(answer.content));
      if (call && key === "late") await gate;
      const delta = read ? { role: "assistant", tool_calls: [{
        id: readId, index: 0, type: "function", function: { name: "keepdeck_library_call",
          arguments: JSON.stringify({ server: "memory", tool: "read", arguments: {} }) },
      }] } : call ? { role: "assistant", tool_calls: [{
        id, index: 0, type: "function", function: { name: "keepdeck_task_create",
          arguments: JSON.stringify({ title: "Test assignment", assignee: "lead" }) },
      }] } : { role: "assistant", content: "fixture result" };
      const entry = { id: "chatcmpl-demo", created: 1, model: "synthetic", object: "chat.completion.chunk" };
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      for (const [part, finish] of [[delta, null], [{}, call || read ? "tool_calls" : "stop"]]) {
        res.write("data: " + JSON.stringify({ ...entry, choices: [{ index: 0, delta: part, finish_reason: finish }] }) + "\n\n");
      }
      res.end("data: [DONE]\n\n");
    });
  });
  return { server, first, results, identities, requests, offered, release: () => release?.() };
}

describe.each([
  ["opencode-native", false], ["opencode-native", true],
  ["opencode", false], ["opencode", true],
] as const)("%s shared service (second client auto = %s)", (client, auto) => {
  const isNative = client === "opencode-native";
  const host = useHost();
  it.skipIf(!serverBinary || (isNative && !nativeBinary) || process.platform !== "darwin")(
    "keeps two sessions and their permissions separate in one directory", async () => {
      if (!serverBinary) return;
      const h = host();
      const root = h.work;
      const plugin = join(root, "plugin");
      cpSync(resolve("plugins/opencode-common/resources/keepdeck-plugin"), plugin, { recursive: true });
      const home = join(h.trees, "profile");
      mkdirSync(home);
      copyFileSync(serverBinary, join(root, "opencode"));
      const model = provider();
      const d = await startDeck(h, {}, { lay: "tiles", stage: { width: 2400, height: 800 } });
      const registration = registerClient(d, client);
      try {
        await new Promise<void>((ready) => model.server.listen(0, "127.0.0.1", ready));
        const address = model.server.address();
        if (!address || typeof address === "string") throw new Error("No local model");
        const config = JSON.stringify({
          plugin: [plugin], permission: { "*": "allow", keepdeck_task_create: "ask" },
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
        const launcher = join(root, "fixture.cjs");
        const starts = join(root, "starts");
        writeFileSync(launcher, `
          const args = process.argv.slice(2);
          const fs = require("node:fs");
          const root = ${JSON.stringify(root)};
          const home = ${JSON.stringify(home)};
          const serving = args[0] === "serve";
          const env = {
            PATH: "/usr/bin:/bin", OPENCODE_CONFIG_CONTENT: ${JSON.stringify(config)},
            TERM: "xterm-256color", HOME: home, TMPDIR: home,
            XDG_CONFIG_HOME: home+"/config", XDG_DATA_HOME: home+"/data",
            XDG_CACHE_HOME: home+"/cache", XDG_STATE_HOME: home+"/state",
            OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_DISABLE_AUTOUPDATE: "1",
            OPENCODE_PASSWORD: process.env.OPENCODE_PASSWORD,
            OPENCODE_KEEPDECK_CHANNEL: process.env.OPENCODE_KEEPDECK_CHANNEL,
          };
          if (serving) {
            if (process.env.KEEPDECK_BRIDGE) process.exit(21);
            fs.appendFileSync(${JSON.stringify(starts)}, JSON.stringify({
              pid: process.pid, channel: env.OPENCODE_KEEPDECK_CHANNEL
            }) + "\\n");
          } else {
            if (process.cwd() !== root) process.exit(22);
            const bridge = JSON.parse(process.env.KEEPDECK_BRIDGE);
            env.OPENCODE_KEEPDECK_LIBRARY = '["memory"]';
            const deck = JSON.stringify({path:${JSON.stringify(d.runtime.mcp.status().socket)}});
            if (${isNative}) {
              env.OPENCODE_KEEPDECK_SCREEN_DIR = root + "/screen-" + bridge.pane;
              env.OPENCODE_KEEPDECK_BRIDGE = process.env.KEEPDECK_BRIDGE;
              env.OPENCODE_KEEPDECK_DECK = deck;
            } else {
              env.KEEPDECK_BRIDGE = process.env.KEEPDECK_BRIDGE;
              env.KEEPDECK_OPENCODE_DECK = deck;
              fs.symlinkSync(bridge.dir, root + "/screen-" + bridge.pane);
            }
          }
          const sandbox = '(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*") (remote unix-socket))' +
            // The system resolver is a unix socket too: no name leaves either.
            '(deny network-outbound (literal "/private/var/run/mDNSResponder"))';
          const exe = serving || !${isNative} ? root+"/opencode" : ${JSON.stringify(nativeBinary)};
          process.execve("/usr/bin/sandbox-exec", ["sandbox-exec","-p",sandbox,exe,...args], env);
        `);
        d.stub.shared = {
          command: "node", args: [launcher],
          service: {
            key: client + "-fixture", command: "node", env: [],
            args: [launcher, "serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"],
            ready: { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
            channelEnv: "OPENCODE_KEEPDECK_CHANNEL", clientFlag: "--server", clientArgIndex: 1,
          },
        };
        const team = await d.teamUp("pair", { kind: "root" });
        await d.runtime.mcpLibrary.create({ kind: "global" }, memoryFixture(root, auto)("session"), null);
        const foreground = (pane: string) => join(root, "screen-" + pane, "foreground.json");
        const a = await open(d, team, "lead", client);
        if (isNative) await approve(h, d, a, plugin);
        await h.until("approved TUI online", () => existsSync(foreground(a)), waitForClient);
        const normal = d.stub.shared;
        if (auto) d.stub.shared = {
          ...normal, args: [launcher, isNative ? "--auto" : "--dangerously-skip-permissions"],
        };
        const b = await open(d, team, "impl-1", client);
        await h.until("second TUI reuses approval", () => existsSync(foreground(b)), waitForClient);
        d.stub.shared = normal;
        const [service] = generations(starts);
        const { channel, pid } = service;
        expect(existsSync(channel)).toBe(true);
        const asking = (pane: string) => /allow once/i.test(d.output(pane));

        await d.type(a, "fixture-alpha");
        await h.until("first panel asks permission", () => asking(a), waitForClient);
        expect(asking(b)).toBe(false);
        // Submit an empty line to send only Enter, then wait for the real
        // tool result, which can arrive after the host's key echo timeout.
        expect(d.output(a)).toContain("keepdeck_task_create");
        expect(model.results.has("alpha")).toBe(false);
        if (auto) {
          // B may automatically answer only its own prompt. Keep A's
          // approval open until the host has applied B's role policy.
          await d.type(b, "fixture-bravo");
          await h.until("automatic answer in the second session", () => model.results.has("bravo"), waitForClient);
          expect(asking(a)).toBe(true);
          expect(model.results.has("alpha")).toBe(false);
        }
        await d.type(a, "");
        await h.until("lead allowed", () => model.results.has("alpha"), waitForClient);
        if (!auto) {
          await d.type(b, "fixture-bravo");
          await h.until("second panel asks permission", () => asking(b), waitForClient);
          expect(asking(a)).toBe(false);
          expect(d.output(b)).toContain("keepdeck_task_create");
          expect(model.results.has("bravo")).toBe(false);
          await d.type(b, "");
        }
        await h.until("both roles receive a tool result", () => model.results.size === 2, waitForClient);
        await h.until("both memory results", () => model.identities.size === 2, waitForClient);
        for (const value of model.identities.values()) expect(value).toMatch(/session-\d+/);
        expect(new Set(model.identities.values()).size).toBe(auto ? 1 : 2);
        expect(model.results.get("alpha")).toContain("task-1");
        expect(model.results.get("bravo")).toContain("assignee is set by lead");
        for (const key of ["alpha", "bravo"]) expect(model.first.get(key)).toContain("How to use session");
        expect(model.first.get("alpha")).toContain('as \\"lead\\"');
        expect(model.first.get("bravo")).toContain('as \\"impl-1\\"');
        const sessions = await Promise.all([d.upAndBound(a), d.upAndBound(b)]);
        expect(new Set(sessions).size).toBe(2);

        // Native replaces a JS host that stops answering, and the terminal
        // and its conversation go on: the replacement speaks for the same
        // pane, so the pane's turns still end and its mail still arrives.
        if (isNative) {
          const record: unknown = JSON.parse(readFileSync(foreground(b), "utf8"));
          if (!isJsonRecord(record) || typeof record.pid !== "number") throw new Error("No terminal pid");
          const terminal = record.pid;
          const [hung, ...others] = childrenOf(terminal);
          expect(others).toEqual([]);
          process.kill(hung, "SIGSTOP");
          await d.type(b, "while-host-hangs");
          await h.until("Native replaces its JS host", () =>
            childrenOf(terminal).some((child) => child !== hung), waitForClient);
          const asked = Date.now();
          await d.type(b, "after-host-replaced");
          await h.until("the replaced host's turn ends on the deck", () => {
            const activity = d.runtime.statusTracker.getSnapshot().panes.get(b);
            return model.requests.some((text) => text.includes("after-host-replaced")) &&
              activity?.state === "done" && activity.at >= asked;
          }, waitForClient);
        }

        const body = "only-bravo-marker";
        expect(await d.ask(baseline.paneId, "mail.send", { to: `impl-1@${team}`, kind: "note", body })).toMatchObject({ ok: true });
        await h.until("mail reaches the second model", () => model.requests.some((text) => text.includes(body)), waitForClient);
        expect(model.requests.filter((text) => text.includes(body))).toEqual([expect.stringContaining("fixture-bravo")]);

        // Complete the first conversation's tool call after switching to a new one.
        await d.type(a, "fixture-late");
        await h.until("turn in progress", () => model.first.has("late"), waitForClient);
        if (isNative) {
          await d.type(a, "/new");
        } else {
          // Wait for slash-command completion before accepting it.
          const { inputTerminal } = await import("../src/ipc/terminal");
          const session = d.session(a);
          if (session === null) throw new Error("Missing lead PTY");
          await inputTerminal(session, { kind: "text", text: "/new", by: "person", submit: false });
          await h.until("new session selected", () => /\/new\s+New session/.test(d.output(a)), waitForClient);
          await d.type(a, "");
        }
        await h.until("left the old session", () => readFileSync(foreground(a), "utf8").includes('"home"'), waitForClient);
        await d.type(a, "after-switch");
        await h.until("new session", () => model.requests.some((text) => text.includes("after-switch")), waitForClient);
        model.release();
        await h.until("stale tool rejected", () => model.results.has("late"), waitForClient);
        expect(model.results.get("late")).toContain("one active terminal");
        expect(asking(a) || asking(b)).toBe(false);
        expect(await d.upAndBound(a)).not.toBe(sessions[0]);
        expect(await d.upAndBound(b)).toBe(sessions[1]);
        expect(model.requests.some((text) => text.includes(body) && !text.includes("fixture-bravo"))).toBe(false);

        await d.closeAgent(a);
        await d.type(b, "survives-close");
        await h.until("remaining panel still works", () => model.requests.some((text) => text.includes("survives-close")), waitForClient);
        expect(generations(starts)).toEqual([service]);
        const c = await open(d, team, "lead", client);
        await h.until("replacement joins the same server", () => existsSync(foreground(c)), waitForClient);
        // Mail on home opens the conversation itself. It must open in the
        // pane's directory, not the server's, where KeepDeck has no tools.
        const opening = "opens-in-pane-directory";
        expect(await d.ask(baseline.paneId, "mail.send", { to: `lead@${team}`, kind: "note", body: opening })).toMatchObject({ ok: true });
        await h.until("mail opens a conversation", () => model.requests.some((text) => text.includes(opening)), waitForClient);
        expect(model.offered[model.requests.findIndex((text) => text.includes(opening))]).toContain("keepdeck_task_create");

        // Only terminate the fixture we just started. Verify the executable
        // and command line in case the service has already exited.
        const command = execFileSync("/bin/ps", ["-p", String(pid), "-o", "command="], { encoding: "utf8" });
        expect(command.trim()).toBe(join(root, "opencode") + " serve --stdio --hostname 127.0.0.1 --port 0");
        process.kill(pid, "SIGKILL");
        await h.until("both clients exit on service loss", () => d.slot(b) === "exited" && d.slot(c) === "exited", waitForClient);
        await h.until("failed service released", () => !existsSync(channel), waitForClient);
        expect(generations(starts)).toEqual([service]);

        const recovered = await open(d, await d.teamUp("recovery", { kind: "root" }), "lead", client);
        await h.until("fresh service", () => existsSync(foreground(recovered)), waitForClient);
        expect(model.requests.filter((text) => text.includes("survives-close"))).toHaveLength(1);
        await d.type(recovered, "after-recovery");
        await h.until("manual turn after restart", () => model.requests.some((text) => text.includes("after-recovery")), waitForClient);
        expect(model.requests.filter((text) => text.includes("survives-close"))).toHaveLength(1);
        expect(model.requests.find((text) => text.includes("after-recovery"))).not.toContain(body);
        const restarted = generations(starts);
        expect(restarted).toHaveLength(2);
        expect(existsSync(restarted[1].channel)).toBe(true);
        expect(restarted[1].pid).not.toBe(pid);
        expect(restarted[1].channel).not.toBe(channel);
        await d.closeAgent(recovered);
        await h.until("last lease released", () => !existsSync(restarted[1].channel), waitForClient);
        await d.closeAgent(c);
        await d.closeAgent(b);
        await d.closeAgent(baseline.paneId);
      } finally {
        model.release();
        model.server.closeAllConnections();
        model.server.close();
        registration.dispose();
        d.dispose();
      }
    }, 180_000,
  );
});
