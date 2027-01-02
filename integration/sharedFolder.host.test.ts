// @vitest-environment happy-dom
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { API_VERSION, type KeepDeckPlugin, type McpServerSpec } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import type { PluginInstall } from "../src/plugins/host/host";
import { startDeck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";
import { flushed } from "../src/testing/host/stage";
import { memoryFixture } from "./memoryFixture";

/** Where the agent below reads its servers: one file for everyone in the
 * folder, as kimi's is. */
const CONFIG = ".file-fed/mcp.json";

/** An agent that starts every server its folder's file names, detached as
 * kimi does, calls one tool of each and writes the answers down. */
const AGENT = `
  const { spawn } = require("node:child_process");
  const { readFileSync, writeFileSync, renameSync } = require("node:fs");
  const TOOLS = { keepdeck: "project_list", memory: "read" };
  const ask = (name, { command, args }) => new Promise((answered) => {
    const server = spawn(command, args, { stdio: ["pipe", "pipe", "ignore"], detached: true });
    require("node:readline").createInterface({ input: server.stdout }).on("line", (line) => {
      const reply = JSON.parse(line);
      if (reply.id !== 2) return;
      server.stdin.end();
      answered([name, reply.error?.data?.reason ?? reply.result?.content?.[0]?.text ?? line]);
    });
    const say = (message) => server.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + "\\n");
    say({ id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "file-fed", version: "1" } } });
    say({ method: "notifications/initialized" });
    say({ id: 2, method: "tools/call", params: { name: TOOLS[name], arguments: {} } });
  });
  const { mcpServers } = JSON.parse(readFileSync(${JSON.stringify(CONFIG)}, "utf8"));
  const answers = "answers-" + JSON.parse(process.env.KEEPDECK_BRIDGE).pane + ".json";
  Promise.all(Object.entries(mcpServers).map(([name, server]) => ask(name, server))).then((all) => {
    writeFileSync(answers + ".new", JSON.stringify(Object.fromEntries(all)));
    renameSync(answers + ".new", answers);
  });
  process.stdin.resume();
`;

const render = (servers: readonly McpServerSpec[]) => JSON.stringify({
  mcpServers: Object.fromEntries(servers.flatMap((server) =>
    server.transport === "stdio" ? [[server.name, { command: server.command, args: server.args }]] : [])),
});

function fileFed(script: string): PluginInstall {
  const plugin: KeepDeckPlugin = {
    activate(ctx) {
      ctx.agents.register({
        id: "file-fed", label: "File-fed", detect: { bin: "node" },
        hooks: {
          "spawn.plan": (_input, output) => { output.args.push(script); },
          "arm.plan": (input, output) => {
            output.cwd.push({ kind: "file", path: CONFIG, content: render(input.mcp?.servers ?? []) });
          },
        },
      });
    },
  };
  return {
    manifest: {
      id: "keepdeck.test-file-fed", name: "File-fed", version: "1.0.0", minApiVersion: API_VERSION,
      category: "cli", description: "An agent fed by a file in its folder",
      capabilities: [{ kind: "exec", commands: ["node"] }],
      contributes: { agents: [{ id: "file-fed", label: "File-fed", bin: "node", features: [
        { id: "session.new", label: "New", group: "sessions" },
      ] }] },
    },
    load: async () => plugin,
  };
}

/**
 * Agents whose CLI reads its MCP servers from a file in its folder, through
 * the shim KeepDeck ships. The folder has one file, planted for whoever
 * started there first, so what is in it may name no pane: each server reads
 * which pane it serves from its environment.
 */
describe("agents fed their servers by one file, on the host", () => {
  const host = useHost();

  it("two projects on one folder: each agent reaches the deck and its own library as itself", async () => {
    const h = host();
    const script = join(h.trees, "file-fed.cjs");
    writeFileSync(script, AGENT);
    const d = await startDeck(h, {}, { plugins: [fileFed(script)] });
    try {
      const first = await d.projectUp();
      const second = await d.anotherProject("two", h.work);
      await h.until("the MCP socket is up", () => d.runtime.mcp.status().socket !== null);
      const fixture = memoryFixture(h.trees, true);
      await d.runtime.mcpLibrary.create({ kind: "project", projectId: first.id }, fixture("one"), null);
      await d.runtime.mcpLibrary.create({ kind: "project", projectId: second.id }, fixture("two"), null);

      const file = join(h.work, CONFIG);
      let planted: string | undefined;
      const panes: string[] = [];
      for (const [project, tag] of [[first, "one"], [second, "two"]] as const) {
        const pane = await d.addAgent({ role: "lead", agentType: "file-fed", project, share: true, asker: "user" });
        panes.push(pane);
        // A Share is refused if anything moves while it is checked: the next
        // one waits until this start is written, saved and decided on.
        await h.until("the agent is up", () => d.slot(pane) === "live", 15_000);
        await flushed(h, d);
        await d.saveHandled();
        await h.until("the machine has decided on the saved deck", () => d.decided(), 15_000);
        const answers = join(h.work, `answers-${pane}.json`);
        await h.until("the agent's servers answered", () => existsSync(answers), 15_000);
        const said: unknown = JSON.parse(readFileSync(answers, "utf8"));
        expect(said).toEqual({
          keepdeck: expect.stringContaining(project.id),
          memory: expect.stringMatching(new RegExp(`^${tag}-`)),
        });
        const journal = d.journal();
        expect(journal[journal.length - 1]).toMatchObject({
          commandId: "project.list",
          source: { kind: "external", pane: { id: pane } },
        });
        const content = readFileSync(file, "utf8");
        expect(content).not.toContain(present(d.plan(pane)?.token, "the pane's secret"));
        planted ??= content;
        expect(content).toBe(planted);
      }

      // The file stays for whoever is still in the folder, and goes with the
      // last there: the project that planted it.
      const closeProject = async (project: typeof first) => {
        const mark = h.tape.length;
        const consent = await d.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } });
        expect((await d.runtime.orchestrator.close({ kind: "project", project, consent })).kind).toBe("accepted");
        await h.until("the project's close is over", () => d.over(mark), 15_000);
      };
      const closing = h.tape.length;
      await d.closeAgent(present(panes[0], "the first pane"));
      await h.until("the agent's close is over", () => d.over(closing), 15_000);
      expect(existsSync(file)).toBe(true);
      await closeProject(second);
      expect(existsSync(file)).toBe(true);
      await closeProject(first);
      expect(existsSync(file)).toBe(false);
    } finally {
      d.dispose();
    }
  }, 45_000);
});
