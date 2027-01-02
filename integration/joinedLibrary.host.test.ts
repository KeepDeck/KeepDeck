// @vitest-environment happy-dom
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { API_VERSION, type KeepDeckPlugin } from "@keepdeck/plugin-api";
import kimiManifest from "../plugins/kimi/manifest.json";
import companion from "../plugins/kimi/resources/keepdeck/kimi.plugin.json";
import { kimiMcpEnv } from "../plugins/kimi/src/mcp";
import type { PluginInstall } from "../src/plugins/host/host";
import { startDeck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";
import { flushed } from "../src/testing/host/stage";
import { memoryFixture } from "./memoryFixture";

const COMPANION = resolve("plugins/kimi/resources/keepdeck");

/** An agent that starts the companion's servers as kimi does: detached, from
 * the companion's folder, by its manifest. It asks each for its tools, then
 * calls every library tool at once and notes what it has after each answer. */
const AGENT = `
  const { spawn } = require("node:child_process");
  const { writeFileSync, renameSync } = require("node:fs");
  const start = ({ command, args }) => {
    const server = spawn(command, args, { cwd: ${JSON.stringify(COMPANION)}, stdio: ["pipe", "pipe", "ignore"], detached: true });
    const waiting = new Map();
    let last = 0;
    require("node:readline").createInterface({ input: server.stdout }).on("line", (line) => {
      const reply = JSON.parse(line);
      waiting.get(reply.id)?.(reply);
    });
    return (method, params) => new Promise((answered) => {
      waiting.set(++last, answered);
      server.stdin.write(JSON.stringify({ method, params, jsonrpc: "2.0", id: last }) + "\\n");
    });
  };
  const hello = { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "kimi", version: "2" } };
  (async () => {
    const said = { tools: {}, answers: [] };
    const asks = {};
    await Promise.all(Object.entries(${JSON.stringify(companion.mcpServers)}).map(async ([name, server]) => {
      const ask = asks[name] = start(server);
      await ask("initialize", hello);
      said.tools[name] = (await ask("tools/list", {})).result.tools.map((tool) => tool.name);
    }));
    const { pane } = JSON.parse(process.env.KEEPDECK_BRIDGE);
    await Promise.all(said.tools.library.map(async (name) => {
      const { result } = await asks.library("tools/call", { name, arguments: {} });
      const count = said.answers.push([name, result.content[0].text]);
      const file = "answers-" + pane + "-" + count + ".json";
      writeFileSync(file + ".new", JSON.stringify(said));
      renameSync(file + ".new", file);
    }));
  })();
  process.stdin.resume();
`;

/** Agents of its kind take their library the way kimi's plugin says. */
function pluginFed(script: string): PluginInstall {
  const plugin: KeepDeckPlugin = {
    activate(ctx) {
      ctx.agents.register({
        id: "plugin-fed", label: "Plugin-fed", detect: { bin: "node" },
        hooks: {
          "spawn.plan": (input, output) => {
            output.args.push(script);
            output.env.push(...kimiMcpEnv(input.mcp));
          },
        },
      });
    },
  };
  const kimi = kimiManifest.contributes.agents[0];
  return {
    manifest: {
      id: "keepdeck.test-plugin-fed", name: "Plugin-fed", version: "1.0.0", minApiVersion: API_VERSION,
      category: "cli", description: "An agent fed by a plugin of its CLI",
      capabilities: [{ kind: "exec", commands: ["node"] }],
      contributes: { agents: [{ id: "plugin-fed", label: "Plugin-fed", bin: "node",
        features: kimi.features.filter(({ id }) => id === "session.new" || id === "integration.mcp") }] },
    },
    load: async () => plugin,
  };
}

/** A server whose one tool answers only once `gate` exists. */
function gated(base: string, gate: string) {
  const script = join(base, "gated.cjs");
  writeFileSync(script, `
    const { existsSync } = require("node:fs");
    require("node:readline").createInterface({ input: process.stdin }).on("line", async (line) => {
      const { id, method } = JSON.parse(line);
      if (id == null) return;
      while (method === "tools/call" && !existsSync(${JSON.stringify(gate)})) await new Promise((next) => setTimeout(next, 20));
      const result = method === "initialize"
        ? { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "gated", version: "1" } }
        : method === "tools/list" ? { tools: [{ name: "read", inputSchema: { type: "object" } }] }
        : { content: [{ type: "text", text: "gated" }] };
      console.log(JSON.stringify({ jsonrpc: "2.0", id, ...(method === "server/discover"
        ? { error: { code: -32601, message: "Method not found" } } : { result }) }));
    });
  `);
  // First by name, so its call is the first the deck is handed.
  return { name: "a-gated", body: { transport: "stdio" as const, command: process.execPath, args: [script], env: {} } };
}

/**
 * A CLI that takes MCP servers only from its own plugins, through what
 * KeepDeck ships into kimi. One folder, two projects, the user's own config
 * in it: each pane gets the library of its project, joined by the deck.
 */
describe("an agent handed its library as one server, on the host", () => {
  const host = useHost();

  it("two projects on one folder: each agent gets its own library, beside a config of the user's", async () => {
    const h = host();
    const script = join(h.trees, "plugin-fed.cjs");
    writeFileSync(script, AGENT);
    const mine = join(h.work, ".kimi-code/mcp.json");
    mkdirSync(dirname(mine));
    writeFileSync(mine, "the user's");
    const d = await startDeck(h, {}, { plugins: [pluginFed(script)] });
    try {
      const first = await d.projectUp();
      const second = await d.anotherProject("two", h.work);
      await h.until("the MCP socket is up", () => d.runtime.mcp.status().socket !== null);
      const gate = join(h.trees, "gate");
      const fixture = memoryFixture(h.trees);
      const broken = { name: "broken", body: { transport: "stdio" as const, command: "/usr/bin/false", args: [], env: {} } };
      await d.runtime.mcpLibrary.create({ kind: "global" }, broken, null);
      await d.runtime.mcpLibrary.create({ kind: "project", projectId: first.id }, fixture("one"), null);
      await d.runtime.mcpLibrary.create({ kind: "project", projectId: first.id }, gated(h.trees, gate), null);
      await d.runtime.mcpLibrary.create({ kind: "project", projectId: second.id }, fixture("two"), null);

      const said = async (project: typeof first) => {
        const pane = await d.addAgent({ role: "lead", agentType: "plugin-fed", project, share: true, asker: "user" });
        // A Share is refused if anything moves while it is checked: the next
        // one waits until this start is written, saved and decided on.
        await h.until("the agent is up", () => d.slot(pane) === "live", 15_000);
        await flushed(h, d);
        await d.saveHandled();
        await h.until("the machine has decided on the saved deck", () => d.decided(), 15_000);
        return async (count: number) => {
          const file = join(h.work, `answers-${pane}-${count}.json`);
          await h.until(`the agent has ${count} of its answers`, () => existsSync(file), 15_000);
          const notes: unknown = JSON.parse(readFileSync(file, "utf8"));
          return notes;
        };
      };
      const one = await said(first);
      const two = await said(second);
      expect(await two(1)).toEqual({
        tools: { keepdeck: expect.arrayContaining(["project_list"]), library: ["memory.read"] },
        answers: [["memory.read", expect.stringMatching(/^two-/)]],
      });
      // The gated call went first and holds up no other: its gate opens only
      // once the other's answer is in.
      const memory = ["memory.read", expect.stringMatching(/^one-/)];
      expect(await one(1)).toEqual({
        tools: { keepdeck: expect.arrayContaining(["project_list"]), library: ["a-gated.read", "memory.read"] },
        answers: [memory],
      });
      writeFileSync(gate, "");
      expect(await one(2)).toMatchObject({ answers: [memory, ["a-gated.read", "gated"]] });
      expect(readFileSync(mine, "utf8")).toBe("the user's");
    } finally {
      d.dispose();
    }
  }, 45_000);
});
